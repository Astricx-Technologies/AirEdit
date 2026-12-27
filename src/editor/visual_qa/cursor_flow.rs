//! Exercise the native gap buffer on the toolkit thread. Avoid displaying the
//! pathological line, so these samples isolate status calculation from layout.
use super::{Action, Buffer, Editor, Instant, Message};
use crate::multicursor::{Direction, Edit};
use fltk::enums::Key;

pub(super) fn step(editor: &mut Editor, key: Key, shift: bool) {
    let motion = Direction::from_key(key).unwrap();
    let origin = Buffer::attachment(&editor.ui.editor);
    editor.handle(Message::MultiEdit(origin, Edit::Move(motion, shift)));
}

pub(super) fn check_heads(editor: &Editor, heads: &[i32]) -> Result<(), String> {
    let mut actual = editor.ui.qa_secondary_heads();
    actual.push(editor.cursor_position());
    if actual != heads {
        return Err(format!("Expected cursor heads {heads:?}, saw {actual:?}"));
    }
    Ok(())
}

fn verify_columns(editor: &mut Editor) -> Result<(), String> {
    let text = "abcd\nx\n東京yz\nmore";
    if !editor.open_draft("columns.txt".into(), text) {
        return Err("Could not create the column test draft".into());
    }
    editor.move_cursor(14);
    editor.add_vertical_cursor(true);
    editor.add_vertical_cursor(true);
    check_heads(editor, &[14, 6, 3])?;
    step(editor, Key::Down, false);
    check_heads(editor, &[19, 14, 6])?;
    step(editor, Key::Up, false);
    check_heads(editor, &[14, 6, 3])?;
    editor.edit_cursors(Edit::Insert("!".into(), 0));
    if editor.document().buffer.text() != "abc!d\nx!\n東京y!z\nmore"
        || editor.cursor_position() != 4
    {
        return Err("Typing moved the primary cursor off the first row".into());
    }
    editor.action(Action::Undo);
    if editor.document().buffer.text() != text {
        return Err("Column Undo lost the original text".into());
    }
    editor.set_multicursor(vec![1..1, 3..3], None);
    step(editor, Key::Home, false);
    check_heads(editor, &[0])?;
    if editor.multi_state.count() != 0 {
        return Err("Merged cursors did not return control to the editor".into());
    }
    editor.move_cursor(2);
    editor.add_vertical_cursor(false);
    check_heads(editor, &[2, 6])?;
    let origin = Buffer::attachment(&editor.ui.editor);
    editor.action(Action::ToggleReadOnly);
    editor.handle(Message::MultiEdit(origin, Edit::Insert("late".into(), 0)));
    if editor.document().buffer.text() != text || editor.multi_state.count() != 0 {
        return Err("A queued edit modified a read-only draft".into());
    }
    editor.action(Action::ToggleReadOnly);
    eprintln!(
        "PASS multi-cursor direction, joined selections, preferred columns, primary focus and read-only guard"
    );
    Ok(())
}

pub(super) fn prepare_log(editor: &mut Editor) -> Result<(), String> {
    use std::fmt::Write;
    let mut log = String::new();
    for i in 0..12000 {
        let level = if i % 5 == 1 { "WARN" } else { "INFO" };
        let detail = match i % 5 {
            0 => "Checking shipment status",
            1 => "Request timed out. Retrying in 2 s.",
            2 => "Retrying status check",
            3 => "Status received",
            _ => "Shipment record updated",
        };
        writeln!(
            log,
            "09:{:02}:{:02}.{:03}  {level}   order-{}   {detail}",
            i / 300,
            i / 5 % 60,
            (i % 5) * 150,
            8700 + i / 5
        )
        .unwrap();
    }
    if !editor.open_draft("shipments.log".into(), &log) {
        return Err("Could not open the log draft".into());
    }
    let starts: Vec<_> = log
        .match_indices("WARN")
        .take(6)
        .map(|(at, _)| at as i32)
        .collect();
    editor.move_cursor(starts[0]);
    for _ in &starts {
        editor.add_occurrences(false);
    }
    step(editor, Key::Right, false);
    for _ in 0..4 {
        step(editor, Key::Left, true);
    }
    check_heads(editor, &starts)?;
    if !editor
        .cursor_ranges()
        .iter()
        .all(|r| editor.document().buffer.range(r.clone()) == "WARN")
    {
        return Err("Wrong warning selection in unstyled log".into());
    }
    eprintln!(
        "PASS six reversed warning selections in {} bytes without full styling",
        log.len()
    );
    Ok(())
}

