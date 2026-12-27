//! Exercise the mounted JSON workbench, without dispatching system input.
use super::{Action, Editor, Run, native};
use crate::workbench::JsonPad;
use fltk::prelude::*;

const SAMPLE: &str = "{\n  \"📦\":\"東京\",\n  \"text\":\"नमस्ते\"\n}";

const RAW: &str = r#"{"key":"東京"}"#;
const NEWER: &str = r#"{"key":"newer"}"#;

fn pad(editor: &Editor) -> &JsonPad {
    editor.pages[&editor.document().id]
        .json_pad
        .as_ref()
        .unwrap()
}

// Grab near the far end of the thumb. With FLTK's proportional minimum
// this was a track click and the subsequent drag did nothing.
fn check_thumb(editor: &Editor, across: bool) -> Result<(), String> {
    use objc2_app_kit::NSEventType as Mouse;
    let win = &editor.ui.window;
    let pane = pad(editor).pane(0);
    let bars = crate::appearance::text_scrollbars(&pane).ok_or("Missing scrollbars")?;
    let bar = &bars[usize::from(!across)];
    let (length, width) = if across {
        (bar.w(), bar.h())
    } else {
        (bar.h(), bar.w())
    };
    let track = length - 2 * width;
    let offset = |delta| {
        if across {
            (bar.x() + width + delta, bar.y() + width / 2)
        } else {
            (bar.x() + width / 2, bar.y() + width + delta)
        }
    };
    let span = bar.maximum() - bar.minimum();
    let ratio = f64::from(bar.slider_size());
    let page = span * ratio / (1.0 - ratio);
    if !bar.visible()
        || span <= 0.0
        || bar.value() != bar.minimum()
        || track < 100
        || ratio * f64::from(track) >= 15.0
    {
        return Err(format!(
            "Expected a long document, got {span} at {} on {track} pt",
            bar.value()
        ));
    }
    native::client_pointer(win, offset(18), Mouse::LeftMouseDown, 1)?;
    native::render(win)?;
    let pressed = bar.value();
    native::drag_rail(bar, offset(18 + track / 3))?;
    native::render(win)?;
    let dragged = (bar.value() - bar.minimum()) / span;
    native::drag_rail(bar, offset(0))?;
    native::client_pointer(win, offset(0), Mouse::LeftMouseUp, 1)?;
    native::render(win)?;
    if pressed != bar.minimum() || !(0.32..0.37).contains(&dragged) || bar.value() != bar.minimum()
    {
        return Err(format!(
            "Thumb across={across}, press {pressed}, drag {dragged}, return {}",
            bar.value()
        ));
    }
    native::click(win, offset(track / 2))?;
    native::render(win)?;
    let moved = bar.value() - bar.minimum();
    if (moved - page).abs() > 1.1 {
        return Err(format!(
            "Scroll track moved {moved} instead of a page ({page})"
        ));
    }
    eprintln!("PASS thumb across={across} drag {dragged:.3} page {moved} of {span}");
    Ok(())
}

fn check_cluster_motion(model: &JsonPad) -> Result<(), String> {
    use crate::buffer::Buffer;
    use fltk::enums::Key;
    for (side, buffer) in [&model.input, &model.output].into_iter().enumerate() {
        let mut pane = model.pane(side);
        let before = buffer.text();
        let start = before.find("स्ते").ok_or("Missing Hindi in JSON")? as i32;
        let end = start + "स्ते".len() as i32;
        pane.set_insert_position(start);
        if !Buffer::cluster_action(&mut pane, Key::Right, true, side == 1)
            || pane.insert_position() != end
            || buffer.selection() != Some(start..end)
            || !Buffer::cluster_action(&mut pane, Key::Left, false, side == 1)
            || pane.insert_position() != start
            || buffer.selection().is_some()
        {
            return Err(format!("JSON pane {side} lost a conjunct"));
        }
        if !Buffer::cluster_action(&mut pane, Key::Delete, false, side == 1) {
            return Err(format!("JSON pane {side} deferred deletion to FLTK"));
        }
        if side == 0
            && (buffer.text() != before.replacen("स्ते", "", 1) || buffer.undo(false).is_none())
        {
            return Err("JSON deletion or Undo split Hindi input".into());
        }
        if before != buffer.text() {
            return Err(format!("JSON pane {side} changed unexpectedly"));
        }
        pane.set_insert_position(0);
    }
    eprintln!("PASS JSON conjunct selection, input Undo and read-only output");
    Ok(())
}

