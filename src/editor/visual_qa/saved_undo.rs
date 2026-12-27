//! Drive the editor's saved-state check across a large live edit gap.
use super::{Action, Document, Editor, Instant, Run, app, io};

const ROW: &str = "USD 2345 | Closed | 東京 | इतिहास | e\u{301} | Order shipped\n";
const ROWS: usize = (16 << 20) / ROW.len() + 1;

impl Run {
    pub(super) fn setup_saved_undo(&mut self, editor: &mut Editor) -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("Transactions.txt");
        std::fs::write(&file, ROW.repeat(ROWS))?;
        let data = crate::files::load(&file, None)?.with_original();
        let doc = Document::loaded(editor.next_id(), data);
        assert!(doc.saved_text.is_some());
        editor.set_theme(self.theme);
        editor.documents.push(doc);
        editor.activate(editor.documents.len() - 1);
        self.scratch = Some(dir);
        self.schedule_tick(editor);
        Ok(())
    }

    pub(super) fn check_saved_undo(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let at = (ROW.len() * (ROWS / 2)) as i32;
        let step = self.review_step;
        let buf = editor.document().buffer.clone();
        if step == 0 {
            editor.move_cursor(at);
            buf.replace(at..at + 3, "EUR");
            editor.update();
        } else {
            let undo = step % 2 == 1;
            let started = Instant::now();
            editor.action(if undo { Action::Undo } else { Action::Redo });
            editor.update();
            let action = started.elapsed();
            app::flush();
            eprintln!(
                "{} action {:.3} ms flush {:.3} ms",
                if undo { "Undo" } else { "Redo" },
                action.as_secs_f64() * 1000.,
                started.elapsed().as_secs_f64() * 1000.
            );
        }
        let edited = step % 2 == 0;
        if editor.document().dirty() != edited
            || buf.range(at..at + 3) != if edited { "EUR" } else { "USD" }
            || buf.len() as usize != ROW.len() * ROWS
        {
            return Err(format!("Save state or value incorrect at step {step}"));
        }
        let tab = editor
            .ui
            .tab_info(editor.active, editor.document().id)
            .ok_or("Missing saved file tab")?;
        use fltk::prelude::WidgetExt;
        let tooltip = editor
            .ui
            .qa_tab_button(editor.active)
            .and_then(|close| close.tooltip())
            .ok_or("Missing close hint")?;
        if tab.dirty != edited || tooltip.contains("unsaved changes") != edited {
            return Err(format!("Stale tab marker at step {step}"));
        }
        if matches!(step, 22 | 25) {
            Self::check_window_repaint(&editor.ui.window, "saved state", 0)?;
        }
        if step == 25 {
            let expected = ROW.repeat(ROWS);
            let start = Instant::now();
            let snapshot = buf.text();
            eprintln!(
                "Read {} bytes in {:.3} ms",
                snapshot.len(),
                start.elapsed().as_secs_f64() * 1000.
            );
            if snapshot != expected
                || std::fs::read(editor.document().path.as_ref().unwrap())
                    .map_err(|e| e.to_string())?
                    != expected.as_bytes()
            {
                return Err("Large Undo changed the document or saved file".into());
            }
            eprintln!(
                "PASS 13 Undo and 12 Redo actions with correct dirty state, unchanged disk and complete text"
            );
            check_gap_positions();
            check_replay_edges(editor, at)?;
            return Ok(true);
        }
        self.review_step += 1;
        Ok(false)
    }
}

// The toolkit's copying range getter is an independent reference for
// the fast reads, including ranges on either side of and across each edit.
fn check_gap_positions() {
    use crate::buffer::Buffer;
    let original = "one\n東京🇮🇳e\u{301}\tनमस्ते\nend";
    let edges: Vec<_> = original
        .char_indices()
        .map(|(i, _)| i)
        .chain([original.len()])
        .collect();
    let buf = Buffer::new("", true);
    assert!(buf.matches_text(""));
    assert_eq!(buf.text(), "");
    buf.set_text(original);
    for &gap in &edges {
        let pos = gap as i32;
        buf.replace(pos..pos, "test");
        let mut moved = original.to_owned();
        moved.insert_str(gap, "test");
        assert_eq!(buf.text(), moved);
        assert!(buf.matches_text(&moved));
        buf.replace(pos..pos + 4, "");
        assert_eq!(buf.text(), original);
        assert!(buf.matches_text(original));
        assert!(!buf.matches_text(&original.replace("one", "One")));
        assert!(!buf.matches_text(&original.replace("end", "END")));
        for &a in &edges {
            for &b in edges.iter().filter(|&&b| b >= a) {
                let range = a as i32..b as i32;
                let expected = &original[a..b];
                assert_eq!(buf.range(range.clone()), expected);
                assert!(buf.matches_range(range.clone(), expected));
                assert!(!buf.matches_range(range, "x"));
            }
        }
    }
    assert!(!buf.matches_range(5..5, "")); // inside 東
    assert!(!buf.matches_range(-1..2, "on"));
    assert!(!buf.matches_range(0..buf.len() + 1, original));
    assert!(!buf.matches_range(buf.len()..0, ""));
    eprintln!("PASS native byte comparisons across all UTF-8 boundaries and invalid ranges");
}

// A shortened row must erase the former tail. If the caret, selection or
// row count changed the same assertion exercises the full redraw fallback.
fn check_replay_edges(editor: &mut Editor, at: i32) -> Result<(), String> {
    let buf = editor.document().buffer.clone();
    for (label, old, new) in [
        ("longer row", "USD", "Currency / USD"),
        ("shorter row", "USD 2345 | ", ""),
        ("end of row", "", " · delivered"),
        ("new line", "USD", "EUR\nJPY"),
        ("moved caret", "USD", "CAD"),
        ("selection", "USD", "GBP"),
    ] {
        let start = if old.is_empty() {
            at + ROW.len() as i32 - 1
        } else {
            at
        };
        let end = start + old.len() as i32;
        let changed = start + new.len() as i32;
        let mut edited = ROW.to_owned();
        edited.replace_range((start - at) as usize..(end - at) as usize, new);
        buf.replace(start..end, new);
        editor.move_cursor(if label == "moved caret" {
            at - 1
        } else {
            changed
        });
        if label == "selection" {
            buf.select(at - 4..changed);
        }
        editor.update();
        app::flush();
        for dirty in [false, true, false] {
            editor.action(if dirty { Action::Redo } else { Action::Undo });
            editor.update();
            let expected = if dirty { edited.as_str() } else { ROW };
            if editor.document().dirty() != dirty
                || buf.range(at..at + expected.len() as i32) != expected
            {
                return Err(format!("Incorrect {label} replay, dirty={dirty}"));
            }
            Run::check_window_repaint(&editor.ui.window, label, 0)?;
        }
    }
    Ok(())
}
