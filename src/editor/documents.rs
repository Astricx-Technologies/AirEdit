use super::*;
use crate::{
    files::{self, DiskStamp, Encoding},
    large::DocumentData,
};
use fltk::dialog::{FileDialog, FileDialogAction, FileDialogOptions, FileDialogType};
use std::path::Path;

pub(super) use crate::session::MAX_TABS;
#[derive(Clone, Copy)]
pub(super) enum Inspect {
    Preview,
    Hex,
    External,
    #[cfg(target_os = "macos")]
    QuickLook,
    Source,
    Reveal,
}

impl Editor {
    fn offer_inspection(&mut self, path: PathBuf, info: &crate::large::Container) {
        use Inspect::*;
        let mut rows = Vec::new();
        let mut add = |title: &str, action| {
            rows.push((
                title.into(),
                palette::Choice::InspectFile(path.clone(), action),
            ))
        };
        if info.image {
            add("Preview image · Read only", Preview);
        }
        if info.audio {
            add("Preview waveform · Read only", Preview);
        }
        if info.source {
            add("Open RTF source…", Source);
        }
        #[cfg(target_os = "macos")]
        if info.external && !info.image {
            add("Preview in Quick Look…", QuickLook);
        }
        add("Inspect bytes in Hex Viewer", Hex);
        if info.external {
            add("Open in default app…", External);
        }
        add(
            if cfg!(windows) {
                "Show in Explorer"
            } else if cfg!(target_os = "macos") {
                "Show in Finder"
            } else {
                "Show in folder"
            },
            Reveal,
        );
        self.choices(
            &format!(
                "{info} · {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            rows,
        );
    }

    pub(super) fn inspect_file(&mut self, path: PathBuf, choice: Inspect) {
        match choice {
            Inspect::Preview => self.preview_image(path),
            Inspect::Hex => self.open_hex(path),
            #[cfg(target_os = "macos")]
            Inspect::QuickLook => {
                if let Err(e) = super::file_menu::quick_look(&path) {
                    self.error("Could not open Quick Look", e);
                }
            }
            Inspect::Source => self.retry_encoding(path),
            Inspect::Reveal => {
                if let Err(e) = super::file_menu::reveal(&path) {
                    self.error("Could not show the file", e);
                }
            }
            Inspect::External => if self.ui.confirm_change(
                "Open in the default app?",
                &format!(
                    "{}\n\nOnly open files you trust. The other app controls playback and editing.",
                    path.display()
                ),
                "Open",
                false,
            ) && let Err(e) = super::file_menu::external_viewer(&path)
            {
                self.error("Could not open in the default app", e);
            },
        }
    }
}
pub(super) const MAX_OPEN_BYTES: usize = 288 * 1024 * 1024;

fn picker_directory<'a>(path: Option<&'a Path>, root: Option<&'a Path>) -> Option<&'a Path> {
    path.and_then(Path::parent)
        .filter(|dir| !dir.as_os_str().is_empty())
        .or(root)
}

fn set_picker_directory(dialog: &mut FileDialog, path: Option<&Path>, root: Option<&Path>) {
    if let Some(dir) = picker_directory(path, root) {
        // File dialogs use shell syntax. Keep the canonical path for I/O.
        #[cfg(windows)]
        let dir = PathBuf::from(file_menu::display_path(dir));
        let _ = dialog.set_directory(&dir);
    }
}

fn suggested_name(path: Option<&Path>, name: &str, language: &str) -> String {
    if let Some(file) = path.and_then(Path::file_name) {
        return file.to_string_lossy().into_owned();
    }
    if name == "Untitled"
        || name
            .strip_prefix("Untitled ")
            .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
    {
        match crate::languages::named(language).and_then(|lang| lang.extensions.first()) {
            Some(ext) => format!("{name}.{ext}"),
            None => name.to_owned(),
        }
    } else {
        name.to_owned()
    }
}

#[derive(Default)]
pub(super) struct Opening {
    remaining: usize,
    single: bool,
    overflow: bool,
    expected: Option<OpenFocus>,
}

// File loads may finish after typing, moving the caret or opening a tool.
#[derive(Clone, PartialEq)]
pub(super) struct OpenFocus {
    id: u64,
    revision: u64,
    cursor: i32,
    selection: Option<std::ops::Range<i32>>,
    right: bool,
    find: bool,
    palette: bool,
}

// A path alone is insufficient to authorize replacing a live buffer.
// The tab can close, move to a different path, or change while the reader runs.
pub(super) enum Pending {
    Open {
        expected: Option<OpenFocus>,
        intent: Option<crate::actions::FileIntent>,
    },
    // Dedicated reads never advance their anchor when another file opens.
    // Keep a cancelled read in the map until its one response arrives.
    Capture(OpenFocus),
    Reload {
        id: u64,
        revision: u64,
        format: files::Format,
        stamp: Option<DiskStamp>,
    },
    FullPage {
        requester: u64,
    },
}

impl Pending {
    pub(super) fn reload(doc: &Document) -> Self {
        Self::Reload {
            id: doc.id,
            revision: doc.buffer.revision(),
            format: doc.format,
            stamp: doc.stamp.clone(),
        }
    }

