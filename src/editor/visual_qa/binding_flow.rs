//! Exercise the live widget after rebinding, including edits to the detached
//! source. The scrollbar range comes from FLTK, independently of our index.
use super::{Action, Editor, Run, native};
use crate::appearance;
use fltk::prelude::*;
use std::time::Instant;

const ROWS: i32 = 65_536;
const EXTRA: i32 = 8_192;
const OFFSET: i32 = 12_000 * 80;

fn inspect(editor: &Editor) -> Result<(i32, i32), String> {
    native::render(&editor.ui.window)?;
    let pane = &editor.ui.editor;
    if !editor.document().buffer.attached_to(pane) {
        return Err("Editor kept an obsolete attachment".into());
    }
    let [_, down] = appearance::text_scrollbars(pane).ok_or("Missing document scrollbars")?;
    Ok((pane.get_absolute_top_line_number(), down.maximum() as i32))
}

impl Run {
    pub(super) fn setup_indexed_tabs(&self, editor: &mut Editor) {
        editor.set_theme(self.theme);
        let row = format!("東京{}\n", "x".repeat(73));
        assert_eq!(row.len(), 80);
        editor.open_draft("note.txt".into(), "small");
        editor.open_draft(
            "second.txt".into(),
            &format!("{}last", row.repeat((ROWS + EXTRA) as usize)),
        );
        editor.open_draft("first.txt".into(), &row.repeat(ROWS as usize));
        self.schedule_tick(editor);
    }

