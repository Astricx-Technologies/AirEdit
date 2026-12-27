//! Exercise clipboard delivery with a fixture instead of touching NSPasteboard.
use super::*;
use crate::actions::shortcuts;
use fltk::enums::{Key, Shortcut};

const BEFORE: &str = "price = <value>\n";
const SMALL: &str = r#"{"shipment":{"tracking":"AE-1024","city":"東京","price":19.9900,"currency":"EUR","insured":true,"items":[{"sku":"P1"}]}}"#;

fn offer(editor: &mut Editor, text: &str) {
    let doc = editor.document();
    editor.paste_choices(
        doc.id,
        doc.buffer.revision(),
        editor.cursor_position(),
        editor.selection(),
        text.to_owned(),
    );
}

fn pick(editor: &mut Editor, term: &str) {
    editor.ui.palette_input.set_value(term);
    editor.refresh_palette(true);
    editor.pick_palette(usize::MAX);
}

fn expect(editor: &Editor, term: &str) -> Result<(), String> {
    let label = editor
        .ui
        .focused_field()
        .map(|(_, s)| s)
        .unwrap_or_default();
    if !label.contains(term) {
        return Err(format!(
            "Paste picker expected {term:?}, got {label:?}, {}",
            editor.ui.qa_notice()
        ));
    }
    Ok(())
}

