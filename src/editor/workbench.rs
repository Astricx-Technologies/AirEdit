use super::*;
use crate::workbench::{Comparison, GitEvent, Page, PreparedComparison, git};
use fltk::dialog::{FileDialog, FileDialogAction, FileDialogType};
use std::path::Path;

// A block includes its final line separator to keep the next record
// intact. Typing after a copy should still edit the last copied line.
fn transfer_caret(start: i32, inserted: &[u8]) -> i32 {
    let content = inserted
        .strip_suffix(b"\r\n")
        .or_else(|| inserted.strip_suffix(b"\n"))
        .unwrap_or(inserted);
    start + content.len() as i32
}

impl Editor {
    pub(super) fn open_settings(&mut self) {
        self.close_palette();
        self.sync_preferences();
        if self.settings_overlay.is_none() {
            self.settings_return = app::focus()
                .filter(|w| {
                    self.ui
                        .project_target()
                        .is_some_and(|tree| tree.has_focus())
                        || self.ui.find.has_focus()
                        || self.ui.replace.has_focus()
                        || self
                            .folder_state
                            .view
                            .as_ref()
                            .is_some_and(|v| w.inside(&v.group))
                })
                .map(|w| w.as_base_widget());
            let page = Page::settings(
                &self.ui.window,
                &self.ui.colors,
                self.sender,
                self.preferences.clone(),
                self.ui.profile.clone(),
                &self.library,
            );
            self.ui.mount_settings(&page.group);
            self.settings_overlay = Some(page);
        }
        self.ui.settings_open.set(true);
        let reveal = self.preferences.reveal.get().is_some();
        if let Some(page) = &mut self.settings_overlay {
            page.group.show();
            if !reveal {
                let _ = page.group.take_focus();
            }
        }
        self.layout_settings();
        self.ui.window.redraw();
        self.animate_settings(true);
    }

    pub(super) fn sync_preferences(&self) {
        let (marks, guides) = self.ui.display_marks();
        self.preferences.capture_key.set(self.capture.key);
        self.preferences
            .capture_unavailable
            .set(self.capture.unavailable.is_some());
        self.preferences
            .updates
            .set(self.updater.preferences.automatic);
        self.preferences.editing.set([
            self.word_wrap,
            self.auto_indent,
            self.pair_brackets,
            !self.disable_word_highlight,
            !self.disable_paste_hints,
            guides,
            marks,
        ]);
    }

    pub(super) fn layout_settings(&mut self) {
        self.sync_preferences();
        if let Some(page) = &mut self.settings_overlay {
            let (w, h) = (self.ui.window.w(), self.ui.window.h());
            let offset = ((1. - self.settings_slide.fraction) * -17.).round() as i32;
            self.preferences.offset.set(offset);
            page.place(0, 0, w, h);
            self.ui.set_settings_region(self.preferences.region.get());
        }
    }

    pub(super) fn dismiss_settings(&mut self, animate: bool) {
        if self.settings_overlay.is_some() {
            self.close_palette();
        }
        if animate {
            self.animate_settings(false)
        } else {
            self.remove_settings()
        }
    }

    fn remove_settings(&mut self) {
        if let Some(page) = self.settings_overlay.take() {
            self.ui.unmount_settings();
            page.close(&mut self.ui.window);
            if !self.settings_return.take().is_some_and(|mut target| {
                !target.was_deleted()
                    && target.visible_r()
                    && target.active_r()
                    && target.take_focus().is_ok()
            }) {
                self.focus_content();
            }
            self.ui.window.redraw();
        }
        self.settings_slide = Default::default();
    }

    fn animate_settings(&mut self, open: bool) {
        self.ui.settings_open.set(open);
        let schedule = self.settings_slide.start(open);
        if crate::motion::reduced() {
            if open {
                self.layout_settings()
            } else {
                self.remove_settings()
            }
        } else if schedule {
            self.schedule_settings_frame()
        }
    }

    fn schedule_settings_frame(&self) {
        let sender = self.sender;
        fltk::app::add_timeout3(crate::motion::FRAME, move |_| {
            sender.send(Message::SettingsFrame)
        });
    }

    pub(super) fn settings_frame(&mut self) {
        if self.settings_overlay.is_none() {
            return;
        }
        if self.settings_slide.advance() {
            self.schedule_settings_frame();
        } else if !self.ui.settings_open.get() {
            self.remove_settings();
            return;
        }
        let offset = ((1. - self.settings_slide.fraction) * -17.).round() as i32;
        if offset != self.preferences.offset.get() {
            self.layout_settings();
        }
    }

