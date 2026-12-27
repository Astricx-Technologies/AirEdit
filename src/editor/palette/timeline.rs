//! The timeline picker never opens project files until a batch is chosen.
//! Keep a single worker and replace queued work on rapid close or reselection.
use super::*;
use crate::folder::{self, timeline};
use std::io;

#[derive(Default)]
pub(super) struct Picker {
    pub(super) query: String,
    entries: Option<Vec<timeline::Summary>>,
    running: bool,
    queued: Option<(u64, Job)>,
    opening: bool,
}

impl Picker {
    pub(super) fn dismiss(&mut self) {
        self.entries = None;
        self.queued = None;
        self.query.clear();
        self.opening = false;
    }
}

enum Job {
    List(PathBuf),
    Review(PathBuf),
}

enum Reply {
    List(Vec<timeline::Summary>),
    Review(folder::Preview),
}

pub(crate) struct TimelineResult {
    generation: u64,
    result: io::Result<Reply>,
}

impl Editor {
    pub(in crate::editor) fn choose_timeline(&mut self) {
        if self.folder_state.applying {
            self.ui
                .notice("Wait for the current folder edit to finish.");
            return;
        }
        let Some(root) = self.storage.as_ref().map(Storage::history_dir) else {
            self.ui.notice("History is available in the main session.");
            return;
        };
        self.palette.timeline.dismiss();
        self.palette.mode = Mode::Timeline;
        self.ui.show_palette("Folder Edit Timeline");
        self.refresh_palette(true);
        self.queue_batch(Job::List(root));
    }

    pub(super) fn open_batch(&mut self, path: PathBuf) {
        self.palette.timeline.opening = true;
        self.palette.waiting = true;
        self.palette.results.clear();
        self.ui.search_pending();
        self.queue_batch(Job::Review(path));
    }

    fn queue_batch(&mut self, job: Job) {
        let generation = self.palette.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.palette.timeline.queued = Some((generation, job));
        self.run_batch();
    }

    fn run_batch(&mut self) {
        if self.palette.timeline.running {
            return;
        }
        let Some((generation, job)) = self.palette.timeline.queued.take() else {
            return;
        };
        let sender = self.sender;
        let live = self.palette.generation.clone();
        self.palette.timeline.running = true;
        if std::thread::Builder::new()
            .name("folder-timeline".into())
            .spawn(move || {
                let active = || live.load(Ordering::Relaxed) == generation;
                let result = match job {
                    Job::List(root) => timeline::summaries(&root, active).map(Reply::List),
                    Job::Review(path) => timeline::review_while(&path, active).map(Reply::Review),
                };
                sender.send(Message::TimelineReady(Box::new(TimelineResult {
                    generation,
                    result,
                })));
            })
            .is_err()
        {
            self.palette.timeline.running = false;
            self.close_palette();
            self.ui.notice("Could not start the timeline reader.");
        }
    }

    pub(super) fn timeline_rows(&mut self, query: String) {
        let picker = &mut self.palette.timeline;
        if picker.opening && picker.query == query {
            self.palette.waiting = true;
            return;
        }
        if picker.opening {
            self.palette.generation.fetch_add(1, Ordering::Relaxed);
            picker.queued = None;
            picker.opening = false;
        }
        picker.query = query;
        self.palette.results.clear();
        let Some(entries) = &picker.entries else {
            self.palette.waiting = true;
            self.ui.set_rows(Vec::new(), 0, "Reading previous edits…");
            return;
        };
        let lower = picker.query.trim().to_lowercase();
        let mut rows = Vec::new();
        for entry in entries {
            if let Some(name) = entry.matching_file(&lower) {
                rows.push(Row {
                    title: entry.title(name),
                    detail: entry.when.clone(),
                    icon: Some(if entry.single_file() {
                        PaletteIcon::File(FileIcon::for_name(name))
                    } else {
                        PaletteIcon::Control(Control::History)
                    }),
                    shortcut: "",
                    sample: None,
                });
                self.palette
                    .results
                    .push(Choice::Timeline(entry.path.clone()));
            }
        }
        let empty = if entries.is_empty() {
            "No saved folder edits. Check Local History in Settings."
        } else {
            "No batches match this file name or date."
        };
        self.palette.position = self.palette.position.min(rows.len().saturating_sub(1));
        self.ui.set_rows(rows, self.palette.position, empty);
    }

    pub(in crate::editor) fn finish_timeline(&mut self, result: TimelineResult) {
        self.palette.timeline.running = false;
        if self.palette.mode != Mode::Timeline {
            self.palette.timeline.dismiss();
            return;
        }
        if self.palette.generation.load(Ordering::Relaxed) != result.generation {
            self.run_batch();
            return;
        }
        let changed = self.ui.palette_input.value() != self.palette.timeline.query;
        if self.palette.timeline.opening && changed {
            self.refresh_palette(true);
            return;
        }
        match result.result {
            Ok(Reply::List(entries)) => {
                self.palette.timeline.entries = Some(entries);
                self.refresh_palette(changed);
                let movement = std::mem::take(&mut self.palette.movement);
                if movement != 0 {
                    self.move_palette(movement);
                }
                if std::mem::take(&mut self.palette.enter_when_ready) {
                    self.pick_palette(usize::MAX);
                }
            }
            Ok(Reply::Review(preview)) => {
                self.close_palette();
                if self.folder_state.applying {
                    self.ui
                        .notice("Wait for the current folder edit to finish.");
                    return;
                }
                let previous = std::mem::take(&mut self.folder_state.undo);
                #[cfg(feature = "desktop-qa")]
                let start = std::time::Instant::now();
                self.show_undo(previous, Ok(preview));
                #[cfg(feature = "desktop-qa")]
                eprintln!(
                    "Timeline review UI through layout {:.3} ms",
                    start.elapsed().as_secs_f64() * 1000.
                );
            }
            Err(reason) => {
                self.close_palette();
                self.error("Cannot read folder edit timeline", reason);
            }
        }
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(in crate::editor) fn qa_timeline_loading(&self) -> bool {
        self.palette.timeline.running
            || (self.palette.mode == Mode::Timeline && self.palette.waiting)
    }
}
