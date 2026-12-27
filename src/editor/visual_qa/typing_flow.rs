//! Time the same input on parsed code and two large buffers. Deliver text to
//! this test window alone, independent of the user's foreground application.
use super::{Editor, Run, native};
use fltk::{app, enums::Damage, prelude::*};
use std::time::{Duration, Instant};

impl Run {
    pub(super) fn time_insertions(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.started.elapsed() < Duration::from_millis(450) {
            return Ok(false);
        }
        if !native::background() {
            return Err("Requires an inactive test window".into());
        }
        if matches!(self.state.as_str(), "typing-colors" | "typing-priority") {
            return self.check_tab_colors(editor);
        }
        if self.state == "typing-cache" {
            return self.check_parser_lifetime(editor);
        }
        if self.state == "typing-empty" {
            return self.check_empty_edits(editor);
        }
        if self.state.starts_with("typing-edge") {
            return verify_edges(editor);
        }
        if self.state.starts_with("typing-log") {
            Self::setup_panes(editor);
        } else if editor.syntax_timer
            || editor.syntax_again
            || editor.syntax_worker
            || editor.syntax_base.is_none()
        {
            return Ok(false);
        }
        editor.ui.editor.take_focus().map_err(|e| e.to_string())?;
        editor.update();
        app::flush();
        let window = &editor.ui.window.clone();
        native::check_inactive(native::native(window)?)?;
        native::render(window)?;
        let pos = editor.ui.editor.insert_position();
        let bytes = editor.document().buffer.len();
        let chars = ["a", "b", " ", "-", ">", " ", "=", "=", " ", "c"];
        let mut samples = Vec::with_capacity(40);
        let mut localized = 0;
        for i in 0..50 {
            let ch = chars[i % chars.len()];
            let start = Instant::now();
            if self.state.contains("-palette") {
                native::input_text(window, ch, false)?;
            } else {
                native::printable(window, ch)?;
            }
            let key = Instant::now();
            editor.update();
            let update = Instant::now();
            let damage = editor.ui.editor.damage_type();
            app::flush();
            let end = Instant::now();
            let caret = editor.ui.editor.insert_position();
            if caret != pos + i as i32 + 1
                || editor.document().buffer.len() != bytes + i as i32 + 1
                || editor.document().buffer.range(caret - 1..caret) != ch
            {
                return Err(format!(
                    "Missed {ch:?} at step {i}, caret {caret}, initial {pos}, size {} expected {}",
                    editor.document().buffer.len(),
                    bytes + i as i32 + 1
                ));
            }
            if i >= 10 {
                localized +=
                    usize::from(damage.contains(Damage::Scroll) && !damage.contains(Damage::All));
                samples.push([key - start, update - key, end - update, end - start]);
            }
        }
        for (i, phase) in ["input", "update", "flush", "total"].iter().enumerate() {
            samples.sort_by_key(|s| s[i]);
            let ms = |index: usize| samples[index][i].as_secs_f64() * 1000.;
            eprintln!(
                "{phase}: median {:.3} ms, p95 {:.3} ms, max {:.3} ms",
                ms(20),
                ms(37),
                ms(39)
            );
        }
        Self::check_repaint(editor, "text input")?;
        native::check_inactive(native::native(window)?)?;
        eprintln!(
            "PASS local typing on {bytes} bytes, {localized}/40 localized, 50 exact insertions and caret positions"
        );
        Ok(true)
    }
}

// Verify that a forced layout of the same text leaves the caret and both
// scrollbars exactly where the incremental keyboard path put them.
#[derive(Debug, PartialEq)]
struct Position {
    caret: i32,
    pixel: (i32, i32),
    scroll: [(f64, f64, f32); 2],
}

fn position(editor: &Editor) -> Result<Position, String> {
    let widget = &editor.ui.editor;
    let caret = widget.insert_position();
    let pixel = widget.position_to_xy(caret);
    let scroll = crate::appearance::text_scrollbars(widget)
        .ok_or("Missing editor scrollbars")?
        .map(|s| (s.value(), s.maximum(), s.slider_size()));
    Ok(Position {
        caret,
        pixel,
        scroll,
    })
}

fn verify_layout(editor: &mut Editor, step: &str) -> Result<Position, String> {
    editor.update();
    app::flush();
    let first = position(editor)?;
    let widget = &mut editor.ui.editor;
    widget.show_insert_position();
    widget.redraw();
    app::flush();
    let full = position(editor)?;
    if first != full {
        return Err(format!(
            "{step} moved the caret or scrollbar during forced layout: {first:?} -> {full:?}"
        ));
    }
    Ok(first)
}

