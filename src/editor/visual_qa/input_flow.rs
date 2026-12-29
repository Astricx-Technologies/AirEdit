//! Exercise actual attached editors without requesting a key window or
//! injecting any OS events. Only temporary fixture paths are ever saved.
use super::*;
use crate::indent::{Indent, Style};

const BEFORE: &str = "fn location() {\n    let city = 東京;\n}\n";
const AFTER: &str = "fn location() {\n    let city = दिल्ली;\n}\n";

impl Run {
    pub(super) fn check_paste_table(&mut self, editor: &mut Editor) -> Result<bool, String> {
        const NOTES: &str = "Trip notes\n\tConfirm bookings\n\tCheck train times\n\n";
        const TABLE: &str = "City\tNights\tRate\nKyoto\t3\t128\nTokyo\t2\t145";
        // Exercise the post-paste notification without replacing the user's clipboard.
        if self.review_step < 2 {
            let text = if self.review_step == 0 { NOTES } else { TABLE };
            let start = editor.document().buffer.len();
            editor.document().buffer.replace(start..start, text);
            editor.move_cursor(start + text.len() as i32);
            editor.handle(Message::Pasted(
                crate::multicursor::Origin::new(&editor.ui.editor, editor.ui.active_on_right()),
                start,
            ));
            if editor.lens.is_some() != (self.review_step == 1) {
                return Err("Expected a hint only for the spreadsheet paste".into());
            }
            self.review_step += 1;
            self.issued_at = Instant::now();
            return Ok(false);
        }
        if self.issued_at.elapsed() < Duration::from_millis(260) {
            return Ok(false);
        }
        if editor.document().buffer.text() != format!("{NOTES}{TABLE}") || editor.lens.is_none() {
            return Err("Missing table hint or changed pasted text".into());
        }
        capture_client(&mut editor.ui.window, &self.capture)?;
        eprintln!("PASS notes stayed quiet and the table hint preserved both pastes");
        Ok(true)
    }