pub(super) fn prepare_movement(editor: &mut Editor) -> Result<(), String> {
    let text = r#"export const editorLabels = {
    en: { title: "Save changes",  cancel: "Cancel" },
    es: { title: "Guardar cambios",  cancel: "Cancelar" },
    fr: { title: "Enregistrer",  cancel: "Annuler" },
    de: { title: "Speichern",  cancel: "Abbrechen" },
    pt: { title: "Salvar alterações",  cancel: "Cancelar" },
    it: { title: "Salva modifiche",  cancel: "Annulla" },
};

export function getLabels(locale) {
    return editorLabels[locale] ?? editorLabels.en;
}
"#;
    if !editor.open_draft("labels.js".into(), text) {
        return Err("Could not open the labels draft".into());
    }
    let starts: Vec<_> = text
        .match_indices("title")
        .map(|(at, _)| at as i32)
        .collect();
    editor.move_cursor(starts[0] + 5);
    for _ in 1..starts.len() {
        editor.add_vertical_cursor(false);
    }
    for _ in 0..5 {
        step(editor, Key::Left, true);
    }
    check_heads(editor, &starts)?;
    if !editor
        .cursor_ranges()
        .iter()
        .all(|r| editor.document().buffer.range(r.clone()) == "title")
    {
        return Err("Reverse selection missed a label".into());
    }
    eprintln!("PASS six reversed selections with visible heads on the left");
    Ok(())
}

fn check(buffer: &Buffer, at: i32, expected: (i32, usize)) -> Result<(), String> {
    let got = buffer.line_and_column(at);
    if got != expected {
        return Err(format!("At byte {at} expected {expected:?}, found {got:?}"));
    }
    Ok(())
}

fn check_reload(buffer: &Buffer, at: i32, expected: (i32, usize)) -> Result<(), String> {
    check(buffer, at, expected)?;
    if buffer.position_at(expected.0, expected.1) != at {
        return Err(format!(
            "Reloading position {expected:?} did not return to byte {at}"
        ));
    }
    Ok(())
}

fn verify_edits() -> Result<(), String> {
    let mut text = String::from("a\n雪\ne\u{301}\n🙂abc\n");
    let buffer = Buffer::new(&text, true);
    for i in 0usize..160 {
        let boundaries = text
            .char_indices()
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect::<Vec<_>>();
        let start = i * 29 % boundaries.len();
        let end = (start + i % 4).min(boundaries.len() - 1);
        let a = boundaries[start];
        let b = boundaries[end];
        let new = ["", "🙂", "हिंदी", "\n", "a\nc", "ب", "\t", "x"][i % 8];
        let cursor = boundaries[(end + i % 3).min(boundaries.len() - 1)];
        let position = |s: &str, byte| {
            let p: &str = &s[..byte];
            (
                p.bytes().filter(|&x| x == b'\n').count() as i32 + 1,
                p.rsplit('\n').next().unwrap().chars().count() + 1,
            )
        };
        check_reload(&buffer, cursor as i32, position(&text, cursor))?;
        buffer.replace(a as i32..b as i32, new);
        text.replace_range(a..b, new);
        for pos in [a + new.len(), a, text.len(), 0, text.len()] {
            check_reload(&buffer, pos as i32, position(&text, pos))?;
        }
    }
    let before = "起\nx\t🙂é";
    let b = Buffer::new(before, true);
    check_reload(&b, b.len(), (2, 5))?;
    b.replace(3..b.len(), "δ");
    check_reload(&b, b.len(), (1, 3))?;
    for (redo, expected) in [(false, (2, 5)), (true, (1, 3))] {
        b.undo(redo).ok_or("Missing undo/redo")?;
        check_reload(&b, b.len(), expected)?;
    }
    Ok(())
}