fn check_recovery(editor: &mut Editor) -> Result<(), String> {
    use crate::{document::Document, session::Storage};
    let folder = tempfile::tempdir().map_err(|e| e.to_string())?;
    let original = editor.storage.take();
    editor.storage = Some(Storage::open_in(folder.path().into()).map_err(|e| e.to_string())?);
    let excluded = editor.recovery_snapshot().tabs.len();
    if editor.preferences.recover_json.get() || editor.in_session(editor.document()) {
        return Err("Default JSON recovery leaked input".into());
    }
    editor.action(Action::ToggleJsonRecovery);
    let mut batch = super::super::recovery::Batch::default();
    let snapshot = batch
        .advance(editor)
        .map_err(|e| e.to_string())?
        .ok_or("Small JSON checkpoint did not finish")?;
    let storage = editor.storage.as_ref().unwrap();
    storage.save(&snapshot).map_err(|e| e.to_string())?;
    let mut session = storage.load().map_err(|e| e.to_string())?;
    if !session.recover_json || session.tabs.len() != excluded + 1 || session.active != excluded {
        return Err("Recovery preference, active draft or tab count lost".into());
    }
    let recovered =
        Document::recover(0, session.tabs.remove(session.active)).map_err(|e| e.to_string())?;
    if !recovered.dirty()
        || recovered.read_only
        || recovered.path.is_some()
        || recovered.cursor != pad(editor).input_cursor()
        || recovered.language() != "JSON"
        || recovered.buffer.text() != pad(editor).input.text()
    {
        return Err("Recovered JSON input lost edits, language, caret or independence".into());
    }
    editor.action(Action::ToggleJsonRecovery);
    if editor.in_session(editor.document()) || editor.recovery_snapshot().tabs.len() != excluded {
        return Err("Disabling JSON recovery kept the input".into());
    }
    editor.storage = original;
    Ok(())
}

fn focus(editor: &Editor, side: usize, position: &str) -> Result<(), String> {
    let current = pad(editor);
    let pane = current.pane(side);
    if !pane.has_focus() || current.selected() != side || editor.ui.qa_position_label() != position
    {
        return Err(format!(
            "Expected focus {side}, {position}. Saw {}, {}, {}",
            pane.has_focus(),
            current.selected(),
            editor.ui.qa_position_label()
        ));
    }
    super::super::accessibility::qa_label(
        editor,
        ["Input, JSON Tools", "Output, read only, JSON Tools"][side],
    )
}

impl Run {
    pub(super) fn setup_json_workflow(&self, editor: &mut Editor) {
        editor.set_theme(self.theme);
        editor.open_draft("sample.json".into(), SAMPLE);
        self.schedule_tick(editor);
    }

    fn export_json(&self, editor: &mut Editor, side: usize, name: &str) -> Result<(), String> {
        let path = self.scratch.as_ref().unwrap().path().join(name);
        if pad(editor).selected() != side
            || !editor.save_destination(editor.active, path, super::super::saving::After::Stay)
        {
            return Err(format!("Failed to start export of {name}"));
        }
        Ok(())
    }

    fn saved_json(&self, name: &str) -> Result<String, String> {
        std::fs::read_to_string(self.scratch.as_ref().unwrap().path().join(name))
            .map_err(|e| e.to_string())
    }