    pub(super) fn start_compare_input(&mut self, editor: &mut Editor) -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        for (name, text, style, step) in [
            ("before.rs", BEFORE, Style::Spaces, 2),
            ("after.rs", AFTER, Style::Tabs, 4),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, text).map_err(|e| e.to_string())?;
            let loaded = crate::files::load(&path, None).map_err(|e| e.to_string())?;
            let doc = Document::loaded(editor.next_id(), loaded);
            doc.buffer.set_indent(Indent::new(style, step, step));
            editor.documents.push(doc);
        }
        self.scratch = Some(dir);
        let last = editor.documents.len() - 1;
        editor.activate(last);
        editor.compare_document(editor.documents[last - 1].id);
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(super) fn check_arrows(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let page = editor.document().id;
        let Some(view) = editor.pages.get(&page).and_then(|p| p.comparison.as_ref()) else {
            return Ok(false);
        };
        if !view.is_current() {
            return Ok(false);
        }
        if self.review_step == 0 {
            native::resize_gesture(&editor.ui.window, &view.editor(0), true, 110)?;
            self.review_step += 1;
            return Ok(false);
        }
        let stage = self.review_step - 1;
        if view.editor(0).w() != 672 || view.editor(1).w() != 452 {
            return Err(format!(
                "Wrong pane widths after drag at step {stage}: {}, {}",
                view.editor(0).w(),
                view.editor(1).w()
            ));
        }
        let source = view.source();
        let side = usize::from(stage >= 2);
        let originals = [BEFORE, AFTER];
        if stage % 2 == 0 {
            if view.qa_count() != 1
                || source.before.flat().unwrap() != BEFORE
                || source.after.flat().unwrap() != AFTER
            {
                return Err("Arrow undo failed to restore both panes".into());
            }
            if stage == 4 {
                eprintln!("PASS both transfers landed in the correct file after resizing");
                eprintln!("PASS AppKit left and right arrows, rediff and Undo in both panes");
                return Ok(true);
            }
            native::render(&editor.ui.window)?;
            native::click(&editor.ui.window, view.qa_arrow(side)?)?;
        } else {
            let expected = originals[1 - side];
            if source.before.flat().unwrap() != expected
                || source.after.flat().unwrap() != expected
                || view.qa_count() != 0
                || view.selected.get() != side
            {
                return Err(format!(
                    "Click on arrow {side} failed to copy the intended difference"
                ));
            }
            let undo = Message::CompareAction(page, source.ids[side], Action::Undo);
            drop(source);
            editor.handle(undo);
        }
        self.review_step += 1;
        Ok(false)
    }

    pub(super) fn check_compare_input(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let page = editor.document().id;
        let Some(view) = editor.pages.get(&page).and_then(|p| p.comparison.as_ref()) else {
            return Ok(false);
        };
        if !view.is_current() {
            return Ok(false);
        }
        let ids = view.source().ids;
        let [a, b] = ids.map(|id| {
            editor
                .documents
                .iter()
                .find(|d| d.id == id)
                .unwrap()
                .buffer
                .clone()
        });
        let mut left = view.editor(0);
        let mut right = view.editor(1);
        let quoted = BEFORE.replace("東京", "\"東京\"");
        if !self.tested_key {
            // No event-loop turns between the pane edits.
            left.set_insert_position(0);
            right.set_insert_position(0);
            view.qa_input(0, SmartInput::Tab(false))?;
            view.qa_input(1, SmartInput::Tab(false))?;
            if a.text() != format!("  {BEFORE}") || b.text() != format!("\t{AFTER}") {
                return Err("Indentation crossed between Compare sources".into());
            }
            view.qa_input(1, SmartInput::Tab(true))?;
            view.qa_input(0, SmartInput::Tab(true))?;
            if a.text() != BEFORE || b.text() != AFTER {
                return Err("Compare outdent failed".into());
            }
            let initial = b.indent();
            b.set_indent(Indent::new(Style::Tabs, 4, 8));
            right.set_insert_position(0);
            view.qa_input(1, SmartInput::Tab(false))?;
            view.qa_input(1, SmartInput::Tab(false))?;
            if a.text() != BEFORE
                || b.text() != format!("\t{AFTER}")
                || right.insert_position() != 1
            {
                return Err("Two half-stop indents did not form one tab in Compare".into());
            }
            view.qa_input(1, SmartInput::Tab(true))?;
            if b.text() != format!("    {AFTER}") {
                return Err("Compare lost the four-column step on outdent".into());
            }
            view.qa_input(1, SmartInput::Tab(true))?;
            b.set_indent(initial);
            if b.text() != AFTER {
                return Err("Compare retained a partial stop".into());
            }
            eprintln!("PASS Compare converted two partial stops to a tab and back");
            let start = BEFORE.find("東京").unwrap() as i32;
            a.select(start..start + "東京".len() as i32);
            view.qa_input(0, SmartInput::Delimiter('"'))?;
            let revision = a.revision();
            let pos = left.insert_position();
            view.qa_input(0, SmartInput::Delimiter('"'))?;
            if a.text() != quoted || a.revision() != revision || left.insert_position() != pos + 1 {
                return Err("Stepping over a closing quote created a second edit".into());
            }
            let start = AFTER.find("दिल्ली").unwrap() as i32;
            b.select(start..start + "दिल्ली".len() as i32);
            view.qa_input(1, SmartInput::Delimiter('"'))?;
            left.set_insert_position(15);
            view.qa_input(0, SmartInput::Newline)?;
            if !a.text().starts_with("fn location() {\n  \n")
                || b.text() != AFTER.replace("दिल्ली", "\"दिल्ली\"")
            {
                return Err("Compare newline or Unicode selection failed".into());
            }
            let undo = Message::CompareAction(page, ids[0], Action::Undo);
            view.selected.set(1);
            editor.handle(undo);
            if a.text() != quoted || b.text() == AFTER {
                return Err("Compare Undo followed focus to the wrong document".into());
            }
            editor.handle(Message::CompareAction(page, ids[0], Action::Save));
            self.tested_key = true;
            return Ok(false);
        }
        if !editor.saves.is_empty() {
            return Ok(false);
        }
        let dir = self.scratch.as_ref().unwrap().path();
        let read = |name| std::fs::read_to_string(dir.join(name)).map_err(|e| e.to_string());
        if read("before.rs")? != quoted
            || read("after.rs")? != AFTER
            || a.text() != quoted
            || b.text() == AFTER
        {
            return Err("Independent pane Save or refresh changed the wrong file".into());
        }
        eprintln!(
            "PASS interleaved edits, paired delimiters, separate tab stops, targeted Undo and Save"
        );
        Ok(true)
    }
}

