//! The event thread owns the live buffers. Workers receive complete UTF-8
//! pieces and perform conversion, history capture, sync and atomic replacement.
use super::{Editor, Message, app};
use crate::{
    buffer::Snapshot,
    document::{Document, MERGE_BASE_BYTES},
    files::{self, DiskStamp, Encoding, Format},
};
use std::{
    io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc::{self, SyncSender, TrySendError},
    time::{Duration, Instant},
};

const WRITERS: usize = 2;

#[derive(Default)]
pub(super) enum After {
    #[default]
    Stay,
    Close(Vec<u64>),
    EndCapture(u64),
    Quit(QuitPlan),
}

// Waiting for a save must not turn a previous Quit into a request to close
// new work. Include auxiliary JSON inputs, which live outside document buffers.
#[derive(PartialEq)]
pub(super) struct QuitPlan {
    active: u64,
    tabs: Vec<(u64, u64, Format, Option<u64>)>,
}

impl QuitPlan {
    pub(super) fn capture(editor: &Editor) -> Self {
        let tabs = editor
            .documents
            .iter()
            .map(|doc| {
                let json = editor
                    .pages
                    .get(&doc.id)
                    .and_then(|page| page.json_pad.as_ref())
                    .map(|pad| pad.input.revision());
                // Normalizing mixed endings during this save is expected.
                let format = Format {
                    mixed: false,
                    ..doc.format
                };
                (doc.id, doc.buffer.revision(), format, json)
            })
            .collect();
        Self {
            active: editor.document().id,
            tabs,
        }
    }
}

impl After {
    // Saving during Close or Quit always protects the editable input, even
    // if keyboard focus is currently in the read-only result.
    pub(super) fn export_output(&self, pad: &crate::workbench::JsonPad) -> bool {
        matches!(self, Self::Stay) && pad.selected() == 1
    }

    pub(super) fn quit(editor: &Editor) -> Self {
        Self::Quit(QuitPlan::capture(editor))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Document,
    PrivateExport,
    JsonInput,
    JsonOutput,
    Note,
}

#[derive(Clone)]
struct Destination {
    path: PathBuf,
    expected: Option<DiskStamp>,
    format: Format,
    kind: Kind,
    history: Option<(PathBuf, Encoding)>,
}

pub(crate) struct Written {
    stamp: DiskStamp,
    base: Option<String>,
    history_failed: bool,
}

pub(super) struct Job {
    token: u64,
    snapshot: Snapshot,
    target: Destination,
    running: bool,
    tx: Option<SyncSender<io::Result<String>>>,
    pending: Option<io::Result<String>>,
    queued: Option<Snapshot>,
    after: After,
    #[cfg(feature = "desktop-qa")]
    peak: Duration,
}

impl Job {
    pub(super) fn pause_history(&mut self) {
        // A queued follow-up must respect an opt-out, even across resume.
        self.target.history = None;
    }

    pub(super) fn path(&self) -> &Path {
        &self.target.path
    }

    fn compatible(&self, doc: &Document) -> bool {
        doc.format == self.target.format && Rc::ptr_eq(&doc.buffer, &self.snapshot.buffer)
    }

    pub(super) fn follows(&mut self, doc: &Document, after: After) -> bool {
        if self.compatible(doc)
            && self.queued.as_ref().unwrap_or(&self.snapshot).revision == doc.buffer.revision()
        {
            self.after = after;
            return true;
        }
        false
    }

    pub(super) fn queue(&mut self, doc: &Document, after: After) -> bool {
        if !self.compatible(doc) || self.target.kind == Kind::PrivateExport {
            return false;
        }
        if !self.follows(doc, After::Stay) {
            self.queued = Some(Snapshot::new(&doc.buffer));
        }
        self.after = after;
        true
    }

