//! Search Everywhere reads native buffers on the event thread in short turns.
//! The worker requests a bounded slice at a time. The UI never waits for it.
mod results;
use super::*;
use crate::universal::{Hit, LiveText, Request, Scope, Source, search_batches};
use std::rc::{Rc, Weak};
#[cfg(feature = "desktop-qa")]
use std::time::{Duration, Instant};

const BLOCK: usize = 512 << 10;
const INLINE: usize = 64 << 10;

#[derive(Default)]
pub(super) struct SearchState {
    pub(super) query: String,
    inputs: Vec<Input>,
    skipped: usize,
    local: Vec<Hit>,
    showing_local: bool,
    file_permit: Option<std::sync::mpsc::Sender<()>>,
    #[cfg(feature = "desktop-qa")]
    timing: (usize, usize, Duration),
}

// A directory read can still be blocked in the OS after cancellation.
// Allow two file searches per window. Reserve one more slot for live
// text and commands, even when both disk reads are stuck. Replacing the
// query drops any outstanding permit, waking a waiting worker immediately.
const FILE_WORKERS: usize = 2;
#[derive(Default)]
pub(super) struct Workers {
    running: Vec<u64>,
    deferred: Option<u64>,
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    hold_files: Option<std::sync::mpsc::Receiver<()>>,
}
impl Workers {
    fn available(&mut self, id: u64) -> bool {
        if self.running.contains(&id) {
            return false;
        }
        if self.running.len() > FILE_WORKERS {
            self.deferred = Some(id);
            return false;
        }
        true
    }
    fn finished(&mut self, id: u64) -> bool {
        if let Some(index) = self.running.iter().position(|running| *running == id) {
            self.running.swap_remove(index);
            true
        } else {
            false
        }
    }
}

struct Input {
    index: usize,
    buffer: Weak<Buffer>,
    revision: u64,
}

impl Input {
    fn current(&self, editor: &Editor) -> bool {
        editor.documents.get(self.index).is_some_and(|doc| {
            !doc.private
                && self.buffer.as_ptr() == Rc::as_ptr(&doc.buffer)
                && self.revision == doc.buffer.revision()
        })
    }
}

impl SearchState {
    fn prepare(&mut self, editor: &Editor, id: u64) -> Result<Request, &'static str> {
        let (scope, _) = Scope::parse(&self.query);
        let mut documents = editor
            .documents
            .iter()
            .enumerate()
            .filter(|(i, d)| {
                !d.private
                    && !editor.pages.contains_key(&d.id)
                    && scope.includes(
                        editor.is_scratchpad(*i),
                        d.path.as_deref(),
                        editor.root.as_deref(),
                        &editor.recent_files,
                    )
            })
            .collect::<Vec<_>>();
        documents.sort_by_key(|(i, d)| (*i != editor.active, !d.dirty()));
        let mut remaining = documents::MAX_OPEN_BYTES;
        // Batch small notes so a workspace with many tiny files does not
        // need a round trip to the UI thread per file.
        let mut inline = BLOCK;
        let mut request = Request {
            live: Vec::with_capacity(documents.len()),
            root: editor.root.clone(),
            recent: editor.recent_files.clone(),
            query: self.query.clone(),
            state: editor
                .storage
                .as_ref()
                .map(|s| s.history_dir().parent().unwrap().to_path_buf()),
        };
        for (index, doc) in documents {
            let len = doc.buffer.len() as usize;
            let revision = doc.buffer.revision();
            let kind = if let Some(page) = &doc.large {
                format!("Page {}", page.index + 1)
            } else if editor.is_scratchpad(index) {
                "Scratchpad".into()
            } else if doc.path.is_none() {
                "Untitled".into()
            } else if doc.dirty() {
                "Unsaved".into()
            } else {
                "Open".into()
            };
            let text = if len > remaining || len > crate::files::MAX_EDIT_BYTES as usize {
                // Keep the path in the request to suppress stale disk results.
                self.skipped += 1;
                None
            } else if len <= INLINE.min(inline) {
                inline -= len;
                remaining -= len;
                let text = doc.buffer.range(0..len as i32);
                if text.len() != len {
                    return Err("An open tab could not be read. Try the search again.");
                }
                Some(LiveText::Inline(text))
            } else {
                remaining -= len;
                let sender = editor.sender;
                let slot = self.inputs.len();
                Some(LiveText::Stream {
                    len,
                    read: Box::new(move |from| {
                        let (tx, rx) = std::sync::mpsc::channel();
                        sender.send(Message::SearchRead(id, slot, from, tx));
                        // Closing or superseding the search drops the reply.
                        rx.recv().ok()
                    }),
                })
            };
            request.live.push(Source {
                id: doc.id,
                name: doc.name.clone(),
                kind,
                path: doc.path.clone(),
                revision,
                text,
            });
            self.inputs.push(Input {
                index,
                buffer: Rc::downgrade(&doc.buffer),
                revision,
            });
        }
        Ok(request)
    }
}