    pub(super) fn indexed_tab_step(&self, editor: &mut Editor) -> Result<bool, String> {
        let first = editor.active;
        let second = first - 1;
        let small = first - 2;
        let source = editor.document().buffer.clone();
        let (top, extent) = inspect(editor)?;
        if top != 1 || !(ROWS - 100..ROWS).contains(&extent) {
            return Err(format!("Bad initial line range {top}, {extent}"));
        }
        editor.move_cursor(OFFSET + 6);
        editor.select(OFFSET..OFFSET + 6);
        editor.ui.editor.scroll(11_997, 0);
        let (row, _) = inspect(editor)?;
        if row != 11_997 {
            return Err(format!("Expected top line 11997, got {row}"));
        }
        let mut peak = 0.0_f64;
        let mut largest_return = 0.0_f64;
        for turn in 0..4 {
            let start = Instant::now();
            editor.activate(second);
            peak = peak.max(start.elapsed().as_secs_f64() * 1000.);
            if inspect(editor)? != (1, extent + EXTRA) || editor.cursor_position() != 0 {
                return Err(format!("Mismatched second tab viewport after pass {turn}"));
            }
            editor.activate(small);
            inspect(editor)?;
            if editor.document().buffer.text() != "small" || editor.cursor_position() != 0 {
                return Err("Large document state leaked into a note".into());
            }
            let returning = Instant::now();
            editor.activate(first);
            largest_return = largest_return.max(returning.elapsed().as_secs_f64() * 1000.);
            if inspect(editor)? != (row, extent)
                || editor.selection() != Some(OFFSET..OFFSET + 6)
                || editor.cursor_position() != OFFSET + 6
            {
                return Err(format!(
                    "Lost scroll, selection or caret on return {turn}: {:?}, {:?}, {}",
                    inspect(editor)?,
                    editor.selection(),
                    editor.cursor_position()
                ));
            }
        }
        editor.unselect();
        editor.ui.editor.insert("\nΔ\n");
        if inspect(editor)?.1 != extent + 2 {
            return Err("Duplicate or lost edit callback on a rebound editor".into());
        }
        editor.activate(second);
        source.replace(source.len()..source.len(), "line\n");
        if inspect(editor)?.1 != extent + EXTRA {
            return Err("A detached buffer still changed the live editor".into());
        }
        editor.activate(first);
        if inspect(editor)?.1 != extent + 3 {
            return Err("Rebinding missed a detached edit".into());
        }
        editor.action(Action::Undo);
        if inspect(editor)?.1 != extent + 2 {
            return Err("Undo after tab switch did not remove one row".into());
        }
        editor.action(Action::Redo);
        editor.activate(second);
        editor.activate(first);
        if inspect(editor)?.1 != extent + 3 {
            return Err("Redo after tab switch did not restore one row".into());
        }
        eprintln!(
            "PASS large tab switches kept viewport, selection, undo, redo and detached edits, peak handler {peak:.3} ms, peak return {largest_return:.3} ms"
        );
        // An insertion beyond the incremental budget must discard the old
        // count. The standard binding must recover the full line range.
        editor.activate(small);
        let stale = source.revision();
        source.replace(0..0, &"雪\n".repeat(2048));
        source.remember_newlines(stale, source.len() as usize, 1);
        editor.activate(first);
        if inspect(editor)?.1 != extent + 3 + 2048 {
            return Err("Used obsolete count after bulk edit".into());
        }
        editor.activate(small);
        editor.action(Action::ToggleWrap);
        let start = Instant::now();
        editor.activate(second);
        let switched = start.elapsed().as_secs_f64() * 1000.;
        inspect(editor)?;
        let rendered = start.elapsed().as_secs_f64() * 1000.;
        eprintln!("Wrapped switch {switched:.3} ms, through client bitmap {rendered:.3} ms");
        if !editor.ui.wrap_modes()[0] || editor.document().buffer.range(0..6) != "東京" {
            return Err("Wrapped rebind lost editor mode or text".into());
        }
        editor.action(Action::ToggleWrap);
        if inspect(editor)?.1 != extent + EXTRA {
            return Err("Turning off wrap left a wrong line count".into());
        }
        // The previous document has short lines. Exercise actual soft
        // breaks too, comparing a rebind with FLTK's in-place wrap toggle.
        let long = format!("東京{}\n", "abcd ".repeat(62));
        let rows = 16_384;
        if !editor.open_draft("long.txt".into(), &long.repeat(rows)) {
            return Err("Could not create the wrap fixture".into());
        }
        let wrapped = editor.active;
        let (_, unwrapped) = inspect(editor)?;
        editor.action(Action::ToggleWrap);
        let (_, expected) = inspect(editor)?;
        let y = |editor: &Editor, p| editor.ui.editor.position_to_xy(p).1;
        let next_row = y(editor, long.len() as i32) - y(editor, 0);
        if expected < 2 * unwrapped || next_row <= editor.editor_size {
            return Err(format!(
                "Long rows did not wrap: {unwrapped}, {expected}, {next_row}"
            ));
        }
        editor.activate(small);
        inspect(editor)?;
        let start = Instant::now();
        editor.activate(wrapped);
        let switched = start.elapsed().as_secs_f64() * 1000.;
        let (_, actual) = inspect(editor)?;
        let rendered = start.elapsed().as_secs_f64() * 1000.;
        if actual != expected || y(editor, long.len() as i32) - y(editor, 0) != next_row {
            return Err(format!(
                "Wrapped range changed after rebind: {expected} to {actual}"
            ));
        }
        eprintln!("Long wrapped switch {switched:.3} ms, through client bitmap {rendered:.3} ms");
        editor.move_cursor(6);
        editor.ui.editor.insert("\n");
        inspect(editor)?;
        if editor.document().buffer.range(0..8) != "東京\na" {
            return Err("Wrapped insert after switching went to the wrong row".into());
        }
        editor.action(Action::Undo);
        if inspect(editor)?.1 != expected || editor.document().buffer.range(0..7) != "東京a" {
            return Err("Undo lost the wrapped viewport or the edit".into());
        }
        // A scroll offset beyond the number of hard breaks must survive
        // the time between connection and the first displayed layout.
        editor.ui.editor.scroll(18_001, 0);
        let before = inspect(editor)?;
        let screen_row = editor.ui.editor.scroll_row();
        editor.activate(small);
        inspect(editor)?;
        editor.activate(wrapped);
        let after = inspect(editor)?;
        if before != after
            || screen_row <= rows as i32
            || screen_row != editor.ui.editor.scroll_row()
        {
            return Err(format!(
                "Wrapped scroll changed from {before:?} / {screen_row} to {after:?} / {}",
                editor.ui.editor.scroll_row()
            ));
        }
        eprintln!("PASS wrapped scroll beyond hard breaks");
        eprintln!("PASS bulk edit invalidation, wrapped range, row height and undo");
        Ok(true)
    }
}
