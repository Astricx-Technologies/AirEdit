use super::*;
use crate::{
    folder,
    folder_ui::{Event, View},
};
use fltk::dialog::{FileDialog, FileDialogAction, FileDialogType};
use std::path::Path;
use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub(super) struct State {
    pub(super) view: Option<View>,
    root: Option<PathBuf>,
    request: Option<folder::Request>,
    filters: folder::scope::Selection,
    filter_root: String,
    pub(super) inventory: Option<Box<folder::scope::Inventory>>,
    preview: Option<Arc<folder::Preview>>,
    selected: Option<usize>,
    included: Vec<bool>,
    lines: Vec<Vec<bool>>,
    generation: u64,
    scan: Option<Arc<AtomicBool>>,
    pub applying: bool,
    pub sheets: HashMap<u64, Arc<folder::Sheet>>,
    review: Option<(u64, u64)>,
    pub(super) undo: Vec<folder::Backup>,
    undoing: bool,
    archived: bool,
}

fn resolve_path(path: String, workspace: Option<PathBuf>) -> PathBuf {
    let path = PathBuf::from(path);
    let home = path.strip_prefix("~").ok().and_then(|relative| {
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(|path| PathBuf::from(path).join(relative))
    });
    if let Some(home) = home {
        home
    } else if path.is_absolute() {
        path
    } else if let Some(workspace) = workspace {
        workspace.join(path)
    } else {
        path
    }
}
impl Editor {
    pub(super) fn search_in_folder(&mut self, root: PathBuf, replace: bool) {
        if self.folder_state.applying {
            self.ui
                .notice("Wait for the current folder edit to finish.");
            return;
        }
        // Never substitute a lossy string for an actual directory name on disk.
        if root.to_str().is_none() {
            self.ui
                .notice("This path cannot be shown in the folder field.");
            return;
        }
        self.open_folder_replace(replace);
        if let Some(view) = self.folder_state.view.as_mut() {
            view.root(Some(&root));
            self.folder_state.root = Some(root);
            let _ = view.query.take_focus();
        }
        // Cancel the old scan and clear out-of-scope checkbox selections
        // after the field has its new value, even in the same search mode.
        self.invalidate_folder();
    }

    pub(super) fn open_folder_replace(&mut self, replace: bool) {
        self.close_palette();
        if !self.ui.folder_fits() {
            self.dismiss_find();
        }
        self.layout_folder();
        if let Some(view) = self.folder_state.view.as_mut() {
            let changed = view.replace_mode != replace || view.reviewing;
            if changed {
                view.set_mode(replace);
            }
            let _ = view.query.take_focus();
            if changed {
                self.invalidate_folder();
            }
            return;
        }
        if self.folder_state.root.is_none() {
            self.folder_state.root = self.root.clone();
        }
        let mut view = View::new(self.sender, &self.ui.colors, &self.ui.window);
        // This dock is created after the picker. Keep it below all overlays
        // so it cannot cover their last rows or intercept clicks.
        self.ui.mount_page(&view.group);
        view.root(self.folder_state.root.as_deref());
        view.filters.set_value(
            self.folder_state.filters.active()
                && self.folder_state.filter_root == view.folder_path.value(),
        );
        if !self.document().private && !self.ui.find.value().is_empty() {
            view.query.set_value(&self.ui.find.value());
        }
        view.set_mode(replace);
        view.group.show();
        self.ui.set_dock_height(300);
        let (w, h) = (self.ui.window.w(), self.ui.window.h());
        let height = self.ui.dock_height();
        view.place(0, h - crate::ui::FOOTER - height, w, height);
        let _ = view.query.take_focus();
        self.folder_state.view = Some(view);
    }