    pub(super) fn json_position(&mut self, editor: &mut Editor) -> Result<bool, String> {
        editor.update();
        let window = editor.ui.window.clone();
        native::render(&window)?;
        if self.review_step == 0 {
            editor.action(Action::JsonTools);
            let rows = (10000..11500)
                .map(|id| format!(r#"{{"order":{id},"city":"東京","price":52}}"#))
                .collect::<Vec<_>>();
            pad(editor)
                .input
                .set_text(format!("[\n{}\n]", rows.join(",\n")));
            editor.update();
            self.review_step = 1;
            return Ok(false);
        }
        let p = pad(editor);
        let (copy, status, busy) = p.qa_status();
        if busy {
            return Ok(false);
        }
        let mut right = p.pane(1);
        if self.review_step == 3 {
            if copy
                || p.can_export_output()
                || p.output.len() != 0
                || !status.contains("line")
                || !right.active()
            {
                return Err(format!(
                    "Invalid JSON kept an old preview or missed the error: {status}"
                ));
            }
            p.input.replace(0..1, "");
            editor.update();
            self.review_step += 1;
            return Ok(false);
        }
        if !copy || !p.can_export_output() || !right.active() {
            return Err(format!("Missing current JSON result: {status}"));
        }
        if self.review_step == 1 {
            let at = p.output.text().find("10500").ok_or("Missing order")? as i32;
            right.set_insert_position(at);
            crate::motion::scroll_at(&mut right, 2498, 0, 4);
            native::capture(&window, &self.capture.with_extension("before.ppm"))?;
            eprintln!(
                "Before edit row {} offset {} caret {}",
                right.scroll_row(),
                crate::motion::offset(&right),
                at
            );
            let price = p.input.text().find("52}").ok_or("Missing first price")? as i32;
            p.input.replace(price..price, "1");
            editor.update();
            let p = pad(editor);
            let (copy, status, busy) = p.qa_status();
            native::capture(&window, &self.capture.with_extension("pending.ppm"))?;
            eprintln!(
                "Pending row {} offset {} output {} bytes, copy {} locked {}, {}",
                right.scroll_row(),
                crate::motion::offset(&right),
                p.output.len(),
                copy,
                p.showing_previous(),
                status
            );
            if copy
                || p.can_export_output()
                || !busy
                || !p.showing_previous()
                || right.take_focus().is_ok()
                || right.has_focus()
            {
                return Err("The old preview could still be focused or exported".into());
            }
        } else if self.review_step == 2 {
            native::capture(&window, &self.capture.with_extension("after.ppm"))?;
            let at = p
                .output
                .text()
                .find("10500")
                .ok_or("Lost unchanged order")? as i32;
            eprintln!(
                "After edit row {} offset {} caret {} expected {}",
                right.scroll_row(),
                crate::motion::offset(&right),
                right.insert_position(),
                at
            );
            if p.showing_previous()
                || right.scroll_row() != 2498
                || crate::motion::offset(&right) != 4
                || right.insert_position() != at
                || !p.output.text().contains("\"price\": 152")
            {
                return Err("Updating a price moved the reader or lost the edit".into());
            }
            p.input.replace(0..0, "!");
            editor.update();
        } else if self.review_step == 4 {
            let at = p
                .output
                .text()
                .find("10500")
                .ok_or("Failed to repair the order")? as i32;
            eprintln!(
                "Repaired row {} offset {} caret {} expected {}",
                right.scroll_row(),
                crate::motion::offset(&right),
                right.insert_position(),
                at
            );
            if right.scroll_row() != 2498
                || crate::motion::offset(&right) != 4
                || right.insert_position() != at
                || p.showing_previous()
            {
                return Err("Repairing a temporary JSON error lost the reading position".into());
            }
            native::capture(&window, &self.capture)?;
            editor.set_editor_size(18);
        } else {
            for side in 0..2 {
                let pane = p.pane(side);
                fltk::draw::set_font(pane.text_font(), pane.linenumber_size());
                let needed = fltk::draw::width("8888  ").ceil() as i32 + 6;
                if pane.text_size() != 18 || pane.linenumber_width() < needed {
                    return Err(format!(
                        "Pane {side} needs {needed} pt for four digits, found {} at size {}",
                        pane.linenumber_width(),
                        pane.text_size()
                    ));
                }
            }
            native::capture(&window, &self.capture.with_extension("large.ppm"))?;
            if native::background() {
                check_thumb(editor, false)?;
            }
            p.input.set_text(format!("[{}1]", "0,".repeat(4000)));
            editor.update();
            let next = pad(editor);
            if next.output.len() != 0 || next.can_export_output() || next.showing_previous() {
                return Err("A new document retained the previous result".into());
            }
            if native::background() {
                editor.action(Action::ToggleWrap);
                editor.update();
                native::render(&window)?;
                check_thumb(editor, true)?;
            }
            eprintln!("PASS JSON preview held its position, rejected invalid input and recovered");
            return Ok(true);
        }
        self.review_step += 1;
        Ok(false)
    }

    pub(super) fn json_colors(&mut self, editor: &mut Editor) -> Result<bool, String> {
        editor.update();
        native::render(&editor.ui.window)?;
        if self.review_step == 0 {
            editor.action(Action::JsonTools);
            let mut source = String::from("[\n");
            for id in 10000..17000 {
                use std::fmt::Write;
                writeln!(
                    source,
                    r#"  {{"order":{id},"city":"東京","price":1.25e+2,"paid":true}},"#
                )
                .unwrap();
            }
            source.push_str("  {\"total\":7000}\n]");
            pad(editor).input.set_text(source);
            editor.update();
            self.review_step = 1;
            return Ok(false);
        }
        let model = pad(editor);
        let (copy, status, busy) = model.qa_status();
        if busy {
            return Ok(false);
        }
        if !copy || !status.starts_with("Valid JSON") {
            return Err(format!("Large JSON preview not available: {status}"));
        }
        let styles = model.qa_styles();
        for (side, buffer) in [&model.input, &model.output].into_iter().enumerate() {
            if buffer.len() as usize <= crate::syntax::MAX_STYLED_BYTES
                || buffer.len() != styles[side].len()
            {
                return Err(format!(
                    "Large JSON pane {side} has {} styles for {} bytes",
                    styles[side].len(),
                    buffer.len()
                ));
            }
            let source = buffer.text();
            for (token, tone) in [
                ("\"city\"", b'C'),
                ("東京", b'H'),
                ("1.25e+2", b'F'),
                ("true", b'F'),
            ] {
                for at in [source.find(token), source.rfind(token)] {
                    let start = at.ok_or("Missing order field")? as i32;
                    if !styles[side]
                        .range(start..start + token.len() as i32)
                        .bytes()
                        .all(|v| v == tone)
                    {
                        return Err(format!("Wrong color for {token} in pane {side} at {start}"));
                    }
                }
            }
            if self.review_step == 2 && !source.contains("1.025e+2") {
                return Err("The preview ignored a price edit".into());
            }
        }
        if self.review_step == 1 {
            let at = model.input.text().find("1.25e+2").unwrap() as i32 + 2;
            model.input.replace(at..at, "0");
            editor.update();
            let model = pad(editor);
            let (copy, _, busy) = model.qa_status();
            let styles = model.qa_styles()[0];
            let price = model.input.text().rfind("1.25e+2").unwrap() as i32;
            if copy
                || !busy
                || model.can_export_output()
                || !model.showing_previous()
                || model.output.len() == 0
                || styles.len() != model.input.len()
                || styles.range(price..price + 7) != "FFFFFFF"
            {
                return Err("Pending edit lost input colors or enabled stale output".into());
            }
            self.review_step = 2;
            return Ok(false);
        }
        let first_row_height = |p: &JsonPad| {
            let pane = p.pane(0);
            let y = |line| pane.position_to_xy(p.input.start_of_line(line)).1;
            (y(2) - y(1), y(1) - y(0))
        };
        let (height, pitch) = first_row_height(model);
        if height != pitch || pitch <= 0 {
            return Err(format!(
                "Large input broke a record over multiple rows ({height}, {pitch})"
            ));
        }
        let global = editor.word_wrap;
        let revision = (model.input.revision(), model.output.revision());
        let pane = model.pane(0);
        let end = model.input.start_of_line(2) - 1;
        let mut wheel = crate::motion::Wheel::default();
        let across = |points, wheel: &mut crate::motion::Wheel| -> Result<i32, String> {
            if !wheel.scroll_across(&pane, points) {
                return Err("JSON input did not accept a horizontal scroll".into());
            }
            native::render(&editor.ui.window)?;
            Ok(pane.position_to_xy(end).0)
        };
        let initial = pane.position_to_xy(end).0;
        let right = across(100., &mut wheel)?;
        if right >= initial || right > pane.x() + pane.w() || across(-100., &mut wheel)? != initial
        {
            return Err(format!(
                "Horizontal scroll did not reach the comma and return from {initial} to {right}"
            ));
        }
        native::capture(&editor.ui.window, &self.capture)?;
        for wrapped in [true, false] {
            editor.action(Action::ToggleWrap);
            editor.update();
            native::render(&editor.ui.window)?;
            let p = pad(editor);
            let (height, pitch) = first_row_height(p);
            if editor.word_wrap != global
                || (height > pitch) != wrapped
                || (p.input.revision(), p.output.revision()) != revision
                || !p.can_export_output()
            {
                return Err(format!(
                    "JSON wrap {wrapped} changed a setting or preview, height {height} pitch {pitch}"
                ));
            }
        }
        let model = pad(editor);
        eprintln!("PASS switching JSON wrap leaves the preview and document settings intact");
        eprintln!(
            "PASS JSON styles in both large panes and during a pending edit, {} input and {} output bytes",
            model.input.len(),
            model.output.len()
        );
        Ok(true)
    }

    pub(super) fn json_workflow(&mut self, editor: &mut Editor) -> Result<bool, String> {
        editor.update();
        native::render(&editor.ui.window)?;
        if !editor.saves.is_empty() {
            return Ok(false);
        }
        match self.review_step {
            0 => {
                editor.action(Action::JsonTools);
                editor.update();
                native::render(&editor.ui.window)?;
                focus(editor, 0, "Ln 1, Col 1")?;
                check_cluster_motion(pad(editor))?;
                let mut input = pad(editor).pane(0);
                input.set_insert_position(2);
                editor.update();
                focus(editor, 0, "Ln 2, Col 1")?;
                editor.action(Action::NextPane);
                editor.update();
                focus(editor, 1, "Ln 1, Col 1")?;
                let mut output = pad(editor).pane(1);
                output.set_insert_position(3);
                editor.update();
                focus(editor, 1, "Ln 2, Col 2")?;
                editor.action(Action::Tool(crate::tools::Tool::JsonValidate));
                if output.insert_position() != 3 {
                    return Err("Validate moved the output caret".into());
                }
                editor.action(Action::PreviousPane);
                editor.update();
                focus(editor, 0, "Ln 2, Col 1")?;
                input.insert("!");
                editor.update();
                let (copy, label, _) = pad(editor).qa_status();
                if !editor.tab_dirty
                    || copy
                    || !label.contains("line")
                    || pad(editor).output.len() != 0
                {
                    return Err(format!(
                        "Missing dirty dot or stale JSON output: {copy} {label}"
                    ));
                }
                check_recovery(editor)?;
                editor.action(Action::Undo);
                editor.update();
                if editor.tab_dirty
                    || pad(editor).input.text() != SAMPLE
                    || !pad(editor).qa_status().0
                {
                    return Err("Undo did not restore valid input or remove the dirty dot".into());
                }
                editor.action(Action::Redo);
                editor.update();
                if !editor.tab_dirty || pad(editor).qa_status().0 {
                    return Err("Redo kept stale output".into());
                }
                editor.action(Action::Undo);
                editor.set_editor_size(18);
                editor.action(Action::LineSpacing(6));
                eprintln!(
                    "PASS JSON pane focus, accessible labels, cursor status, validation, undo, redo and dirty tab"
                );
            }
            1 => {
                for side in 0..2 {
                    let pane = pad(editor).pane(side);
                    let height = pane.position_to_xy(2).1 - pane.position_to_xy(0).1;
                    if pane.text_size() != 18
                        || height != crate::appearance::row_geometry(&pane, 6).0
                    {
                        return Err(format!(
                            "JSON pane {side} metrics: {}, {height}",
                            pane.text_size()
                        ));
                    }
                }
                let input = pad(editor).input.clone();
                input.set_text(format!("[{}0]", "1,".repeat(400_000)));
                editor.update();
                if pad(editor).qa_status().0
                    || !pad(editor).qa_status().2
                    || pad(editor).output.len() > 0
                {
                    return Err("Large input did not queue or still allowed Copy".into());
                }
                // Force the slow job to start, then replace its input before
                // returning to the event loop. It must never win the race.
                editor.action(Action::FormatDocument);
                input.set_text("{\"latest\":true}");
                editor.update();
                if !pad(editor).output.text().contains("latest") {
                    return Err("Latest input was delayed".into());
                }
            }
            2 => {
                if pad(editor).qa_status().2 {
                    return Ok(false);
                }
                if !pad(editor).output.text().contains("latest") {
                    return Err("A stale preview replaced the new result".into());
                }
                let json = format!("[{}0]", "7,".repeat(20_000));
                pad(editor).input.set_text(json);
                editor.update();
                let page = editor
                    .pages
                    .get_mut(&editor.documents[editor.active].id)
                    .unwrap();
                let mut mode = page.visual_choice.clone().unwrap();
                mode.set_value(1);
                mode.do_callback();
            }
            3 => {
                let (copy, status, busy) = pad(editor).qa_status();
                if busy {
                    return Ok(false);
                }
                if !copy
                    || !status.contains("Valid JSON")
                    || pad(editor).output.text() != pad(editor).input.text()
                {
                    return Err(format!("Failed to minify the latest large input: {status}"));
                }
                if !editor
                    .documents
                    .iter()
                    .any(|doc| doc.name == "sample.json" && doc.buffer.text() == SAMPLE)
                {
                    return Err("A tool edit affected the source document".into());
                }
                eprintln!(
                    "PASS JSON metrics, asynchronous preview, stale output suppression, minify and source isolation"
                );
                editor.action(Action::JsonTree);
                if !editor.qa_tree_state().0 {
                    return Err("Large tree ran synchronously".into());
                }
                editor.ui.palette_input.set_value("[12]");
                editor.refresh_palette(true);
            }
            4 => {
                if editor.qa_tree_state().0 {
                    return Ok(false);
                }
                editor.pick_palette(0);
                editor.update();
                if pad(editor).input.selection() != Some(25..26) {
                    return Err(format!(
                        "Tree missed filtered item at byte 25: {:?}",
                        pad(editor).input.selection()
                    ));
                }
                editor.action(Action::JsonTree);
                editor.close_palette();
                editor.command_palette();
            }
            5 => {
                if editor.qa_tree_state().0 {
                    return Ok(false);
                }
                if !editor.qa_tree_state().1 {
                    return Err("Late JSON tree took over Commands".into());
                }
                editor.close_palette();
                self.scratch = Some(tempfile::tempdir().map_err(|e| e.to_string())?);
                let mut mode = editor.pages[&editor.document().id]
                    .visual_choice
                    .clone()
                    .unwrap();
                mode.set_value(0);
                pad(editor).input.set_text(RAW);
                mode.do_callback();
                editor.update();
                editor.action(Action::NextPane);
                editor.update();
                editor.action(Action::JsonTree);
                editor.pick_palette(1);
                editor.update();
                let output = &pad(editor).output;
                let selected = output.selection().map(|span| output.range(span));
                if selected.as_deref() != Some("\"東京\"") || !pad(editor).pane(1).has_focus() {
                    return Err(format!(
                        "JSON tree did not reveal UTF-8 in result: {selected:?}"
                    ));
                }
                eprintln!("PASS JSON tree input filter, cancellation and UTF-8 output selection");
                check_recovery(editor)?;
                eprintln!(
                    "PASS opt-in JSON recovery, malformed input, output focus, caret, independent draft and opt-out"
                );
                self.export_json(editor, 1, "output.json")?;
            }
            6 => {
                let saved = self.saved_json("output.json")?;
                if !saved.contains('\n')
                    || saved != pad(editor).output.text()
                    || !editor.tab_dirty
                    || editor.document().path.is_some()
                {
                    return Err(
                        "Exporting output changed the input state or wrote the wrong bytes".into(),
                    );
                }
                editor.action(Action::PreviousPane);
                editor.update();
                self.export_json(editor, 0, "input.json")?;
                pad(editor).input.set_text(NEWER);
                editor.update();
            }
            7 => {
                if self.saved_json("input.json")? != RAW
                    || pad(editor).input.text() != NEWER
                    || !editor.tab_dirty
                {
                    return Err(
                        "Input export did not preserve the requested revision or subsequent edits"
                            .into(),
                    );
                }
                self.export_json(editor, 0, "input.json")?;
            }
            8 => {
                if self.saved_json("input.json")? != NEWER
                    || editor.tab_dirty
                    || editor.document().path.is_some()
                    || !editor
                        .documents
                        .iter()
                        .any(|doc| doc.name == "sample.json" && doc.buffer.text() == SAMPLE)
                {
                    return Err(
                        "Saving the latest revision left an incorrect tab or source state".into(),
                    );
                }
                pad(editor).input.set_text(RAW);
                editor.update();
                editor.action(Action::NextPane);
                editor.update();
                if pad(editor).selected() != 1 {
                    return Err("Expected focus in output before closing".into());
                }
                let path = self.scratch.as_ref().unwrap().path().join("closing.json");
                if !editor.save_destination(
                    editor.active,
                    path,
                    super::super::saving::After::Close(vec![]),
                ) {
                    return Err("Closing save did not start".into());
                }
            }
            9 => {
                if self.saved_json("closing.json")? != RAW
                    || editor.document().buffer.text() != SAMPLE
                    || editor.document().name != "sample.json"
                    || editor.pages.values().any(|p| p.json_pad.is_some())
                {
                    return Err("Closing saved the wrong pane or affected the original".into());
                }
                eprintln!("PASS JSON input and output exports, snapshot isolation and clean state");
                crate::motion::reduce_motion(true);
                editor.action(Action::JsonTools);
                editor.update();
                pad(editor).input.set_text(RAW);
                editor.update();
                editor.action(Action::NextPane);
                native::render(&editor.ui.window)?;
                native::resize_gesture(&editor.ui.window, &pad(editor).pane(0), false, 120)?;
            }
            10..=15 => {
                if self.resize_json(editor)? {
                    return Ok(true);
                }
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }

    fn resize_json(&self, editor: &mut Editor) -> Result<bool, String> {
        use objc2_app_kit::NSEventType as Mouse;
        let json = pad(editor);
        let (a, b) = (json.pane(0), json.pane(1));
        let stacked = a.x() == b.x();
        let delta = if stacked {
            a.h() - b.h()
        } else {
            a.w() - b.w()
        };
        let gap = if stacked {
            b.y() - 26 - a.y() - a.h()
        } else {
            b.x() - a.x() - a.w()
        };
        let (expect_stack, expect_delta) = match self.review_step {
            10 | 14 => (false, 240),
            11 => (true, 0),
            12 => (true, -80),
            13 | 15 => (
                true,
                -80 - ((a.h() + b.h() + 60) as f32 * 0.16).round() as i32,
            ),
            _ => unreachable!(),
        };
        if stacked != expect_stack
            || (delta - expect_delta).abs() > 2
            || gap != 8
            || !json.dirty()
            || json.input.text() != RAW
            || !json.output.text().contains("東京")
            || !json.qa_status().0
            || !b.has_focus()
            || json.selected() != 1
        {
            return Err(format!(
                "JSON resize step {} stacked {stacked}, delta {delta} expected {expect_delta}, gap {gap}, dirty {}, output focus {}",
                self.review_step,
                json.dirty(),
                b.has_focus()
            ));
        }
        match self.review_step {
            10 | 14 => {
                editor.ui.window.set_size(790, 740);
                editor.ui.set_project_open(true);
            }
            11 => {
                let win = &editor.ui.window;
                let x = a.x() + a.w() / 2;
                let y = a.y() + a.h() + 2;
                native::client_pointer(win, (x, y), Mouse::LeftMouseDown, 1)?;
                native::client_pointer(win, (x, y - 36), Mouse::LeftMouseDragged, 1)?;
                native::client_pointer(win, (x, y - 40), Mouse::LeftMouseUp, 1)?;
            }
            12 => editor.action(Action::WidenPane),
            13 => {
                editor.ui.set_project_open(false);
                editor.ui.window.set_size(1180, 740);
            }
            15 => {
                eprintln!(
                    "PASS JSON grip drag on both axes, active output resize and independent layouts"
                );
                return Ok(true);
            }
            _ => unreachable!(),
        }
        Ok(false)
    }
}
