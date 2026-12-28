use super::*;
use fltk::dialog::{FileDialog, FileDialogAction, FileDialogType};

// Font metrics change the relationship between a byte offset and the
// horizontal scrollbar. Keep an on-screen selection or caret anchored
// through the update, without taking focus from Settings.
struct TextAnchor {
    pane: fltk::text::TextEditor,
    byte: i32,
    x: i32,
}

impl TextAnchor {
    fn capture(pane: &fltk::text::TextEditor) -> Option<Self> {
        if !pane.visible_r() || !pane.has_buffer() {
            return None;
        }
        let left = pane.x() + pane.linenumber_width() + 3;
        let right = pane.x() + pane.w() - 10;
        let point = |byte| {
            let (x, y) = pane.position_to_xy(byte);
            (x >= left && x <= right && y >= pane.y() && y < pane.y() + pane.h()).then(|| Self {
                pane: pane.clone(),
                byte,
                x,
            })
        };
        if let Some(anchor) = point(pane.insert_position()) {
            return Some(anchor);
        }
        if let Some((from, to)) = pane.buffer()?.selection_position()
            && let Some(anchor) = point(from).or_else(|| point(to))
        {
            return Some(anchor);
        }
        if pane.scroll_col() == 0 {
            return None;
        }
        // The user can be reading a different part of the document from
        // the insertion point. Do not jump back to an offscreen caret.
        let byte = Buffer::viewport_hit(
            pane,
            left + 8,
            pane.y() + 6,
            fltk::text::PositionType::Cursor,
        )?;
        point(byte)
    }

    fn restore(mut self) {
        let (x, _) = self.pane.position_to_xy(self.byte);
        let col = self.pane.scroll_col();
        let right = self.pane.x() + self.pane.w() - 10;
        if col == 0 && x <= right {
            return;
        }
        let next = col
            .saturating_add(x.saturating_sub(self.x.min(right)))
            .max(0);
        if col != next {
            let row = self.pane.scroll_row();
            let inset = crate::motion::offset(&self.pane);
            crate::motion::scroll_at(&mut self.pane, row, next, inset);
        }
    }
}

impl Editor {
    fn text_anchors(&self) -> Vec<TextAnchor> {
        if let Some(view) = self
            .pages
            .get(&self.document().id)
            .and_then(|page| page.comparison.as_ref())
        {
            return (0..2)
                .filter_map(|side| TextAnchor::capture(&view.editor(side)))
                .collect();
        }
        [false, true]
            .into_iter()
            .filter_map(|right| TextAnchor::capture(self.ui.editor_at(right)))
            .collect()
    }

    pub(super) fn toggle_clip_history(&mut self) {
        self.close_palette();
        let enabled = self.ui.clips.toggle();
        if let Some(page) = &mut self.settings_overlay {
            page.group.redraw();
        }
        self.ui.notice(if enabled {
            "Clipboard history on for this window. Private tabs are excluded."
        } else {
            "Automatic clipboard history off. Local copies cleared."
        });
    }

    pub(super) fn toggle_json_recovery(&mut self) {
        if self.storage.is_none() {
            self.ui
                .notice("JSON input recovery needs a main window with local session storage.");
            return;
        }
        let enabled = !self.preferences.recover_json.get();
        self.preferences.recover_json.set(enabled);
        if let Some(page) = &mut self.settings_overlay {
            page.group.redraw();
        }
        self.ui.notice(if enabled {
            "Edited JSON input will reopen as a local draft."
        } else {
            "JSON Tools recovery off. Open inputs leave the next checkpoint."
        });
        self.schedule_checkpoint();
    }

    pub(super) fn import_theme(&mut self) {
        let mut dialog = FileDialog::new(FileDialogType::BrowseFile);
        dialog.set_title("Import AirEdit Theme");
        dialog.set_filter("AirEdit theme\t*.json");
        if !matches!(dialog.try_show(), Ok(FileDialogAction::Success)) {
            return;
        }
        match crate::theme::Custom::load(&dialog.filename()) {
            Ok(custom) => {
                if self
                    .custom_theme
                    .iter()
                    .chain(&self.other_themes)
                    .any(|c| c.name == custom.name)
                    && !self.ui.confirm_change(
                        "Replace imported theme?",
                        &format!(
                            "A theme named “{}” already exists in this window.",
                            custom.name
                        ),
                        "Replace",
                        true,
                    )
                {
                    return;
                }
                self.use_custom_theme(custom);
            }
            Err(error) => self.error("Could not import theme", error),
        }
    }

