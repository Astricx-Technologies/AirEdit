use super::*;
use crate::files::DiskStamp;
use notify::{EventKind, RecursiveMode, Watcher};
use std::path::Path;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

#[derive(Debug, PartialEq, Eq)]
struct Target {
    id: u64,
    path: PathBuf,
    expected: Option<DiskStamp>,
}

impl Target {
    fn new(doc: &Document) -> Option<Self> {
        if doc.private {
            return None;
        }
        Some(Self {
            id: doc.id,
            path: doc.path.clone()?,
            expected: doc.stamp.clone(),
        })
    }

    fn matches(&self, doc: &Document) -> bool {
        !doc.private
            && self.id == doc.id
            && Some(&self.path) == doc.path.as_ref()
            && match (&self.expected, &doc.stamp) {
                (Some(base), Some(active)) => base.same_baseline(active),
                (None, None) => true,
                _ => false,
            }
    }
}

pub(crate) struct Report {
    target: Target,
    observed: std::io::Result<Option<DiskStamp>>,
    unchanged_bytes: bool,
}

pub(super) struct Watch {
    worker: Option<mpsc::SyncSender<Option<Target>>>,
    scheduled: std::cell::Cell<bool>,
    running: bool,
    repeat: bool,
    active: Option<PathBuf>,
    pending: Arc<AtomicBool>,
    pub missing: HashSet<PathBuf>,
    pub changed: HashSet<PathBuf>,
}

impl Watch {
    pub fn new() -> Self {
        Self {
            worker: None,
            scheduled: Default::default(),
            running: false,
            repeat: false,
            active: None,
            pending: Default::default(),
            changed: HashSet::new(),
            missing: HashSet::new(),
        }
    }

    // Network volumes can block both registration and metadata reads. Start
    // one worker lazily for file-backed windows. Bursts collapse to a single
    // follow-up using the latest active document, never a queue of old tabs.
    fn dispatch(&mut self, sender: Sender<Message>, target: Option<Target>) -> bool {
        if self.worker.is_none() && target.is_none() {
            return true;
        }
        if self.running {
            self.repeat = true;
            return true;
        }
        self.pending.store(false, Ordering::Relaxed);
        if self.worker.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            let pending = self.pending.clone();
            if std::thread::Builder::new()
                .name("file-changes".into())
                .spawn(move || monitor(sender, pending, rx))
                .is_err()
            {
                return false;
            }
            self.worker = Some(tx);
        }
        if self.worker.as_ref().unwrap().try_send(target).is_err() {
            self.worker = None;
            return false;
        }
        self.running = true;
        true
    }
}

// A directory watch is necessary for replace-by-rename saves. Ignore
// unambiguous sibling writes, but preserve pathless, overflow, rename and
// directory events. Never perform I/O in the native notification callback.
fn relevant(event: &notify::Event, path: Option<&Path>) -> bool {
    use notify::event::{ModifyKind, RenameMode};
    if event.need_rescan()
        || matches!(
            event.kind,
            EventKind::Modify(ModifyKind::Name(RenameMode::Any | RenameMode::Other))
        )
    {
        return true;
    }
    if matches!(event.kind, EventKind::Access(_) | EventKind::Other) {
        return false;
    }
    let Some(target) = path else { return true };
    if event.paths.is_empty() || matches!(event.kind, EventKind::Any) {
        return true;
    }
    event.paths.iter().any(|other| {
        if other.parent() != target.parent() {
            return true;
        }
        let (Some(name), Some(expected)) = (other.file_name(), target.file_name()) else {
            return true;
        };
        if cfg!(any(target_os = "macos", target_os = "windows")) {
            // A normalized Unicode path or Windows short name may differ.
            if !name.is_ascii()
                || !expected.is_ascii()
                || (cfg!(windows) && name.as_encoded_bytes().contains(&b'~'))
            {
                return true;
            }
            name.eq_ignore_ascii_case(expected)
        } else {
            name == expected
        }
    })
}

