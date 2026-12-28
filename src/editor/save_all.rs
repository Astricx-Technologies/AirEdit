//! Save named, ordinary documents through the existing bounded writers.
//! Keep identities rather than tab indices, which can move during a save.
use super::*;
#[derive(Default)]
pub(super) struct Batch {
    pending: HashMap<u64, String>,
    written: usize,
    attention: Vec<String>,
}
impl Batch {
    pub(super) fn contains(&self, id: u64) -> bool {
        self.pending.contains_key(&id)
    }
    pub(super) fn fail(&mut self, id: u64, why: &str) -> bool {
        if let Some(name) = self.pending.remove(&id) {
            self.attention.push(format!("{name}  ·  {why}"));
            true
        } else {
            false
        }
    }
    pub(super) fn success(&mut self, id: u64, newer: bool) {
        if let Some(name) = self.pending.remove(&id) {
            self.written += 1;
            if newer {
                self.attention
                    .push(format!("{name}  ·  Newer edits remain unsaved"));
            }
        }
    }
}
impl Editor {
    pub(super) fn save_all(&mut self) {
        if !self.batch.pending.is_empty() {
            self.ui.notice("Save All is already running.");
            return;
        }
        let labels = self.tab_labels();
        for (i, label) in labels.into_iter().enumerate() {
            let doc = &self.documents[i];
            if !self.is_tab_dirty(doc) {
                continue;
            }
            if doc.private {
                self.batch
                    .attention
                    .push("Private tab  ·  Save a copy explicitly".into());
                continue;
            }
            let id = doc.id;
            let reason = if self.saves.contains_key(&id) {
                Some("Save in progress")
            } else if self.pages.contains_key(&id)
                || self.folder_state.sheets.contains_key(&id)
                || doc.review.is_some()
                || self.page_edits.contains_key(&id)
            {
                Some("Review or export separately")
            } else if doc.read_only || doc.large.is_some() {
                Some("Read-only")
            } else if doc.format.mixed {
                Some("Review mixed line endings")
            } else if self.is_scratchpad(i) {
                Some("Managed by Scratchpad")
            } else if let Some(p) = &doc.path {
                (self.disk_watch.changed.contains(p)
                    || self.disk_watch.missing.contains(p)
                    || doc.stamp.is_none())
                .then_some("Review changes on disk")
            } else {
                Some("Choose a filename with Save As")
            };
            if let Some(why) = reason {
                self.batch.attention.push(format!("{label}  ·  {why}"));
                continue;
            }
            self.batch.pending.insert(id, label);
            self.save(i, false);
            if !self.saves.contains_key(&id) {
                self.batch.fail(id, "Busy or unavailable");
            }
        }
        self.finish_batch();
    }
    pub(super) fn finish_batch(&mut self) {
        let n = self.batch.pending.len();
        if n > 0 {
            self.ui.notice(&format!("Saving {n}…"));
            return;
        }
        let Batch {
            written, attention, ..
        } = std::mem::take(&mut self.batch);
        let summary = format!(
            "Saved {written} {} · {} need attention",
            if written == 1 { "file" } else { "files" },
            attention.len()
        );
        if !attention.is_empty() {
            if self.documents.len() + self.pending.len() < documents::MAX_TABS {
                self.report_tab(
                    "Save All summary".into(),
                    Ok(format!("{summary}\n\n{}", attention.join("\n"))),
                );
            } else {
                self.ui.show_error(&summary, &attention.join("\n"));
            }
        }
        self.ui.notice(if written == 0 && attention.is_empty() {
            "No unsaved edits"
        } else {
            &summary
        });
    }
}
#[test]
fn batch_tracks_identity_once_even_after_tabs_move() {
    let mut batch = Batch::default();
    batch.pending.insert(1, "a".into());
    batch.pending.insert(2, "b".into());
    batch.pending.insert(3, "c".into());
    batch.success(2, true);
    batch.success(2, false);
    assert!(batch.fail(1, "Changed on disk"));
    assert!(!batch.fail(1, "Repeated"));
    batch.success(3, false);
    assert_eq!(batch.written, 2);
    assert_eq!(
        batch.attention,
        ["b  ·  Newer edits remain unsaved", "a  ·  Changed on disk"]
    );
    assert!(batch.pending.is_empty());
}