    pub(super) fn json_action(&mut self, action: Action) -> bool {
        let id = self.document().id;
        let Some(pad) = self
            .pages
            .get_mut(&id)
            .and_then(|page| page.json_pad.as_mut())
        else {
            return false;
        };
        match action {
            Action::JsonTree => {
                let rev = pad.pane_revision();
                self.json_tree(id, rev, vec![]);
            }
            Action::Undo | Action::Redo => pad.undo(action == Action::Redo),
            Action::ToggleWrap => {
                let on = pad.toggle_wrap();
                self.ui.set_wrap_status(Some(on));
                self.ui.notice(if on {
                    "Word wrap on for this JSON Tools tab"
                } else {
                    "Word wrap off for this JSON Tools tab"
                });
            }
            Action::FormatDocument
            | Action::Tool(crate::tools::Tool::JsonFormat | crate::tools::Tool::JsonValidate) => {
                pad.run()
            }
            _ => return false,
        }
        true
    }

    pub(super) fn open_json_tools(&mut self) {
        let doc = self.document();
        if self
            .pages
            .get(&doc.id)
            .is_some_and(|p| p.json_pad.is_some())
        {
            return;
        }
        let selection = doc.buffer.selection();
        let origin = (doc.language() == "JSON"
            || selection.is_some()
            || doc.path.is_none() && !doc.read_only)
            .then_some(doc.id);
        if let Some(index) = self.documents.iter().position(|d| {
            self.pages
                .get(&d.id)
                .and_then(|page| page.json_pad.as_ref())
                .is_some_and(|json| json.origin == origin && (json.dirty() || origin.is_none()))
        }) {
            self.activate(index);
            return;
        }
        let source = if origin.is_some() {
            let range = selection.unwrap_or(0..doc.buffer.len());
            if range.len() > crate::tools::MAX_BYTES || doc.large.is_some() {
                self.ui
                    .notice("Select up to 2 MiB of JSON to open in JSON Tools.");
                return;
            }
            doc.buffer.range(range)
        } else {
            String::new()
        };
        let existing = self.documents.iter().position(|d| {
            self.pages
                .get(&d.id)
                .and_then(|page| page.json_pad.as_ref())
                .is_some_and(|json| json.origin == origin)
        });
        let id = if let Some(index) = existing {
            self.documents[index].id
        } else {
            self.next_id()
        };
        let mut page = Page::json(
            id,
            &self.ui.window,
            &self.ui.colors,
            self.sender,
            &source,
            self.preferences.clone(),
        );
        page.json_pad.as_mut().unwrap().origin = origin;
        if let Some(index) = existing {
            self.close_page(id);
            self.ui.mount_page(&page.group);
            self.pages.insert(id, page);
            self.activate(index);
        } else {
            self.mount_identified_page(id, "JSON Tools".into(), page);
        }
    }

    pub(super) fn open_compare(&mut self) {
        if self.document().large.is_some() {
            self.load_entire(self.active, crate::actions::AfterLoad::ChooseComparison);
            return;
        }
        if self.document().buffer.len() as usize > crate::tools::DIFF_BYTES {
            self.ui.notice("Compare supports documents up to 128 MiB.");
            return;
        }
        if self.pages.contains_key(&self.document().id) {
            self.ui.notice("Select an editor tab to compare.");
            return;
        }
        self.choose_compare_source();
    }

    pub(super) fn browse_compare_source(&mut self) {
        let mut picker = FileDialog::new(FileDialogType::BrowseFile);
        picker.set_title("Choose original file");
        if let Some(dir) = self
            .document()
            .path
            .as_deref()
            .and_then(Path::parent)
            .or(self.root.as_deref())
        {
            let _ = picker.set_directory(&dir);
        }
        match picker.try_show() {
            Ok(FileDialogAction::Success) => self.compare_path(picker.filename()),
            Ok(_) => {}
            Err(error) => self
                .ui
                .notice(&format!("Could not open file picker. {error}")),
        }
    }

    pub(super) fn compare_document(&mut self, id: u64) {
        if self.document().private || self.documents.iter().any(|d| d.id == id && d.private) {
            self.ui
                .notice("Private tabs cannot be used as comparison sources.");
            return;
        }
        if self.document().large.is_some() && id != self.document().id {
            self.load_entire(self.active, crate::actions::AfterLoad::CompareDocument(id));
            return;
        }
        if let Some(index) = self
            .documents
            .iter()
            .position(|d| d.id == id && d.large.is_some())
            && self.document().id != id
        {
            self.load_entire(
                index,
                crate::actions::AfterLoad::CompareDocument(self.document().id),
            );
            return;
        }
        self.compare_open_pair(id, self.active, Some(self.open_focus()));
    }