    pub(super) fn folder_event(&mut self, event: Event) {
        if self.folder_state.applying {
            return;
        }
        let Some(view) = self.folder_state.view.as_mut() else {
            return;
        };
        if view.reviewing
            && self.folder_state.scan.is_some()
            && !matches!(event, Event::Close | Event::Preview)
        {
            return;
        }
        match event {
            Event::Filters => self.scan_filters(),
            Event::Close => {
                self.invalidate_folder();
                if let Some(mut view) = self.folder_state.view.take() {
                    view.group.hide();
                    self.ui.window.remove(&view.group);
                    fltk::app::delete_widget(view.group);
                    self.ui.set_dock_height(0);
                    self.focus_content();
                }
            }
            Event::Browse => {
                let mut dialog = FileDialog::new(FileDialogType::BrowseDir);
                dialog.set_title("Choose Folder to Search");
                if let Some(root) = self.folder_state.root.as_ref() {
                    let _ = dialog.set_directory(root);
                }
                match dialog.try_show() {
                    Ok(FileDialogAction::Success) => {
                        let root = dialog.filename();
                        view.root(Some(&root));
                        self.folder_state.root = Some(root);
                        self.invalidate_folder();
                    }
                    Ok(FileDialogAction::Cancelled) => {}
                    Err(error) => {
                        view.status.set_label("Folder picker failed");
                        view.footer.set_label(&error.to_string());
                    }
                }
            }
            Event::FocusDetails => view.focus_details(),
            Event::FocusFiles => view.focus_files(),
            Event::ToggleGroup(file) => view.toggle_group(file),
            Event::Mode if view.reviewing => self.folder_event(Event::Preview),
            Event::Expand => {
                let expand = view.expand.label() == "Expand";
                view.expand
                    .set_label(if expand { "Reduce" } else { "Expand" });
                self.ui.set_dock_height(if expand { i32::MAX } else { 300 });
                self.layout_folder();
            }
            Event::Skipped => {
                if let Some(p) = self.folder_state.preview.as_ref() {
                    let text = format!(
                        "{} skipped. Showing {}.\n\n{}",
                        quantity(p.skipped, "file"),
                        p.omissions.len(),
                        p.omissions.join("\n")
                    );
                    self.report_tab("Skipped files".into(), Ok(text));
                }
            }
            Event::Mode | Event::FindMode => {
                let replace = matches!(event, Event::Mode);
                let changed = view.replace_mode != replace;
                view.set_mode(replace);
                if !changed {
                    return;
                }
                self.invalidate_folder();
            }
            Event::Edit | Event::Case | Event::Regex if view.reviewing => {}
            Event::Edit | Event::Case | Event::Regex => {
                self.invalidate_folder();
            }
            Event::Preview if view.reviewing => {
                let id = self.folder_state.review.map(|(id, _)| id);
                self.folder_event(Event::Close);
                if let Some(index) = self.documents.iter().position(|doc| Some(doc.id) == id) {
                    self.activate(index);
                }
            }
            Event::Preview => self.preview_folder(),
            Event::Apply
                if self.folder_state.preview.is_none() && !self.folder_state.undo.is_empty() =>
            {
                self.review_undo()
            }
            Event::Apply if !view.replace_mode => self.edit_results(),
            Event::Apply => self.apply_folder(),
            Event::Row(file, row) => {
                let state = &mut self.folder_state;
                if let Some(flags) = state.lines.get_mut(file)
                    && let Some(flag) = flags.get_mut(row)
                {
                    *flag = !*flag;
                    state.included[file] = flags.iter().any(|f| *f);
                    self.refresh_folder_selection();
                }
            }
            Event::Select(index, toggle) => {
                if let Some(included) = self.folder_state.included.get_mut(index) {
                    if toggle {
                        *included = !*included;
                        self.folder_state.lines[index].fill(*included);
                    }
                    self.folder_state.selected = Some(index);
                    self.refresh_folder_selection();
                }
            }
            Event::Jump(file, sample) => {
                if let Some(result) = self
                    .folder_state
                    .preview
                    .as_ref()
                    .and_then(|preview| preview.files.get(file))
                    && let Some(hit) = result.samples.get(sample)
                {
                    let (path, line) = (result.path.clone(), hit.line as i32);
                    if let Some(&(id, revision)) = self
                        .folder_state
                        .preview
                        .as_ref()
                        .and_then(|p| p.live.get(&file))
                    {
                        let Some(index) = self.documents.iter().position(|d| {
                            d.id == id
                                && !d.private
                                && d.path.as_ref() == Some(&path)
                                && d.buffer.revision() == revision
                        }) else {
                            self.ui.notice("Unsaved text changed. Run Find again.");
                            return;
                        };
                        let hit = result.hit(sample);
                        self.activate(index);
                        if let Some(hit) = hit {
                            self.select_search_match(hit.range);
                        }
                    } else {
                        self.open_result(path, line, result.hit(sample));
                    }
                }
            }
            Event::ToggleAll => {
                let select = !self.folder_state.included.iter().all(|included| *included)
                    || self.folder_state.lines.iter().flatten().any(|yes| !*yes);
                self.folder_state.included.fill(select);
                for flags in &mut self.folder_state.lines {
                    flags.fill(select)
                }
                self.refresh_folder_selection();
            }
        }
    }

    pub(super) fn theme_folder(&mut self) {
        if let Some(view) = self.folder_state.view.as_mut() {
            view.apply_theme(self.ui.colors.get());
        }
    }

    pub(super) fn layout_folder(&mut self) {
        // When a resize leaves room for only one search, keep the one
        // the user is typing in. Dismissing Find can move keyboard focus.
        if !self.ui.folder_fits()
            && let Some(view) = &self.folder_state.view
            && let Some(mut focus) = app::focus().filter(|w| w.inside(&view.group))
        {
            self.dismiss_find();
            let _ = focus.take_focus();
        }
        if let Some(view) = self.folder_state.view.as_mut() {
            let (w, h) = (self.ui.window.w(), self.ui.window.h());
            let height = self.ui.dock_height();
            crate::ui::set_visible(&mut view.group, height > 0);
            let y = h - crate::ui::FOOTER - height;
            let g = &view.group;
            if height > 0 && (g.x(), g.y(), g.w(), g.h()) != (0, y, w, height) {
                view.place(0, y, w, height);
            }
        }
    }

    pub(super) fn detach_folder_search(&mut self, root: &Path) {
        if self
            .folder_state
            .root
            .as_ref()
            .is_some_and(|path| path.starts_with(root))
        {
            self.folder_event(Event::Close);
            self.folder_state.root = None;
        }
    }

    fn invalidate_folder(&mut self) {
        let state = &mut self.folder_state;
        if let Some(cancel) = state.scan.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        state.generation += 1;
        state.inventory = None;
        state.review = None;
        state.request = None;
        state.preview = None;
        state.included.clear();
        state.lines.clear();
        state.selected = None;
        if let Some(view) = state.view.as_mut() {
            if state.filter_root != view.folder_path.value() {
                state.filters = Default::default();
            }
            view.filters.set_value(state.filters.active());
            view.set_preview(PathBuf::new().as_path(), None, &[]);
            view.scan
                .set_label(if view.replace_mode { "Preview" } else { "Find" });
            view.apply.set_tooltip(if view.replace_mode {
                "Apply selected changes"
            } else {
                "Edit matching lines in a results tab"
            });
            view.apply.set_label(if view.replace_mode {
                "Save changes"
            } else {
                "Edit Results"
            });
            view.apply.deactivate();
            view.status.set_label("");
            view.status.set_tooltip("");
            let query = view.query.value();
            let bytes = query.len();
            view.footer.set_label(&if bytes == 0 {
                String::new()
            } else {
                format!(
                    "{} · {}",
                    quantity(bytes, "byte"),
                    quantity(1 + query.matches('\n').count(), "line")
                )
            });
            view.layout();
        }
    }

