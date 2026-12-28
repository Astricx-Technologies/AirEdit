//! Mounted workbench checks. Dispatch only to local widget handlers.
use super::{Action, Editor, native};
use crate::editor::accessibility::qa_label;
use fltk::{enums::Key, prelude::*};

pub(super) fn unified(
    editor: &mut Editor,
    capture: Option<&std::path::Path>,
) -> Result<(), String> {
    let id = editor.document().id;
    for (key, label, status) in [
        (
            None,
            "added, right line 211, change 2 of 3, Order 150   shipped",
            "Added · Ln 211",
        ),
        (
            Some(Key::Up),
            "removed, left line 151, change 2 of 3, Order 150   pending",
            "Removed · Ln 151",
        ),
        (
            Some(Key::Up),
            "unchanged, left line 150, right line 210, Order 149   pending",
            "L 150 · R 210",
        ),
        (
            Some(Key::F8),
            "removed, left line 151, change 2 of 3, Order 150   pending",
            "Removed · Ln 151",
        ),
        (
            Some(Key::Down),
            "added, right line 211, change 2 of 3, Order 150   shipped",
            "Added · Ln 211",
        ),
        (
            Some(Key::Home),
            "unchanged, left line 1, right line 1, Order 0   pending",
            "L 1 · R 1",
        ),
        (
            Some(Key::End),
            "unchanged, left line 400, right line 440, Order 399   pending",
            "L 400 · R 440",
        ),
    ] {
        if let Some(key) = key {
            let view = editor
                .pages
                .get_mut(&id)
                .unwrap()
                .comparison
                .as_mut()
                .unwrap();
            if !view.qa_step_row(key) {
                return Err(format!("No unified keyboard focus on {key:?}"));
            }
        }
        editor.update();
        native::render(&editor.ui.window)?;
        qa_label(editor, &format!("Unified Compare, read only, {label}"))?;
        if key == Some(Key::Down)
            && let Some(path) = capture
        {
            native::capture(&editor.ui.window, path)?;
        }
        if editor.ui.qa_position_label() != status {
            return Err(format!(
                "Unified footer {:?} expected {status}",
                editor.ui.qa_position_label()
            ));
        }
    }
    eprintln!("PASS Unified row focus, change labels and status after Find, arrows, Home and End");
    Ok(())
}

pub(super) fn table(editor: &mut Editor, range: bool) -> Result<(), String> {
    let id = editor.document().id;
    let mut pane = editor.grids[&id].qa_table();
    let source = editor.grids[&id].source;
    let buffer = editor
        .documents
        .iter()
        .find(|d| d.id == source)
        .unwrap()
        .buffer
        .clone();
    let original = buffer.text();
    editor.focus_content();
    native::render(&editor.ui.window)?;
    editor.ui.qa_page_status("5 rows · 5 columns")?;
    let check = |editor: &Editor, prefix: &str| qa_label(editor, &format!("CSV table, {prefix}"));
    check(editor, "row 3 of 5, column 4 of 5, 187")?;
    let go = |editor: &Editor, key, shift, primary| {
        if editor.grids[&id].qa_navigate(key, shift, primary) {
            Ok(())
        } else {
            Err(format!("Table skipped key {key:?}"))
        }
    };
    go(editor, Key::Right, true, false)?;
    go(editor, Key::Up, true, false)?;
    check(
        editor,
        "2 rows by 2 columns selected, row 2 of 5, column 5 of 5, Delivered",
    )?;
    if editor.grids[&id].selected_text()? != "470\tDelivered\n187\tIn transit" {
        return Err("Reversed table selection changed clipboard order".into());
    }
    go(editor, Key::Tab, false, false)?;
    check(editor, "row 3 of 5, column 1 of 5, AE-1002")?;
    go(editor, Key::Tab, true, false)?;
    check(editor, "row 2 of 5, column 5 of 5, Delivered")?;
    let wide = format!(
        "{}{}",
        "a,b,c,d,e,f,g,h,i,j,k,l\n".repeat(2047),
        "a,b,c,d,e,f,g,h,i,j,k,\"東京, \"\"नमस्ते\"\"\""
    );
    buffer.replace(0..buffer.len(), &wide);
    qa_label(editor, "Table, source changed")?;
    editor.refresh_grid(id);
    editor.ui.qa_page_status("2048 rows · 12 columns")?;
    native::render(&editor.ui.window)?;
    go(editor, Key::End, false, true)?;
    native::render(&editor.ui.window)?;
    check(editor, "row 2048 of 2048, column 12 of 12, 東京, \"नमस्ते\"")?;
    let visible = pane.visible_cells();
    if visible.1 != 2047
        || visible.3 != 11
        || pane.scrollbar().value() <= 0.
        || pane.hscrollbar().value() <= 0.
    {
        return Err(format!("Last cell not visible {visible:?}"));
    }
    go(editor, Key::Home, true, true)?;
    check(
        editor,
        "2048 rows by 12 columns selected, row 1 of 2048, column 1 of 12, a",
    )?;
    if pane.scrollbar().value() != 0. || pane.hscrollbar().value() != 0. {
        return Err("First cell scrolled out of view".into());
    }
    editor.action(Action::Undo);
    if buffer.text() != original || pane.get_selection() != (0, 0, 0, 0) {
        return Err("Selection or source stale after table shrank".into());
    }
    editor.ui.qa_page_status("5 rows · 5 columns")?;
    pane.set_selection(2, 3, 2, 3);
    editor.focus_content();
    native::render(&editor.ui.window)?;
    check(editor, "row 3 of 5, column 4 of 5, 187")?;
    if range {
        go(editor, Key::Left, true, false)?;
        go(editor, Key::Left, true, false)?;
        go(editor, Key::Down, true, false)?;
        go(editor, Key::Down, true, false)?;
        check(
            editor,
            "3 rows by 3 columns selected, row 5 of 5, column 2 of 5, London",
        )?;
        eprintln!("PASS table range focuses London");
    }
    eprintln!(
        "PASS Table keyboard range, Tab, far scroll, accessible value, stale source and shrink"
    );
    Ok(())
}