    fn compare_open_pair(&mut self, id: u64, right: usize, focus: Option<documents::OpenFocus>) {
        let Some(original) = self.documents.iter().find(|doc| doc.id == id) else {
            return;
        };
        let modified = &self.documents[right];
        if id == modified.id
            || [original, modified].iter().any(|doc| {
                doc.large.is_some()
                    || doc.private
                    || self.pages.contains_key(&doc.id)
                    || doc.buffer.len() as usize > crate::tools::DIFF_BYTES
            })
        {
            self.ui
                .notice("Choose two different, non-private files up to 128 MiB.");
            return;
        }
        self.queue_from(
            Comparison {
                revisions: [original.buffer.revision(), modified.buffer.revision()],
                ids: [id, modified.id],
                original: original.name.clone(),
                modified: modified.name.clone(),
                ignore: false,
                keyed: None,
                page: None,
                before: Default::default(),
                after: Default::default(),
            },
            None,
            focus,
        );
    }

    pub(super) fn compare_saved(&mut self) {
        if let Some(path) = self.document().path.clone() {
            self.load_compare_source(path, true, self.active);
        }
    }

    pub(super) fn compare_clipboard(&mut self) {
        self.ui.notice("Copy text to the clipboard to compare it.");
        self.read_clipboard(false)
    }

    pub(super) fn read_clipboard(&mut self, special: bool) {
        let id = self.document().id;
        let sender = self.sender;
        let revision = self.document().buffer.revision();
        let pos = self.cursor_position();
        let selection = self.selection();
        let max_bytes = if special {
            crate::tools::MAX_BYTES
        } else {
            crate::tools::DIFF_BYTES
        };
        Self::request_clipboard(sender, max_bytes, move |text| {
            if special {
                sender.send(Message::PasteOptions(id, revision, pos, selection, text));
            } else {
                sender.send(Message::ClipboardSource(id, text));
            }
        });
    }

    // On X11 clipboard delivery can be asynchronous. A one-shot hidden
    // receiver keeps the paste event out of live documents and text fields.
    pub(super) fn request_clipboard(
        sender: app::Sender<Message>,
        max_bytes: usize,
        deliver: impl FnOnce(String) + 'static,
    ) {
        let mut receiver = fltk::input::MultilineInput::new(0, 0, 0, 0, None);
        receiver.hide();
        receiver.super_handle_first(false);
        let mut deliver = Some(deliver);
        receiver.handle(move |_, event| {
            if event != fltk::enums::Event::Paste {
                return false;
            }
            if let Some(deliver) = deliver.take() {
                let length = app::event_length() as usize;
                if length > max_bytes {
                    let message = if max_bytes == crate::tools::MAX_BYTES {
                        "Paste up to 2 MiB of text at once."
                    } else {
                        "Clipboard text exceeds 128 MiB."
                    };
                    sender.send(Message::InputNotice(message));
                    return true;
                }
                let text = app::event_text();
                if text.len() != length {
                    sender.send(Message::InputNotice("Paste valid text without null bytes."));
                    return true;
                }
                deliver(text);
            }
            true
        });
        app::paste_text(&receiver);
        app::add_timeout3(5., move |_| {
            if !receiver.was_deleted() {
                app::delete_widget(receiver.clone());
            }
        });
    }