fn verify_boundaries() -> Result<(), String> {
    for length in [
        0usize, 1, 255, 256, 257, 65_530, 65_531, 65_532, 65_535, 65_536, 131_071,
    ] {
        let prefix = "雪\n";
        let text = format!("{prefix}{}🙂\n\nक", "a".repeat(length));
        let b = Buffer::new(&text, true);
        let start = prefix.len() as i32;
        let end = start + length as i32 + 4;
        for pos in [start, start + 1, end - 4, end - 1, end] {
            if b.line_range(pos) != (start..end) {
                return Err(format!("Wrong line at {pos}, {length} ASCII bytes"));
            }
        }
        if b.position_at(1, 0) != 0
            || b.position_at(2, usize::MAX) != end
            || b.position_at(200, 1) != b.len()
        {
            return Err(format!("Reload jumped past a boundary at {length} bytes"));
        }
        check_reload(&b, end, (2, length + 2))?;
        check_reload(&b, end + 1, (3, 1))?;
        check_reload(&b, end, (2, length + 2))?;
        for (idx, expected) in [0, start, end + 1, end + 2, b.len()]
            .into_iter()
            .enumerate()
        {
            if b.start_of_line(idx as i32) != expected {
                return Err(format!("Wrong jump to {idx}, {length} ASCII bytes"));
            }
        }
    }
    Ok(())
}

fn verify_jumps() -> Result<(), String> {
    let line = "雪 café مرحبا 🧭 record 1234567890 \n";
    let width = line.len() as i32;
    let rows = 262_144;
    let b = Buffer::new(line.repeat(rows as usize), true);
    let jump = |row: i32| -> Result<(), String> {
        let offset = b.start_of_line(row);
        if offset != row * width {
            return Err(format!("Incorrect byte offset {offset} for row {row}"));
        }
        check(&b, offset, (row + 1, 1))
    };
    jump(rows)?;
    let mut timings = Vec::new();
    for row in [
        1,
        rows - 3,
        25,
        rows,
        22,
        rows - 777,
        0,
        rows - 15,
        52,
        rows,
    ] {
        let start = Instant::now();
        jump(row)?;
        timings.push(start.elapsed().as_secs_f64() * 1000.);
    }
    timings.sort_by(f64::total_cmp);
    eprintln!(
        "Repeated jumps in {} bytes, median {:.3} ms",
        b.len(),
        (timings[4] + timings[5]) / 2.
    );
    // Change the line count near a block boundary and then cross the edit
    // from both directions. Check the untouched prefix and trailing empty row.
    let at = (65536 / width) * width;
    b.set_bookmarks(vec![1, rows]);
    b.replace(at..at + width, "one\n二\nthree\n");
    let last = b.len();
    check(&b, last, (rows + 3, 1))?;
    check(&b, 0, (1, 1))?;
    if b.start_of_line(rows + 2) != last || b.bookmarks() != [1, rows + 2] {
        return Err("Jump or bookmark skipped a multiline replacement".into());
    }
    b.undo(false).ok_or("Missing jump undo")?;
    jump(rows)?;
    b.undo(true).ok_or("Missing jump redo")?;
    check(&b, last, (rows + 3, 1))?;
    b.set_text("α\nβ\nγ");
    check(&b, b.len(), (3, 2))?;
    if b.start_of_line(rows) != b.len() {
        return Err("Replaced buffer kept stale line offsets".into());
    }
    eprintln!("PASS multilingual jumps and bookmark shifts across edits");
    Ok(())
}