fn verify_edges(editor: &mut Editor) -> Result<bool, String> {
    use crate::actions::Action;
    let window = &editor.ui.window.clone();
    native::check_inactive(native::native(window)?)?;
    editor.open_draft("Layout.txt".into(), &"a\n".repeat(80));
    editor.move_cursor(1);
    editor.ui.editor.take_focus().map_err(|e| e.to_string())?;
    let initial = verify_layout(editor, "initial")?;
    let pane = &editor.ui.editor;
    let pitch = initial.pixel.0 - pane.position_to_xy(0).0;
    let width = pane.w() - pane.linenumber_width();
    if pitch <= 0 || pitch > width {
        return Err(format!("Invalid font pitch {pitch}/{width}"));
    }
    let window_edge = pane.x() + pane.w();
    let mut crossed = false;
    let mut last = initial;
    for i in 0..(2 * width / pitch) {
        if i % 2 == 0 {
            native::input_text(window, "x", false)?;
        } else {
            native::printable(window, "x")?;
        }
        let result = verify_layout(editor, "growing horizontal range")?;
        if result.caret != last.caret + 1 || result.pixel.0 > window_edge || result.pixel.0 <= 0 {
            return Err(format!("Invalid insertion {i}: {result:?}"));
        }
        if result.scroll[0].0 > 0. {
            if crossed {
                break;
            }
            eprintln!("PASS horizontal scroll at column {}", result.caret + 1);
            crossed = true;
        }
        last = result;
    }
    if !crossed {
        return Err("Test did not reach horizontal overflow".into());
    }
    Run::check_repaint(editor, "horizontal edge")?;

    // Replace the wide row, shrink the range, then exercise a live marked
    // string and a committed grapheme sequence with a non-ASCII prefix.
    let row = editor.document().buffer.line_range(0);
    editor.select(row);
    editor.update();
    app::flush();
    native::input_text(window, "z", false)?;
    let reset = verify_layout(editor, "selection replacement")?;
    if reset.scroll[0].0 != 0.
        || reset.scroll[0].1 != 0.
        || !editor.document().buffer.text().starts_with("z\n")
    {
        return Err(format!(
            "Stale horizontal scroll after replacement: {reset:?}"
        ));
    }
    let before = editor.document().buffer.text();
    native::input_text(window, "とう", true)?;
    app::flush();
    if before != editor.document().buffer.text() {
        return Err("Marked text edited the document".into());
    }
    let international = "東京 क्ष 👩🏽‍💻 مرحبا";
    native::input_text(window, international, false)?;
    verify_layout(editor, "commit marked text")?;
    native::printable(window, "!")?;
    verify_layout(editor, "after composition")?;
    let prefix = format!("z{international}!");
    if !editor.document().buffer.text().starts_with(&prefix) {
        return Err("Composed prefix changed".into());
    }
    Run::check_repaint(editor, "composition")?;

    editor.action(Action::ToggleWrap);
    if !editor.ui.wrap_modes()[0] {
        return Err("Wrap was not enabled".into());
    }
    verify_layout(editor, "wrap")?;
    let mut wrapped = false;
    let y0 = position(editor)?.pixel.1;
    for _ in 0..(2 * width / pitch) {
        native::input_text(window, "a", false)?;
        let current = verify_layout(editor, "wrap boundary")?;
        if current.pixel.1 > y0 {
            wrapped = true;
            break;
        }
    }
    if !wrapped {
        return Err("Row did not wrap".into());
    }
    Run::check_repaint(editor, "wrap boundary")?;
    native::check_inactive(native::native(window)?)?;
    eprintln!(
        "PASS local typing across horizontal edge, selection replacement, composition and wrapping"
    );
    Ok(true)
}

impl Run {
    // Sample the first colored flush after opening a tab, including when an
    // edit timer from a previous document and a superseded parse are pending.
    fn check_tab_colors(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.review_step != 0 {
            let Some((id, language, revision, styles)) = &editor.syntax_base else {
                if self.issued_at.elapsed() > Duration::from_secs(3) {
                    return Err("Visible tab did not receive syntax".into());
                }
                return Ok(false);
            };
            let doc = editor.document();
            if *id != doc.id
                || *revision != doc.buffer.revision()
                || language != doc.language()
                || styles.len() != doc.buffer.len() as usize
                || styles.iter().all(|&c| c == crate::syntax::NORMAL)
            {
                return Err("Wrong syntax after switching with a pending edit".into());
            }
            if self.review_step == 2
                && (styles.get(..6) != Some(b"BBBBBB")
                    || styles.get(7..12) != Some(b"AAAAA")
                    || styles.get(13..17) != Some(b"BBBB"))
            {
                return Err("The SQL tab lost its keyword or identifier colors".into());
            }
            if self.review_step == 4 {
                if self.issued_at.elapsed() > Duration::from_secs(10) {
                    return Err("Background parse never settled".into());
                }
                if editor.syntax_worker
                    || editor.syntax_again
                    || editor.syntax_timer
                    || self.issued_at.elapsed() < Duration::from_millis(250)
                {
                    return Ok(false);
                }
                Self::check_repaint(editor, "settled tab colors")?;
                eprintln!(
                    "PASS current language and revision after a pending edit and fast switches"
                );
                return Ok(true);
            }
            app::flush();
            eprintln!(
                "First colored flush for {} {:.2} ms",
                language,
                self.issued_at.elapsed().as_secs_f64() * 1000.
            );
        }
        self.issued_at = Instant::now();
        match self.review_step {
            0 => {
                if self.state == "typing-priority" {
                    if editor.syntax_worker || editor.syntax_again || editor.syntax_timer {
                        return Ok(false);
                    }
                    let source =
                        "    private final String label = getLabel(4); // price\n".repeat(600);
                    if !editor.open_draft("Plans.java".into(), &source) || !editor.syntax_worker {
                        return Err("Large Java tab did not start a parse".into());
                    }
                    self.issued_at = Instant::now();
                }
                editor.open_draft("Cost.rs".into(), "fn cost() -> usize { 42 }\n");
            }
            1 => {
                editor.ui.editor.insert(" ");
                editor.update();
                editor.open_draft("Prices.sql".into(), "SELECT price FROM plans;\n");
            }
            2 => {
                editor.open_draft("Short.rs".into(), "fn other() {}\n");
                editor.open_draft("Final.json".into(), "{\"total\":42}\n");
            }
            _ => {}
        }
        if self.review_step < 3 && (editor.syntax_timer || !editor.syntax_worker) {
            return Err("New tab waited for the typing timer".into());
        }
        self.review_step += 1;
        Ok(false)
    }