    pub(super) fn applies_to(&self, doc: &Document) -> bool {
        match self {
            Self::Open { .. } | Self::Capture(_) => false,
            Self::FullPage { .. } => doc.large.is_some(),
            Self::Reload {
                id,
                revision,
                format,
                stamp,
            } => {
                *id == doc.id
                    && *revision == doc.buffer.revision()
                    && *format == doc.format
                    && *stamp == doc.stamp
                    && !doc.private
            }
        }
    }
}

impl Editor {
    pub(super) fn new_tab(&mut self) {
        if self.documents.len() + self.pending.len() >= MAX_TABS {
            self.ui.notice("Close a tab before opening another.");
            return;
        }
        let id = self.next_id();
        let name = self.available_draft_name("Untitled", false);
        self.documents.push(Document::untitled(id, name, "", false));
        self.activate(self.documents.len() - 1);
    }

    pub(super) fn available_draft_name(&self, base: &str, private: bool) -> String {
        let names = self
            .documents
            .iter()
            .filter(|document| document.private == private && document.path.is_none())
            .map(|document| document.name.as_str())
            .collect::<std::collections::HashSet<_>>();
        (1..=names.len() + 1)
            .map(|number| {
                if number == 1 {
                    base.to_owned()
                } else {
                    format!("{base} {number}")
                }
            })
            .find(|name| !names.contains(name.as_str()))
            .expect("an unused tab name")
    }

    pub(super) fn choose_open(&mut self, encoding: Option<Encoding>) {
        let mut dialog = FileDialog::new(if encoding.is_some() {
            FileDialogType::BrowseFile
        } else {
            FileDialogType::BrowseMultiFile
        });
        dialog.set_title("Open in AirEdit");
        set_picker_directory(
            &mut dialog,
            self.document().path.as_deref(),
            self.root.as_deref(),
        );
        match dialog.try_show() {
            Ok(FileDialogAction::Success) => {
                for path in dialog.filenames() {
                    self.start_open(path, encoding);
                }
            }
            Ok(FileDialogAction::Cancelled) => {}
            Err(error) => self.error("Could not open the file picker", error),
        }
    }

    pub(super) fn choose_directories(&mut self) {
        let pick = |title: &str, base: Option<&Path>| -> std::io::Result<Option<PathBuf>> {
            let mut dialog = FileDialog::new(FileDialogType::BrowseDir);
            dialog.set_title(title);
            if let Some(base) = base {
                let _ = dialog.set_directory(&base);
            }
            match dialog.try_show() {
                Ok(FileDialogAction::Success) => dialog.filename().canonicalize().map(Some),
                Ok(FileDialogAction::Cancelled) => Ok(None),
                Err(e) => Err(std::io::Error::other(e.to_string())),
            }
        };
        let choose = || -> std::io::Result<Option<(PathBuf, PathBuf)>> {
            let Some(left) = pick("Choose the left folder", self.root.as_deref())? else {
                return Ok(None);
            };
            let Some(right) = pick("Choose the right folder", left.parent())? else {
                return Ok(None);
            };
            if left == right {
                return Err(files::invalid("Choose two different folders."));
            }
            Ok(Some((left, right)))
        };
        match choose() {
            Ok(Some((left, right))) => {
                let sender = self.sender;
                self.ui.notice("Comparing folders on disk…");
                std::thread::spawn(move || {
                    sender.send(Message::FolderDiff(crate::directory_diff::scan(
                        &left, &right,
                    )))
                });
            }
            Ok(None) => {}
            Err(e) => self.error("Could not choose folders", e),
        }
    }

    pub(super) fn choose_folder(&mut self) {
        self.choose_project_folder(false);
    }

    pub(super) fn choose_project_folder(&mut self, filter: bool) {
        let title = if filter {
            "Choose a folder to filter"
        } else {
            "Choose a folder for Quick Open"
        };
        if let Some(root) = self.pick_workspace(title) {
            self.root = Some(root);
            self.ui.set_project_open(true);
            self.start_index();
            if filter {
                self.ui.focus_file_filter();
            } else {
                self.quick_open();
            }
            self.schedule_checkpoint();
        }
    }

    pub(super) fn pick_workspace(&mut self, title: &str) -> Option<PathBuf> {
        let mut dialog = FileDialog::new(FileDialogType::BrowseDir);
        dialog.set_title(title);
        if let Some(root) = &self.root {
            let _ = dialog.set_directory(root);
        }
        match dialog.try_show() {
            Ok(FileDialogAction::Success) => {
                let folder = dialog.filename();
                if !folder.as_os_str().is_empty() {
                    match folder.canonicalize() {
                        Ok(root) => return Some(root),
                        Err(error) => self.error("Could not open the folder", error),
                    }
                }
            }
            Ok(FileDialogAction::Cancelled) => {}
            Err(error) => self.error("Could not open the folder picker", error),
        }
        None
    }