impl Run {
    pub(super) fn check_paste(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.issued_at.elapsed() < Duration::from_millis(90)
            || editor.tool_running
            || editor.qa_tree_state().0
        {
            return Ok(false);
        }
        let large = || {
            format!(
                r#"{{"shipment":{{"price":19.9900}},"padding":"{}"}}"#,
                "x".repeat(65536)
            )
        };
        match self.review_step {
            0 => {
                let profile = editor.ui.profile.get();
                let key = Key::from_char('v');
                if shortcuts::resolve(profile, key, Shortcut::Command | Shortcut::Shift, "")
                    != Some(Action::PasteSpecial)
                    || shortcuts::resolve(profile, key, Shortcut::Command, "").is_some()
                {
                    return Err("Wrong clipboard binding".into());
                }
                native::check_menu_key("Edit", "Paste Special…", "⇧⌘V")?;
                editor.action(Action::Commands);
                editor.ui.palette_input.set_value("Paste Special");
                editor.refresh_palette(true);
                if !editor.ui.qa_key_hint("⇧⌘V") {
                    return Err("Missing Paste Special key hint".into());
                }
                editor.close_palette();
                editor.open_draft("Prices.txt".into(), BEFORE);
                editor.select(8..15);
                offer(editor, &large());
                expect(editor, "Replace selection")?;
                pick(editor, "Browse JSON");
                if !editor.qa_tree_state().0 {
                    return Err("Large clipboard tree was not sent to a worker".into());
                }
                editor.close_palette();
            }
            1 => {
                if !editor.ui.editor.has_focus()
                    || editor.document().buffer.text() != BEFORE
                    || editor.selection() != Some(8..15)
                {
                    return Err("Cancelled tree affected selection, focus or content".into());
                }
                offer(editor, &large());
                pick(editor, "Browse JSON");
                editor.ui.palette_input.set_value("shipment");
                editor.refresh_palette(true);
            }
            2 => {
                expect(editor, "1 of 1, \"shipment\"")?;
                editor.pick_palette(usize::MAX);
            }
            3 => {
                expect(editor, "Up one level")?;
                // A queued Return must use the latest filter, even before
                // the palette's change notification reaches the event loop.
                editor.ui.palette_input.set_value("price");
                editor.pick_palette(usize::MAX);
                if !editor.tool_running {
                    return Err("Filtered Return missed the selected value".into());
                }
            }
            4 => {
                if editor.document().buffer.text() != "price = 19.9900\n"
                    || !editor.ui.editor.has_focus()
                {
                    return Err(format!(
                        "Wrong replacement or focus: {}",
                        editor.ui.qa_notice()
                    ));
                }
                editor.action(Action::Undo);
                if editor.document().buffer.text() != BEFORE {
                    return Err("One Undo did not restore the original".into());
                }
                editor.select(8..15);
                offer(editor, SMALL);
                pick(editor, "Browse JSON");
                pick(editor, "shipment");
                pick(editor, "city");
                if !editor.tool_running {
                    return Err("Missing UTF-8 paste worker".into());
                }
                // Simulate navigation before the worker's result is dispatched.
                editor.unselect();
                editor.move_cursor(0);
            }
            5 => {
                if editor.document().buffer.text() != BEFORE || editor.cursor_position() != 0 {
                    return Err("Paste followed a moved caret".into());
                }
                editor.select(8..15);
                offer(editor, SMALL);
                pick(editor, "Browse JSON");
                pick(editor, "Back to Paste Special");
                expect(editor, "Paste Special")?;
                pick(editor, "Browse JSON");
                pick(editor, "shipment");
                pick(editor, "city");
            }
            6 => {
                if editor.document().buffer.text() != "price = \"東京\"\n" {
                    return Err("Quoted clipboard string changed".into());
                }
                editor.action(Action::Undo);
                editor.select(8..15);
                offer(editor, SMALL);
                pick(editor, "Browse JSON");
                pick(editor, "shipment");
                pick(editor, "Up one level");
                pick(editor, "shipment");
                expect(editor, "Paste JSON")?;
                eprintln!(
                    "PASS clipboard JSON escape, filtered Return, typed number, quoted UTF-8, one Undo and moved caret"
                );
            }
            7 => {
                if editor.document().buffer.text() != BEFORE || editor.selection() != Some(8..15) {
                    return Err("Browsing changed the document".into());
                }
                expect(editor, "Up one level")?;
                editor.ui.palette_input.set_value("東京");
                editor.refresh_palette(true);
                expect(editor, "1 of 1, \"city\" \"東京\"")?;
                editor.ui.palette_input.set_value("");
                editor.refresh_palette(true);
                editor.move_palette(4);
                expect(editor, "\"price\" 19.9900")?;
                eprintln!("PASS JSON key and value columns, value search and selection");
            }
            _ => {
                expect(editor, "\"price\" 19.9900")?;
                if editor.document().buffer.text() != BEFORE || editor.selection() != Some(8..15) {
                    return Err("Filtered navigation changed the document".into());
                }
                return Ok(true);
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}

impl Run {
    pub(super) fn check_row_paste(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.tool_running || self.issued_at.elapsed() < Duration::from_millis(90) {
            return Ok(false);
        }
        match self.review_step {
            0 => {
                editor.open_draft("Prices.txt".into(), BEFORE);
                editor.select(8..15);
                offer(editor, "001\t東京\r\n");
                expect(editor, "Replace selection")?;
                pick(editor, "JSON rows");
            }
            1 => {
                if editor.document().buffer.text() != "price = [\n  [\"001\",\"東京\"]\n]\n" {
                    return Err(format!(
                        "Headerless paste lost data. {}",
                        editor.ui.qa_notice()
                    ));
                }
                editor.action(Action::Undo);
                if editor.document().buffer.text() != BEFORE {
                    return Err("Headerless paste undo failed".into());
                }
                editor.select(8..15);
                offer(editor, "001\t東京\r\n");
            }
            _ => {
                expect(editor, "Replace selection")?;
                editor.ui.qa_picker_icons(&[
                    crate::icons::Control::Table,
                    crate::icons::Control::Pairing,
                    crate::icons::Control::Document,
                ])?;
                eprintln!("PASS single spreadsheet row, quoted UTF-8 output, selection and Undo");
                return Ok(true);
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }

    pub(super) fn check_cell_paste(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let id = editor.document().id;
        let grid = editor.grids.get(&id).ok_or("Table closed during Paste")?;
        if grid.paste_pending() || self.issued_at.elapsed() < Duration::from_millis(90) {
            return Ok(false);
        }
        let mut pane = grid.qa_table();
        let source = editor
            .documents
            .iter()
            .find(|d| d.id == grid.source)
            .unwrap()
            .buffer
            .clone();
        let cells = "205\t\"Shipped, by air\"\r\n299\tReceived\r\n";
        let before = "AE-1002,Delhi,12.5,187,In transit\nAE-1003,Paris,38.7,210,Pending";
        let after = "AE-1002,Delhi,12.5,205,\"Shipped, by air\"\nAE-1003,Paris,38.7,299,Received";
        match self.review_step {
            0 => {
                editor.paste_cells(id, Some(cells.into()));
                pane.set_selection(3, 3, 3, 3);
            }
            1 => {
                if !source.text().contains(before) || !editor.ui.qa_notice().contains("cancelled") {
                    return Err(format!(
                        "Moving the selection failed to cancel paste. {}",
                        editor.ui.qa_notice()
                    ));
                }
                pane.set_selection(2, 3, 2, 3);
                editor.paste_cells(id, Some(cells.into()));
                source.replace(0..0, "#");
            }
            2 => {
                if !source.text().starts_with('#') || !source.text().contains(before) {
                    return Err("Source changed while waiting for clipboard".into());
                }
                editor.action(Action::Undo);
                editor.paste_cells(id, Some(cells.into()));
            }
            3 => {
                let text = source.text();
                if !text.contains(after)
                    || !pane.has_focus()
                    || pane.get_selection() != (2, 3, 3, 4)
                    || pane.col_width(1) != 218
                    || grid.clipboard_text()? != "205\tShipped, by air\n299\tReceived"
                {
                    return Err(format!(
                        "Range paste lost focus, width, selection or data. {} {text:?}",
                        editor.ui.qa_notice()
                    ));
                }
                editor.action(Action::Undo);
                if source.text() != text.replace(after, before) {
                    return Err("Undo did not restore both rows".into());
                }
                editor.action(Action::Redo);
                if source.text() != text {
                    return Err("Redo did not restore pasted cells".into());
                }
                editor.focus_content();
            }
            _ => {
                crate::editor::accessibility::qa_label(
                    editor,
                    "CSV table, 2 rows by 2 columns selected, row 3 of 5, column 4 of 5, 205",
                )?;
                eprintln!(
                    "PASS table paste, changed destination cancellation, focus, width, accessibility, grouped undo and redo"
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}

// Use the same target as the Copy callback without writing to the Mac pasteboard.
pub(super) fn check_clips(editor: &mut Editor, settings: bool) -> Result<(), String> {
    let item = crate::workbench::Setting::all()
        .find(|s| s.name == "Automatic clipboard history")
        .ok_or("Clipboard setting missing from search")?;
    let toggle = Action::ToggleClipboardHistory;
    if editor.preferences.clip_history.get() {
        return Err("Clipboard history should start off".into());
    }
    if settings {
        editor.preferences.reveal.set(Some(item));
        editor.action(Action::Settings);
        editor.action(toggle);
        if !editor.preferences.clip_history.get() || editor.settings_overlay.is_none() {
            return Err("Clipboard history toggle closed Settings".into());
        }
        #[cfg(target_os = "macos")]
        if !editor
            .preferences
            .accessible_label(item.name.into())
            .ends_with(", on")
        {
            return Err("Missing accessible switch state".into());
        }
        eprintln!("PASS clipboard preference, window-only state and Settings focus");
        return Ok(());
    }
    let start = editor.active;
    let clips = editor.ui.clips.clone();
    let text = "price = 24.95";
    editor.open_draft("Shipment.txt".into(), text);
    let target = InputTarget::for_document(editor.document());
    editor.select(8..13);
    target.capture_selection(&editor.ui.editor, &clips);
    if clips.get(0).is_some() {
        return Err("History captured a value without consent".into());
    }
    editor.action(toggle);
    target.capture_selection(&editor.ui.editor, &clips);
    editor.new_private();
    editor.document().buffer.set_text("Private draft");
    editor.select(0..13);
    target.capture_selection(&editor.ui.editor, &clips);
    InputTarget::for_document(editor.document()).capture_selection(&editor.ui.editor, &clips);
    if clips.get(0).as_deref() != Some("24.95") || clips.get(1).is_some() {
        return Err("Private or delayed copy leaked into history".into());
    }
    editor.action(Action::Clips);
    editor.pick_palette(usize::MAX);
    if editor.document().buffer.text() != "24.95" {
        return Err("Clipboard picker did not replace private selection".into());
    }
    editor.action(Action::Undo);
    if editor.document().buffer.text() != "Private draft" {
        return Err("Undo did not restore private text".into());
    }
    editor.action(toggle);
    if clips.get(0).is_some() || editor.preferences.clip_history.get() {
        return Err("History survived opt-out".into());
    }
    editor.activate(start);
    editor.action(toggle);
    clips.remember("SELECT id, status FROM shipments".into());
    clips.remember("Tokyo  →  Singapore".into());
    clips.remember("public ResponseEntity<ShipmentDto> getShipment(Long id)".into());
    editor.action(Action::ClearClips);
    if clips.get(0).is_some() || !editor.preferences.clip_history.get() {
        return Err("Explicit clear should empty the list and preserve consent".into());
    }
    editor.open_draft("Labels.txt".into(), "SKU: \nSKU: ");
    clips.remember("A17".into());
    editor.set_multicursor(vec![5..5, 11..11], None);
    editor.action(Action::Clips);
    editor.pick_palette(usize::MAX);
    if editor.document().buffer.text() != "SKU: A17\nSKU: A17" {
        return Err("History did not paste at both carets".into());
    }
    editor.action(Action::Undo);
    if editor.document().buffer.text() != "SKU: \nSKU: " {
        return Err("Multiple inserts should undo together".into());
    }
    editor.clear_multicursor();
    editor.move_cursor(11);
    editor.document().buffer.replace(11..11, "X");
    editor.move_cursor(12);
    editor.action(Action::Clips);
    editor.pick_palette(usize::MAX);
    if editor.document().buffer.text() != "SKU: \nSKU: XA17" {
        return Err("History paste missed insertion point".into());
    }
    editor.action(Action::Undo);
    if editor.document().buffer.text() != "SKU: \nSKU: X" {
        return Err("Undo removed preceding keystroke".into());
    }
    editor.activate(start);
    clips.remember("SELECT id, status FROM shipments".into());
    clips.remember("Tokyo  →  Singapore".into());
    clips.remember("public ResponseEntity<ShipmentDto> getShipment(Long id)".into());
    editor.action(Action::Clips);
    eprintln!(
        "PASS history opt-in, stale targets, private exclusion, clear, multiple carets and independent Undo"
    );
    Ok(())
}