impl Run {
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(super) fn compare_typing_burst(&self, editor: &mut Editor) -> Result<(), String> {
        // The Save fixture has finished and its image is on disk. Keep the
        // same two attached editors and add 100 similar file names to the strip.
        let page = editor.document().id;
        let view = editor.pages[&page].comparison.as_ref().unwrap();
        view.qa_headers()?;
        let ids = view.source().ids;
        let sources = ids.map(|id| editor.tab_index(id).unwrap());
        let panes = [view.editor(0), view.editor(1)];
        let tmp = self.scratch.as_ref().unwrap().path();
        for index in 0..100 {
            let mut doc = Document::untitled(editor.next_id(), "settings.rs".into(), "", false);
            doc.path = Some(tmp.join(format!("region-{index:03}/src/settings.rs")));
            editor.documents.push(doc);
        }
        editor.refresh_tabs();
        app::flush();
        let mut updates = Vec::new();
        let mut draws = Vec::new();
        for step in 0..88 {
            let side = step % 2;
            let buffer = &editor.documents[sources[side]].buffer;
            let start = Instant::now();
            let end = buffer.len();
            buffer.replace(
                end..end,
                if step % 10 < 2 {
                    "
"
                } else {
                    "a"
                },
            );
            panes[side].clone().set_insert_position(end + 1);
            editor.update();
            let update_ms = start.elapsed().as_secs_f64() * 1000.;
            app::flush();
            if step >= 8 {
                updates.push(update_ms);
                draws.push(start.elapsed().as_secs_f64() * 1000.);
            }
            let view = editor.pages[&page].comparison.as_ref().unwrap();
            view.qa_headers()?;
            for (index, id) in sources.into_iter().zip(ids) {
                let dirty = editor.documents[index].dirty();
                if !dirty || editor.ui.tab_info(index, id).map(|tab| tab.dirty) != Some(dirty) {
                    return Err(format!("Stale tab {id} during Compare input step {step}"));
                }
            }
        }
        updates.sort_by(f64::total_cmp);
        draws.sort_by(f64::total_cmp);
        eprintln!(
            "PASS Compare typing with 100 extra tabs, both dirty indicators and live positions"
        );
        eprintln!(
            "Compare input 80 buffer edits, p95 through update {:.3} ms, through flush {:.3} ms",
            updates[75], draws[75]
        );
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    fn check_split_restore(editor: &mut Editor) -> Result<(), String> {
        let first = editor.documents.len();
        let row = format!("東京 {}\n", "0123456789 ".repeat(24));
        let body = row.repeat(170);
        for name in ["first.txt", "second.txt"] {
            let id = editor.next_id();
            editor
                .documents
                .push(Document::untitled(id, name.into(), &body, false));
        }
        editor.activate(first + 1);
        editor.toggle_split();
        for close in [true, false] {
            app::flush();
            native::render(&editor.ui.window)?;
            let mut before = [(0, 0, 0); 2];
            for right in [false, true] {
                let mut pane = editor.ui.editor_at(right).clone();
                let top = if right { 88 } else { 40 };
                pane.set_insert_position((top + 4) * row.len() as i32 + 14);
                pane.scroll(top, if right { 93 } else { 42 });
            }
            app::flush();
            native::render(&editor.ui.window)?;
            for right in [false, true] {
                let pane = editor.ui.editor_at(right);
                let pos = (pane.insert_position(), pane.scroll_row(), pane.scroll_col());
                if pos.1 < 35 || pos.2 < 30 {
                    return Err(format!("Split did not scroll on both axes: {pos:?}"));
                }
                before[right as usize] = pos;
            }
            editor.handle(Message::ClosePane(close));
            app::flush();
            native::render(&editor.ui.window)?;
            let kept = &editor.ui.editor;
            let pos = (kept.insert_position(), kept.scroll_row(), kept.scroll_col());
            if pos != before[(!close) as usize] {
                return Err(format!(
                    "Close {close} moved retained pane: {pos:?}, started {before:?}"
                ));
            }
            editor.toggle_split();
            app::flush();
            native::render(&editor.ui.window)?;
            for right in [false, true] {
                let pane = editor.ui.editor_at(right);
                let pos = (pane.insert_position(), pane.scroll_row(), pane.scroll_col());
                if pos != before[(right == close) as usize] {
                    return Err(format!(
                        "Reopen after closing {close} moved pane {right}: {pos:?}, started {before:?}"
                    ));
                }
            }
        }
        editor.close_split();
        editor.activate(first - 1);
        editor.close(first + 1);
        editor.close(first);
        eprintln!(
            "PASS both split carets and horizontal and vertical scroll survive close and reopen"
        );
        Ok(())
    }

    pub(super) fn check_split_input(editor: &mut Editor) -> Result<(), String> {
        use SmartInput::{Delimiter, Newline, Tab};
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        Self::check_split_restore(editor)?;
        let javascript = "export function greet(name) {\n  return Hello;\n}\n";
        let rust = "fn greet() {\n    let language = English;\n}\n";
        editor.open_draft("greet.js".into(), javascript);
        let js = editor.document().buffer.clone();
        editor.open_draft("greet.rs".into(), rust);
        let rs = editor.document().buffer.clone();
        rs.set_indent(Indent::new(Style::Spaces, 4, 4));
        editor.toggle_split();
        let side = editor.ui.active_on_right();
        let stale = Buffer::attachment(editor.ui.editor_at(!side));
        if js.attached_to(editor.ui.editor_at(side)) || !js.attached_to(editor.ui.editor_at(!side))
        {
            return Err("Split editor showed the wrong file".into());
        }
        let english = rust.find("English").unwrap() as i32;
        let hello = javascript.find("Hello").unwrap() as i32;
        rs.select(english..english + 7);
        editor.ui.qa_input(side, Delimiter('"'))?;
        js.select(hello..hello + 5);
        editor.ui.qa_input(!side, Delimiter('`'))?;
        editor.handle(Message::SmartInput(stale, Newline));
        if js.text() != javascript.replace("Hello", "`Hello`")
            || rs.text() != rust.replace("English", "\"English\"")
        {
            return Err("Split editor lost input order or language rules".into());
        }

        let before = rs.text();
        let origin = Buffer::attachment(&editor.ui.editor);
        editor.set_multicursor(vec![0..0, 13..13], None);
        editor.handle(Message::SmartInput(origin, Tab(false)));
        if !rs.text().starts_with("    fn greet() {\n        let") {
            return Err(format!(
                "Multi-cursor indentation missed a row, got {:?}",
                rs.text()
            ));
        }
        editor.action(Action::Undo);
        if rs.text() != before {
            return Err("Multi-cursor indentation did not undo atomically".into());
        }
        editor.clear_multicursor();
        let count = editor.documents.len();
        for close in [true, false] {
            let retained = Buffer::attachment(editor.ui.editor_at(!close));
            editor.handle(Message::ClosePane(close));
            if editor.ui.split()
                || editor.documents.len() != count
                || Buffer::attachment(&editor.ui.editor) != retained
                || rs.text() != before
                || js.text() != javascript.replace("Hello", "`Hello`")
            {
                return Err("Closing a split detached the wrong document or lost edits".into());
            }
            editor.toggle_split();
        }
        editor.move_cursor(0);
        eprintln!("PASS closing either pane keeps both edited documents");
        eprintln!("PASS pane-specific input, stale event rejection and one-step multi-cursor Undo");
        Ok(())
    }
}

pub(super) fn check_tab_stops(editor: &mut Editor) -> Result<(), String> {
    let buffer = editor.document().buffer.clone();
    let original = buffer.text();
    let second = original
        .find('\n')
        .ok_or("Need a multiline test document")? as i32
        + 1;
    let rules = buffer.indent();
    buffer.set_indent(Indent::new(Style::Tabs, 4, 8));
    editor.set_multicursor(vec![0..0, second..second], None);
    editor.smart_input(SmartInput::Tab(false));
    let half = buffer.text();
    if !half.starts_with("    ") || !half[second as usize + 4..].starts_with("    ") {
        return Err("First indentation did not stop at four columns".into());
    }
    editor.smart_input(SmartInput::Tab(false));
    let last = second + 2;
    if buffer.text()
        != format!(
            "\t{}\t{}",
            &original[..second as usize],
            &original[second as usize..]
        )
        || editor.cursor_ranges() != vec![1..1, last..last]
    {
        return Err("Two indents did not form one tab per caret".into());
    }
    editor.action(Action::Undo);
    if buffer.text() != half {
        return Err("Undo skipped the intermediate four-column indent".into());
    }
    editor.action(Action::Undo);
    if buffer.text() != original {
        return Err("Undo did not restore both lines".into());
    }
    // The second caret must not take spaces away from the first one.
    buffer.replace(0..0, "    ");
    editor.set_multicursor(vec![0..0, 4..4], None);
    editor.smart_input(SmartInput::Tab(false));
    if buffer.text() != format!("        \t{original}")
        || editor.cursor_ranges() != vec![4..4, 9..9]
    {
        return Err("A hard stop consumed text between carets".into());
    }
    editor.action(Action::Undo);
    editor.action(Action::Undo);
    if buffer.text() != original {
        return Err("Same-line Tab undo lost original text".into());
    }
    buffer.set_indent(rules);
    editor.unselect();
    editor.move_cursor(0);
    eprintln!("PASS multiple carets, half stops, hard tabs and exact Undo");
    Ok(())
}

fn select_row(editor: &mut Editor, query: &str) {
    editor.ui.palette_input.set_value(query);
    editor.refresh_palette(true);
    editor.pick_palette(usize::MAX);
}

impl Run {
    pub(super) fn start_indent_picker(&mut self, editor: &mut Editor) -> Result<(), String> {
        check_tab_stops(editor)?;
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = dir.path().join("Controller.java");
        std::fs::write(&path, editor.document().buffer.text()).map_err(|e| e.to_string())?;
        std::fs::write(
            dir.path().join(".editorconfig"),
            "root=true\n[*.java]\nindent_style=space\nindent_size=4\ntab_width=8\n",
        )
        .map_err(|e| e.to_string())?;
        let loaded = crate::files::load_for_editing(&path, None, crate::files::MAX_EDIT_BYTES)
            .map_err(|e| e.to_string())?;
        let id = editor.next_id();
        editor.documents.push(Document::loaded(id, loaded));
        editor.activate(editor.documents.len() - 1);
        self.scratch = Some(dir);
        editor.move_cursor(7);
        editor.select(0..7);
        editor.action(Action::SelectIndentation);
        select_row(editor, "Change Tab Width");
        if !editor.ui.palette_input.visible_r() || !editor.ui.palette_input.value().is_empty() {
            return Err("Tab width submenu lost focus or kept the old query".into());
        }
        select_row(editor, "6 columns");
        if editor.document().buffer.indent() != Indent::new(Style::Spaces, 4, 6) {
            return Err("Changing only the width also changed the indent step".into());
        }
        editor.action(Action::SelectIndentation);
        select_row(editor, "Use Project Indentation");
        if !editor.style_pending {
            return Err("Use Project Indentation did not queue a read".into());
        }
        editor.action(Action::SelectTabWidth);
        select_row(editor, "3 columns");
        Ok(())
    }
    pub(super) fn check_indent_picker(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.style_pending {
            return Ok(false);
        }
        let doc = editor.document();
        if doc.buffer.revision() != 0
            || doc.dirty()
            || editor.selection() != Some(0..7)
            || editor.cursor_position() != 7
        {
            return Err(format!(
                "Indentation reflow changed text, caret or selection {:?} {:?}",
                editor.cursor_position(),
                editor.selection()
            ));
        }
        if !self.tested_key {
            if doc.buffer.indent() != Indent::new(Style::Spaces, 4, 3) {
                return Err("An old project response overrode a newer width".into());
            }
            self.tested_key = true;
            editor.action(Action::ProjectIndent);
            editor.action(Action::Commands);
            editor.ui.palette_input.set_value("Save");
            editor.refresh_palette(true);
            if !editor.style_pending {
                return Err("Project settings worker did not start".into());
            }
            return Ok(false);
        }
        if doc.buffer.indent() != Indent::new(Style::Spaces, 4, 8) {
            return Err("Project settings were not restored".into());
        }
        if self.review_step == 0 {
            if !editor.ui.palette_input.visible_r()
                || !editor.ui.palette_input.has_focus()
                || editor.ui.palette_input.value() != "Save"
            {
                return Err("Project settings interrupted a palette search".into());
            }
            editor.close_palette();
            editor.action(Action::SelectIndentation);
            self.issued_at = Instant::now();
            self.review_step = 1;
            return Ok(false);
        }
        if self.issued_at.elapsed() < Duration::from_millis(310) {
            return Ok(false);
        }
        if self.review_step == 1 {
            eprintln!(
                "PASS tab width picker, project refresh, stale choice, selection and search focus"
            );
            self.review_step += 1;
        }
        Ok(true)
    }
}
