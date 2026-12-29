//! Client-area checks on disposable fixtures. Never post events to the system.
use super::*;
use fltk::{group::Group, prelude::*, widget::Widget};

fn control(group: &Group, name: &str) -> Option<Widget> {
    for index in 0..group.children() {
        let child = group.child(index)?;
        if !child.visible() {
            continue;
        }
        if child.label() == name {
            return Some(child);
        }
        if let Some(nested) = child.as_group()
            && let Some(found) = control(&nested, name)
        {
            return Some(found);
        }
    }
    None
}

fn click_setting(editor: &Editor, name: &str) -> Result<(), String> {
    let panel = &editor
        .settings_overlay
        .as_ref()
        .ok_or("Settings disappeared")?
        .group;
    let b = control(panel, name).ok_or_else(|| format!("Missing {name}"))?;
    native::click(&editor.ui.window, (b.x() + b.w() / 2, b.y() + b.h() / 2))
}

fn picker_open(editor: &Editor) -> bool {
    crate::ui::visible_in_window(&editor.ui.palette_input, &editor.ui.window)
}

fn expect_appearance(editor: &Editor, control: &str) -> Result<(), String> {
    if picker_open(editor)
        || editor.settings_overlay.is_none()
        || app::focus().is_none_or(|f| {
            f.label() != control || !crate::ui::visible_in_window(&f, &editor.ui.window)
        })
    {
        return Err(format!(
            "Expected Settings focus on {control}, found {:?}",
            app::focus().map(|f| f.label())
        ));
    }
    Ok(())
}