    pub(super) fn use_custom_theme(&mut self, theme: crate::theme::Custom) {
        match crate::theme::remember(&mut self.custom_theme, &mut self.other_themes, theme) {
            Ok(()) => {
                self.set_theme(Theme::Custom);
                self.schedule_checkpoint();
            }
            Err(error) => self.error("Could not add theme", error),
        }
    }

    pub(super) fn remove_theme(&mut self) {
        let choices: Vec<_> = self
            .custom_theme
            .iter()
            .chain(&self.other_themes)
            .map(|t| {
                (
                    t.name.clone(),
                    super::palette::Choice::SavedTheme(t.name.clone(), true),
                )
            })
            .collect();
        if choices.is_empty() {
            self.ui.notice("No imported themes in this window.");
        } else {
            self.choices("Remove imported theme", choices);
        }
    }

    pub(super) fn forget_theme(&mut self, name: &str) {
        if !self.ui.confirm_change(
            "Remove imported theme?",
            &format!("Remove “{name}” from this window? The original JSON file stays on disk."),
            "Remove",
            true,
        ) {
            return;
        }
        if self.custom_theme.as_ref().is_some_and(|t| t.name == name) {
            self.custom_theme = self.other_themes.pop();
            if self.theme == Theme::Custom {
                self.set_theme(Theme::System);
            }
        } else {
            self.other_themes.retain(|t| t.name != name);
        }
        self.schedule_checkpoint();
    }

    pub(super) fn export_theme(&mut self) {
        let name = match (self.theme, self.custom_theme.as_ref()) {
            (Theme::Custom, Some(c)) => c.name.clone(),
            _ => format!("My {}", self.ui.colors.get().theme.label()),
        };
        let theme = crate::theme::Custom::snapshot(name, self.ui.colors.get());
        let mut dialog = FileDialog::new(FileDialogType::BrowseSaveFile);
        dialog.set_title("Export Theme to a New File");
        dialog.set_filter("AirEdit theme\t*.json");
        dialog.set_preset_file("AirEdit-theme.json");
        if !matches!(dialog.try_show(), Ok(FileDialogAction::Success)) {
            return;
        }
        let mut path = dialog.filename();
        if path.extension().is_none() {
            path.set_extension("json");
        }
        let bytes = match serde_json::to_vec_pretty(&theme) {
            Ok(bytes) => bytes,
            Err(e) => return self.error("Could not export theme", e),
        };
        match crate::files::write_checked(&path, None, &bytes, false) {
            Ok(()) => self.ui.notice("Theme exported."),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => self.error(
                "File already exists",
                "Export the theme with a new filename.",
            ),
            Err(e) => self.error("Could not export theme", e),
        }
    }

    pub(super) fn apply_font(&mut self, name: Option<String>) {
        self.editor_font = name;
        self.refresh_code_font();
        self.schedule_checkpoint();
    }

    pub(super) fn refresh_code_font(&mut self) {
        *self.preferences.font.borrow_mut() = self
            .editor_font
            .clone()
            .unwrap_or_else(|| crate::fonts::bundled_name(self.preferences.ligatures.get()).into());
        let anchors = self.text_anchors();
        crate::fonts::apply_code_font(
            self.editor_font.as_deref(),
            self.preferences.ligatures.get(),
        );
        self.update_code_metrics(anchors);
    }

    pub(super) fn refresh_code_metrics(&mut self) {
        self.update_code_metrics(self.text_anchors());
    }

    fn update_code_metrics(&mut self, anchors: Vec<TextAnchor>) {
        self.preferences.size.set(self.editor_size);
        self.ui.set_editor_size(self.editor_size);
        self.bind_editor_styles();
        for page in self.pages.values_mut() {
            if let Some(view) = page.hex.as_mut() {
                view.set_code_size(self.editor_size);
            }
            if let Some(compare) = page.comparison.as_mut() {
                compare.set_code_size(self.editor_size);
            }
        }
        let active = self.document().id;
        if let Some(page) = self.pages.get_mut(&active) {
            let (x, y, w, h) = self.ui.workbench_bounds();
            page.place(x, y, w, h);
            page.group.redraw();
        }
        for anchor in anchors {
            anchor.restore();
        }
        self.layout_settings();
        self.ui.redraw_editor();
    }

    pub(super) fn set_editor_size(&mut self, size: i32) {
        let size = size.clamp(10, 30);
        if size == self.editor_size {
            return;
        }
        self.editor_size = size;
        self.refresh_code_metrics();
        self.ui
            .notice(&format!("Editor font · {} pt", self.editor_size));
        self.schedule_checkpoint();
    }
}