fn monitor(
    sender: Sender<Message>,
    pending: Arc<AtomicBool>,
    requests: mpsc::Receiver<Option<Target>>,
) {
    // Only the current document can receive a disk report. Register before
    // reading its stamp on activation, even when switching within a folder.
    let filter = Arc::new(Mutex::new(None::<PathBuf>));
    let mut subscription: Option<(PathBuf, notify::RecommendedWatcher)> = None;
    for target in requests {
        let Some(target) = target else {
            subscription = None;
            *filter.lock().unwrap() = None;
            sender.send(Message::DiskChecked(None));
            continue;
        };
        let parent = target
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        *filter.lock().unwrap() = None;
        if subscription.as_ref().map(|(dir, _)| dir.as_path()) != Some(parent) {
            let selected = filter.clone();
            let pending = pending.clone();
            subscription =
                notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                    if !pending.load(Ordering::Relaxed)
                        && event.is_ok_and(|event| {
                            relevant(&event, selected.lock().unwrap().as_deref())
                        })
                        && !pending.swap(true, Ordering::Relaxed)
                    {
                        sender.send(Message::FilesChanged);
                    }
                })
                .and_then(|mut watcher| {
                    watcher.watch(parent, RecursiveMode::NonRecursive)?;
                    Ok((parent.to_owned(), watcher))
                })
                .ok();
        }
        #[cfg(feature = "desktop-qa")]
        if std::env::var_os("AIREDIT_QA_WATCH").is_some() {
            eprintln!("Disk check");
        }
        let observed = DiskStamp::read_metadata(&target.path).map(|metadata| {
            // Changes through a second hard link can have a different name.
            #[cfg(unix)]
            let aliases = metadata
                .as_ref()
                .is_some_and(|m| std::os::unix::fs::MetadataExt::nlink(m) > 1);
            #[cfg(not(unix))]
            let aliases = false;
            if !aliases {
                *filter.lock().unwrap() = Some(target.path.clone());
            }
            metadata.as_ref().map(DiskStamp::from_metadata)
        });
        let mut unchanged_bytes = false;
        let observed = observed.and_then(|stamp| {
            if stamp != target.expected
                && let Some(expected) = &target.expected
                && let Some(revised) = expected.reconcile(&target.path, stamp.as_ref())?
            {
                unchanged_bytes = true;
                return Ok(Some(revised));
            }
            Ok(stamp)
        });
        sender.send(Message::DiskChecked(Some(Box::new(Report {
            target,
            unchanged_bytes,
            observed,
        }))));
    }
}

impl Editor {
    pub(super) fn sync_file_watches(&mut self) {
        let watch = &mut self.disk_watch;
        if !watch.changed.is_empty() {
            let paths: HashSet<_> = self
                .documents
                .iter()
                .filter(|d| !d.private)
                .filter_map(|d| d.path.as_deref())
                .collect();
            watch.changed.retain(|p| paths.contains(p.as_path()));
            watch.missing.retain(|p| watch.changed.contains(p));
        }
        let doc = &self.documents[self.active];
        let active = if doc.private { None } else { doc.path.as_ref() };
        if watch.active.as_ref() != active {
            watch.active = active.cloned();
            self.schedule_disk_check();
        }
    }

    pub(super) fn schedule_disk_check(&self) {
        if self.disk_watch.scheduled.replace(true) {
            return;
        }
        let sender = self.sender;
        app::add_timeout3(0.2, move |_| sender.send(Message::CheckFileChanges));
    }

    pub(super) fn check_disk_changes(&mut self) {
        self.disk_watch.scheduled.set(false);
        let target = self
            .documents
            .get(self.active)
            .filter(|doc| !self.saves.contains_key(&doc.id))
            .and_then(Target::new);
        if !self.disk_watch.dispatch(self.sender, target) {
            self.ui
                .notice("Could not check for file changes. Your edits are still open.");
        }
    }