impl Run {
    pub(super) fn check_appearance(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.settings_slide.fraction < 1. {
            return Ok(false);
        }
        let (x, y, _, _) = editor.preferences.region.get();
        native::render(&editor.ui.window)?;
        match self.review_step {
            0 => click_setting(editor, "Editor font")?,
            1 => {
                if !picker_open(editor) || !editor.ui.palette_input.has_focus() {
                    return Err("No font picker focus".into());
                }
                for (delta, row) in [(40, 40), (-40, 0)] {
                    editor.move_palette(delta);
                    native::render(&editor.ui.window)?;
                    if !editor.ui.qa_picker_row(row) {
                        return Err(format!("Missing scroll thumb or clipped font row {row}"));
                    }
                }
                eprintln!("PASS font list thumb and full-row reveal in both directions");
                // An empty search should present the full list. Cancelling
                // after filtering must preserve both the family and focus.
                editor.ui.palette_input.set_value("monaco");
                editor.refresh_palette(true);
                native::click(&editor.ui.window, (x + 26, y + 30))?;
            }
            2 => {
                expect_appearance(editor, "Editor font")?;
                if editor.editor_font.is_some() {
                    return Err("Cancel changed the family".into());
                }
                click_setting(editor, "Editor font")?;
            }
            3 => {
                editor.ui.palette_input.set_value("monaco");
                editor.refresh_palette(true);
            }
            4 => {
                if !picker_open(editor) {
                    return Err("Filter closed the chooser".into());
                }
                native::click(&editor.ui.window, (x + 84, y + 95))?;
            }
            5 => {
                expect_appearance(editor, "Editor font")?;
                if editor.editor_font.as_deref() != Some("Monaco")
                    || app::get_font(EDITOR_FONT) != "Monaco"
                {
                    return Err(format!(
                        "Font row failed to select Monaco: {:?}",
                        editor.editor_font
                    ));
                }
                click_setting(editor, "Increase font size")?;
            }
            6 => {
                if editor.editor_size != EDITOR_SIZE + 1 {
                    return Err("Size button had no effect".into());
                }
                click_setting(editor, "Increase line height")?;
            }
            7 => {
                if editor.preferences.spacing.get() != 1 {
                    return Err("Height button had no effect".into());
                }
                click_setting(editor, "Theme options…")?;
            }
            8 => {
                if !picker_open(editor) {
                    return Err("Missing theme chooser".into());
                }
                if self.state == "theme-list" {
                    return Ok(true);
                }
                editor.close_palette();
                expect_appearance(editor, "Theme options…")?;
                eprintln!(
                    "PASS pointer font filtering, Cancel, apply, focus return, type size, line height and theme picker"
                );
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }

    pub(super) fn check_compare_spacing(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let id = editor.document().id;
        let Some(view) = editor.pages.get(&id).and_then(|p| p.comparison.as_ref()) else {
            return Ok(false);
        };
        if !view.is_current() {
            return Ok(false);
        }
        native::render(&editor.ui.window)?;
        let source = view.source();
        let mut heights = [0; 2];
        for (i, height) in heights.iter_mut().enumerate() {
            let pane = view.editor(i);
            let text = if i == 0 {
                &source.before
            } else {
                &source.after
            };
            let second = text
                .flat()
                .unwrap()
                .find('\n')
                .ok_or("Expected multiline example")? as i32
                + 1;
            *height = pane.position_to_xy(second).1 - pane.position_to_xy(0).1;
            let (expected, top) =
                crate::appearance::row_geometry(&pane, editor.preferences.spacing.get());
            if *height != expected || pane.text_size() != editor.editor_size || *height <= 0 {
                return Err(format!(
                    "Pane {i} actual rows {height} expected {expected} at stage {}",
                    self.review_step
                ));
            }
            if i == 0 {
                let arrow = view.qa_arrow(0)?.1;
                let target = pane.position_to_xy(second).1 + (expected + top) / 2;
                if arrow != target {
                    return Err(format!("Arrow at {arrow} instead of {target}"));
                }
            }
        }
        if heights[0] != heights[1] || !view.qa_styles_current() {
            return Err("Inconsistent comparison typography".into());
        }
        drop(source);
        match self.review_step {
            0 => {
                editor.action(Action::Settings);
                editor.action(Action::SelectFont);
                editor.ui.palette_input.set_value("monaco");
                editor.refresh_palette(true);
                editor.pick_palette(0);
                if editor.settings_overlay.is_none() || app::get_font(EDITOR_FONT) != "Monaco" {
                    return Err("Compare font selection failed".into());
                }
                editor.set_editor_size(18);
                editor.action(Action::LineSpacing(6));
                editor.dismiss_settings(false);
            }
            1 => {
                if editor.preferences.spacing.get() != 6 || heights[0] < 24 {
                    return Err("Compare leading was ignored".into());
                }
                editor.action(Action::LineSpacing(-6));
            }
            2 => {
                if heights[0] >= 24 {
                    return Err("Compare leading did not reset".into());
                }
                editor.action(Action::LineSpacing(6));
            }
            3 => {
                eprintln!(
                    "PASS Compare font, size, line height and arrow alignment in both panes at {} pt row height",
                    heights[0]
                );
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }
}

impl Run {
    pub(super) fn check_settings_sections(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.settings_slide.fraction < 1. {
            return Ok(false);
        }
        let sequence = [
            ("Keyboard Shortcuts", "Change shortcut profile…"),
            ("Files & Encoding", "Open with Encoding…"),
            ("Languages", "Select language for the open document…"),
            ("Git", "Git History"),
            ("Advanced", "Check for Updates…"),
            ("Editor", "Word wrap"),
            ("Appearance", "Editor font"),
            ("Keyboard Shortcuts", "Change shortcut profile…"),
        ];
        let n = self.review_step as usize;
        native::render(&editor.ui.window)?;
        if n != 0 {
            let (section, first) = sequence[n - 1];
            let page = &editor.settings_overlay.as_ref().ok_or("No Settings")?.group;
            let b = control(page, first).ok_or_else(|| format!("Missing {first}"))?;
            let (x, y, w, h) = editor.preferences.region.get();
            let gap = b.y() - y;
            if !crate::ui::visible_in_window(&b, &editor.ui.window)
                || b.x() < x
                || b.x() + b.w() > x + w
                || b.y() + b.h() > y + h
                || b.h() < 20
                || gap < 0
                || (section != "Appearance" && gap > 54)
            {
                return Err(format!(
                    "Clipped {section}: {first} at {},{} {}x{} viewport {x},{y} {w}x{h}",
                    b.x(),
                    b.y(),
                    b.w(),
                    b.h()
                ));
            }
            if section == "Keyboard Shortcuts" {
                let last =
                    control(page, "Open command palette").ok_or("Missing last shortcut command")?;
                let list =
                    control(page, "Shortcut reference").ok_or("Missing shortcut reference")?;
                // Check immediately after the navigation click, before another
                // interaction can trigger a fresh layout and mask the offset.
                if list.x() != last.x() + 12 || list.x() < x + 28 {
                    return Err(format!(
                        "Shortcut inset {} does not align with action inset {}",
                        list.x() - x,
                        last.x() - x
                    ));
                }
                if !(8..=14).contains(&(list.y() - last.y() - last.h())) {
                    return Err("Shortcut gap".into());
                }
                if n == sequence.len() {
                    // Observe the full slide before clicking unused header space.
                    if self.issued_at.elapsed() < Duration::from_millis(250) {
                        return Ok(false);
                    }
                    if list.x() != x + 28 {
                        return Err("Shortcut panel did not settle at its normal inset".into());
                    }
                    native::click(&editor.ui.window, (x + w - 45, y + 22))?;
                    native::render(&editor.ui.window)?;
                    if list.x() != x + 28 || last.x() != x + 16 {
                        return Err("Clicking outside the rows changed the shortcut inset".into());
                    }
                    eprintln!("PASS shortcut alignment during slide, at rest and after click");
                }
                if n == 1 {
                    let before = list.y();
                    native::wheel_over(&editor.ui.window, x + w / 2, y + h / 2, 0, 6);
                    if list.y() >= before {
                        return Err("Shortcut list did not scroll".into());
                    }
                    native::render(&editor.ui.window)?;
                }
            }
            eprintln!("PASS {section}, {first} at {gap} pt");
        }
        if n == sequence.len() {
            return Ok(true);
        }
        click_setting(editor, sequence[n].0)?;
        self.issued_at = Instant::now();
        self.review_step += 1;
        Ok(false)
    }
}

impl Run {
    pub(super) fn check_footer_controls(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.ui.check_strip()? {
            return Ok(false);
        }
        native::render(&editor.ui.window)?;
        let x = editor.ui.editor.x() + 80;
        let y = editor.ui.editor.y() + 80;
        match self.review_step {
            0 => {
                editor.ui.qa_footer_checks()?;
                eprintln!("PASS long and short branch, repeated Auto and tab hover");
                let at = editor.ui.qa_wrap(false)?;
                native::capture_wrap(
                    &editor.ui.window,
                    at,
                    &self.capture.with_extension("wrap-off.png"),
                )?;
                native::click(&editor.ui.window, at)?;
            }
            1 => {
                if !editor.word_wrap {
                    return Err("First wrap click did not enable wrapping".into());
                }
                let at = editor.ui.qa_wrap(true)?;
                native::capture_wrap(
                    &editor.ui.window,
                    at,
                    &self.capture.with_extension("wrap-on.png"),
                )?;
                native::click(&editor.ui.window, at)?;
            }
            2 => {
                if editor.word_wrap {
                    return Err("Second wrap click did not disable wrapping".into());
                }
                editor.ui.qa_wrap(false)?;
                eprintln!("PASS wrap clicks and status");
                if !native::zoom_over(&editor.ui.window, x, y, -3) {
                    return Err("Zoom in ignored".into());
                }
            }
            3 => {
                if editor.editor_size != 16 {
                    return Err(format!(
                        "Expected 16 after zoom in, got {}",
                        editor.editor_size
                    ));
                }
                if !native::zoom_over(&editor.ui.window, x, y, 3) {
                    return Err("Zoom out ignored".into());
                }
            }
            _ => {
                if editor.editor_size != 15 {
                    return Err(format!(
                        "Expected 15 after zoom out, got {}",
                        editor.editor_size
                    ));
                }
                eprintln!("PASS Command-wheel in and out");
                let old = (editor.ui.window.w(), editor.ui.window.h());
                for width in [768, 683, 500] {
                    editor.ui.window.set_size(width, 540);
                    editor.layout_window();
                    editor.ui.qa_wrap(false)?;
                    if !editor.ui.qa_editor_is_visible() || editor.ui.editor.w() < width - 100 {
                        return Err(format!("Editor too narrow at {width}"));
                    }
                    native::capture(
                        &editor.ui.window,
                        &self.capture.with_extension(format!("{width}.png")),
                    )?;
                }
                editor.ui.window.set_size(old.0, old.1);
                editor.layout_window();
                eprintln!("PASS narrow editor at 768, 683 and 500");
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}

impl Run {
    pub(super) fn prepare_csv(&mut self, editor: &mut Editor) -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        std::fs::write(
            root.join("Orders.CSV"),
            "10015,125.00,In transit,Washington,United States,USD\n".repeat(150_000),
        )?;
        std::fs::write(root.join("Prices.tsv"), "Item\tPrice\nChair\t199\n")?;
        editor.root = Some(root.clone());
        editor.ui.set_project_open(true);
        editor.start_index();
        if self.state == "csv-large" {
            editor.open(root.join("Orders.CSV"));
        }
        self.scratch = Some(dir);
        Ok(())
    }

    pub(super) fn check_csv(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.index_loading
            || !editor.pending.is_empty()
            || self.issued_at.elapsed() < Duration::from_millis(230)
        {
            return Ok(false);
        }
        let large = self.state == "csv-large";
        let path = self
            .scratch
            .as_ref()
            .unwrap()
            .path()
            .canonicalize()
            .map_err(|e| e.to_string())?
            .join(if large { "Orders.CSV" } else { "Prices.tsv" });
        let (row, original) = if large {
            (149_999, "125.00")
        } else {
            (1, "199")
        };
        match self.review_step {
            0 if large => {
                if editor.document().buffer.len() < 7 * 1024 * 1024
                    || editor.document().path.as_ref() != Some(&path)
                {
                    return Err("Large CSV did not load".into());
                }
                let point = editor.ui.qa_table_button()?;
                capture_client(
                    &mut editor.ui.window,
                    &self.capture.with_file_name("csv-navigation.png"),
                )?;
                native::click(&editor.ui.window, point)?;
            }
            0 => {
                native::select_menu_item("Edit in Table");
                native::control_click(&editor.ui.window, editor.ui.qa_project_row(&path)?)?;
            }
            1..=3 => {
                let id = editor.document().id;
                let grid = editor.grids.get_mut(&id).ok_or("Expected a table tab")?;
                if grid.revision.is_none() {
                    return Ok(false);
                }
                let dims = if large {
                    (150_000, 6, "CSV")
                } else {
                    (2, 2, "TSV")
                };
                if grid.summary() != dims {
                    return Err(format!("Unexpected table size {:?}", grid.summary()));
                }
                editor
                    .ui
                    .qa_page_status(&format!("{} rows · {} columns", dims.0, dims.1))?;
                let table = grid.qa_table();
                fltk::draw::set_font(fltk::enums::Font::Helvetica, 13);
                if fltk::draw::width(&dims.0.to_string()) > f64::from(table.row_header_width() - 14)
                {
                    return Err("Last row number was clipped".into());
                }
                grid.qa_table().set_selection(row, 1, row, 1);
                let expected = if self.review_step == 3 {
                    "101.990"
                } else {
                    original
                };
                if grid.selected_text()? != expected {
                    return Err(format!("Wrong value after step {}", self.review_step));
                }
                if self.review_step == 1 {
                    use crate::workbench::grid::View;
                    let width = table.row_header_width();
                    grid.view(id, View::Freeze, String::new(), editor.sender)?;
                    if table.row_header_width() <= width {
                        return Err("Frozen column did not reserve space".into());
                    }
                    grid.view(id, View::Freeze, String::new(), editor.sender)?;
                    if table.row_header_width() != width {
                        return Err("Unfreezing changed the source row number width".into());
                    }
                    editor.edit_cell(id, row, 1, Some("101.990".into()));
                    if editor.grids[&id].selected_text()? != "101.990" {
                        return Err("Edit did not take".into());
                    }
                    editor.action(Action::Undo);
                } else if self.review_step == 2 {
                    editor.action(Action::Redo);
                } else {
                    editor.action(Action::Table);
                }
            }
            4 => {
                if editor.document().path.as_ref() != Some(&path)
                    || !editor.document().buffer.text().contains("101.990")
                {
                    return Err("Source edit was lost".into());
                }
                native::select_menu_item("Edit in Table");
                editor.tab_menu(editor.active);
            }
            5 => {
                if editor.grids.len() != 1 || !editor.grids.contains_key(&editor.document().id) {
                    return Err("Tab menu did not reuse the table".into());
                }
                native::select_menu_item("Close Folder");
                if large {
                    native::click(&editor.ui.window, editor.ui.qa_files_menu())?;
                } else {
                    let root = path.parent().unwrap();
                    native::control_click(&editor.ui.window, editor.ui.qa_project_row(root)?)?;
                }
            }
            _ => {
                let grid = editor
                    .grids
                    .get(&editor.document().id)
                    .ok_or("Closing folder lost the table")?;
                if editor.root.is_some()
                    || editor.ui.project_open()
                    || !editor.index.files.is_empty()
                    || !path.exists()
                    || grid.selected_text()? != "101.990"
                    || std::fs::read_to_string(&path)
                        .map_err(|e| e.to_string())?
                        .contains("101.990")
                {
                    return Err("Close Folder failed or changed the document".into());
                }
                eprintln!(
                    "PASS {dims:?} edit, undo/redo, tab menu, close folder and preserve unsaved edits",
                    dims = grid.summary()
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}
