//! Start the ordinary file reader while the OS is setting up the application.
//! A slow mount must never delay creation of the first window.
use crate::{
    actions::Message,
    files::Encoding,
    large::{self, DocumentData},
};
use fltk::app;
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
};

pub type Requests = mpsc::Sender<(PathBuf, Option<Encoding>)>;
pub type Restoring = mpsc::Sender<Vec<PathBuf>>;

pub struct Reader {
    #[cfg(target_os = "macos")]
    from_appkit: mpsc::Sender<Vec<PathBuf>>,
    connect: mpsc::Sender<app::Sender<Message>>,
    requests: Requests,
}

impl Reader {
    pub fn start(paths: Vec<PathBuf>) -> (Self, Option<Restoring>) {
        let (connect, ready) = mpsc::channel::<app::Sender<Message>>();
        let (requests, incoming) = mpsc::channel::<(PathBuf, Option<Encoding>)>();
        let (notify, restored) = mpsc::channel::<Vec<PathBuf>>();
        // Finder can supply the first paths during finishLaunching, even if
        // the command line was empty. It needs the same recovery protection.
        let notify = (!paths.is_empty() || cfg!(target_os = "macos")).then_some(notify);
        #[cfg(target_os = "macos")]
        let (from_appkit, native) = mpsc::channel::<Vec<PathBuf>>();
        std::thread::spawn(move || {
            // The first read overlaps AppKit initialization. Never call FLTK
            // before the main thread has installed its message channel.
            #[cfg(target_os = "macos")]
            let mut paths = paths
                .into_iter()
                .chain(native.into_iter().take(1).flatten());
            #[cfg(not(target_os = "macos"))]
            let mut paths = paths.into_iter();
            let mut tabs = Vec::new();
            let first = paths.next().map(|argument| {
                tabs = restored.recv().unwrap_or_default();
                let opened = prepare(&argument, &tabs);
                (argument, opened)
            });
            let Ok(ui) = ready.recv() else { return };
            let mut budget = Turn::default();
            let mut current = first;
            while let Some((argument, opened)) = current {
                let message = check(&argument, opened);
                if let Message::InitialFile(path, Ok(_)) = &message {
                    // Subsequent aliases activate the same tab. The UI rechecks
                    // that the document is still open before using it.
                    tabs.push(path.clone());
                }
                let full = budget.record(&message);
                ui.send(message);
                let Some(next) = paths.next() else { break };
                if full {
                    // Do not enqueue a whole folder's worth of loaded buffers.
                    // A short UI timer yields to paint and input before resuming.
                    let (resume, resumed) = mpsc::channel();
                    ui.send(Message::InitialTurn(resume));
                    if resumed.recv().is_err() {
                        return;
                    }
                    budget = Turn::default();
                }
                let opened = prepare(&next, &tabs);
                current = Some((next, opened));
            }
            for (path, encoding) in incoming {
                let loaded = large::open(&path, encoding);
                ui.send(Message::LoadFinished(path, loaded));
            }
        });
        (
            Self {
                #[cfg(target_os = "macos")]
                from_appkit,
                connect,
                requests,
            },
            notify,
        )
    }

    #[cfg(target_os = "macos")]
    pub fn append_native(
        &self,
        mut files: Vec<PathBuf>,
        count: usize,
        overflow: bool,
    ) -> (usize, bool) {
        let limit = crate::session::MAX_TABS.saturating_sub(count);
        let overflow = overflow || files.len() > limit;
        files.truncate(limit);
        let total = count + files.len();
        let _ = self.from_appkit.send(files);
        (total, overflow)
    }

    pub fn attach(self, ui: app::Sender<Message>) -> Requests {
        let _ = self.connect.send(ui);
        self.requests
    }
}

#[derive(Default)]
struct Turn {
    count: usize,
    bytes: usize,
}

impl Turn {
    // Count completed reads, including recovered tabs and failures. A single
    // large file can exceed the byte target and then ends this turn.
    fn record(&mut self, message: &Message) -> bool {
        self.count += 1;
        if let Message::InitialFile(_, Ok(data)) = message {
            self.bytes += match data {
                DocumentData::Text(file) => file.text.len(),
                DocumentData::Large(page) => page.text.len(),
            };
        }
        self.count >= 8 || self.bytes >= 4 << 20
    }
}

