//! Rectangular selection, mixed indentation and queued pane gestures.
use super::{
    Action, Editor, Instant, Message,
    cursor_flow::{check_heads, step},
};
use crate::multicursor::Edit;
use fltk::enums::Key;

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
pub(super) fn open_tabbed_draft(editor: &mut Editor) -> Result<(), String> {
    let text = concat!(
        "const rates = {\n",
        "    usd: {\n",
        "        price: 12.50,\n",
        "\t\tprice: 19.00,\n",
        " \t    price: 21.40,\n",
        "    \tprice: 28.30,\n",
        "\t \tprice: 33.00,\n",
        "        price: 38.51,\n",
        "    },\n",
        "};\n",
    );
    if !editor.open_draft("rates.js".into(), text) {
        return Err("Could not open mixed indentation draft".into());
    }
    let first = text.find("price").unwrap() as i32;
    let last = text.rfind("price").unwrap() as i32;
    editor.column_selection(last + 5, first);
    Ok(())
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
pub(super) fn check_tabbed_draft(
    editor: &mut Editor,
    capture: &std::path::Path,
) -> Result<(), String> {
    use fltk::prelude::*;
    let before = editor.document().buffer.text();
    let starts: Vec<_> = before
        .match_indices("price")
        .map(|(pos, _)| pos as i32)
        .collect();
    let mut positions: Vec<_> = editor
        .cursor_ranges()
        .into_iter()
        .map(|range| {
            (
                editor.ui.editor.position_to_xy(range.start).0,
                editor.ui.editor.position_to_xy(range.end).0,
            )
        })
        .collect();
    eprintln!("Rectangle edges in points: {positions:?}");
    super::native::capture(&editor.ui.window, capture)?;
    positions.dedup();
    let expected: Vec<_> = starts.iter().rev().map(|&pos| pos..pos + 5).collect();
    if editor.cursor_ranges() != expected
        || positions.len() != 1
        || positions[0].0 >= positions[0].1
    {
        return Err(format!(
            "Rectangular selection drifted: {:?}, expected {expected:?}",
            editor.cursor_ranges()
        ));
    }
    editor.edit_cursors(Edit::Insert("amount".into(), 0));
    if editor.document().buffer.text() != before.replace("price", "amount")
        || editor.cursor_position() != starts[0] + 6
    {
        return Err("Backwards rectangle edited the wrong text or moved the primary cursor".into());
    }
    editor.action(Action::Undo);
    if editor.document().buffer.text() != before {
        return Err("Undo changed indentation".into());
    }
    editor.move_cursor(*starts.last().unwrap() + 5);
    for _ in 1..starts.len() {
        editor.add_vertical_cursor(true);
    }
    for _ in 0..5 {
        step(editor, Key::Left, true);
    }
    if editor.cursor_ranges() != expected {
        return Err(format!(
            "Keyboard selection drifted: {:?}",
            editor.cursor_ranges()
        ));
    }
    eprintln!("PASS mixed tab stops, backwards rectangle, replace, Undo and keyboard selections");
    Ok(())
}

fn verify_tab_stops(editor: &mut Editor) -> Result<(), String> {
    use crate::indent::{Indent, Style};
    // The middle lines are shorter than the requested column or have
    // a tab under it. Nothing may be inserted into a partial tab.
    let text = "        x\n\t\n \t\tz\nabcde\n        y";
    if !editor.open_draft("indent.txt".into(), text) {
        return Err("Could not create tab stop draft".into());
    }
    let buffer = editor.document().buffer.clone();
    buffer.set_indent(Indent::new(Style::Tabs, 2, 8));
    editor.move_cursor(buffer.len() - 1);
    for _ in 0..4 {
        editor.add_vertical_cursor(true);
    }
    let starts: Vec<_> = (0..5).map(|n| buffer.start_of_line(n)).collect();
    check_heads(
        editor,
        &[
            starts[4] + 8,
            starts[3] + 5,
            starts[2] + 2,
            starts[1] + 1,
            8,
        ],
    )?;
    step(editor, Key::Down, false);
    check_heads(
        editor,
        &[starts[4] + 8, starts[3] + 5, starts[2] + 2, starts[1] + 1],
    )?;
    step(editor, Key::Up, false);
    check_heads(editor, &[starts[3] + 5, starts[2] + 2, starts[1] + 1, 8])?;
    editor.edit_cursors(Edit::Insert("!".into(), 0));
    if buffer.text() != "        !x\n\t!\n \t!\tz\nabcde!\n        y"
        || editor.cursor_position() != 9
    {
        return Err("Vertical cursor drifted on the short line".into());
    }
    editor.action(Action::Undo);
    if buffer.text() != text {
        return Err("Tab alignment Undo damaged the original bytes".into());
    }
    editor.clear_multicursor();
    buffer.set_indent(Indent::new(Style::Spaces, 8, 4));
    editor.move_cursor(5);
    editor.add_vertical_cursor(false);
    editor.add_vertical_cursor(false);
    editor.add_vertical_cursor(false);
    check_heads(editor, &[5, starts[1] + 1, starts[2] + 2, starts[3] + 5])?;
    eprintln!(
        "PASS 8- and 4-column tab stops independent of indentation step, short line, nearest tab edge, primary and Undo"
    );
    Ok(())
}

fn verify_folded_rectangle(editor: &mut Editor) -> Result<(), String> {
    let source = "def east():\n    call()\ndef west():\n    keep()\ndef done(): pass\n";
    if !editor.open_draft("routes.py".into(), source) {
        return Err("Missing folded rectangle fixture".into());
    }
    editor.update_regions(super::folding::parse(source, "Python", None));
    editor.fold_action(Action::FoldAll);
    let shown = "def east():\ndef west():\ndef done(): pass\n";
    if editor.editor_buffer().text() != shown {
        return Err("Code was not folded before selection".into());
    }
    let last = shown.rfind("done").unwrap() as i32;
    let origin = crate::multicursor::Origin::new(&editor.ui.editor, editor.ui.active_on_right());
    editor.handle(Message::ColumnSelect(origin, last + 4, 4));
    let lines: Vec<_> = editor
        .cursor_ranges()
        .into_iter()
        .map(|span| editor.document().buffer.range(span))
        .collect();
    if lines != ["done", "west", "east"] || editor.editor_buffer().text() != shown {
        return Err(format!(
            "Rectangle crossed into hidden source rows: {lines:?}"
        ));
    }
    editor.edit_cursors(Edit::Insert("south".into(), 0));
    let replaced = |s: &str| {
        s.replace("east", "south")
            .replace("west", "south")
            .replace("done", "south")
    };
    if editor.document().buffer.text() != replaced(source) {
        return Err("Folding allowed rectangle edits inside hidden text".into());
    }
    if editor.editor_buffer().text() != replaced(shown) {
        return Err(format!(
            "Rectangle edit opened the collapsed rows: {:?}",
            editor.editor_buffer().text()
        ));
    }
    editor.action(Action::Undo);
    if editor.document().buffer.text() != source || editor.editor_buffer().text() != shown {
        return Err("Undo did not restore the original folded source".into());
    }
    editor.action(Action::Redo);
    if editor.document().buffer.text() != replaced(source)
        || editor.editor_buffer().text() != replaced(shown)
    {
        return Err("Redo changed a folded body or opened a block".into());
    }
    editor.action(Action::Undo);
    // The start of each following heading abuts an invisible newline.
    let middle = source.find("def west").unwrap() as i32;
    let bottom = source.find("def done").unwrap() as i32;
    editor.set_multicursor(vec![bottom..bottom, middle..middle], None);
    editor.edit_cursors(Edit::Backspace);
    if editor.document().buffer.text() != source || editor.editor_buffer().text() != source {
        return Err(
            "Backspace deleted hidden line endings before revealing the affected blocks".into(),
        );
    }
    check_heads(editor, &[bottom, middle])?;
    editor.fold_action(Action::FoldAll);
    let first = source.find('\n').unwrap() as i32;
    let second = middle + first;
    editor.set_multicursor(vec![first..first, second..second], None);
    editor.edit_cursors(Edit::Delete);
    if editor.document().buffer.text() != source || editor.editor_buffer().text() != source {
        return Err(
            "Delete joined code to a hidden line before revealing the affected blocks".into(),
        );
    }
    check_heads(editor, &[first, second])?;
    editor.edit_cursors(Edit::Delete);
    if editor.document().buffer.text() != source.replace(":\n    ", ":    ") {
        return Err("Repeating Delete after reveal did not remove the two line breaks".into());
    }
    editor.action(Action::Undo);
    if editor.document().buffer.text() != source {
        return Err("Undo lost text at a fold boundary".into());
    }
    eprintln!(
        "PASS folded rectangle, replacement, Undo, Redo and protected deletion across hidden line endings"
    );
    Ok(())
}

fn verify_rectangle_limit(editor: &mut Editor) -> Result<(), String> {
    let text = "item reference\n".repeat(50_000);
    if !editor.open_draft("records.log".into(), &text) {
        return Err("Missing large rectangle fixture".into());
    }
    let buffer = editor.document().buffer.clone();
    let last = buffer.start_of_line(49999);
    let primary = buffer.start_of_line(49000);
    let started = Instant::now();
    editor.column_selection(last + 4, 0);
    let elapsed = started.elapsed().as_secs_f64() * 1e3;
    if editor.multi_state.count() != 1000
        || editor.cursor_position() != primary
        || editor.cursor_ranges().first() != Some(&(last..last + 4))
        || !editor.ui.qa_notice().contains("1,000")
    {
        return Err(format!(
            "Upward rectangle dropped its anchor at {last}, primary is {} instead of {primary}",
            editor.cursor_position()
        ));
    }
    editor.edit_cursors(Edit::Insert("SKU".into(), 0));
    let expected = "item reference\n".repeat(49000) + &"SKU reference\n".repeat(1000);
    if buffer.text() != expected || editor.cursor_position() != primary + 3 {
        return Err("Capped rectangle changed the wrong rows or primary cursor".into());
    }
    editor.action(Action::Undo);
    if buffer.text() != text {
        return Err("Undo did not restore the 50,000-row log".into());
    }
    eprintln!(
        "PASS upward rectangle in 50,000 rows kept the last 1,000 in {elapsed:.3} ms, replacement and Undo"
    );
    Ok(())
}

fn verify_queued_gestures(editor: &mut Editor) -> Result<(), String> {
    use crate::multicursor::Origin;
    let old = Origin::new(&editor.ui.editor, editor.ui.active_on_right());
    if !editor.open_draft("later.txt".into(), "new\ntext\n") {
        return Err("Missing destination draft".into());
    }
    editor.set_multicursor(vec![0..0, 4..4], None);
    for message in [
        Message::ColumnSelect(old, 1, 7),
        Message::MultiClick(old, 8),
        Message::MultiClear(old),
    ] {
        editor.handle(message);
        check_heads(editor, &[0, 4])?;
    }
    editor.action(Action::ToggleReadOnly);
    let source = Origin::new(&editor.ui.editor, editor.ui.active_on_right());
    editor.handle(Message::MultiClick(source, 1));
    editor.handle(Message::ColumnSelect(source, 1, 7));
    if editor.multi_state.count() != 0 || editor.document().buffer.text() != "new\ntext\n" {
        return Err("Queued selection reached a read-only document".into());
    }
    editor.action(Action::ToggleReadOnly);
    eprintln!(
        "PASS queued clicks, drags and cancellation stayed in their original editable buffer"
    );
    Ok(())
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
impl super::Run {
    pub(super) fn open_cursor_panes(&self, editor: &mut Editor) -> std::io::Result<()> {
        if !editor.open_draft(
            "Menu.txt".into(),
            "    pear  1.75\n\tplum  1.25\n  \tkiwi  2.80\n",
        ) {
            return Err(std::io::Error::other("Missing right document"));
        }
        editor.move_cursor(0);
        if !editor.open_draft(
            "Notes.txt".into(),
            "Fresh produce\n\nCheck prices before printing.\n",
        ) {
            return Err(std::io::Error::other("Missing left document"));
        }
        editor.move_cursor(4);
        editor.toggle_split();
        Ok(())
    }

    pub(super) fn check_cursor_panes(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use fltk::prelude::*;
        if editor.ui.check_strip()? {
            return Ok(false);
        }
        let target = |at| {
            let (x, y) = editor.ui.editor_at(true).position_to_xy(at);
            (x + 1, y + 7)
        };
        match self.review_step {
            0 => {
                if !editor.ui.split() || editor.ui.active_on_right() {
                    return Err("Expected split with focus on left".into());
                }
                super::native::column_gesture(&editor.ui.window, target(4), None)?;
            }
            1 => {
                if !editor.ui.active_on_right()
                    || editor.document().name != "Menu.txt"
                    || editor.multi_state.count() != 2
                    || editor.cursor_position() != 4
                {
                    return Err(format!(
                        "Option-click went to {} at {} with {} cursors",
                        editor.document().name,
                        editor.cursor_position(),
                        editor.multi_state.count()
                    ));
                }
                eprintln!("PASS Option-click focused the other pane, original cursor retained");
                super::native::column_gesture(&editor.ui.window, target(34), Some(target(4)))?;
            }
            2 => {
                let text: Vec<_> = editor
                    .cursor_ranges()
                    .into_iter()
                    .map(|r| editor.document().buffer.range(r))
                    .collect();
                if text != ["kiwi", "plum", "pear"] {
                    return Err(format!("Unexpected Shift+Option-drag selection {text:?}"));
                }
                super::native::capture(&editor.ui.window, &self.capture)?;
                let left = crate::multicursor::Origin::new(editor.ui.editor_at(false), false);
                editor.handle(Message::MultiClear(left));
                editor.handle(Message::MultiClick(left, 0));
                editor.handle(Message::ColumnSelect(left, 0, 5));
                editor.edit_cursors(Edit::Insert("item".into(), 0));
                if editor.document().buffer.text()
                    != "    item  1.75\n\titem  1.25\n  \titem  2.80\n"
                {
                    return Err("The right pane changed outside its three selections".into());
                }
                editor.action(Action::Undo);
                if editor.document().buffer.text()
                    != "    pear  1.75\n\tplum  1.25\n  \tkiwi  2.80\n"
                {
                    return Err("Undo changed the original right pane".into());
                }
                editor.focus_pane(false);
                if editor.document().name != "Notes.txt"
                    || editor.cursor_position() != 4
                    || editor.document().buffer.text()
                        != "Fresh produce\n\nCheck prices before printing.\n"
                {
                    return Err("Editing the right pane changed the left".into());
                }
                eprintln!("PASS native reverse drag, edit and Undo preserved the other document");
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }
}

pub(super) fn verify(editor: &mut Editor) -> Result<(), String> {
    verify_tab_stops(editor)?;
    verify_queued_gestures(editor)?;
    verify_folded_rectangle(editor)?;
    verify_rectangle_limit(editor)
}
