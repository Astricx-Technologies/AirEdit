//! A version belongs to a single read-only buffer. Changing a snapshot must
//! never assign to the working file or read a path supplied by the document.
use super::*;
pub(super) struct Track {
    pub list: Arc<Vec<crate::history::Version>>,
    pub at: usize,
    pub seq: u64,
    pub live: u64,
    pub reading: bool,
    pub queued: Option<usize>,
}
impl Editor {
    pub(super) fn choose_snapshot(&mut self, page: u64, at: usize) {
        if self.document().id != page {
            return;
        }
        let Some(view) = self.pages.get(&page).and_then(|p| p.comparison.as_ref()) else {
            return;
        };
        let [left, live] = view.source().ids;
        let Some(track) = self.snapshots.get_mut(&left).filter(|t| t.live == live) else {
            return;
        };
        let Some(version) = track.list.get(at).cloned() else {
            return;
        };
        if track.reading {
            track.queued = Some(at);
            return;
        }
        if track.at == at {
            return;
        }
        track.reading = true;
        track.seq = track.seq.wrapping_add(1);
        let seq = track.seq;
        let sender = self.sender;
        std::thread::spawn(move || {
            sender.send(Message::HistoryLoaded(
                page,
                left,
                seq,
                at,
                crate::history::read(&version),
            ))
        });
    }
    pub(super) fn load_snapshot(
        &mut self,
        page: u64,
        left: u64,
        seq: u64,
        at: usize,
        result: std::io::Result<String>,
    ) {
        let Some(active) = self.snapshots.get_mut(&left).filter(|t| t.seq == seq) else {
            return;
        };
        active.reading = false;
        if let Some(next) = active.queued.take()
            && next != at
        {
            self.choose_snapshot(page, next);
            return;
        }
        if self.document().id != page {
            return;
        }
        let Some(view) = self
            .pages
            .get_mut(&page)
            .and_then(|p| p.comparison.as_mut())
        else {
            return;
        };
        let Some(track) = self
            .snapshots
            .get_mut(&left)
            .filter(|t| t.seq == seq && view.source().ids == [left, t.live])
        else {
            return;
        };
        let Ok(text) = result else {
            self.ui
                .notice("Snapshot unavailable. Open Local History again.");
            return;
        };
        let Some(doc) = self
            .documents
            .iter_mut()
            .find(|d| d.id == left && d.read_only && d.path.is_none())
        else {
            return;
        };
        if text.contains('\0') {
            return;
        }
        doc.buffer
            .set_text(text.replace("\r\n", "\n").replace('\r', "\n"));
        doc.mark_applied();
        track.at = at;
        view.snapshot_selected(at);
        self.refresh_comparison(page);
        self.ui.notice("Local history · Snapshot changed");
    }
}