fn verify_clusters(editor: &mut super::Editor) -> Result<(), String> {
    use fltk::prelude::*;

    // Long clusters and runs of flags cross both the initial sample and
    // block boundaries. Keep those pathological strings out of layout.
    let long = format!("A{}B", "\u{301}".repeat(5000));
    let joined = Buffer::new(&long, true);
    let stop = joined.len() - 1;
    for range in [
        joined.delete_range(0, false),
        joined.delete_range(stop, true),
        joined.delete_range(4101, true),
        joined.delete_range(8193, false),
    ] {
        if range != (0..stop) {
            return Err(format!("Incomplete combining sequence {range:?}"));
        }
    }
    joined.replace(0..stop, "");
    if joined.text() != "B" || joined.undo(false).is_none() || joined.text() != long {
        return Err("Long combining sequence was lost on Undo".into());
    }
    let flags = Buffer::new("🇮🇳".repeat(1200), true);
    if flags.delete_range(9300, false) != (9296..9304)
        || flags.grapheme_column(0..flags.len()) != 1200
        || flags.grapheme_span(0..flags.len(), 1162..1163) != (9296..9304)
    {
        return Err("Flag boundaries changed across blocks".into());
    }

    let text = "a👩🏽‍💻z\nbक्षz\ncକିz\ndنَz\neகிz\nfe\u{301}z\ng🇮🇳z";
    if !editor.open_draft("clusters.txt".into(), text) {
        return Err("Could not create the cursor test draft".into());
    }
    let buffer = editor.document().buffer.clone();
    let mut pane = editor.ui.editor.clone();
    let mut spans = Vec::new();
    let mut offset = 0;
    for row in text.lines() {
        let start = offset + 1;
        let end = offset + row.len() as i32 - 1;
        spans.push(start..end);
        offset = end + 2;
        pane.set_insert_position(start);
        for (key, shift, pos) in [
            (Key::Right, true, end),
            (Key::Left, true, start),
            (Key::Right, false, end),
            (Key::Left, false, start),
        ] {
            if !Buffer::cluster_action(&mut pane, key, shift, false)
                || pane.insert_position() != pos
                || buffer.selection() != (shift && pos == end).then_some(start..end)
            {
                return Err(format!("Caret or selection split {row} at {pos}"));
            }
        }
        for key in [Key::BackSpace, Key::Delete] {
            pane.set_insert_position(if key == Key::BackSpace { end } else { start });
            if !Buffer::cluster_action(&mut pane, key, false, false)
                || pane.insert_position() != start
                || buffer.range(start..start + 1) != "z"
                || buffer.undo(false).is_none()
                || buffer.text() != text
            {
                return Err(format!("Deletion or Undo split {row}"));
            }
        }
    }
    editor.move_cursor(1);
    for _ in 1..spans.len() {
        editor.add_vertical_cursor(false);
    }
    let carets: Vec<_> = spans.iter().map(|r| r.start..r.start).collect();
    if editor.cursor_ranges() != carets {
        return Err("Vertical cursors drifted on mixed scripts".into());
    }
    let starts: Vec<_> = spans.iter().map(|r| r.start).collect();
    let ends: Vec<_> = spans.iter().map(|r| r.end).collect();
    for (key, shift, heads, selected) in [
        (Key::Right, true, &ends, true),
        (Key::Left, true, &starts, false),
        (Key::Right, false, &ends, false),
        (Key::Left, true, &starts, true),
        (Key::Right, true, &ends, false),
        (Key::Left, false, &starts, false),
        (Key::Right, true, &ends, true),
        (Key::Left, false, &starts, false),
    ] {
        step(editor, key, shift);
        check_heads(editor, heads)?;
        let ranges = editor.cursor_ranges();
        if (selected && ranges != spans) || (!selected && ranges.iter().any(|r| !r.is_empty())) {
            return Err(format!("Incorrect selection after {key:?}, Shift {shift}"));
        }
    }
    step(editor, Key::End, false);
    check_heads(editor, &ends.iter().map(|pos| pos + 1).collect::<Vec<_>>())?;
    step(editor, Key::Home, false);
    check_heads(
        editor,
        &starts.iter().map(|pos| pos - 1).collect::<Vec<_>>(),
    )?;
    step(editor, Key::Right, false);
    check_heads(editor, &starts)?;
    editor.edit_cursors(Edit::Delete);
    if buffer.text() != "az\nbz\ncz\ndz\nez\nfz\ngz" {
        return Err("A multi-cursor deletion split a character".into());
    }
    editor.action(Action::Undo);
    if buffer.text() != text {
        return Err("Multi-cursor Undo did not recover the original".into());
    }
    editor.column_selection(1, buffer.len() - 1);
    if editor.cursor_ranges() != spans {
        return Err("Rectangular selection split a character".into());
    }
    editor.column_selection(buffer.len() - 1, 1);
    check_heads(editor, &starts.into_iter().rev().collect::<Vec<_>>())?;
    editor.edit_cursors(Edit::Insert("Q".into(), 0));
    if buffer.text() != "aQz\nbQz\ncQz\ndQz\neQz\nfQz\ngQz" || editor.cursor_position() != 2 {
        return Err("Replacement lost the topmost cursor or split a cluster".into());
    }
    editor.action(Action::Undo);
    if buffer.text() != text {
        return Err("Undo of reverse rectangle did not recover original bytes".into());
    }
    eprintln!("PASS joined text, flag runs, navigation, deletion, Undo and rectangular cursors");
    Ok(())
}