    // Clear a styled buffer while its timer is pending, then test the
    // other direction with that timer landing on an empty split pane.
    fn check_empty_edits(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.syntax_timer || editor.syntax_worker || editor.syntax_again {
            return Ok(false);
        }
        native::check_inactive(native::native(&editor.ui.window)?)?;
        match self.review_step {
            0 => {
                if editor.folding.display().markers.is_empty() {
                    return Err("Expected a Rust fold before clearing".into());
                }
                editor.ui.editor.insert(" ");
                editor.update();
                if !editor.syntax_timer {
                    return Err("Edit did not queue a highlight".into());
                }
                let buf = &editor.document().buffer;
                buf.replace(0..buf.len(), "");
                editor.update();
                if editor.syntax_base.is_some()
                    || !editor.folding.display().markers.is_empty()
                    || editor.styles.len() != 0
                {
                    return Err("Cleared editor retained syntax or folds".into());
                }
                Self::check_repaint(editor, "clearing a styled document")?;
            }
            1 => {
                Self::check_repaint(editor, "expired syntax timer")?;
                editor.ui.editor.insert("fn next() {\n    load();\n}\n");
                editor.update();
                editor.open_draft("Second.rs".into(), "");
                editor.toggle_split();
                editor.update();
                if !editor.ui.split() || editor.document().buffer.len() != 0 {
                    return Err("Expected an empty active split".into());
                }
            }
            2 => {
                Self::check_repaint(editor, "empty split beside edited Rust")?;
                editor.ui.editor.insert("fn current() {\n    run();\n}\n");
                editor.update();
            }
            _ => {
                if !editor.qa_both_panes_styled() || editor.folding.display().markers.is_empty() {
                    return Err("Typing into a blank split lost syntax or folds".into());
                }
                Self::check_repaint(editor, "typing into the empty split")?;
                eprintln!("PASS local typing after clearing, switching and refilling a split");
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }

    // A compact array can have a much larger parse tree than source text.
    // Sample settled windows without allocating any screenshot bitmaps.
    fn check_parser_lifetime(&mut self, editor: &mut Editor) -> Result<bool, String> {
        native::check_inactive(native::native(&editor.ui.window)?)?;
        if editor.syntax_timer
            || editor.syntax_worker
            || editor.syntax_again
            || self.issued_at.elapsed() < Duration::from_millis(1900)
        {
            return Ok(false);
        }
        match self.review_step {
            0 => {
                native::log_peak_rss("before JSON");
                let text = format!("[\n{}[]\n]", "[0,1,2,3,4,5,6,7,8,9],\n".repeat(10000));
                let id = editor.next_id();
                editor.documents.push(super::Document::untitled(
                    id,
                    "Dense.json".into(),
                    &text,
                    false,
                ));
                editor.activate(editor.documents.len() - 1);
            }
            1 => {
                let Some((id, lang, _, styles)) = &editor.syntax_base else {
                    return Err("No syntax for dense JSON".into());
                };
                if *id != editor.document().id
                    || lang != "JSON"
                    || styles.iter().filter(|&&c| c == b'F').count() != 100_000
                {
                    return Err("Incorrect highlight coverage for dense JSON".into());
                }
                native::log_peak_rss("parsed JSON");
                editor.close(editor.active);
            }
            _ => {
                if editor.document().name != "Keep.txt"
                    || editor.documents.iter().any(|d| d.name == "Dense.json")
                {
                    return Err("Failed to close the large syntax fixture".into());
                }
                native::log_peak_rss("closed JSON");
                eprintln!("PASS local typing fixture closed after styling 100000 numbers");
                return Ok(true);
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}