    pub(super) fn compare_fragment(&mut self, id: u64, name: &str, text: String) {
        if self.document().id != id || self.document().private || self.pages.contains_key(&id) {
            return;
        }
        if text.len() > crate::tools::DIFF_BYTES {
            self.ui.notice("Clipboard text exceeds 128 MiB.");
            return;
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        if normalized.contains('\0') || !self.comparison_fits(normalized.len()) {
            self.ui
                .notice("Choose nonempty clipboard text that fits the editor limits.");
            return;
        }
        let new_id = self.next_id();
        let mut snapshot = Document::untitled(new_id, name.into(), &normalized, false);
        snapshot.read_only = true;
        self.documents.push(snapshot);
        self.compare_document(new_id);
    }

    fn comparison_fits(&self, len: usize) -> bool {
        self.documents.len() + self.pending.len() + 2 <= documents::MAX_TABS
            && len <= crate::tools::DIFF_BYTES
            && self
                .documents
                .iter()
                .map(|d| d.buffer.len() as usize)
                .sum::<usize>()
                + len
                <= documents::MAX_OPEN_BYTES
    }

    pub(super) fn compare_path(&mut self, path: PathBuf) {
        self.load_compare_source(path, false, self.active);
    }

    // Explicit pairs can start while a tool or an unrelated editor is
    // visible. Keep it mounted until the complete diff is ready.
    pub(super) fn compare_selected(&mut self, path: PathBuf, right: usize) {
        if self.documents[right].large.is_some() {
            self.activate(right);
            self.load_entire(right, crate::actions::AfterLoad::ComparePath(path));
        } else {
            self.load_compare_source(path, false, right);
        }
    }

    fn load_compare_source(&mut self, path: PathBuf, saved: bool, right: usize) {
        if !saved
            && let Some(doc) = self
                .documents
                .iter()
                .find(|doc| doc.path.as_ref() == Some(&path))
        {
            if doc.large.is_some() {
                let id = doc.id;
                self.activate(right);
                self.compare_document(id);
            } else {
                self.compare_open_pair(doc.id, right, Some(self.open_focus()));
            }
            return;
        }
        if self.pending.contains_key(&path) || self.saving_to(&path) {
            self.ui
                .notice("Wait for the left file to finish opening or saving.");
            return;
        }
        let encoding = saved.then(|| self.documents[right].format.encoding);
        let ids = [self.next_id(), self.documents[right].id];
        let revisions = [0, self.documents[right].buffer.revision()];
        self.queue_compare(
            Comparison {
                revisions,
                ignore: false,
                keyed: None,
                ids,
                page: None,
                original: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                modified: self.documents[right].name.clone(),
                before: Default::default(),
                after: Default::default(),
            },
            Some((path, encoding)),
        );
    }

    pub(super) fn finish_compare(
        &mut self,
        result: Result<PreparedComparison, String>,
        focus: Option<documents::OpenFocus>,
    ) {
        match result {
            Ok(mut data) => {
                if let Some(file) = data.loaded.take() {
                    let Some(active) = self
                        .documents
                        .iter()
                        .find(|doc| doc.id == data.source.ids[1])
                    else {
                        self.ui.notice("The file being compared was closed.");
                        return;
                    };
                    if !self.comparison_fits(file.text.len()) {
                        self.ui
                            .notice("Close some tabs before opening another comparison.");
                        return;
                    }
                    let file_id = data.source.ids[0];
                    let saved = active.path.as_ref() == Some(&file.path);
                    if saved {
                        let mut copy = Document::from_file_text(
                            file_id,
                            data.source.original.clone(),
                            file.text,
                            active.buffer.indent(),
                        );
                        copy.read_only = true;
                        self.documents.push(copy);
                    } else if let Some(other) = self
                        .documents
                        .iter()
                        .find(|doc| doc.path.as_ref() == Some(&file.path))
                    {
                        // Another open won the race. Recompare the live
                        // document, retaining the original focus guard.
                        if let Some(index) = self.tab_index(active.id) {
                            self.compare_open_pair(other.id, index, focus);
                        }
                        return;
                    } else {
                        self.documents.push(Document::loaded(file_id, *file));
                    }
                }
                for (side, text) in [&data.source.before, &data.source.after]
                    .into_iter()
                    .enumerate()
                {
                    if let Some(index) = self.tab_index(data.source.ids[side]) {
                        self.documents[index].buffer.remember_newlines(
                            data.source.revisions[side],
                            text.len(),
                            text.newlines(),
                        );
                    }
                }
                let refreshing = data.source.page;
                if refreshing.is_none()
                    && data.source.ids.iter().enumerate().any(|(side, &id)| {
                        self.tab_index(id).is_some_and(|index| {
                            self.documents[index].buffer.revision() != data.source.revisions[side]
                        })
                    })
                {
                    // The initial comparison ran while the user was typing.
                    // Keep its unchanged source and index, but never display
                    // offsets or transfer controls for obsolete text.
                    self.queue_from(data.source, None, focus);
                    return;
                }
                let foreground = match refreshing {
                    Some(id) => id == self.document().id,
                    None => focus
                        .as_ref()
                        .is_some_and(|anchor| self.may_focus_file(anchor)),
                };
                if foreground {
                    self.ui.notice("");
                }
                let track = self
                    .snapshots
                    .get(&data.source.ids[0])
                    .filter(|t| t.live == data.source.ids[1])
                    .map(|t| (t.list.clone(), t.at));
                let name = if track.is_some() {
                    format!("History · {}", data.modified())
                } else {
                    format!("Compare: {}", data.modified())
                };
                if refreshing.is_some_and(|id| !self.pages.contains_key(&id)) {
                    return;
                }
                let id = refreshing.unwrap_or_else(|| self.next_id());
                let Some(panes) = self.compare_panes(data.source.ids) else {
                    self.ui
                        .notice("A source file closed or is too large to edit.");
                    return;
                };
                let mut swap = None;
                if refreshing.is_some()
                    && let Some(view) = self.pages.get_mut(&id).and_then(|p| p.comparison.as_mut())
                {
                    if view.source().ids == data.source.ids {
                        let requested = view.rescanning;
                        view.install(data);
                        if foreground && requested && !view.rescanning {
                            self.ui.notice(&view.scan_result());
                        }
                        return;
                    }
                    // A delayed swap cannot replace edits or a newer choice of
                    // comparison rule. Let the existing view refresh as usual.
                    if !view.is_current()
                        || view.source().ids != [data.source.ids[1], data.source.ids[0]]
                        || view.source().ignore != data.source.ignore
                        || view.source().keyed != data.source.keyed
                        || view.current() != [data.source.revisions[1], data.source.revisions[0]]
                    {
                        view.pending = false;
                        if foreground {
                            self.ui.notice(
                                "The comparison changed. Swap sides again when it finishes.",
                            );
                        }
                        return;
                    }
                    swap = Some(view.swap_position());
                }
                let mut page = Page::comparison(
                    id,
                    &self.ui.window,
                    &self.ui.colors,
                    self.sender,
                    data,
                    panes,
                    &self.preferences,
                );
                if let Some((list, at)) = track {
                    page.mount_history(&self.ui.colors, list, at);
                }
                if refreshing.is_some() {
                    if let Some(tab) = self.documents.iter_mut().find(|tab| tab.id == id) {
                        tab.name = name;
                    }
                    let previous = &self.pages[&id];
                    let focused =
                        foreground && app::focus().is_some_and(|w| w.inside(&previous.group));
                    if let (Some(position), Some(view)) = (swap, &mut page.comparison) {
                        view.queue_swap(position);
                    }
                    self.ui.mount_page(&page.group);
                    if let Some(old) = self.pages.insert(id, page) {
                        old.close(&mut self.ui.window);
                    }
                    self.refresh_tabs();
                    if foreground {
                        self.last_position = None;
                        self.show_active_page();
                        if focused {
                            self.focus_content();
                        }
                    }
                } else {
                    // A comparison can finish after the user has moved on
                    // to another tab. Keep the result without moving focus.
                    self.add_page(id, name, page, foreground);
                }
            }
            Err(error) => self.ui.notice(&error),
        }
    }

    pub(super) fn swap_sides(&mut self, id: u64) {
        if id != self.document().id {
            return;
        }
        let Some(view) = self
            .pages
            .get_mut(&id)
            .and_then(|page| page.comparison.as_mut())
        else {
            return;
        };
        if !view.is_current() || view.pending {
            self.ui.notice("Wait for the comparison to finish.");
            return;
        }
        let mut source = view.source().clone();
        source.ids.swap(0, 1);
        source.revisions.swap(0, 1);
        std::mem::swap(&mut source.before, &mut source.after);
        std::mem::swap(&mut source.original, &mut source.modified);
        source.page = Some(id);
        view.pending = true;
        self.queue_compare(source, None);
    }

    pub(super) fn transfer(
        &mut self,
        request: crate::actions::Transfer,
        prepared: Option<std::ffi::CString>,
    ) {
        let crate::actions::Transfer {
            page: id,
            side,
            index,
            generation,
            mark,
        } = request;
        let Some(view) = self
            .pages
            .get(&id)
            .and_then(|page| page.comparison.as_ref())
        else {
            return;
        };
        if id != self.document().id || side > 1 {
            return;
        }
        if self.comparisons.preparing_transfer {
            self.ui.notice("A change is already being copied.");
            return;
        }
        // A menu request or a prepared large copy can arrive after the
        // user has returned to Find, a key field, or another work area.
        if self.settings_overlay.is_some() || self.ui.palette_input.visible_r() || !view.focused() {
            self.ui
                .notice("Copy cancelled. Return to Compare to try again.");
            return;
        }
        if view.generation() != generation || view.selected_change() != index {
            self.ui
                .notice("The comparison changed. Choose the difference again.");
            return;
        }
        let plan = match view.replacement(side, mark) {
            Ok(plan) => plan,
            Err(reason) => {
                self.ui.notice(reason);
                return;
            }
        };
        let source = view.source();
        for (side, source_id) in source.ids.iter().enumerate() {
            if !self
                .documents
                .iter()
                .any(|d| d.id == *source_id && view.matches(side, &d.buffer))
            {
                self.ui.notice("The source file changed or closed.");
                return;
            }
        }
        let target = self
            .documents
            .iter()
            .find(|doc| doc.id == source.ids[side])
            .unwrap();
        if target.read_only || target.large.is_some() {
            self.ui.notice("The destination is read-only.");
            return;
        }
        match view.review_transfer(side, mark) {
            Ok(true) => {
                self.ui.review_transfer(generation, index);
                return;
            }
            Err(reason) => {
                self.ui.notice(reason);
                return;
            }
            Ok(false) => {}
        }
        let range = plan.target.clone();
        let growth = plan.len().saturating_sub(range.len());
        if growth > 0
            && self
                .documents
                .iter()
                .map(|d| d.buffer.len() as usize)
                .sum::<usize>()
                + growth
                > documents::MAX_OPEN_BYTES
        {
            self.ui
                .notice("This change would exceed 288 MiB of open text. Close other tabs first.");
            return;
        }
        // The same generation, document identities, revisions, permissions,
        // selected change and budget must still hold when the worker returns.
        let bytes = if let Some(text) = prepared {
            text
        } else if plan.len() > crate::workbench::COMPARE_WINDOW as usize {
            let sender = self.sender;
            self.comparisons.preparing_transfer = true;
            if std::thread::Builder::new()
                .name("compare-copy".into())
                .spawn(move || {
                    sender.send(Message::TransferReady(request, plan.prepare()));
                })
                .is_err()
            {
                self.comparisons.preparing_transfer = false;
                self.ui.notice("Could not start copying the change.");
            }
            return;
        } else {
            match plan.prepare() {
                Ok(text) => text,
                Err(reason) => {
                    self.ui.notice(reason);
                    return;
                }
            }
        };
        let caret = transfer_caret(range.start, bytes.as_bytes());
        target.buffer.unselect();
        let copied_at = range.start;
        target.buffer.replace_cstr(range, &bytes);
        view.confirm_copy(side, copied_at);
        if matches!(mark, Some(crate::actions::TransferPart::HistoryLine(_))) {
            view.confirm_restore();
        }
        drop(source);
        self.ui.end_transfer_review();
        view.selected.set(side);
        let mut pane = view.editor(side);
        pane.set_insert_position(caret);
        if matches!(mark, Some(crate::actions::TransferPart::JsonValue(_))) {
            view.copied_json_value(side, caret);
        }
        pane.set_changed();
        let _ = pane.take_focus();
        self.refresh_comparison(id);
        self.refresh_tabs();
        self.schedule_checkpoint();
    }

    fn compare_panes(&self, ids: [u64; 2]) -> Option<[crate::workbench::PaneSource; 2]> {
        let [a, b] = ids.map(|id| {
            self.documents
                .iter()
                .find(|d| {
                    d.id == id && !d.private && d.large.is_none() && !self.pages.contains_key(&id)
                })
                .map(|doc| crate::workbench::PaneSource {
                    icon: std::rc::Rc::new(std::cell::Cell::new(crate::icons::FileIcon::for_name(
                        &doc.name,
                    ))),
                    buffer: doc.buffer.clone(),
                    input: std::rc::Rc::new(std::cell::RefCell::new(InputTarget::new(
                        &doc.buffer,
                        doc.language(),
                    ))),
                    options: self.ui.editing_options.clone(),
                    state: std::rc::Rc::new(std::cell::Cell::new("")),
                    readonly: std::rc::Rc::new(std::cell::Cell::new(doc.read_only)),
                })
        });
        Some([a?, b?])
    }

    pub(super) fn rescan_comparison(&mut self, id: u64) {
        if self.document().id != id {
            return;
        }
        let Some(view) = self.pages.get_mut(&id).and_then(|p| p.comparison.as_mut()) else {
            return;
        };
        // Coalesce repeated clicks into the active comparison worker. A
        // result with stale revisions is discarded and retried after editing.
        view.rescanning = true;
        self.ui.notice("Rescanning current edits…");
        self.refresh_comparison(id);
    }

    pub(super) fn refresh_comparison(&mut self, id: u64) {
        let (x, y, w, h) = self.ui.workbench_bounds();
        if let Some(page) = self.pages.get_mut(&id)
            && let Some(view) = page.comparison.as_mut()
        {
            let data = view.snapshot(id);
            if view.over_limit() && id == self.documents[self.active].id {
                self.ui
                    .notice("Compare paused. Undo or shorten the edit to 128 MiB per side.");
            }
            if view.key_bar_needs_layout() {
                page.place(x, y, w, h);
            }
            let Some(data) = data else { return };
            self.queue_compare(data, None);
        }
    }

    pub(super) fn comparison_action(&mut self, action: Action) -> bool {
        self.comparison_action_for(action, None)
    }

    pub(super) fn comparison_action_for(&mut self, action: Action, origin: Option<u64>) -> bool {
        let id = self.document().id;
        let Some(view) = self.pages.get(&id).and_then(|p| p.comparison.as_ref()) else {
            return false;
        };
        // A queued action follows its document even if the user switches
        // focus or swaps the panes while the diff worker finishes.
        let ids = view.source().ids;
        let source_id = origin.unwrap_or_else(|| ids[view.selected.get()]);
        let Some(side) = ids.iter().position(|&id| id == source_id) else {
            return false;
        };
        let Some(index) = self
            .documents
            .iter()
            .position(|doc| doc.id == source_id && view.matches(side, &doc.buffer))
        else {
            return false;
        };
        match action {
            Action::Save | Action::SaveAs => {
                if self.documents[index].read_only && action == Action::Save {
                    self.ui.notice("This side is read-only.");
                } else {
                    self.save(index, action == Action::SaveAs);
                }
            }
            Action::Undo | Action::Redo => {
                let mut pane = view.editor(side);
                if !self.documents[index].read_only
                    && let Some(pos) = self.documents[index]
                        .buffer
                        .undo_in_view(action == Action::Redo, &pane)
                {
                    self.documents[index].clean_after_undo();
                    pane.set_insert_position(pos);
                    pane.show_insert_position();
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn mount_page(&mut self, name: String, page: Page) {
        let id = self.next_id();
        self.mount_identified_page(id, name, page);
    }

    pub(super) fn mount_identified_page(&mut self, id: u64, name: String, page: Page) {
        self.add_page(id, name, page, true);
    }

    fn add_page(&mut self, id: u64, name: String, page: Page, foreground: bool) {
        if self.documents.len() >= documents::MAX_TABS {
            page.close(&mut self.ui.window);
            self.ui.notice("Close a tab to open this view.");
            return;
        }
        let mut doc = Document::untitled(id, name, "", false);
        doc.read_only = true;
        self.ui.mount_page(&page.group);
        self.pages.insert(id, page);
        self.documents.push(doc);
        if foreground {
            self.activate(self.documents.len() - 1);
        } else {
            self.refresh_tabs();
        }
    }

    pub(super) fn show_active_page(&mut self) {
        let id = self.document().id;
        let active = self.pages.contains_key(&id);
        if active && self.ui.find_open() && !self.find.belongs_to(id) {
            self.ui.hide_find();
            self.find.clear();
        }
        self.refresh_grid(id);
        self.ui.set_workbench_active(active);
        let (x, y, w, h) = self.ui.workbench_bounds();
        for (page_id, page) in &mut self.pages {
            if *page_id != id && page.group.visible() {
                page.group.hide();
            }
        }
        if let Some(page) = self.pages.get_mut(&id) {
            if let Some(view) = &page.comparison {
                for (side, id) in view.source().ids.into_iter().enumerate() {
                    if let Some(doc) = self.documents.iter().find(|doc| doc.id == id) {
                        view.bind_language(side, doc.language());
                    }
                }
            }
            page.place(x, y, w, h);
            if !page.group.visible() {
                page.group.show();
            }
        }
        self.ui.window.redraw();
    }

    pub(super) fn close_page(&mut self, id: u64) {
        self.grids.remove(&id);
        if let Some(page) = self.pages.remove(&id) {
            page.close(&mut self.ui.window);
        }
    }

    pub(super) fn update_repository(&mut self, root: PathBuf) {
        let worktree = git::worktree(&root);
        let Some(worktree) = worktree else {
            self.ui.set_branch(None);
            return;
        };
        if !self.trusted_repositories.contains(&worktree) {
            self.ui.set_branch(Some("Git"));
            return;
        }
        let sender = self.sender;
        std::thread::spawn(move || {
            let repo = git::discover(&worktree).ok();
            sender.send(Message::GitDetected(root, repo));
        });
    }

    pub(super) fn set_repository(&mut self, root: PathBuf, repo: Option<git::Repo>) {
        if self.root.as_ref() == Some(&root) {
            self.ui
                .set_branch(repo.as_ref().map(|repo| repo.branch.as_str()));
        }
    }

    pub(super) fn open_git(&mut self, history: bool) {
        self.request_git(history, self.document().path.clone(), false);
    }

    pub(super) fn open_file_history(&mut self, path: PathBuf) {
        self.request_git(true, Some(path), true);
    }

    fn request_git(&mut self, history: bool, file: Option<PathBuf>, scoped: bool) {
        let repository = file
            .as_deref()
            .and_then(Path::parent)
            .and_then(git::worktree)
            .or_else(|| {
                self.pages
                    .get(&self.document().id)
                    .and_then(|page| page.git.as_ref())
                    .map(|git| git.repo.root.clone())
            })
            .or_else(|| self.root.as_deref().and_then(git::worktree));
        let Some(worktree) = repository else {
            self.ui
                .notice("Open a repository folder or a file in a Git repository.");
            return;
        };
        if !self.trusted_repositories.contains(&worktree) {
            let detail = format!(
                "Git can run programs configured by this repository, with your account’s permissions. Continue only if you trust the Git metadata at:\n\n{}",
                worktree.display(),
            );
            if !self.ui.confirm_change(
                "Trust this Git repository?",
                &detail,
                "Trust for this session",
                false,
            ) {
                return;
            }
            self.trusted_repositories.insert(worktree.clone());
        }
        if let Some(root) = self.root.clone()
            && git::worktree(&root).as_ref() == Some(&worktree)
        {
            self.update_repository(root);
        }

        // A status row already names a repository-relative path, even for a
        // deleted file whose parent directory no longer exists.
        let review_path = if history && !scoped && file.is_none() {
            self.pages
                .get(&self.document().id)
                .and_then(|page| page.git.as_ref())
                .filter(|view| view.repo.root == worktree)
                .and_then(|view| view.review_path())
        } else {
            None
        };
        self.ui.notice("Opening Git repository…");
        let sender = self.sender;
        std::thread::spawn(move || {
            let opening = git::discover(&worktree)
                .and_then(|repo| git::opening(repo, history, file.as_deref(), scoped))
                .map(|mut opened| {
                    if opened.repo.root == worktree && opened.file.is_none() {
                        opened.file = review_path;
                    }
                    opened
                });
            sender.send(Message::GitOpen(history, scoped, opening));
        });
    }

    pub(super) fn finish_open_git(
        &mut self,
        history: bool,
        scoped: bool,
        result: Result<git::Opening, String>,
    ) {
        let git::Opening { repo, file, result } = match result {
            Ok(opening) => opening,
            Err(error) => {
                self.ui.notice("");
                self.error("Could not open Git", error);
                return;
            }
        };
        self.ui.notice("");
        let name = if scoped {
            file.as_deref()
                .and_then(Path::file_name)
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            repo.branch.clone()
        };
        let title = format!("{} · {}", if history { "History" } else { "Changes" }, name);
        if let Some(index) = self.documents.iter().position(|doc| {
            doc.name == title
                && self
                    .pages
                    .get(&doc.id)
                    .and_then(|page| page.git.as_ref())
                    .is_some_and(|view| {
                        view.repo.root == repo.root && view.matches_scope(scoped, file.as_deref())
                    })
        }) {
            if history
                && let Some(view) = self
                    .pages
                    .get_mut(&self.documents[index].id)
                    .and_then(|page| page.git.as_mut())
            {
                view.set_file_scope(scoped, file);
            }
            self.activate(index);
            self.git_event(self.document().id, GitEvent::Refresh);
            return;
        }
        let id = self.next_id();
        let page = Page::git(
            &self.ui.window,
            &self.ui.colors,
            self.sender,
            id,
            repo,
            history,
        );
        self.mount_identified_page(id, title, page);
        if let Some(view) = self.pages.get_mut(&id).and_then(|page| page.git.as_mut()) {
            view.set_file_scope(scoped, file);
            view.result(Ok(result));
            view.focus_list();
        }
    }

    pub(super) fn compare_project_file(&mut self, path: PathBuf, active: u64) {
        if self.document().id != active
            || self.document().private
            || self.pages.contains_key(&active)
        {
            self.ui
                .notice("Active file changed. Choose the comparison again.");
            return;
        }
        self.compare_selected(path, self.active);
    }

    pub(super) fn git_event(&mut self, id: u64, event: GitEvent) {
        let Some(view) = self.pages.get_mut(&id).and_then(|page| page.git.as_mut()) else {
            return;
        };
        let Some(request) = view.request(event) else {
            return;
        };
        let sender = self.sender;
        view.busy = true;
        view.serial += 1;
        let (serial, repo) = (view.serial, view.repo.clone());
        std::thread::spawn(move || {
            sender.send(Message::GitReady(id, serial, git::execute(&repo, &request)))
        });
    }

    pub(super) fn git_ready(
        &mut self,
        id: u64,
        serial: u64,
        result: Result<git::ResultData, String>,
    ) {
        if let Some(view) = self.pages.get_mut(&id).and_then(|page| page.git.as_mut())
            && view.serial == serial
        {
            let next = view.result(result);
            if let Some(title) = view.history_title()
                && let Some(tab) = self.documents.iter_mut().find(|tab| tab.id == id)
                && tab.name != title
            {
                tab.name = title;
                self.refresh_tabs();
            }
            if let Some(event) = next {
                self.git_event(id, event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::transfer_caret;

    #[test]
    fn transfer_keeps_the_caret_in_the_copied_row() {
        for (inserted, content) in [
            ("", ""),
            ("値", "値"),
            ("\n", ""),
            ("one\n東京\n", "one\n東京"),
            ("one\n\n", "one\n"),
            ("one\r\ntwo\r\n", "one\r\ntwo"),
        ] {
            assert_eq!(
                transfer_caret(5, inserted.as_bytes()),
                5 + content.len() as i32
            );
        }
    }
}