    pub(super) fn qa_search_folder(&mut self, path: &Path, query: &str) {
        if let Some(view) = self.folder_state.view.as_mut() {
            view.folder_path.set_value(&path.display().to_string());
            view.query.set_value(query);
        }
        self.folder_event(Event::Preview);
    }

    pub(super) fn qa_undo_checked(&mut self) {
        assert!(self.folder_state.review.is_none());
        assert_eq!(self.folder_state.undo.len(), 2);
        if let Some(view) = self.folder_state.view.as_mut() {
            view.apply.deactivate()
        }
        let backup = std::mem::take(&mut self.folder_state.undo);
        self.folder_state.applying = true;
        self.folder_state.undoing = true;
        let sender = self.sender;
        std::thread::spawn(move || sender.send(Message::FolderApplied(folder::undo(backup))));
    }

    pub(super) fn qa_scroll_folder(&mut self) -> bool {
        self.folder_state
            .view
            .as_mut()
            .is_some_and(View::qa_scroll_long_result)
    }

    pub(super) fn qa_check_line_keys(&self, expected: [bool; 2]) -> Result<(), String> {
        let s = &self.folder_state;
        if s.lines != [expected.to_vec()] || !s.view.as_ref().is_some_and(|v| v.reviewing) {
            return Err(format!(
                "Review navigation expected {expected:?}, got {:?} focus {:?}",
                s.lines,
                app::focus().map(|w| w.label())
            ));
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(super) fn qa_find_group(&self, closed: bool) -> Result<(), String> {
        self.folder_state
            .view
            .as_ref()
            .ok_or("Search closed")?
            .qa_find_group(closed)
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(super) fn qa_check_find_jump(&self) -> Result<(), String> {
        let first = &self
            .folder_state
            .preview
            .as_ref()
            .ok_or("No results")?
            .files[0];
        if !self.ui.editor.has_focus()
            || self.document().path.as_ref() != Some(&first.path)
            || self.selection().is_none_or(|range| {
                self.cursor_position() != range.start
                    || self.document().buffer.range(range) != "shipmentId"
            })
        {
            return Err(format!(
                "Find result jump missed {:?}:{} at {}:{} focus {:?}",
                first.path,
                first.samples[0].line,
                self.document().name,
                self.cursor_position(),
                app::focus().map(|w| w.label())
            ));
        }
        Ok(())
    }

    pub(super) fn qa_review_moved(&mut self) -> Result<(), String> {
        let valid = |state: &Self, selected: bool| {
            let s = &state.folder_state;
            s.included == [selected]
                && s.lines == [vec![selected, false]]
                && s.view
                    .as_ref()
                    .is_some_and(|v| v.apply.active() == selected)
        };
        if !valid(self, false) {
            return Err("Moved changes must start unchecked".into());
        }
        self.folder_event(Event::Row(0, 0));
        if !valid(self, true) {
            return Err("Selecting one line should enable undo".into());
        }
        self.folder_event(Event::Row(0, 0));
        if !valid(self, false) {
            return Err("Clearing the last selection must disable undo".into());
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(super) fn qa_timeline_pending(&self) -> bool {
        self.folder_state.applying || self.folder_state.scan.is_some()
    }

    pub(super) fn qa_has_undo_preview(&self) -> bool {
        self.folder_state
            .preview
            .as_ref()
            .is_some_and(|p| p.reversing)
    }

    pub(super) fn qa_folder_has_results(&self, root: &Path) -> bool {
        self.folder_state.root.as_deref() == Some(root)
            && self
                .folder_state
                .preview
                .as_ref()
                .is_some_and(|preview| !preview.files.is_empty())
    }

    pub(super) fn preview_macro(&mut self) {
        let Some(root) = self.root.clone().or_else(|| self.folder_state.root.clone()) else {
            self.ui.notice("Open a folder first.");
            return;
        };
        let Some(include) = self.ui.prompt(
            "Review Recorded Edits",
            "Include files in the open folder (glob patterns)",
            "*.txt",
            "Review",
        ) else {
            return;
        };
        if include.trim().is_empty() {
            self.ui.notice("Specify file types to review.");
            return;
        }
        self.open_folder_replace(true);
        self.invalidate_folder();
        let state = &mut self.folder_state;
        let Some(view) = state.view.as_mut() else {
            return;
        };
        view.root(Some(&root));
        view.review(false);
        view.status.set_label("Running recorded steps…");
        let request = folder::Request {
            root,
            query: "Recorded text edits".into(),
            options: Default::default(),
            replacement: String::new(),
            include,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        state.scan = Some(cancel.clone());
        state.request = Some(request.clone());
        let dirty = self
            .documents
            .iter()
            .filter(|doc| doc.dirty())
            .filter_map(|doc| doc.path.clone())
            .collect();
        let sender = self.sender;
        let generation = state.generation;
        let steps = self.recorder.steps.clone();
        std::thread::spawn(move || {
            let result =
                folder::preview_steps(&request, &dirty, &cancel, &steps).map(|p| (request.root, p));
            sender.send(Message::FolderPreview(generation, result));
        });
    }

    fn scan_filters(&mut self) {
        self.invalidate_folder();
        let state = &mut self.folder_state;
        let Some(view) = state.view.as_mut() else {
            return;
        };
        state.filter_root = view.folder_path.value();
        if state.filter_root.is_empty() {
            view.status.set_label("Enter or choose a folder.");
            let _ = view.folder_path.take_focus();
            return;
        }
        let path = resolve_path(state.filter_root.clone(), self.root.clone());
        let include = view.include.value();
        let exclude = view.exclude.value();
        let shallow = !view.depth.value();
        let cancel = Arc::new(AtomicBool::new(false));
        state.scan = Some(cancel.clone());
        view.status.set_label("Counting files…");
        view.scan.set_label("Cancel");
        let ticket = state.generation;
        let sender = self.sender;
        std::thread::spawn(move || {
            let result =
                folder::scope::inventory(&path, &include, &exclude, shallow, &cancel).map(Box::new);
            sender.send(Message::FolderFilters(ticket, result));
        });
    }
    pub(super) fn finish_filters(
        &mut self,
        ticket: u64,
        result: std::io::Result<Box<folder::scope::Inventory>>,
    ) {
        let state = &mut self.folder_state;
        if state.generation != ticket {
            return;
        }
        let Some(view) = state.view.as_mut() else {
            return;
        };
        state.scan = None;
        view.scan
            .set_label(if view.replace_mode { "Preview" } else { "Find" });
        view.status.set_label("");
        match result {
            Err(e) => view.status.set_label(&e.to_string()),
            Ok(inventory) => {
                if self.ui.palette_visible() {
                    return;
                }
                state.inventory = Some(inventory);
                self.pick_scope(None);
            }
        }
    }
    pub(super) fn pick_scope(&mut self, pick: Option<folder::scope::Pick>) {
        let state = &mut self.folder_state;
        let (Some(inv), Some(view)) = (state.inventory.as_mut(), state.view.as_mut()) else {
            return;
        };
        if let Some(p) = pick {
            inv.select(&mut state.filters, p);
        }
        view.filters.set_value(state.filters.active());
        let (title, rows) = inv.rows(&state.filters);
        view.status.set_label(&title);
        let items = rows
            .into_iter()
            .map(|(label, p, checked)| (label, palette::Choice::Scope(p, checked)))
            .collect();
        if pick.is_some() {
            self.refresh_scope(&title, items);
        } else {
            self.choices(&title, items);
        }
    }

    fn preview_folder(&mut self) {
        let was_scanning = self.folder_state.scan.is_some();
        self.invalidate_folder();
        let workspace = self.root.clone();
        let state = &mut self.folder_state;
        let Some(view) = state.view.as_mut() else {
            return;
        };
        if was_scanning {
            view.status.set_label("Preview canceled.");
            return;
        }
        let path = view.folder_path.value();
        if path.is_empty() {
            view.status.set_label("Enter or choose a folder.");
            let _ = view.folder_path.take_focus();
            return;
        }
        let path = resolve_path(path, workspace);
        let query = view.query.value();
        if query.is_empty() {
            view.status.set_label("Enter text to find.");
            let _ = view.query.take_focus();
            return;
        }
        if query.len() > 65536 || (view.replace_mode && view.replacement.value().len() > 65536) {
            view.status
                .set_label("Find and Replace each support up to 64 KiB.");
            return;
        }
        let request = folder::Request {
            root: path,
            query,
            replacement: if view.replace_mode {
                view.replacement.value()
            } else {
                String::new()
            },
            include: view.include.value(),
            options: crate::search::Options {
                case_sensitive: view.case.value(),
                regex: view.regex.value(),
            },
        };
        let cancel = Arc::new(AtomicBool::new(false));
        state.scan = Some(cancel.clone());
        state.request = Some(request.clone());
        let generation = state.generation;
        let dirty = self
            .documents
            .iter()
            .filter(|doc| doc.dirty())
            .filter_map(|doc| doc.path.clone())
            .collect();
        let sender = self.sender;
        view.scan.set_label("Cancel");
        view.status.set_label("Scanning text files…");
        let replace = view.replace_mode;
        let mut scope = folder::Scope {
            filters: state.filters.clone(),
            exclude: view.exclude.value(),
            shallow: !view.depth.value(),
            individual: replace,
            ..Default::default()
        };
        if !replace {
            // Snapshot only on explicit Find. Never retain draft text in a write request.
            let mut remaining = 32usize << 20;
            for doc in &self.documents {
                if doc.private || !doc.dirty() || doc.large.is_some() {
                    continue;
                }
                let Some(path) = &doc.path else { continue };
                let size = doc.buffer.len() as usize;
                if size <= remaining.min(8 << 20) && path.starts_with(&request.root) {
                    scope.live.insert(
                        path.clone(),
                        (
                            doc.id,
                            doc.buffer.revision(),
                            doc.buffer.range(0..doc.buffer.len()),
                            doc.format,
                        ),
                    );
                    remaining -= size;
                }
            }
        }
        std::thread::spawn(move || {
            let preview = (|| {
                let mut request = request;
                request.root = request.root.canonicalize().map_err(|error| {
                    crate::files::invalid(&format!("Could not open search folder. {error}"))
                })?;
                if !request.root.is_dir() {
                    return Err(crate::files::invalid("Choose a folder to search."));
                }
                let preview = folder::scan(&request, &dirty, &cancel, &[], !replace, scope)?;
                Ok((request.root, preview))
            })();
            sender.send(Message::FolderPreview(generation, preview));
        });
    }

    pub(super) fn finish_folder_preview(
        &mut self,
        generation: u64,
        result: std::io::Result<(PathBuf, folder::Preview)>,
    ) {
        let state = &mut self.folder_state;
        if state.generation != generation {
            return;
        }
        let Some(view) = state.view.as_mut() else {
            return;
        };
        state.scan = None;
        if !view.reviewing {
            view.scan
                .set_label(if view.replace_mode { "Preview" } else { "Find" });
        }
        match result {
            Ok((root, preview)) => {
                state.root = Some(root.clone());
                state.request.as_mut().expect("matching request").root = root.clone();
                let count = preview.files.len();
                let changes = preview.files.iter().map(|file| file.matches).sum::<usize>();
                let suffix = if preview.limited {
                    " · preview limit reached"
                } else {
                    ""
                };
                let skipped = if preview.skipped > 0 {
                    format!(" · {} skipped", quantity(preview.skipped, "file"))
                } else {
                    String::new()
                };
                let count_label = format!(
                    "{} in {}",
                    quantity(changes, if view.replace_mode { "edit" } else { "result" }),
                    quantity(count, "file"),
                );
                view.status.set_label(&count_label);
                view.status
                    .set_tooltip(&format!("{count_label}{skipped}{suffix}"));
                let preview = Arc::new(preview);
                state.selected = (count > 0).then_some(0);
                state.included = vec![true; count];
                state.lines = preview.line_selection();
                view.set_preview(&root, Some(preview.clone()), &state.included);
                state.preview = Some(preview);
                self.refresh_folder_selection();
            }
            Err(error) => {
                let message = error.to_string();
                view.status.set_label("Search failed");
                view.footer.set_label(&message);
                view.footer.set_tooltip(&message);
            }
        }
    }

    fn refresh_folder_selection(&mut self) {
        let state = &mut self.folder_state;
        let Some(view) = state.view.as_mut() else {
            return;
        };
        let Some(preview) = state.preview.as_ref() else {
            return;
        };
        let files = state.included.iter().filter(|&&included| included).count();
        let changes = preview
            .files
            .iter()
            .zip(&state.included)
            .zip(&state.lines)
            .filter(|((_, yes), _)| **yes)
            .map(|((file, _), flags)| {
                if flags.is_empty() {
                    file.matches
                } else {
                    file.samples
                        .iter()
                        .zip(flags)
                        .filter(|(_, yes)| **yes)
                        .map(|(row, _)| row.changes)
                        .sum()
                }
            })
            .sum();
        view.set_rows(&state.lines);
        view.selection(state.selected, &state.included);
        let summary = if preview.reversing && changes == 0 {
            "Select a change to restore".to_owned()
        } else {
            format!(
                "{} selected in {}",
                quantity(
                    changes,
                    if preview.reversing {
                        "change"
                    } else if state.review.is_some() {
                        "edited line"
                    } else {
                        "replacement"
                    }
                ),
                quantity(files, "file"),
            )
        };
        let scan_details = if preview.skipped > 0 || preview.limited {
            let mut notes = Vec::new();
            if preview.skipped > 0 {
                notes.push(format!("{} skipped", quantity(preview.skipped, "file")));
            }
            if preview.limited {
                notes.push("Preview limit reached".into());
            }
            notes.join(" · ")
        } else {
            String::new()
        };
        let footer = if view.replace_mode && !scan_details.is_empty() {
            format!("{summary} · {scan_details}")
        } else if view.replace_mode {
            summary
        } else {
            scan_details
        };
        if view.replace_mode {
            let verb = if preview.reversing { "Undo" } else { "Save" };
            let label = format!("{verb} {changes} in {}", quantity(files, "file"));
            view.apply.set_label(&label);
            view.apply.set_tooltip(&format!(
                "{verb} {} in {} on disk",
                quantity(changes, "change"),
                quantity(files, "file")
            ));
        }
        let footer = if !preview.live.is_empty() {
            format!(
                "{} unsaved · {footer}",
                quantity(preview.live.len(), "file")
            )
            .trim_end_matches(" · ")
            .to_string()
        } else {
            footer
        };
        view.footer.set_label(&footer);
        view.footer.set_tooltip(&footer);
        if !view.replace_mode && !preview.live.is_empty() {
            view.apply.set_label("Edit Saved");
            view.apply.set_tooltip(
                "Edit only the saved results. Save unsaved tabs and search again to include them.",
            );
        }
        if files > preview.live.len() {
            view.apply.activate();
        } else {
            view.apply.deactivate();
        }
    }

    pub(super) fn edit_results(&mut self) {
        let state = &mut self.folder_state;
        let (Some(mut request), Some(preview)) = (state.request.clone(), state.preview.clone())
        else {
            self.ui
                .notice("Run Find in Files, then choose Edit Results.");
            return;
        };
        if preview.files.is_empty() || state.view.as_ref().is_none_or(|v| v.replace_mode) {
            self.ui
                .notice("Choose Edit Results after a successful Find in Files.");
            return;
        }
        if preview.files.len() == preview.live.len() {
            self.ui
                .notice("Save the matching tabs and search again to edit these results.");
            return;
        }
        let generation = state.generation;
        if let Some(view) = state.view.as_mut() {
            view.apply.deactivate();
            view.status.set_label("Collecting matches…");
        }
        if let Some(root) = state.root.clone() {
            request.root = root
        }
        let sender = self.sender;
        std::thread::spawn(move || {
            sender.send(Message::SheetReady(
                generation,
                folder::Sheet::open(request, preview.saved_only()),
            ))
        });
    }

    pub(super) fn show_sheet(
        &mut self,
        generation: u64,
        result: std::io::Result<(folder::Sheet, String)>,
    ) {
        if self.folder_state.generation != generation || self.folder_state.applying {
            return;
        }
        let (sheet, text) = match result {
            Ok(value) => value,
            Err(error) => {
                if let Some(view) = self.folder_state.view.as_mut() {
                    view.apply.activate();
                    view.status.set_label("Could not open results");
                    view.footer.set_label(&error.to_string());
                }
                return;
            }
        };
        if self.documents.len() + self.pending.len() >= documents::MAX_TABS
            || self
                .documents
                .iter()
                .map(|d| d.buffer.len() as usize)
                .sum::<usize>()
                + text.len()
                > documents::MAX_OPEN_BYTES
        {
            self.ui.notice("Close a tab to edit results.");
            if let Some(view) = self.folder_state.view.as_mut() {
                view.apply.activate()
            }
            return;
        }
        self.folder_event(Event::Close);
        let id = self.next_id();
        let name = format!(
            "Results · {}",
            sheet.request.query.chars().take(48).collect::<String>()
        );
        self.documents
            .push(Document::untitled(id, name, &text, false));
        self.folder_state.sheets.insert(id, Arc::new(sheet));
        self.schedule_checkpoint();
        self.activate(self.documents.len() - 1);
        self.ui
            .notice("Edit after │  ·  Keep one row per result  ·  Save to review changes");
    }

    pub(super) fn review_results(&mut self, index: usize) {
        let doc = &self.documents[index];
        let Some(sheet) = self.folder_state.sheets.get(&doc.id).cloned() else {
            self.ui.notice("Choose an editable results tab first.");
            return;
        };
        let (id, revision) = (doc.id, doc.buffer.revision());
        let text = doc.buffer.text();
        let sender = self.sender;
        self.ui.notice("Checking original files…");
        std::thread::spawn(move || {
            sender.send(Message::SheetReview(id, revision, sheet.review(&text)))
        });
    }

    pub(super) fn show_review(
        &mut self,
        id: u64,
        revision: u64,
        result: std::io::Result<folder::Preview>,
    ) {
        let Some(sheet) = self.folder_state.sheets.get(&id).cloned() else {
            return;
        };
        if self.folder_state.applying
            || self.document().id != id
            || self.document().buffer.revision() != revision
        {
            return;
        }
        let preview = match result {
            Ok(preview) if preview.files.is_empty() => {
                self.ui.notice("No lines changed.");
                return;
            }
            Ok(preview) => preview,
            Err(error) => {
                self.error("Cannot review results", error);
                return;
            }
        };
        self.present_review(sheet.request.clone(), preview, Some((id, revision)));
    }

    fn present_review(
        &mut self,
        request: folder::Request,
        preview: folder::Preview,
        source: Option<(u64, u64)>,
    ) {
        self.open_folder_replace(true);
        self.invalidate_folder();
        let state = &mut self.folder_state;
        let Some(view) = state.view.as_mut() else {
            return;
        };
        view.apply.set_tooltip("Only selected changes are written");
        view.review(source.is_some());
        view.expand.set_label("Reduce");
        self.ui.set_dock_height(i32::MAX);
        let height = self.ui.dock_height();
        view.place(
            0,
            self.ui.window.h() - crate::ui::FOOTER - height,
            self.ui.window.w(),
            height,
        );
        view.status.set_tooltip("");
        if preview.reversing {
            view.undo_review();
            if !preview.relocated.is_empty() {
                view.status
                    .set_label("Review moved lines before selecting them");
            }
        }
        self.ui
            .notice("Right Arrow to review changes · Space to select · Left Arrow to return");
        state.request = Some(request.clone());
        state.review = source;
        state.included = vec![true; preview.files.len()];
        state.lines = preview.line_selection();
        for &i in &preview.relocated {
            state.included[i] = false;
            state.lines[i].fill(false);
        }
        state.selected = Some(preview.relocated.iter().copied().min().unwrap_or(0));
        let preview = Arc::new(preview);
        view.set_preview(&request.root, Some(preview.clone()), &state.included);
        view.focus_files();
        state.preview = Some(preview);
        self.refresh_folder_selection();
    }

    pub(super) fn review_undo(&mut self) {
        let state = &mut self.folder_state;
        if state.applying {
            self.ui
                .notice("Wait for the current folder edit to finish.");
            return;
        }
        if state.undo.is_empty() {
            self.choose_timeline();
            return;
        }
        state.applying = true;
        let backup = std::mem::take(&mut state.undo);
        let sender = self.sender;
        std::thread::spawn(move || {
            let preview = folder::reverse_preview(&backup);
            sender.send(Message::UndoPreview(backup, preview));
        });
    }

    pub(super) fn show_undo(
        &mut self,
        backup: Vec<folder::Backup>,
        result: std::io::Result<folder::Preview>,
    ) {
        self.folder_state.applying = false;
        self.folder_state.undo = backup;
        let preview = match result {
            Ok(preview) if preview.files.is_empty() => {
                self.ui.notice("No changed lines to undo.");
                return;
            }
            Ok(preview) => preview,
            Err(e) => {
                self.error("Cannot review undo", e);
                return;
            }
        };
        let mut root = preview.files[0]
            .path
            .parent()
            .unwrap_or(Path::new(""))
            .to_owned();
        while !preview
            .files
            .iter()
            .all(|file| file.path.starts_with(&root))
            && root.pop()
        {}
        let request = folder::Request {
            root,
            query: "Undo".into(),
            replacement: String::new(),
            include: String::new(),
            options: Default::default(),
        };
        let skipped = preview.skipped;
        self.present_review(request, preview, None);
        if skipped > 0 {
            self.ui.notice(&format!(
                "Skipped {}. Review the remaining changes.",
                quantity(skipped, "changed or unavailable file")
            ));
        }
    }

    pub(super) fn undo_batch(&mut self) {
        if self.folder_state.applying
            || self.writing_page.is_some()
            || self
                .folder_state
                .undo
                .iter()
                .any(|item| self.saving_to(&item.path))
        {
            self.ui
                .notice("Wait for pending file writes before undoing.");
            return;
        }
        if self.folder_state.undo.is_empty() {
            self.ui.notice("No reversible folder edit in this session.");
            return;
        }
        if self.documents.iter().any(|doc| {
            doc.dirty()
                && self
                    .folder_state
                    .undo
                    .iter()
                    .any(|item| doc.path.as_ref() == Some(&item.path))
        }) {
            self.ui
                .notice("Save unsaved changes in the affected files before undoing.");
            return;
        }
        if !self.ui.confirm_change("Undo last folder edit?",&format!("Restore {} files to their contents before the last batch? Changed files will block undo.",self.folder_state.undo.len()),"Undo Batch",true){return}
        if let Some(view) = self.folder_state.view.as_mut() {
            view.apply.deactivate()
        }
        let backup = std::mem::take(&mut self.folder_state.undo);
        self.folder_state.applying = true;
        self.folder_state.undoing = true;
        self.ui.set_pane_read_only(true);
        let sender = self.sender;
        std::thread::spawn(move || sender.send(Message::FolderApplied(folder::undo(backup))));
    }

    fn apply_folder(&mut self) {
        let state = &mut self.folder_state;
        let (Some(view), Some(request), Some(preview)) = (
            state.view.as_mut(),
            state.request.clone(),
            state.preview.clone(),
        ) else {
            return;
        };
        let selected: Vec<_> = state
            .included
            .iter()
            .enumerate()
            .filter_map(|(index, included)| included.then_some(index))
            .collect();
        if selected.is_empty() || !view.replace_mode || state.applying {
            return;
        }
        if self.writing_page.is_some()
            || self.saves.values().any(|job| {
                selected
                    .iter()
                    .any(|&index| job.path() == preview.files[index].path)
            })
        {
            view.block_apply(
                "Save in progress",
                "Wait for pending file writes and preview again.",
            );
            return;
        }
        let dirty: HashSet<_> = self
            .documents
            .iter()
            .filter(|doc| doc.dirty())
            .filter_map(|doc| doc.path.as_ref())
            .collect();
        if selected
            .iter()
            .any(|&index| dirty.contains(&preview.files[index].path))
        {
            view.block_apply(
                "Unsaved edits",
                "Save or deselect the files with unsaved edits, then preview again.",
            );
            return;
        }
        if let Some((id, revision)) = state.review
            && !self
                .documents
                .iter()
                .any(|doc| doc.id == id && doc.buffer.revision() == revision)
        {
            view.block_apply("Results changed", "Save the results tab again to review.");
            return;
        }
        let history = self
            .storage
            .as_ref()
            .filter(|_| !self.history_paused)
            .map(Storage::history_dir);
        state.applying = true;
        self.ui.set_pane_read_only(true);
        view.apply.deactivate();
        view.scan.deactivate();
        view.browse.deactivate();
        view.query.deactivate();
        view.folder_path.deactivate();
        view.replacement.deactivate();
        view.include.deactivate();
        view.status.set_label(if preview.reversing {
            "Restoring changes…"
        } else {
            "Applying changes…"
        });
        view.status.set_tooltip("");
        let flags = state.lines.clone();
        let sender = self.sender;
        state.undoing = preview.reversing;
        state.archived = preview.journal.is_some();
        let original = if preview.reversing && !state.archived {
            Some(std::mem::take(&mut state.undo))
        } else {
            None
        };
        std::thread::spawn(move || {
            let mut staged = preview;
            if flags.iter().any(|row| row.contains(&false)) {
                let batch = Arc::make_mut(&mut staged);
                for (file, included) in batch.files.iter_mut().zip(&flags) {
                    file.retain_rows(included)
                }
            }
            let mut result = folder::apply(&request, &staged.files, &selected, history.as_deref());
            if let Some(original) = original {
                folder::keep_pending(original, &mut result, &staged);
            } else if !staged.reversing
                && let Some(root) = history
            {
                result.journal_warning = folder::timeline::record(&root, &result.undo).is_err();
            }
            sender.send(Message::FolderApplied(result));
        });
    }

    pub(super) fn finish_folder_apply(&mut self, result: folder::Applied) {
        self.folder_state.applying = false;
        self.ui
            .set_pane_read_only(self.document().read_only || self.document().large.is_some());
        let count = result.paths.len();
        let undoing = std::mem::take(&mut self.folder_state.undoing);
        let archived = std::mem::take(&mut self.folder_state.archived);
        if !archived && (count > 0 || undoing) {
            self.folder_state.undo = result.undo;
        }
        if let Some((id, revision)) = self.folder_state.review
            && let Some(sheet) = self.folder_state.sheets.get_mut(&id)
            && self
                .documents
                .iter()
                .any(|d| d.id == id && d.buffer.revision() == revision)
        {
            Arc::make_mut(sheet).advance(&result.updates);
            self.schedule_checkpoint();
        }
        if !undoing
            && self.folder_state.lines.iter().flatten().all(|yes| *yes)
            && result.failure.is_none()
            && let Some((id, revision)) = self.folder_state.review
            && result.paths.len() == self.folder_state.included.len()
            && let Some(doc) = self
                .documents
                .iter_mut()
                .find(|d| d.id == id && d.buffer.revision() == revision)
        {
            doc.mark_applied();
            doc.name = "Applied results.txt".into();
            self.folder_state.sheets.remove(&id);
            self.refresh_tabs();
        }
        if undoing {
            if let Some(reason) = &result.failure {
                self.error("Undo stopped", reason)
            } else if archived {
                let changes = self
                    .folder_state
                    .lines
                    .iter()
                    .zip(&self.folder_state.included)
                    .filter(|(_, yes)| **yes)
                    .flat_map(|(rows, _)| rows)
                    .filter(|&&yes| yes)
                    .count();
                self.ui.notice(&format!(
                    "Restored {} in {}.",
                    quantity(changes, "change"),
                    quantity(count, "file")
                ));
            } else {
                self.ui
                    .notice(&format!("Restored {}.", quantity(count, "file")));
            }
        }
        for path in &result.paths {
            if let Some(index) = self
                .documents
                .iter()
                .position(|doc| doc.path.as_ref() == Some(path) && !doc.dirty())
            {
                self.request_reload(index);
            }
        }
        if archived && result.failure.is_none() {
            self.refresh_timeline();
            return;
        }
        self.invalidate_folder();
        if let Some(view) = self.folder_state.view.as_mut() {
            if view.reviewing {
                view.set_mode(false);
                view.footer.set_label("");
            }
            view.scan.activate();
            view.browse.activate();
            view.query.activate();
            view.folder_path.activate();
            view.replacement.activate();
            view.include.activate();
            view.status.set_label(if result.failure.is_some() {
                "Replacement stopped"
            } else {
                if undoing {
                    if self.folder_state.undo.is_empty() {
                        "Undo complete."
                    } else {
                        "Selection restored."
                    }
                } else {
                    "Changes applied."
                }
            });
            let footer = if let Some(failure) = &result.failure {
                format!("{} changed. {failure}", quantity(count, "file"))
            } else {
                if undoing {
                    if self.folder_state.undo.is_empty() {
                        format!("Restored {}.", quantity(count, "file"))
                    } else {
                        format!(
                            "Restored {} · Review Undo for remaining changes",
                            quantity(count, "file")
                        )
                    }
                } else if !self.folder_state.undo.is_empty() {
                    format!(
                        "Saved {}  ·  Undo Last Folder Edit in Commands",
                        quantity(count, "file")
                    )
                } else {
                    format!("Changes saved in {}.", quantity(count, "file"))
                }
            };
            let footer = if result.journal_warning {
                format!("{footer} · Timeline unavailable for this batch")
            } else {
                footer
            };
            view.footer.set_label(&footer);
            view.footer.set_tooltip(&footer);
            if !self.folder_state.undo.is_empty() {
                view.apply.set_label("Review Undo…");
                view.apply.set_tooltip("Review individual changes to restore. Use Undo Last Folder Edit in Commands to restore the full batch.");
                view.apply.activate();
            }
        }
    }

    // Re-read the journal and file stamps, since restoring one block may
    // shift every subsequent position. Never re-arm a previously unchecked
    // row, steal focus back from the editor, or reopen a dismissed review.
    fn refresh_timeline(&mut self) {
        let state = &mut self.folder_state;
        let Some(preview) = state.preview.as_ref() else {
            return;
        };
        let Some(path) = preview.journal.clone() else {
            return;
        };
        let Some(view) = state.view.as_mut().filter(|view| view.reviewing) else {
            return;
        };
        let left = state.lines.iter().flatten().any(|flag| !*flag);
        if !left {
            let skipped = preview.skipped;
            self.folder_event(Event::Close);
            if skipped > 0 {
                self.ui.notice(&format!(
                    "Selection restored. Skipped {}.",
                    quantity(skipped, "file")
                ));
            }
            return;
        }
        view.scan.activate();
        view.browse.activate();
        view.query.activate();
        view.folder_path.activate();
        view.replacement.activate();
        view.include.activate();
        view.updating_review(true);
        let cancel = Arc::new(AtomicBool::new(false));
        state.scan = Some(cancel.clone());
        state.generation += 1;
        let generation = state.generation;
        let sender = self.sender;
        std::thread::spawn(move || {
            let remaining =
                folder::timeline::review_while(&path, || !cancel.load(Ordering::Relaxed));
            sender.send(Message::TimelineRemaining(generation, remaining));
        });
    }

    pub(super) fn finish_timeline_refresh(
        &mut self,
        generation: u64,
        result: std::io::Result<folder::Preview>,
    ) {
        let state = &mut self.folder_state;
        if generation != state.generation || state.scan.take().is_none() {
            return;
        }
        let Some(view) = state.view.as_mut().filter(|v| v.reviewing) else {
            return;
        };
        let preview = match result {
            Ok(remaining) if !remaining.files.is_empty() => Arc::new(remaining),
            other => {
                self.folder_event(Event::Close);
                if let Err(error) = other {
                    self.error("Selection restored. Cannot review remaining changes", error);
                }
                return;
            }
        };
        let selected = state.selected.unwrap_or_default();
        let prior = state.preview.as_ref().and_then(|p| p.files.get(selected));
        state.selected = Some(
            prior
                .and_then(|p| preview.files.iter().position(|f| f.path == p.path))
                .unwrap_or_else(|| selected.min(preview.files.len() - 1)),
        );
        state.included = vec![false; preview.files.len()];
        state.lines = preview
            .files
            .iter()
            .map(|f| vec![false; f.samples.len()])
            .collect();
        let count = state.lines.iter().map(Vec::len).sum::<usize>();
        let root = state
            .request
            .as_ref()
            .map_or(Path::new(""), |req| &req.root);
        view.set_preview(root, Some(preview.clone()), &state.included);
        view.updating_review(false);
        view.status.set_label(&format!(
            "Selection restored  ·  {} left",
            quantity(count, "change")
        ));
        state.preview = Some(preview);
        self.refresh_folder_selection();
    }
}

fn quantity(count: usize, singular: &str) -> String {
    let suffix = if count == 1 { "" } else { "s" };
    format!("{count} {singular}{suffix}")
}