fn verify_folded_motion(editor: &mut Editor) -> Result<(), String> {
    let row = "fn price() {\n    total();\n}\n";
    let source = row.repeat(192);
    if !editor.open_draft("price.rs".into(), &source) {
        return Err("Could not open the folded test draft".into());
    }
    editor.update_regions(super::folding::parse(&source, "Rust", None));
    editor.fold_action(Action::FoldAll);
    let headers: Vec<_> = source
        .match_indices("price")
        .step_by(2)
        .map(|(at, _)| at as i32 + 1)
        .collect();
    editor.set_multicursor(headers.iter().map(|&at| at..at).collect(), None);
    if editor.editor_buffer().text().contains("total") {
        return Err("Moving to headers expanded folded bodies".into());
    }
    let started = Instant::now();
    step(editor, Key::Down, false);
    let elapsed = started.elapsed().as_secs_f64() * 1e3;
    let count = editor.editor_buffer().text().matches("total").count();
    if count != headers.len() || editor.cursor_ranges().len() != count {
        return Err(format!("Movement into 96 folds showed {count} bodies"));
    }
    for (pos, range) in headers.iter().zip(editor.cursor_ranges()) {
        let expected = pos + "fn price() {\n".len() as i32;
        if range != (expected..expected) {
            return Err(format!(
                "Folded movement reached {range:?} instead of {expected}"
            ));
        }
    }
    step(editor, Key::Right, true);
    editor.edit_cursors(Edit::Insert("T".into(), 0));
    let expected = format!("{}{row}", row.replace("total", "Total")).repeat(96);
    if editor.document().buffer.text() != expected
        || editor.editor_buffer().text().matches("Total").count() != 96
    {
        return Err(format!(
            "Expected 96 changed names in the source and view, found {} and {}",
            editor.document().buffer.text().matches("Total").count(),
            editor.editor_buffer().text().matches("Total").count()
        ));
    }
    editor.action(Action::Undo);
    if editor.document().buffer.text() != source {
        return Err("Folded undo lost bytes".into());
    }
    eprintln!(
        "PASS multi-cursor motion revealed 96 of 192 folds in {elapsed:.3} ms, edit and Undo"
    );
    Ok(())
}

pub(super) fn verify(editor: &mut super::Editor) -> Result<(), String> {
    verify_clusters(editor)?;
    verify_columns(editor)?;
    verify_folded_motion(editor)?;
    super::column_flow::verify(editor)?;
    verify_jumps()?;
    verify_edits()?;
    verify_boundaries()?;
    eprintln!("PASS UTF-8 caret round trips and reload clamps across block boundaries");
    let prefix = "x\n".repeat(65_536);
    let units = 512 * 1024;
    let source = format!("{prefix}{}", "A雪🙂".repeat(units));
    for deletion in [false, true] {
        let b = Buffer::new(&source, true);
        let mut pos = b.len();
        let t = Instant::now();
        check(&b, pos, (65_537, units * 3 + 1))?;
        let jump = t.elapsed().as_secs_f64() * 1e3;
        let t = Instant::now();
        if b.line_range(pos - 4) != (prefix.len() as i32..pos) {
            return Err("Incorrect long line boundaries".into());
        }
        eprintln!(
            "4 MiB first jump {jump:.3} ms, line span {:.3} ms",
            t.elapsed().as_secs_f64() * 1e3
        );
        let mut samples = Vec::new();
        for i in 0..45 {
            let bytes = [4, 3, 1][i % 3];
            let now = Instant::now();
            if deletion {
                b.replace(pos - bytes..pos, "");
            }
            pos -= bytes;
            check(&b, pos, (65_537, units * 3 - i))?;
            if i >= 5 {
                samples.push(now.elapsed().as_secs_f64() * 1e6);
            }
        }
        samples.sort_by(f64::total_cmp);
        eprintln!(
            "4 MiB line, {}: median {:.3} us, p95 {:.3} us",
            if deletion {
                "delete and recount"
            } else {
                "backward column"
            },
            samples[20],
            samples[37]
        );
    }
    eprintln!("PASS Unicode column movement, 160 mixed edits, undo, redo, 4 MiB line");
    Ok(())
}