impl Editor {
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(in crate::editor) fn qa_search(&self) -> (u64, bool, usize, bool) {
        (
            self.palette.generation.load(Ordering::Relaxed),
            self.palette.waiting,
            self.palette.results.len(),
            self.palette
                .search_workers
                .running
                .contains(&self.palette.generation.load(Ordering::Relaxed)),
        )
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(in crate::editor) fn qa_hold_file_reads(&mut self) -> std::sync::mpsc::Sender<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.palette.search_workers.hold_files = Some(rx);
        tx
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(in crate::editor) fn qa_files_deferred(&self) -> bool {
        self.palette.search.file_permit.is_some()
    }

    pub(in crate::editor) fn search_settings(&mut self) {
        let prefix = "settings:";
        self.palette.mode = Mode::Search;
        self.ui.show_palette("Search settings");
        self.ui.palette_input.set_value(prefix);
        let _ = self.ui.palette_input.set_position(prefix.len() as i32);
        let _ = self.ui.palette_input.set_mark(prefix.len() as i32);
        self.refresh_palette(true);
    }

    pub(in crate::editor) fn search_all(&mut self) {
        self.palette.mode = Mode::Search;
        self.ui.show_palette("Search Everywhere");
        self.refresh_palette(true);
    }

    // A key event can change the native input before PaletteChanged is
    // delivered. Do not apply a queued Return to any earlier search.
    fn search_current(&mut self, id: u64) -> bool {
        if self.palette.mode != Mode::Search
            || !(self.palette.waiting || self.palette.search.showing_local)
            || self.palette.generation.load(Ordering::Relaxed) != id
        {
            return false;
        }
        if self.ui.palette_input.value() != self.palette.search.query
            || !self
                .palette
                .search
                .inputs
                .iter()
                .all(|input| input.current(self))
        {
            self.refresh_palette(true);
            return false;
        }
        true
    }

    fn search_error(&mut self, message: &str) {
        self.palette.enter_when_ready = false;
        self.palette.waiting = false;
        self.ui.set_rows(vec![], 0, message);
    }

    pub(in crate::editor) fn search_read(
        &mut self,
        id: u64,
        slot: usize,
        from: usize,
        reply: std::sync::mpsc::Sender<String>,
    ) {
        if !self.search_current(id) {
            return;
        }
        #[cfg(feature = "desktop-qa")]
        let start = Instant::now();
        let Some(input) = self.palette.search.inputs.get(slot) else {
            return;
        };
        // search_current checked every input's identity, privacy and
        // revision in this same turn. No native pointer leaves this thread.
        let buffer = &self.documents[input.index].buffer;
        let end = buffer.align((from + BLOCK).min(buffer.len() as usize) as i32);
        let chunk = buffer.range(from as i32..end);
        if chunk.is_empty() || chunk.len() + from != end as usize {
            self.search_error("An open tab could not be read. Try the search again.");
            return;
        }
        #[cfg(feature = "desktop-qa")]
        {
            let timing = &mut self.palette.search.timing;
            timing.0 += 1;
            timing.1 = timing.1.max(chunk.len());
            timing.2 = timing.2.max(start.elapsed());
        }
        let _ = reply.send(chunk);
    }

    pub(in crate::editor) fn begin_search(&mut self, id: u64) {
        if !self.search_current(id) || !self.palette.search_workers.available(id) {
            return;
        }
        let mut state = std::mem::take(&mut self.palette.search);
        let request = state.prepare(self, id);
        self.palette.search = state;
        let req = match request {
            Ok(request) => request,
            Err(message) => {
                self.search_error(message);
                return;
            }
        };
        let sender = self.sender;
        let token = self.palette.generation.clone();
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        let hold = self.palette.search_workers.hold_files.take();
        if std::thread::Builder::new()
            .name("search-everywhere".into())
            .spawn(move || {
                let current = || token.load(Ordering::Relaxed) == id;
                #[cfg(feature = "desktop-qa")]
                let start = Instant::now();
                let hits = search_batches(req, current, |local| {
                    if !current() {
                        return false;
                    }
                    let (grant, ready) = std::sync::mpsc::channel();
                    sender.send(Message::SearchLocal(id, local, grant));
                    if ready.recv().is_err() {
                        return false;
                    }
                    // Simulate an operating system read that is still blocked
                    // after the user has replaced the query.
                    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                    if let Some(gate) = hold {
                        let _ = gate.recv();
                    }
                    true
                });
                #[cfg(feature = "desktop-qa")]
                eprintln!(
                    "Search worker {:.3} ms",
                    start.elapsed().as_secs_f64() * 1000.
                );
                // Even an obsolete worker must release its slot.
                sender.send(Message::SearchDone(
                    id,
                    if current() { hits } else { vec![] },
                ));
            })
            .is_err()
        {
            self.search_error("Could not start the search. Try again.");
        } else {
            self.palette.search_workers.running.push(id);
        }
    }

    fn allow_file_reads(&mut self) {
        if self.palette.search_workers.running.len() <= FILE_WORKERS
            && let Some(grant) = self.palette.search.file_permit.take()
        {
            let _ = grant.send(());
        }
    }

    pub(in crate::editor) fn search_local(
        &mut self,
        id: u64,
        local: Vec<Hit>,
        grant: std::sync::mpsc::Sender<()>,
    ) {
        if !self.search_current(id) {
            return;
        }
        self.palette.search.file_permit = Some(grant);
        self.allow_file_reads();
        if !local.is_empty() {
            self.palette.search.local = local;
            // A fast local drive should produce a single paint. Show the
            // prefix independently only when the file scan takes longer.
            let sender = self.sender;
            app::add_timeout3(0.032, move |_| sender.send(Message::SearchReveal(id)));
        }
    }

    pub(in crate::editor) fn search_reveal(&mut self, id: u64) {
        if !self.search_current(id) || self.palette.search.local.is_empty() {
            return;
        }
        let hits = std::mem::take(&mut self.palette.search.local);
        self.show_search_hits(hits, true);
        if self.palette.search.showing_local {
            // Do not flash a busy label on routine local searches.
            let sender = self.sender;
            app::add_timeout3(0.220, move |_| sender.send(Message::SearchProgress(id)));
        }
    }

    pub(in crate::editor) fn search_progress(&mut self, id: u64) {
        if self.palette.search.showing_local && self.search_current(id) {
            self.ui.reading_files();
        }
    }

    pub(in crate::editor) fn search_done(&mut self, id: u64, hits: Vec<Hit>) {
        if !self.palette.search_workers.finished(id) {
            return;
        }
        self.allow_file_reads();
        if let Some(next) = self.palette.search_workers.deferred.take() {
            self.begin_search(next);
            return;
        }
        if !self.search_current(id) {
            return;
        }
        #[cfg(feature = "desktop-qa")]
        {
            let (n, bytes, max) = self.palette.search.timing;
            if n > 0 {
                eprintln!(
                    "Search read {n} windows, largest {bytes} bytes, longest {:.3} ms",
                    max.as_secs_f64() * 1000.
                );
            }
        }
        self.palette.search.local.clear();
        self.show_search_hits(hits, false);
    }
}

#[test]
fn two_slow_reads_leave_room_for_live_text_and_only_the_latest_deferred_query() {
    let mut workers = Workers::default();
    assert!(workers.available(5));
    workers.running.push(5);
    assert!(!workers.available(5));
    assert!(workers.available(6));
    workers.running.push(6);
    assert!(workers.available(7));
    workers.running.push(7);
    for id in 8..50 {
        assert!(!workers.available(id));
    }
    assert!(!workers.finished(4));
    assert!(workers.finished(6));
    assert_eq!(workers.deferred.take(), Some(49));
    assert!(workers.available(49));
    workers.running.push(49);
    assert!(workers.finished(5));
    assert!(workers.finished(49));
    assert!(workers.finished(7));
    assert!(workers.running.is_empty());
}