fn prepare(argument: &Path, restored: &[PathBuf]) -> Message {
    // A recovered edit can outlive its path on disk.
    if restored.iter().any(|p| p == argument) {
        return Message::InitialTab(argument.to_owned());
    }
    let file = match argument.canonicalize() {
        Ok(path) => path,
        Err(error) => return Message::InitialFile(argument.to_owned(), Err(error)),
    };
    if restored.contains(&file) {
        return Message::InitialTab(file);
    }
    if file.is_dir() {
        return Message::InitialFolder(file);
    }
    let loaded = large::open(&file, None);
    Message::InitialFile(file, loaded)
}

fn check(argument: &Path, opened: Message) -> Message {
    // A sync client can replace a file during application setup. Do not
    // attach stale bytes or silently follow an alias to a different target.
    if let Message::InitialFile(path, Ok(data)) = &opened {
        let (loaded, stamp) = match data {
            DocumentData::Text(file) => (&file.path, &file.stamp),
            DocumentData::Large(page) => (&page.path, &page.stamp),
        };
        if loaded != path || argument.canonicalize().as_ref().ok() != Some(path) {
            return Message::InitialFile(
                path.clone(),
                Err(std::io::Error::other(
                    "The file path changed during startup. Open it again.",
                )),
            );
        }
        if large::require_stamp(path).as_ref().ok() != Some(stamp) {
            let path = path.clone();
            drop(opened);
            let loaded = large::open(&path, None);
            return Message::InitialFile(path, loaded);
        }
    }
    opened
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[cfg(target_os = "macos")]
    #[test]
    fn finder_and_cli_share_one_launch_limit() {
        use crate::session::MAX_TABS;
        for (count, incoming, overflow, expected) in [
            (0, 1, false, (1, false)),
            (MAX_TABS - 1, 1, false, (MAX_TABS, false)),
            (MAX_TABS - 1, 2, false, (MAX_TABS, true)),
            (MAX_TABS, 0, true, (MAX_TABS, true)),
        ] {
            let (reader, _) = Reader::start(Vec::new());
            let paths = vec![PathBuf::from("draft"); incoming];
            assert_eq!(reader.append_native(paths, count, overflow), expected);
        }
    }

    #[test]
    fn reused_tabs_and_failed_reads_still_yield_to_input() {
        let mut turn = Turn::default();
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        let reused = Message::InitialTab(missing.clone());
        for _ in 0..7 {
            assert!(!turn.record(&reused));
        }
        assert!(turn.record(&prepare(&missing, &[])));
    }

    #[test]
    fn byte_budget_yields_before_eight_paths() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("many.txt");
        fs::write(&file, vec![b'x'; 2 << 20]).unwrap();
        let loaded = prepare(&file, &[]);
        let mut turn = Turn::default();
        assert!(!turn.record(&loaded));
        assert!(turn.record(&loaded));
    }

    #[test]
    fn missing_disk_file_still_activates_recovered_draft() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().canonicalize().unwrap().join("draft.md");
        let saved = std::slice::from_ref(&file);
        assert!(matches!(prepare(&file, saved), Message::InitialTab(p) if p == file));
        assert!(
            matches!(prepare(&file, &[]), Message::InitialFile(_, Err(e)) if e.kind() == std::io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn disk_replacement_while_connecting_refreshes_the_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("note.txt");
        fs::write(&file, "old").unwrap();
        let opened = prepare(&file, &[]);
        fs::write(&file, "fresh\r\n").unwrap();
        let Message::InitialFile(path, Ok(DocumentData::Text(loaded))) = check(&file, opened)
        else {
            panic!("expected loaded text")
        };
        assert_eq!(path, file.canonicalize().unwrap());
        assert_eq!(loaded.text.as_str(), "fresh\n");
        assert_eq!(loaded.stamp, large::require_stamp(&file).unwrap());
    }

    #[test]
    fn deleted_file_cannot_attach_old_contents() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("note.txt");
        fs::write(&file, "old").unwrap();
        let opened = prepare(&file, &[]);
        fs::remove_file(&file).unwrap();
        assert!(matches!(
            check(&file, opened),
            Message::InitialFile(_, Err(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn alias_finds_unsaved_tab_and_retargeting_fails_closed() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let saved = dir.path().canonicalize().unwrap().join("draft.txt");
        let second = dir.path().join("other.txt");
        let link = dir.path().join("link");
        fs::write(&saved, "saved version").unwrap();
        fs::write(&second, "other file").unwrap();
        symlink(&saved, &link).unwrap();
        assert!(
            matches!(prepare(&link, std::slice::from_ref(&saved)), Message::InitialTab(p) if p==saved)
        );
        let opened = prepare(&link, &[]);
        fs::remove_file(&link).unwrap();
        symlink(&second, &link).unwrap();
        assert!(matches!(
            check(&link, opened),
            Message::InitialFile(_, Err(_))
        ));
    }
}