    pub(super) fn finish_disk_check(&mut self, report: Option<Box<Report>>) {
        self.disk_watch.running = false;
        if std::mem::take(&mut self.disk_watch.repeat) && !self.disk_watch.scheduled.get() {
            self.check_disk_changes();
        }
        let Some(report) = report else { return };
        let Report {
            target,
            observed,
            unchanged_bytes,
        } = *report;
        let Some(doc) = self.documents.get(self.active) else {
            return;
        };
        if !target.matches(doc) || self.saves.contains_key(&doc.id) {
            return;
        }
        let path = target.path;
        match observed {
            Ok(stamp) => {
                if stamp.is_none() && doc.stamp.is_some() {
                    self.disk_watch.missing.insert(path.clone());
                } else {
                    self.disk_watch.missing.remove(&path);
                }
                if unchanged_bytes || stamp == doc.stamp {
                    if unchanged_bytes {
                        self.documents[self.active].stamp = stamp;
                    }
                    self.disk_watch.changed.remove(&path);
                } else if self.disk_watch.changed.insert(path) {
                    self.ui.notice(if stamp.is_none() {
                        "File removed. Your edits are still open."
                    } else {
                        "File changed on disk. Review the changes before saving."
                    });
                }
            }
            Err(_) => self
                .ui
                .notice("File unavailable. Your edits are still open."),
        }
        self.refresh_review();
    }

    pub(super) fn reload_file(&mut self) {
        let doc = self.document();
        let Some(path) = doc.path.clone() else {
            self.ui.notice("Save the document before reloading.");
            return;
        };
        if self.saves.contains_key(&doc.id) {
            self.ui.notice("Wait for this save before reloading.");
            return;
        }
        if self.pending.contains_key(&path) {
            return;
        }
        if doc.dirty()
            && !self.ui.confirm_change(
                "Reload from disk?",
                &format!("Reloading {} will discard your unsaved edits.", doc.name),
                "Reload",
                true,
            )
        {
            return;
        }
        self.request_reload(self.active);
    }
}

#[cfg(test)]
mod tests {
    use super::relevant;
    use notify::{
        Event, EventKind,
        event::{AccessKind, Flag, ModifyKind, RenameMode},
    };
    use std::path::Path;

    #[test]
    fn ignores_unrelated_writes_but_checks_both_sides_of_renames() {
        let active = Some(Path::new("folder/notes.txt"));
        let write = Event::new(EventKind::Modify(ModifyKind::Any));
        assert!(!relevant(
            &write.clone().add_path("folder/build.log".into()),
            active
        ));
        assert!(relevant(
            &write.clone().add_path("folder/notes.txt".into()),
            active
        ));
        assert!(relevant(&write.add_path("folder".into()), active));
        let rename = Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)));
        for (from, to) in [("notes.tmp", "notes.txt"), ("notes.txt", "notes.bak")] {
            assert!(relevant(
                &rename
                    .clone()
                    .add_path(Path::new("folder").join(from))
                    .add_path(Path::new("folder").join(to)),
                active
            ));
        }
        let ambiguous = Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Any)));
        assert!(relevant(
            &ambiguous.add_path("folder/notes.bak".into()),
            active
        ));
    }

    #[test]
    fn lost_notifications_and_aliases_request_another_check_without_read_loops() {
        let active = Some(Path::new("folder/notes.txt"));
        assert!(relevant(
            &Event::new(EventKind::Other).set_flag(Flag::Rescan),
            active
        ));
        assert!(relevant(&Event::new(EventKind::Any), active));
        assert!(relevant(
            &Event::new(EventKind::Modify(ModifyKind::Any)),
            active
        ));
        assert!(relevant(
            &Event::new(EventKind::Modify(ModifyKind::Any)).add_path("folder/alias.txt".into()),
            None
        ));
        assert!(!relevant(
            &Event::new(EventKind::Access(AccessKind::Read)).add_path("folder/notes.txt".into()),
            active
        ));
    }
}
