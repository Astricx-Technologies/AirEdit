//! A single worker owns the changed JSON tree for the lifetime of the picker.
//! A keystroke only replaces the latest request. The UI receives at most one
//! page of rows, with exact byte ranges from the pair the user opened.
use super::*;
use crate::workbench::json_diff::{self, Location, Page, Target};
use std::sync::{Mutex, mpsc};

#[derive(Default)]
struct Requests {
    sequence: AtomicU64,
    latest: Mutex<Option<(u64, Location)>>,
}

pub(super) struct Browser {
    page: u64,
    comparison: u64,
    ids: [u64; 2],
    location: Location,
    requests: Arc<Requests>,
    wake: mpsc::SyncSender<()>,
}

impl Drop for Browser {
    fn drop(&mut self) {
        // Dropping the sender wakes an idle worker. Zero also cancels an
        // in-progress parse even when no other palette opens.
        self.requests.sequence.store(0, Ordering::Relaxed);
    }
}

impl Browser {
    fn current(&self, editor: &Editor) -> bool {
        editor.document().id == self.page
            && editor
                .pages
                .get(&self.page)
                .and_then(|p| p.comparison.as_ref())
                .is_some_and(|v| {
                    v.generation() == self.comparison
                        && v.is_current()
                        && v.editor(0).visible_r()
                        && v.source().ids == self.ids
                })
    }

    fn request(&mut self, query: String) {
        if query != self.location.query {
            self.location.filter(query);
        }
        let serial = self.requests.sequence.fetch_add(1, Ordering::Relaxed) + 1;
        *self.requests.latest.lock().unwrap() = Some((serial, self.location.clone()));
        // A full channel means the pending wakeup already covers this edit.
        let _ = self.wake.try_send(());
    }
}

pub(crate) struct ChangesResult {
    requests: Arc<Requests>,
    serial: u64,
    result: Result<Page, &'static str>,
}

impl Editor {
    pub(in crate::editor) fn json_waiting(&self) -> bool {
        self.palette.mode == Mode::Changes && self.palette.waiting
    }
    pub(in crate::editor) fn compare_json_paths(&mut self) {
        let page = self.document().id;
        let Some(view) = self.pages.get(&page).and_then(|p| p.comparison.as_ref()) else {
            self.ui
                .notice("Open a side-by-side comparison of two JSON documents.");
            return;
        };
        if !view.editor(0).visible_r() {
            self.ui
                .notice("Choose Side by side to reveal JSON values in both panes.");
            return;
        }
        if !view.is_current() || view.pending {
            self.ui.notice("Wait for comparison to finish.");
            return;
        }
        let source = view.source();
        if source.before.len() + source.after.len() > json_diff::LIMIT {
            self.ui
                .notice("Choose two JSON documents up to 2 MiB combined.");
            return;
        }
        let pair = [source.before.clone(), source.after.clone()];
        let (wake, rx) = mpsc::sync_channel(1);
        let browser = Browser {
            page,
            comparison: view.generation(),
            ids: source.ids,
            location: Location::default(),
            requests: Arc::default(),
            wake,
        };
        drop(source);
        let requests = browser.requests.clone();
        let sender = self.sender;
        if std::thread::Builder::new()
            .name("json-changes".into())
            .spawn(move || {
                let mut root = None;
                while rx.recv().is_ok() {
                    let Some((serial, location)) = requests.latest.lock().unwrap().take() else {
                        continue;
                    };
                    let closed = || requests.sequence.load(Ordering::Relaxed) == 0;
                    if closed() {
                        break;
                    }
                    let tree = root.get_or_insert_with(|| {
                        let inputs = pair.each_ref().map(|s| s.slice(0..s.len()));
                        #[cfg(feature = "desktop-qa")]
                        let start = std::time::Instant::now();
                        let changes = json_diff::compare([&inputs[0], &inputs[1]], closed);
                        #[cfg(feature = "desktop-qa")]
                        eprintln!(
                            "JSON changes worker {:.3} ms",
                            start.elapsed().as_secs_f64() * 1e3
                        );
                        changes
                    });
                    let cancelled = || requests.sequence.load(Ordering::Relaxed) != serial;
                    let result = tree
                        .as_ref()
                        .map_err(|&e| e)
                        .and_then(|entry| entry.page(&location, cancelled));
                    if !cancelled() {
                        sender.send(Message::JsonChanges(Box::new(ChangesResult {
                            requests: requests.clone(),
                            serial,
                            result,
                        })));
                    }
                }
            })
            .is_err()
        {
            self.ui.notice("Couldn’t open JSON changes. Try again.");
            return;
        }
        self.palette.mode = Mode::Changes;
        self.palette.changes = Some(browser);
        self.palette.items.clear();
        self.ui.show_palette("JSON changes · Arrays by position");
        self.refresh_palette(true);
    }