    fn pump(&mut self) -> Option<f64> {
        let start = Instant::now();
        let tx = self.tx.as_ref()?;
        for _ in 0..4 {
            let part = self
                .pending
                .take()
                .or_else(|| self.snapshot.next_block().transpose())?;
            let failed = part.is_err();
            match tx.try_send(part) {
                Ok(()) if failed => return None,
                Ok(()) => {}
                Err(TrySendError::Disconnected(_)) => return None,
                Err(TrySendError::Full(part)) => {
                    self.pending = Some(part);
                    return Some(0.004);
                }
            }
            if start.elapsed() >= Duration::from_millis(2) {
                break;
            }
        }
        Some(0.001)
    }
}

impl Destination {
    fn write(mut self, len: usize, rx: mpsc::Receiver<io::Result<String>>) -> io::Result<Written> {
        let mut base = (!matches!(self.kind, Kind::PrivateExport | Kind::JsonOutput)
            && len <= MERGE_BASE_BYTES)
            .then(|| String::with_capacity(len));
        if self.history.is_some()
            && let Some(stamp) = &self.expected
        {
            let now = DiskStamp::read(&self.path)?;
            if now.as_ref() != Some(stamp)
                && let Some(revised) = stamp.reconcile(&self.path, now.as_ref())?
            {
                self.expected = Some(revised);
            }
        }
        let history_failed = match (&self.history, &self.expected) {
            (Some((dir, encoding)), Some(stamp)) => {
                crate::history::capture(dir, &self.path, stamp, *encoding).is_err()
            }
            _ => false,
        };
        // A disconnect before the promised size cancels the temporary file.
        let mut remaining = len;
        let blocks = std::iter::from_fn(|| {
            if remaining == 0 {
                return None;
            }
            Some(
                rx.recv()
                    .unwrap_or_else(|_| Err(io::Error::other("Save interrupted.")))
                    .and_then(|part| {
                        if part.is_empty() || part.len() > remaining {
                            return Err(io::Error::other("Invalid save block."));
                        }
                        remaining -= part.len();
                        if let Some(text) = base.as_mut() {
                            text.push_str(&part);
                        }
                        Ok(part)
                    }),
            )
        });
        let stamp = files::save_blocks(
            &self.path,
            self.expected.as_ref(),
            blocks,
            self.format,
            self.kind == Kind::Note,
        )?;
        Ok(Written {
            stamp,
            base,
            history_failed,
        })
    }
}

impl Editor {
    pub(super) fn saving_to(&self, path: &Path) -> bool {
        self.pdf_path.as_deref() == Some(path) || self.saves.values().any(|job| job.path() == path)
    }

    pub(super) fn start_stream_save(
        &mut self,
        index: usize,
        path: PathBuf,
        expected: Option<DiskStamp>,
        after: After,
    ) -> bool {
        let doc = &self.documents[index];
        let source = doc.path.as_ref() == Some(&path);
        // Tool tabs have an empty placeholder document. Export the pane
        // selected by the user while keeping both it and its origin unbound.
        let (kind, buffer) =
            if let Some(pad) = self.pages.get(&doc.id).and_then(|p| p.json_pad.as_ref()) {
                if !after.export_output(pad) {
                    (Kind::JsonInput, &pad.input)
                } else if pad.can_export_output() {
                    (Kind::JsonOutput, &pad.output)
                } else {
                    self.ui.notice("There is no current JSON output to save.");
                    return false;
                }
            } else if doc.private {
                (Kind::PrivateExport, &doc.buffer)
            } else if source && self.is_scratchpad(index) {
                (Kind::Note, &doc.buffer)
            } else {
                (Kind::Document, &doc.buffer)
            };
        if self.writing_page == Some(doc.id)
            || self
                .writing_page
                .and_then(|id| self.page_edits.get(&id))
                .is_some_and(|patch| patch.path == path)
            || self.pending.contains_key(&path)
            || self.saving_to(&path)
            || self.saves.contains_key(&doc.id)
            || self.folder_state.applying
        {
            self.ui
                .notice("A file operation is in progress. Save again when it finishes.");
            return false;
        }
        let history = if matches!(kind, Kind::Document | Kind::JsonInput | Kind::JsonOutput)
            && !self.is_scratchpad(index)
            && !self.history_paused
            && !self.is_state_path(&path)
        {
            self.storage.as_ref().map(|store| {
                (
                    store.history_dir(),
                    if source {
                        doc.format.encoding
                    } else {
                        Encoding::Utf8
                    },
                )
            })
        } else {
            None
        };
        let target = Destination {
            path,
            expected,
            kind,
            format: doc.format,
            history,
        };
        let id = doc.id;
        self.enqueue_save(id, Snapshot::new(buffer), target, after);
        self.saves.contains_key(&id)
    }