    pub(super) fn open_focus(&self) -> OpenFocus {
        let doc = self.document();
        OpenFocus {
            id: doc.id,
            revision: doc.buffer.revision(),
            cursor: self.cursor_position(),
            selection: self.selection(),
            right: self.ui.active_on_right(),
            find: self.ui.find_open(),
            palette: crate::ui::visible_in_window(&self.ui.palette_input, &self.ui.window),
        }
    }

    pub(super) fn may_focus_file(&self, expected: &OpenFocus) -> bool {
        self.settings_overlay.is_none()
            && app::compose_state() == 0
            && *expected == self.open_focus()
    }

    // Multi-select issues several requests from one caret position. Only an
    // automatic tab change advances their shared expectation. Closing the
    // last tab creates a new, replaceable starter, with no previous anchor.
    // Typing into that starter invalidates the new expectation as usual.
    fn advance_opens(&mut self, previous: Option<&OpenFocus>) {
        let starter = previous.is_none() && self.opening.remaining > 0;
        if !starter && self.pending.is_empty() {
            return;
        }
        let next = self.open_focus();
        if starter {
            self.opening.expected = Some(next.clone());
        }
        for request in self.pending.values_mut() {
            if let Pending::Open {
                expected: Some(anchor),
                intent: None,
            } = request
                && previous.is_none_or(|last| anchor == last)
            {
                anchor.clone_from(&next);
            }
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn launch_paths_ready(&self) -> bool {
        self.opening.remaining == 0
    }

    pub(crate) fn begin_launch(&mut self, count: usize, overflow: bool) {
        self.opening = Opening {
            remaining: count,
            single: count == 1,
            overflow,
            expected: (count > 0).then(|| self.open_focus()),
        };
    }

    pub(super) fn arrival(&mut self, open: impl FnOnce(&mut Self, bool)) {
        let activate = self
            .opening
            .expected
            .take()
            .is_some_and(|last| self.may_focus_file(&last));
        self.opening.remaining = self.opening.remaining.saturating_sub(1);
        open(self, activate);
        if self.opening.remaining > 0 && activate {
            self.opening.expected = Some(self.open_focus());
        } else if self.opening.remaining == 0 && self.opening.overflow {
            self.ui.notice(&format!(
                "Only the first {MAX_TABS} launch paths were processed."
            ));
        }
    }

    pub(super) fn initial_folder(&mut self, path: PathBuf, focus: bool) {
        // A folder plus explicit files should reveal those files directly.
        self.show_directory(path, focus && self.opening.single);
    }

    pub(super) fn start_open(&mut self, path: PathBuf, encoding: Option<Encoding>) {
        let path = match path.canonicalize() {
            Ok(path) => path,
            Err(error) => {
                self.error(&format!("Could not open {}", path.display()), error);
                return;
            }
        };
        if path.is_dir() {
            self.open_directory(path);
            return;
        }
        self.open_resolved(path, encoding, None, true);
    }

    pub(super) fn open_directory(&mut self, path: PathBuf) {
        self.show_directory(path, true);
    }

    fn show_directory(&mut self, path: PathBuf, quick: bool) {
        self.root = Some(path);
        self.ui.set_project_open(true);
        self.start_index();
        if quick {
            self.quick_open();
        }
        self.schedule_checkpoint();
    }

    // Apply the same duplicate, ownership and capacity guards when the
    // startup reader has finished while the user is already editing.
    pub(super) fn open_resolved(
        &mut self,
        path: PathBuf,
        encoding: Option<Encoding>,
        initial: Option<std::io::Result<DocumentData>>,
        activate: bool,
    ) {
        let already_open = self
            .documents
            .iter()
            .position(|document| document.path.as_ref() == Some(&path));
        if let Some(index) = already_open {
            if !activate {
                return;
            }
            self.activate(index);
            self.remember_file(&path);
            if encoding.is_none() {
                return;
            }
            if self.document().dirty() {
                self.error(
                    "Save your edits first",
                    "Reopening with a different encoding reloads the file from disk.",
                );
                return;
            }
        }
        if self.pending.contains_key(&path) {
            // A normal Open after Escape may still use the reader's pending result.
            if matches!(self.pending.get(&path), Some(Pending::Capture(_)))
                && !self.ui.capturing.get()
            {
                self.pending.insert(
                    path,
                    Pending::Open {
                        intent: None,
                        expected: activate.then(|| self.open_focus()),
                    },
                );
            }
            return;
        }
        if self.saving_to(&path) {
            self.ui
                .notice("Wait for this file to finish saving before opening it.");
            return;
        }
        if already_open.is_none() && self.documents.len() + self.pending.len() >= MAX_TABS {
            self.ui.notice("Close a tab before opening another.");
            return;
        }
        let request = match already_open {
            Some(i) => Pending::reload(&self.documents[i]),
            None => Pending::Open {
                intent: None,
                expected: activate.then(|| self.open_focus()),
            },
        };
        self.pending.insert(path.clone(), request);
        if let Some(result) = initial {
            self.finish_open(path, result);
            return;
        }
        self.ui.notice("Opening file…");
        if self.loader.send((path.clone(), encoding)).is_err() {
            self.pending.remove(&path);
            self.error("Could not open the file", "The file reader has stopped.");
        }
    }

    // Manual reload, encoding changes and post-replacement refreshes share
    // the same ownership and freshness checks on completion.
    pub(super) fn request_reload(&mut self, index: usize) {
        let doc = &self.documents[index];
        let Some(path) = doc.path.clone() else { return };
        if doc.private || self.pending.contains_key(&path) || self.saves.contains_key(&doc.id) {
            return;
        }
        let encoding = doc.format.encoding;
        self.pending.insert(path.clone(), Pending::reload(doc));
        if self.loader.send((path.clone(), Some(encoding))).is_err() {
            self.pending.remove(&path);
            self.ui.notice("The file reader has stopped.");
        }
    }

    pub(super) fn finish_open(&mut self, path: PathBuf, result: std::io::Result<DocumentData>) {
        if matches!(self.pending.get(&path), Some(Pending::Capture(_))) {
            self.finish_capture_load(path, result);
        } else {
            self.finish_open_at(path, result, None);
        }
    }

    pub(super) fn finish_open_at(
        &mut self,
        path: PathBuf,
        result: std::io::Result<DocumentData>,
        page_base: Option<i32>,
    ) {
        let Some(request) = self.pending.remove(&path) else {
            return;
        };
        let existing = self
            .documents
            .iter()
            .position(|d| d.path.as_ref() == Some(&path));
        if !matches!(request, Pending::Open { .. }) {
            if existing == Some(self.active) {
                self.sync_folds();
            }
            let Some(index) = existing else { return };
            let current = &self.documents[index];
            if !request.applies_to(current) || self.saves.contains_key(&current.id) {
                if self.active == index {
                    self.ui
                        .notice("Reload skipped. Your newer changes are still open.");
                    self.schedule_disk_check();
                }
                return;
            }
        } else if existing.is_some() {
            return;
        }
        if self.pending.is_empty() && existing.is_none_or(|i| i == self.active) {
            self.ui.notice("");
        }
        let loaded = match result {
            Ok(loaded) => loaded,
            Err(error)
                if matches!(request, Pending::Open { .. })
                    && error.kind() == std::io::ErrorKind::InvalidData
                    && path.is_file() =>
            {
                if let Some(info) = error
                    .get_ref()
                    .and_then(|e| e.downcast_ref::<crate::large::Container>())
                    && (info.image || info.external || info.audio)
                {
                    self.offer_inspection(path, info);
                    return;
                }
                use crate::ui::OpenFallback;
                match self.ui.open_fallback(&path, &error) {
                    OpenFallback::Hex => self.open_hex(path),
                    OpenFallback::Encoding => self.retry_encoding(path),
                    OpenFallback::Reveal => {
                        if let Err(e) = super::file_menu::reveal(&path) {
                            self.error("Could not show the file", e);
                        }
                    }
                    OpenFallback::Cancel => {}
                }
                return;
            }
            Err(error) => {
                self.error(&format!("Could not open {}", path.display()), error);
                return;
            }
        };
        let open_bytes = self
            .documents
            .iter()
            .filter(|doc| doc.path.as_ref() != Some(&path))
            .map(|document| document.buffer.len() as usize)
            .sum::<usize>();
        let (new_bytes, opened_path) = match &loaded {
            DocumentData::Text(file) => (file.text.len(), &file.path),
            DocumentData::Large(file) => (file.text.len(), &file.path),
        };
        if opened_path != &path {
            self.ui.notice(
                "File location changed while opening. Open it again to review the new location.",
            );
            return;
        }
        if open_bytes + new_bytes > MAX_OPEN_BYTES {
            self.error(
                "Could not open the file",
                "The open tab limit is 288 MiB of text. Close some tabs and try again.",
            );
            return;
        }
        if self.root.is_none() && !self.is_state_path(opened_path) {
            self.root = opened_path.parent().map(Path::to_path_buf);
            if let Some(root) = self.root.clone() {
                self.update_repository(root);
            }
        }
        if existing.is_none() {
            self.remember_file(opened_path);
        }
        let id = self.next_id();
        let mut document = match loaded {
            DocumentData::Text(mut file) => {
                file.indent = self
                    .documents
                    .iter()
                    .find(|d| d.path.as_ref() == Some(&file.path) && d.large.is_none())
                    .map_or(file.indent, |d| d.buffer.indent());
                Document::loaded(id, file)
            }
            DocumentData::Large(file) => Document::large(id, file),
        };
        if let Some(index) = existing {
            let parked = self
                .parked_pane
                .as_ref()
                .is_some_and(|pane| pane.id == self.documents[index].id);
            if let Some(base) = page_base {
                // Both buffers use normalized UTF-8 byte positions. Install the
                // translated range before binding so the first draw is in place.
                let page = &self.documents[index];
                let (caret, selection) = if self.active == index {
                    (self.cursor_position(), self.selection())
                } else {
                    (page.cursor, page.buffer.selection())
                };
                document.cursor = document.buffer.align(base + caret);
                if let Some(range) = selection {
                    document.buffer.select(base + range.start..base + range.end);
                }
            } else if self.documents[index].large.is_none() && document.large.is_none() {
                let previous = &self.documents[index];
                document.continue_after_reload(previous);
                self.restore_reload_position(index, &mut document);
                for view in self
                    .pages
                    .values_mut()
                    .filter_map(|p| p.comparison.as_mut())
                {
                    view.rebind_after_reload(&document);
                }
            }
            document.language = self.documents[index].language.clone();
            document.wrap = self.documents[index].wrap;
            document.pinned = self.documents[index].pinned;
            if document.large.is_none() {
                document
                    .buffer
                    .set_bookmarks(self.documents[index].buffer.bookmarks());
            }
            document.read_only = self.documents[index].read_only;
            self.disk_watch.changed.remove(&path);
            self.disk_watch.missing.remove(&path);
            if self.active == index {
                self.ui.bind_buffer(None);
            } else if parked {
                self.ui.bind_other_pane(None);
            }
            if self.documents[index].id != document.id {
                self.writing.forget_locations(self.documents[index].id);
            }
            self.documents[index] = document;
            if self.active == index {
                self.bind_active();
            } else {
                if parked {
                    self.rebind_parked(index);
                }
                self.refresh_tabs();
            }
        } else if let Pending::Open { expected, intent } = request {
            let expected = expected.filter(|anchor| self.may_focus_file(anchor));
            let starter = expected.is_some()
                && self.documents.len() == 1
                && self.saves.is_empty()
                && self.document().is_placeholder()
                && !matches!(intent, Some(crate::actions::FileIntent::Beside(_)));
            if starter {
                self.ui.bind_buffer(None);
                self.writing.forget_locations(self.documents[0].id);
                self.documents[0] = document;
                self.bind_active();
                if let Some(intent) = intent {
                    self.run_file_intent(0, intent);
                } else {
                    self.advance_opens(expected.as_ref());
                }
            } else if let Some(intent) = intent {
                self.documents.push(document);
                self.refresh_tabs();
                if expected.is_some() {
                    self.run_file_intent(self.documents.len() - 1, intent);
                } else {
                    self.ui.notice(
                        "Opened in the background. Choose the file action again to continue.",
                    );
                }
            } else if let Some(previous) = expected {
                self.documents.push(document);
                self.activate(self.documents.len() - 1);
                self.advance_opens(Some(&previous));
            } else {
                // A workspace's final selection must not undo this decision.
                if self
                    .restoring
                    .as_ref()
                    .is_some_and(|group| group.paths.iter().any(|(member, _)| *member == path))
                {
                    self.restoring = None;
                }
                self.documents.push(document);
                self.refresh_tabs();
            }
        }
        self.schedule_checkpoint();
    }

    fn restore_reload_position(&self, index: usize, next: &mut Document) {
        let old = &self.documents[index];
        let (cursor, selection, viewport) = if index == self.active {
            (
                self.cursor_position(),
                self.selection(),
                Some((self.ui.editor.scroll_row(), self.ui.editor.scroll_col())),
            )
        } else if self.parked_pane.as_ref().is_some_and(|p| p.id == old.id) {
            let (cursor, selection, viewport) = self.parked_position();
            (cursor, selection, Some(viewport))
        } else {
            (old.cursor, old.buffer.selection(), old.viewport)
        };
        let translate = |pos| {
            let (line, column) = old.buffer.line_and_column(pos);
            next.buffer.position_at(line, column)
        };
        next.cursor = translate(cursor);
        next.viewport = viewport;
        // An old selection must never cover different text after a reload:
        // the next keystroke would replace it without a separate warning.
        if let Some(range) = selection.filter(|r| r.len() <= 64 * 1024) {
            let start = translate(range.start);
            let end = start.saturating_add(range.end - range.start);
            if end <= next.buffer.len()
                && next.buffer.align(end) == end
                && (next.cursor == start || next.cursor == end)
                && old.buffer.range(range) == next.buffer.range(start..end)
            {
                next.buffer.select(start..end);
            }
        }
    }

    pub(super) fn activate(&mut self, index: usize) {
        if self.active == index {
            self.ui.reveal_active_tab();
        }
        if index != self.active && index < self.documents.len() {
            self.remember_position();
        }
        if self.documents.get(index).is_some_and(|doc| {
            self.parked_pane
                .as_ref()
                .is_some_and(|pane| pane.id == doc.id)
        }) {
            self.focus_pane(!self.ui.active_on_right());
            let _ = self.ui.editor.take_focus();
            return;
        }
        if index < self.documents.len()
            && index != self.active
            && self.ui.split()
            && self.parked_pane.is_none()
            && !self.pages.contains_key(&self.documents[index].id)
        {
            self.open_other(index);
            self.focus_pane(!self.ui.active_on_right());
            let _ = self.ui.editor.take_focus();
            return;
        }
        if index < self.documents.len() && index != self.active {
            self.documents[self.active].cursor = self.cursor_position();
            if self.ui.editor.visible() && self.ui.editor.has_buffer() {
                self.documents[self.active].viewport =
                    Some((self.ui.editor.scroll_row(), self.ui.editor.scroll_col()));
            }
            self.document().buffer.track_changes(None);
            self.active = index;
            self.bind_active();
            self.schedule_checkpoint();
        }
        self.focus_content();
    }

    pub(super) fn close(&mut self, index: usize) {
        if let Some(doc) = self.documents.get(index) {
            self.close_tabs(vec![doc.id]);
        }
    }

    // Keep stable identities across save callbacks and tab moves.
    pub(super) fn close_tabs(&mut self, mut requested: Vec<u64>) {
        while let Some(id) = requested.pop() {
            let Some(index) = self.tab_index(id) else {
                continue;
            };
            if !self.confirm_close(index, |_| {
                saving::After::Close(std::mem::take(&mut requested))
            }) {
                return;
            }
            self.close_confirmed(index);
        }
    }

    fn close_confirmed(&mut self, index: usize) {
        let closing_active = index == self.active;
        if self
            .parked_pane
            .as_ref()
            .is_some_and(|pane| pane.id == self.documents[index].id || closing_active)
        {
            self.close_split();
        }
        if closing_active {
            self.ui.bind_buffer(None);
        }
        let closed = self.documents.remove(index);
        self.highlighter.forget(closed.id);
        self.tab_styles.forget(closed.id);
        self.writing.forget_locations(closed.id);
        self.snapshots
            .retain(|&src, track| src != closed.id && track.live != closed.id);
        self.note_failures.remove(&closed.id);
        self.page_edits.remove(&closed.id);
        self.folder_state.sheets.remove(&closed.id);
        self.close_page(closed.id);
        if let Some(path) = closed.path.filter(|_| !closed.private) {
            tabs::remember(&mut self.recently_closed, path);
        }
        if self.documents.is_empty()
            && self.exit_on_last_close
            && self.opening.remaining == 0
            && !self
                .pending
                .values()
                .any(|p| matches!(p, Pending::Open { .. }))
        {
            self.ui.window.hide();
            return;
        }
        let new_starter = self.documents.is_empty();
        if new_starter {
            let id = self.next_id();
            self.documents
                .push(Document::untitled(id, "Untitled".into(), "", false));
        }
        if index < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.documents.len() - 1);
        if closing_active {
            if self.pages.is_empty() {
                self.ui.set_workbench_active(false);
            }
            self.bind_active();
            // Removing a workbench page also destroys its focused widget. Rebind
            // keyboard input even when the next source tab already existed.
            if self.settings_overlay.is_none() && !self.ui.palette_visible() && !self.ui.find_open()
            {
                self.focus_content();
            }
            if new_starter {
                self.advance_opens(None);
            }
        } else {
            self.refresh_tabs();
        }
        self.schedule_checkpoint();
    }

    pub(super) fn confirm_close(
        &mut self,
        index: usize,
        after: impl FnOnce(&Self) -> saving::After,
    ) -> bool {
        let doc = &self.documents[index];
        if self.writing_page == Some(doc.id) {
            self.ui
                .notice("Wait for the page edit to finish before closing.");
            return false;
        }
        if self.saves.contains_key(&doc.id) {
            if self.pages.contains_key(&doc.id) {
                self.ui
                    .notice("Wait for the JSON export to finish before closing.");
                return false;
            }
            let action = after(self);
            if self
                .saves
                .get_mut(&doc.id)
                .is_some_and(|job| job.follows(doc, action))
            {
                self.ui.notice("Closing after save…");
            } else {
                self.ui
                    .notice("Newer edits are unsaved. Save again before closing.");
            }
            return false;
        }
        if self.documents[index].dirty() && self.can_autosave_note(index) {
            if !self.save_note(index, after(self)) {
                self.note_failures.insert(self.documents[index].id);
                self.ui
                    .notice("Scratchpad save unavailable. Use Save As or close again to review.");
            }
            return false;
        }
        if !self.is_tab_dirty(&self.documents[index]) {
            return true;
        }
        let json = self
            .pages
            .get(&doc.id)
            .and_then(|page| page.json_pad.as_ref());
        let name = if doc.private {
            format!("Private tab {} · No recovery copy will be kept", index + 1)
        } else if let Some(pad) = json {
            pad.origin
                .and_then(|id| self.tab_index(id))
                .filter(|&i| !self.documents[i].private)
                .map(|i| format!("JSON Tools input · {}", self.save_label(i)))
                .unwrap_or_else(|| "JSON Tools input".into())
        } else {
            self.save_label(index)
        };
        let save_as = doc.path.is_none()
            && !self.page_edits.contains_key(&doc.id)
            && !self.folder_state.sheets.contains_key(&doc.id);
        match self.ui.confirm_unsaved(&name, save_as) {
            crate::ui::SaveDecision::Save => {
                self.save_document(index, false, after(self));
                false
            }
            crate::ui::SaveDecision::Discard => true,
            crate::ui::SaveDecision::Cancel => false,
        }
    }

    // Keep the tab's distinguishing folder even when closing a background
    // document. The last file in a multi-close still needs a location.
    fn save_label(&self, index: usize) -> String {
        let doc = &self.documents[index];
        let mut label = self.tab_labels().swap_remove(index);
        if label == doc.name {
            let folder = split::pane_directory(doc, self.root.as_deref());
            if !folder.is_empty() {
                label.push_str(" · ");
                label.push_str(&folder);
            }
        }
        label.replace(char::is_control, "�")
    }

    pub(super) fn save(&mut self, index: usize, save_as: bool) -> bool {
        self.save_document(index, save_as, saving::After::Stay)
    }

    fn save_document(&mut self, index: usize, save_as: bool, after: saving::After) -> bool {
        if let Some(job) = self.saves.get_mut(&self.documents[index].id) {
            if save_as
                || self.documents[index].private
                || self.pages.contains_key(&self.documents[index].id)
            {
                self.ui.notice("Wait for this export to finish.");
            } else if job.queue(&self.documents[index], after) {
                self.ui.notice("Saving…");
            } else {
                self.ui
                    .notice("File format changed. Save again after this write finishes.");
            }
            return false;
        }
        if !save_as && self.page_edits.contains_key(&self.documents[index].id) {
            self.commit_page(index);
            return false;
        }
        if !save_as
            && self
                .folder_state
                .sheets
                .contains_key(&self.documents[index].id)
        {
            self.review_results(index);
            return false;
        }
        let doc = &self.documents[index];
        let json = self
            .pages
            .get(&doc.id)
            .and_then(|page| page.json_pad.as_ref());
        if self.pages.contains_key(&doc.id) && json.is_none() {
            return true;
        }
        let output = json.is_some_and(|pad| after.export_output(pad));
        if output && !json.is_some_and(|pad| pad.can_export_output()) {
            self.ui
                .notice("Wait for valid JSON output or select the input to save it.");
            return false;
        }
        if doc.large.is_some() {
            self.ui.notice("Large File Mode is read-only.");
            return false;
        }
        if doc.review.is_some() && !review::resolved(doc) && !self.ui.confirm_change(
            "Save an unfinished review?",
            "The copy may contain conflict markers. You can return to the review to resolve them first.",
            "Save a Copy",false
        ){return false;}
        if !save_as && doc.path.is_some() && !doc.dirty() {
            self.ui.notice("No unsaved edits");
            return true;
        }
        let path = if save_as || doc.path.is_none() {
            let mut dialog = FileDialog::new(FileDialogType::BrowseSaveFile);
            dialog.set_title(if output {
                "Save JSON Output As"
            } else if json.is_some() {
                "Save JSON Input As"
            } else if doc.private {
                "Save a permanent copy of this private tab"
            } else {
                "Save File"
            });
            dialog.set_option(FileDialogOptions::SaveAsConfirm | FileDialogOptions::NewFolder);
            let name = suggested_name(doc.path.as_deref(), &doc.name, doc.language());
            dialog.set_preset_file(if output {
                "output.json"
            } else if json.is_some() {
                "input.json"
            } else {
                &name
            });
            set_picker_directory(&mut dialog, doc.path.as_deref(), self.root.as_deref());
            match dialog.try_show() {
                Ok(FileDialogAction::Success) => {
                    let path = dialog.filename();
                    if path.as_os_str().is_empty() {
                        return false;
                    }
                    path.canonicalize()
                        .or_else(|_| {
                            let parent = path
                                .parent()
                                .filter(|parent| !parent.as_os_str().is_empty())
                                .unwrap_or(Path::new("."));
                            parent
                                .canonicalize()
                                .map(|parent| parent.join(path.file_name().unwrap_or_default()))
                        })
                        .unwrap_or(path)
                }
                Ok(FileDialogAction::Cancelled) => return false,
                Err(error) => {
                    self.error("Could not open the Save dialog", error);
                    return false;
                }
            }
        } else {
            doc.path.clone().expect("a named tab has a path")
        };
        self.save_destination(index, path, after)
    }

    pub(super) fn save_destination(
        &mut self,
        index: usize,
        path: PathBuf,
        after: saving::After,
    ) -> bool {
        let doc = &self.documents[index];
        if self
            .documents
            .iter()
            .enumerate()
            .any(|(offset, doc)| offset != index && doc.path.as_ref() == Some(&path))
        {
            self.error(
                "That file is already open",
                "Pick a different filename or save from the open tab.",
            );
            return false;
        }
        if doc.format.mixed
            && !self.ui.confirm_change(
                "Normalize line endings?",
                &format!(
                    "This file has mixed line endings. Saving will use {} for every line.",
                    doc.format.line_ending.label()
                ),
                "Normalize and Save",
                false,
            )
        {
            return false;
        }
        let expected = if doc.path.as_ref() == Some(&path) {
            doc.stamp.clone()
        } else {
            match DiskStamp::read(&path) {
                Ok(stamp) => stamp,
                Err(error) => {
                    self.error("Could not access the save destination", error);
                    return false;
                }
            }
        };
        self.start_stream_save(index, path, expected, after)
    }

    pub(super) fn open_location(&mut self, path: PathBuf, line: i32) {
        self.open_result(path, line, None);
    }

    pub(super) fn open_result(
        &mut self,
        path: PathBuf,
        line: i32,
        hit: Option<crate::folder::Hit>,
    ) {
        self.pending_line = None;
        self.open(path.clone());
        if self.document().path.as_ref() == Some(&path) {
            self.jump_to_result(line, hit);
        } else if self.pending.contains_key(&path) {
            self.pending_line = Some((path, line, hit));
        }
    }

    pub(super) fn jump_to_result(&mut self, line: i32, hit: Option<crate::folder::Hit>) {
        let Some(hit) = hit else {
            self.jump_to_line(line);
            return;
        };
        // Byte positions only belong to the exact snapshot that was searched.
        let doc = self.document();
        if doc.dirty()
            || doc.large.is_some()
            || doc.stamp.as_ref() != Some(&hit.stamp)
            || doc.format != hit.format
            || hit.range.end > doc.buffer.len()
        {
            self.jump_to_line(line);
            self.ui
                .notice("File changed. Search again for the exact match.");
            return;
        }
        self.select_search_match(hit.range);
    }

    pub(super) fn select_search_match(&mut self, range: std::ops::Range<i32>) {
        self.remember_position();
        self.clear_multicursor();
        self.unselect();
        self.move_cursor(range.start);
        self.select(range);
        let _ = self.ui.editor.take_focus();
    }

    pub(super) fn jump_to_line(&mut self, line: i32) {
        self.remember_position();
        let position = self.document().buffer.start_of_line(line.saturating_sub(1));
        self.unselect();
        self.move_cursor(position);
        let _ = self.ui.editor.take_focus();
    }

    pub(super) fn go_to_line(&mut self) {
        let Some(value) = self.ui.prompt("Go to Line", "Line number", "", "Go") else {
            return;
        };
        match value.trim().parse::<i32>() {
            Ok(line) if line >= 1 => {
                self.jump_to_line(line);
            }
            _ => self.ui.notice("Enter a line number of 1 or greater."),
        }
    }

    pub(super) fn duplicate(&mut self) {
        let doc = self.document();
        if let Some(range) = self.selection() {
            let text = doc.buffer.range(range.clone());
            doc.buffer.replace(range.end..range.end, &text);
            self.select(range.end..range.end + text.len() as i32);
            self.move_cursor(range.end + text.len() as i32);
        } else {
            let position = self.cursor_position();
            let range = doc.buffer.line_range(position);
            let text = format!("\n{}", doc.buffer.range(range.clone()));
            doc.buffer.replace(range.end..range.end, &text);
            self.move_cursor(position + text.len() as i32);
        }
    }
}

#[test]
fn file_chooser_prefers_the_focused_files_directory() {
    let root = Some(Path::new("work"));
    assert_eq!(
        picker_directory(Some(Path::new("outside/sub/a.rs")), root),
        Some(Path::new("outside/sub"))
    );
    assert_eq!(picker_directory(None, root), root);
    assert_eq!(picker_directory(Some(Path::new("a")), root), root);
    assert_eq!(picker_directory(None, None), None);
}

#[test]
fn save_as_preserves_real_names_and_distinguishes_new_drafts() {
    for name in [
        "Untitled.csv",
        "Untitled orders.csv",
        "Untitled",
        "Untitled 2",
    ] {
        assert_eq!(
            suggested_name(Some(Path::new(name)), "tab", "Plain Text"),
            name
        );
    }
    assert_eq!(
        suggested_name(None, "Untitled 2", "Plain Text"),
        "Untitled 2.txt"
    );
    assert_eq!(
        suggested_name(None, "Untitled 2", "JSON"),
        "Untitled 2.json"
    );
    assert_eq!(
        suggested_name(None, "Untitled order.json", "Plain Text"),
        "Untitled order.json"
    );
}