    pub(super) fn filter_changes(&mut self, query: String) {
        let Some(browser) = self.palette.changes.as_mut() else {
            return;
        };
        self.palette.filtered_text = query.clone();
        self.palette.waiting = true;
        self.palette.results.clear();
        browser.request(query);
        self.ui.search_pending();
    }

    fn current_changes(&mut self) -> bool {
        if self
            .palette
            .changes
            .as_ref()
            .is_some_and(|b| b.current(self))
        {
            return true;
        }
        self.close_palette();
        self.ui.notice("The JSON changed. Browse changes again.");
        false
    }

    pub(in crate::editor) fn json_changes_ready(&mut self, reply: ChangesResult) {
        if self.palette.mode != Mode::Changes
            || !self
                .palette
                .changes
                .as_ref()
                .is_some_and(|b| Arc::ptr_eq(&reply.requests, &b.requests))
            || reply.serial != reply.requests.sequence.load(Ordering::Relaxed)
            || !self.current_changes()
        {
            return;
        }
        if self.ui.palette_input.value() != self.palette.filtered_text {
            self.refresh_palette(true);
            return;
        }
        let page = match reply.result {
            Err(reason) => {
                self.close_palette();
                self.ui.notice(reason);
                return;
            }
            Ok(page) => page,
        };
        self.palette.waiting = false;
        self.ui.palette_caption(&page.title);
        self.palette.position = page.selected;
        let rows = page
            .items
            .into_iter()
            .map(|item| {
                self.palette.results.push(Choice::JsonChange(item.target));
                Row {
                    title: item.title,
                    detail: item.detail,
                    sample: None,
                    shortcut: match item.icon {
                        Control::Back => "←",
                        Control::Right if self.palette.filtered_text.is_empty() => "→",
                        _ => "",
                    },
                    icon: Some(PaletteIcon::Control(item.icon)),
                }
            })
            .collect();
        self.ui
            .set_rows(rows, page.selected, "No matching changes in this branch");
        let movement = std::mem::take(&mut self.palette.movement);
        if movement != 0 {
            self.move_palette(movement);
        }
        if std::mem::take(&mut self.palette.enter_when_ready) {
            self.pick_palette(usize::MAX);
        }
    }

    pub(in crate::editor) fn step_json_branch(&mut self, forward: bool) {
        if self.palette.mode != Mode::Changes
            || self.palette.waiting
            || !self.ui.palette_input.value().is_empty()
        {
            return;
        }
        let Some(browser) = self.palette.changes.as_ref() else {
            return;
        };
        let location = if forward {
            match self.selected_choice() {
                Some(Choice::JsonChange(Target::Open(loc))) if loc.below(&browser.location) => {
                    Some(loc.clone())
                }
                _ => None,
            }
        } else {
            browser.location.parent()
        };
        if let Some(location) = location {
            self.pick_change(Target::Open(location));
        }
    }

    pub(super) fn pick_change(&mut self, target: Target) {
        if !self.current_changes() {
            return;
        }
        match target {
            Target::Open(location) => {
                self.ui.palette_input.set_value(&location.query);
                self.palette.changes.as_mut().unwrap().location = location;
                self.refresh_palette(true);
            }
            Target::Reveal { spans, branch } => {
                self.close_palette();
                let page = self.document().id;
                if let Some(view) = self
                    .pages
                    .get_mut(&page)
                    .and_then(|p| p.comparison.as_mut())
                {
                    if view.reveal_json(spans, branch) {
                        self.ui.notice(if branch {
                            crate::ui::JSON_BRANCH
                        } else {
                            crate::ui::JSON_VALUE
                        });
                    } else if view.source().keyed.is_none() {
                        self.ui.notice(crate::ui::JSON_BLOCK);
                    }
                }
            }
        }
    }
}