    fn enqueue_save(&mut self, id: u64, snapshot: Snapshot, target: Destination, after: After) {
        let token = self.next_id();
        let note = target.kind == Kind::Note;
        self.saves.insert(
            id,
            Job {
                token,
                snapshot,
                target,
                running: false,
                tx: None,
                pending: None,
                queued: None,
                after,
                #[cfg(feature = "desktop-qa")]
                peak: Duration::ZERO,
            },
        );
        if !note {
            self.ui.notice("Saving…");
        }
        self.launch_saves();
    }

    // At most two channels can hold blocks at once. Additional tabs wait in
    // request order, with only their snapshot ranges and edits retained.
    fn launch_saves(&mut self) {
        while self.saves.values().filter(|job| job.running).count() < WRITERS {
            let Some((&id, job)) = self
                .saves
                .iter_mut()
                .filter(|(_, job)| !job.running)
                .min_by_key(|(_, job)| job.token)
            else {
                break;
            };
            let token = job.token;
            if self.history_paused {
                job.target.history = None;
            }
            let target = job.target.clone();
            let len = job.snapshot.len;
            let (tx, rx) = mpsc::sync_channel(4);
            let sender = self.sender;
            let start = std::thread::Builder::new()
                .name("file-save".into())
                .spawn(move || {
                    let result = std::panic::catch_unwind(|| target.write(len, rx))
                        .unwrap_or_else(|_| Err(io::Error::other("The file writer stopped.")));
                    sender.send(Message::StreamSaved(id, result));
                });
            if let Err(error) = start {
                self.saves.remove(&id);
                if !self.batch.fail(id, &error.to_string()) {
                    self.error("Could not start file save", error);
                }
                continue;
            }
            job.tx = Some(tx);
            job.running = true;
            self.send_save_blocks(id, token);
        }
    }

    pub(super) fn send_save_blocks(&mut self, id: u64, token: u64) {
        let Some(job) = self.saves.get_mut(&id).filter(|job| job.token == token) else {
            return;
        };
        #[cfg(feature = "desktop-qa")]
        let start = Instant::now();
        let resume = job.pump();
        #[cfg(feature = "desktop-qa")]
        {
            job.peak = job.peak.max(start.elapsed());
        }
        if let Some(delay) = resume {
            let sender = self.sender;
            app::add_timeout3(delay, move |_| sender.send(Message::SaveMore(id, token)));
        } else {
            job.tx.take();
        }
    }

    pub(super) fn finish_stream_save(&mut self, id: u64, result: io::Result<Written>) {
        let succeeded = result.is_ok();
        let batch = self.batch.contains(id);
        self.complete_write(id, result);
        if batch && !self.saves.contains_key(&id) {
            if succeeded {
                let newer = self
                    .tab_index(id)
                    .is_some_and(|i| self.documents[i].dirty());
                self.batch.success(id, newer);
            }
            self.finish_batch();
        }
    }
    fn complete_write(&mut self, id: u64, result: io::Result<Written>) {
        let Some(job) = self.saves.remove(&id) else {
            return;
        };
        #[cfg(feature = "desktop-qa")]
        if job.snapshot.len > 4 * 1024 * 1024 {
            eprintln!(
                "Longest save copy turn {:.3} ms",
                job.peak.as_secs_f64() * 1000.
            );
        }
        self.launch_saves();
        self.schedule_disk_check();
        let mut target = job.target;
        let written = match result {
            Ok(written) => written,
            Err(error) => {
                if self.batch.fail(id, &error.to_string()) {
                    return;
                }
                if target.kind == Kind::Note {
                    self.note_failures.insert(id);
                    self.ui
                        .notice("Scratchpad could not be saved. Review the file or use Save As.");
                } else {
                    self.error(
                        "Could not save the file",
                        format!(
                            "{}\n{error}\nUse Save As to keep a separate copy.",
                            target.path.display()
                        ),
                    );
                }
                return;
            }
        };
        if matches!(target.kind, Kind::JsonInput | Kind::JsonOutput) {
            let input_saved = target.kind == Kind::JsonInput
                && self
                    .pages
                    .get_mut(&id)
                    .and_then(|p| p.json_pad.as_mut())
                    .is_some_and(|pad| {
                        if !Rc::ptr_eq(&pad.input, &job.snapshot.buffer) {
                            return false;
                        }
                        pad.input_saved(job.snapshot.revision, written.base);
                        !pad.dirty()
                    });
            self.remember_file(&target.path);
            self.refresh_tabs();
            self.schedule_checkpoint();
            self.ui.notice(if written.history_failed {
                "Saved · local history unavailable"
            } else if target.kind == Kind::JsonOutput {
                "Saved JSON output"
            } else if !input_saved {
                "Saved JSON input · newer edits remain unsaved"
            } else {
                "Saved JSON input"
            });
            if input_saved {
                self.resume_after_save(id, job.after);
            }
            return;
        }
        let Some(index) = self
            .tab_index(id)
            .filter(|&i| Rc::ptr_eq(&self.documents[i].buffer, &job.snapshot.buffer))
        else {
            self.ui
                .notice("The file was saved. Review the reopened document.");
            return;
        };
        self.note_failures.remove(&id);
        let renamed = self.documents[index].path.as_ref() != Some(&target.path);
        if target.kind != Kind::PrivateExport {
            self.disk_watch.changed.remove(&target.path);
            self.disk_watch.missing.remove(&target.path);
            self.page_edits.remove(&id);
            self.folder_state.sheets.remove(&id);
            if renamed {
                self.remember_file(&target.path);
            }
        }
        self.documents[index].finish_save(
            target.path.clone(),
            written.stamp.clone(),
            written.base,
            target.format,
            job.snapshot.revision,
        );
        let dirty = self.documents[index].dirty();
        if target.kind == Kind::PrivateExport {
            self.refresh_tabs();
        } else {
            self.document_settings_changed();
            if renamed {
                self.sync_file_watches();
                self.schedule_highlight();
            }
        }
        if let Some(next) = job.queued {
            target.expected = Some(written.stamp);
            target.format.mixed = false;
            if let Some((_, encoding)) = &mut target.history {
                *encoding = target.format.encoding;
            }
            self.enqueue_save(id, next, target, job.after);
            return;
        }
        // A delayed autosave must not replace another tab's status or hide
        // the Escape hint when the user has already resumed the note.
        if target.kind == Kind::Note
            && (self.document().id != id
                || (self.capture.target == Some(id)
                    && !matches!(job.after, After::EndCapture(g) if g == self.capture.generation)))
        {
            if !dirty {
                self.resume_after_save(id, job.after);
            }
            return;
        }
        if dirty {
            self.ui.notice("Saved · newer edits are still unsaved");
            return;
        }
        self.ui.notice(match target.kind {
            Kind::PrivateExport => "Saved a copy · This tab is still private.",
            Kind::Note => "Scratchpad saved locally",
            Kind::Document if written.history_failed => "Saved · local history unavailable",
            Kind::Document => "Saved to file",
            Kind::JsonInput | Kind::JsonOutput => unreachable!("handled the tool export above"),
        });
        self.resume_after_save(id, job.after);
    }

    fn resume_after_save(&mut self, id: u64, after: After) {
        match after {
            After::Stay => {}
            After::Close(mut remaining) => {
                remaining.push(id);
                self.close_tabs(remaining);
            }
            After::EndCapture(generation)
                if self.document().id == id && self.capture.generation == generation =>
            {
                self.end_capture()
            }
            After::EndCapture(_) => {}
            After::Quit(plan) if plan == QuitPlan::capture(self) => self.quit(),
            After::Quit(_) => self
                .ui
                .notice("Saved · kept open because your workspace changed."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_stream_or_stale_disk_never_publishes_partial_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("draft.txt");
        std::fs::write(&path, "before").unwrap();
        let stamp = DiskStamp::read(&path).unwrap();
        let attempt = |text: &str| {
            let (tx, rx) = mpsc::channel();
            tx.send(Ok(text.to_owned())).unwrap();
            drop(tx);
            Destination {
                path: path.clone(),
                expected: stamp.clone(),
                format: Format::default(),
                kind: Kind::Document,
                history: None,
            }
            .write(6, rx)
        };
        assert!(attempt("less").is_err());
        assert!(attempt("too long").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "before");
        std::fs::write(&path, "external edit").unwrap();
        assert!(attempt("update").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "external edit");
    }
}
