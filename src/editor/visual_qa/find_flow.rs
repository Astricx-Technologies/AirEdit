//! Mounted Find and Replace using only local buffers and the current QA window.
use super::{Action, Editor, Run, native};
use fltk::prelude::*;

const RAW: &str = r#"{"shipments":[{"id":1001,"destination":"東京","status":"In transit"},{"id":1002,"destination":"Mumbai","status":"Delivered"},{"id":1003,"destination":"東京","status":"Pending"}]}"#;
const CUT: usize = 256 * 1024 - 1;

fn search(editor: &mut Editor, query: &str) {
    editor.ui.find.set_value(query);
    editor.refresh_find(true);
}

fn check_selection(
    editor: &Editor,
    side: usize,
    expected: &str,
    readonly: bool,
) -> Result<(), String> {
    let page = &editor.pages[&editor.document().id];
    let (active, buffer) = if let Some(pad) = &page.json_pad {
        (pad.selected(), pad.active().0)
    } else {
        let view = page.comparison.as_ref().unwrap();
        let index = editor.tab_index(view.source().ids[side]).unwrap();
        (view.selected.get(), &*editor.documents[index].buffer)
    };
    let selected = buffer.selection().map(|range| buffer.range(range));
    if active != side
        || selected.as_deref() != Some(expected)
        || !editor.ui.qa_find_scope(side, readonly)
        || !editor.document().buffer.text().is_empty()
        || !editor.ui.find.has_focus()
        || page.group.y() != editor.ui.workbench_bounds().1
    {
        return Err(format!(
            "Expected {expected} on side {side} with readonly={readonly}, saw {selected:?} on {active}, controls {}, focus {}, y {} vs {}",
            editor.ui.qa_find_scope(side, readonly),
            editor.ui.find.has_focus(),
            page.group.y(),
            editor.ui.workbench_bounds().1
        ));
    }
    let name = if page.json_pad.is_some() {
        ["Input", "Output"][side]
    } else {
        ["Left", "Right"][side]
    };
    super::super::accessibility::qa_label(editor, &format!("Find in {name},"))
}

const ROWS_PER_BATCH: usize = 8192;
const TOTAL: usize = 1 << 20;

// 512 KiB of log entries per batch. One heading and a status on every row.
fn orders(batches: usize, status: &str, heading: &str) -> String {
    let padding = "x".repeat(52);
    let row = format!(" {status} {padding}\n");
    format!(
        "{heading}{row}{}",
        format!("order{row}").repeat(ROWS_PER_BATCH - 1)
    )
    .repeat(batches)
}

impl Run {
    fn batches(&self) -> usize {
        if self.state == "find-volume" { 128 } else { 32 }
    }

    pub(super) fn is_find_flow(&self) -> bool {
        matches!(
            self.state.as_str(),
            "find-flow"
                | "find-line-end"
                | "find-edge"
                | "find-split"
                | "find-tail"
                | "find-dense"
                | "find-volume"
                | "find-compare"
                | "find-unified"
                | "compare-row"
                | "find-json"
        )
    }

    pub(super) fn setup_find_flow(&self, editor: &mut Editor) {
        editor.set_theme(self.theme);
        match self.state.as_str() {
            "find-line-end" => {
                assert!(editor.open_draft("deliveries.log".into(),
                    "Dispatch report\n\nOrder     Destination    Status\n4821      Oslo           In transit\n4822      東京           Delivered\n4823      London         In transit\n4824      Mumbai         Delivered"));
            }
            "find-edge" | "find-split" => self.setup_edge_find(editor),
            "find-tail" => {
                use std::fmt::Write;
                let mut text = "dispatch | pending | awaiting pickup\n".repeat(TOTAL - 64);
                for i in TOTAL - 63..=TOTAL {
                    let route = ["Mumbai", "London", "Tokyo", "Stockholm"][i % 4];
                    writeln!(
                        text,
                        "order {i}  |  pending  |  {route:<10}  |  awaiting pickup"
                    )
                    .unwrap();
                }
                assert!(editor.open_draft("dispatch.log".into(), &text));
            }
            "find-dense" | "find-volume" => {
                assert!(editor.open_draft(
                    "orders.log".into(),
                    &orders(self.batches(), "open", "BATCH")
                ));
            }
            "find-flow" => {
                let mut text = ".".repeat(CUT);
                text.push_str("東京42\n");
                text.push_str(&"A delivery awaiting dispatch.\n".repeat(555_000));
                text.push_str("東京99\n");
                assert!(editor.open_draft("delivery.log".into(), &text));
            }
            "find-json" => {
                assert!(editor.open_draft("deliveries.json".into(), RAW));
            }
            _ => Self::open_motion_comparison(editor, false),
        }
        self.schedule_tick(editor);
    }

    pub(super) fn find_flow(&mut self, editor: &mut Editor) -> Result<bool, String> {
        editor.update();
        if !matches!(
            self.state.as_str(),
            "find-flow" | "find-tail" | "find-dense" | "find-volume"
        ) || self.review_step == 0
        {
            native::render(&editor.ui.window)?;
        }
        let wait = editor.find.qa_busy()
            || (matches!(
                self.state.as_str(),
                "find-compare" | "find-unified" | "compare-row"
            ) && !editor
                .pages
                .get(&editor.document().id)
                .and_then(|p| p.comparison.as_ref())
                .is_some_and(|v| v.is_current()));
        if self.state == "find-tail" {
            return self.check_last_match(editor, wait);
        }
        if wait {
            return Ok(false);
        }
        eprintln!(
            "Find step {} after {:?}",
            self.review_step,
            self.started.elapsed()
        );
        match self.state.as_str() {
            "find-dense" | "find-volume" => {
                if self.find_dense(editor)? {
                    return Ok(true);
                }
            }
            "find-line-end" => match self.review_step {
                0 => {
                    editor.show_find(false);
                    search(editor, "Delivered");
                }
                1 => {
                    editor.step_match(false);
                }
                2..=3 => {
                    let doc = editor.document();
                    let selection = doc.buffer.selection().ok_or("Missing line-end result")?;
                    if doc.buffer.range(selection.clone()) != "Delivered"
                        || doc.buffer.line_range(selection.start).end != selection.end
                    {
                        return Err("Find lost the result at the end of the line".into());
                    }
                    let pane = &editor.ui.editor;
                    let (_, y) = pane.position_to_xy(selection.start);
                    let pitch =
                        crate::appearance::row_geometry(pane, editor.preferences.spacing.get()).0;
                    eprintln!(
                        "Active row at {} of {}",
                        y + pitch / 2,
                        editor.ui.window.h()
                    );
                    Self::check_repaint(editor, "line-end match")?;
                    if self.review_step == 2 {
                        native::capture(
                            &editor.ui.window,
                            &self.capture.with_extension("first.png"),
                        )?;
                        editor.step_match(false);
                    } else {
                        native::capture(&editor.ui.window, &self.capture)?;
                        editor.dismiss_find();
                        editor.move_cursor(0);
                    }
                }
                _ => {
                    Self::check_repaint(editor, "closing Find and moving the caret")?;
                    eprintln!("PASS line-end Find navigation and dismissal");
                    return Ok(true);
                }
            },
            "find-edge" | "find-split" => return self.check_edge_find(editor),
            "find-flow" => {
                if self.find_large(editor)? {
                    return Ok(true);
                }
            }
            "find-json" => {
                if self.find_json(editor)? {
                    return Ok(true);
                }
            }
            _ => {
                if self.find_compare(editor)? {
                    return Ok(true);
                }
            }
        }
        self.review_step += 1;
        Ok(false)
    }

    fn check_last_match(&mut self, editor: &mut Editor, wait: bool) -> Result<bool, String> {
        let buf = editor.document().buffer.clone();
        let verify = |editor: &Editor, index: usize| {
            let span = editor.selection().ok_or("Find lost the selection")?;
            if editor.find.active != Some(index) || buf.range(span.clone()) != "pending" {
                return Err(format!(
                    "Unexpected status at {} (selection {:?})",
                    index + 1,
                    span
                ));
            }
            Ok(())
        };
        if wait {
            if self.review_step == 1
                && !self.switched_commit
                && editor.find.hits.len() == crate::search::PREVIEW
            {
                verify(editor, 0)?;
                native::render(&editor.ui.window)?;
                eprintln!(
                    "First Find selection through client image {:.3} ms",
                    self.issued_at.elapsed().as_secs_f64() * 1000.
                );
                editor.action(Action::NextMatch);
                verify(editor, 1)?;
                self.switched_commit = true;
            }
            return Ok(false);
        }
        let pos = buf.position_at(TOTAL as i32, 19);
        match self.review_step {
            0 => {
                self.issued_at = std::time::Instant::now();
                editor.action(Action::Replace);
                search(editor, "pending");
            }
            1 => {
                if editor.find.hits.len() != TOTAL {
                    return Err("Incorrect exact count".into());
                }
                verify(editor, usize::from(self.switched_commit))?;
                if self.switched_commit {
                    editor.action(Action::PreviousMatch);
                    verify(editor, 0)?;
                    eprintln!(
                        "PASS moved within the prefix without losing the selection at completion"
                    );
                }
                eprintln!(
                    "Find exact count after {:.3} ms",
                    self.issued_at.elapsed().as_secs_f64() * 1000.
                );
                editor.action(Action::PreviousMatch);
                verify(editor, TOTAL - 1)?;
                if editor.cursor_position() != pos || buf.range(pos..pos + 7) != "pending" {
                    return Err(format!(
                        "Expected final match at {pos}, got {}",
                        editor.cursor_position()
                    ));
                }
                editor.ui.replace.set_value("shipped");
                editor.ui.window.set_size(790, 540);
            }
            2 => {
                editor.ui.qa_find_count("1,048,576 of 1,048,576")?;
                native::capture(&editor.ui.window, &self.capture)?;
                editor.action(Action::ReplaceOne);
            }
            3 => {
                let previous = buf.position_at(TOTAL as i32 - 1, 19);
                if editor.find.hits.len() != TOTAL - 1
                    || buf.range(pos..pos + 7) != "shipped"
                    || buf.range(previous..previous + 7) != "pending"
                {
                    return Err(
                        "Final status replacement changed a neighbor or the result count".into(),
                    );
                }
                editor.action(Action::Undo);
            }
            4 => {
                if buf.range(pos..pos + 7) != "pending" || editor.find.hits.len() != TOTAL {
                    return Err("Undo lost the tail or its count".into());
                }
                editor.action(Action::HideFind);
                editor.unselect();
                editor.move_cursor(pos - 1);
                editor.action(Action::Find);
                search(editor, "pending");
            }
            5 => {
                verify(editor, TOTAL - 1)?;
                editor.action(Action::NextMatch);
                verify(editor, 0)?;
                eprintln!(
                    "PASS millionth match, narrow count, Replace One, Undo, distant caret and wrap"
                );
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }

    fn find_dense(&self, editor: &mut Editor) -> Result<bool, String> {
        let buf = editor.document().buffer.clone();
        let new_status = if self.state == "find-volume" {
            "closed\n"
        } else {
            "closed"
        };
        let verify = |editor: &Editor, status: &str, heading: &str| -> Result<(), String> {
            let mut expected = orders(self.batches(), status, heading);
            expected.push('!');
            let rows =
                (self.batches() * ROWS_PER_BATCH * (1 + status.matches('\n').count())) as i32;
            native::render(&editor.ui.window)?;
            let [_, down] = crate::appearance::text_scrollbars(&editor.ui.editor)
                .ok_or("Missing scrollbars")?;
            if buf.text() != expected
                || buf.line_and_column(buf.len()) != (rows + 1, 2)
                || !(rows - 100..rows).contains(&(down.maximum() as i32))
            {
                return Err(format!(
                    "Wrong contents or row count after step {}",
                    self.review_step
                ));
            }
            Ok(())
        };
        let verify_caret = |editor: &Editor, status: &str| -> Result<(), String> {
            let first = editor.ui.editor.get_absolute_top_line_number();
            let row = 12_345 * (1 + status.matches('\n').count() as i32) + 1;
            let pos = buf.position_at(row, 7);
            if editor.cursor_position() != pos
                || !(first..first + 100).contains(&row)
                || buf.range(pos..pos + status.len() as i32) != status
            {
                return Err(format!(
                    "Lost caret on row {row}, first {first}, expected {pos}, got {}",
                    editor.cursor_position()
                ));
            }
            Ok(())
        };
        let replay = |editor: &mut Editor, redo: bool| {
            let now = std::time::Instant::now();
            editor.action(if redo { Action::Redo } else { Action::Undo });
            eprintln!(
                "{} step {} {:.3} ms",
                if redo { "Redo" } else { "Undo" },
                self.review_step,
                now.elapsed().as_secs_f64() * 1000.
            );
        };
        match self.review_step {
            0 => {
                editor.action(Action::Replace);
                search(editor, "open");
            }
            1 => {
                let count = self.batches() * ROWS_PER_BATCH;
                if editor.find.hits.len() != count {
                    return Err(format!(
                        "Expected {count} statuses, found {}",
                        editor.find.hits.len()
                    ));
                }
                eprintln!(
                    "Find index {count} matches in {} bytes",
                    editor.find.hits.allocated_bytes()
                );
                for (action, index) in [
                    (Action::PreviousMatch, count - 1),
                    (Action::PreviousMatch, count - 2),
                    (Action::NextMatch, count - 1),
                    (Action::NextMatch, 0),
                ] {
                    editor.action(action);
                    let pos = index as i32 * 64 + 6;
                    if editor.find.active != Some(index)
                        || editor.selection() != Some(pos..pos + 4)
                        || buf.range(pos..pos + 4) != "open"
                    {
                        return Err(format!("Wrong status at {} of {count}", index + 1));
                    }
                }
                eprintln!("PASS dense navigation reached the final two rows and wrapped");
                editor.ui.replace.set_value("closed");
                editor.action(Action::ReplaceAll);
                editor.pump_find();
                if !editor.find.qa_busy() {
                    return Err("Replace All ran on the UI thread".into());
                }
                let now = std::time::Instant::now();
                buf.replace(buf.len()..buf.len(), "!");
                eprintln!(
                    "Concurrent edit {:.3} ms",
                    now.elapsed().as_secs_f64() * 1000.
                );
            }
            2 => {
                verify(editor, "open", "BATCH")?;
                search(editor, "BATCH");
            }
            3 => {
                if editor.find.hits.len() != self.batches() {
                    return Err("Missing batch headings".into());
                }
                editor.ui.replace.set_value("批次");
                editor.action(Action::ReplaceAll);
            }
            4 => {
                verify(editor, "open", "批次")?;
                replay(editor, false);
                verify(editor, "open", "BATCH")?;
                replay(editor, true);
                verify(editor, "open", "批次")?;
                search(editor, "open");
            }
            5 => {
                // Keep the caret just before "open" on a distant row.
                let hit = editor.find.hits.get(12_345).ok_or("Missing row")?.start as i32;
                editor.unselect();
                editor.move_cursor(hit);
                editor.ui.editor.scroll(12_341, 0);
                native::render(&editor.ui.window)?;
                editor.ui.replace.set_value(new_status);
                editor.action(Action::ReplaceAll);
            }
            _ => {
                verify(editor, new_status, "批次")?;
                verify_caret(editor, new_status)?;
                replay(editor, false);
                verify(editor, "open", "批次")?;
                verify_caret(editor, "open")?;
                replay(editor, true);
                verify(editor, new_status, "批次")?;
                verify_caret(editor, new_status)?;
                replay(editor, false);
                replay(editor, false);
                verify(editor, "open", "BATCH")?;
                replay(editor, false);
                if buf.text() != orders(self.batches(), "open", "BATCH") {
                    return Err("Concurrent edit lost its Undo boundary".into());
                }
                editor.ui.editor.set_insert_position(0);
                editor.ui.editor.insert("new\n");
                let revision = buf.revision();
                editor.action(Action::Redo);
                native::render(&editor.ui.window)?;
                if buf.revision() != revision
                    || buf.range(0..9) != "new\nBATCH"
                    || buf.line_and_column(buf.len())
                        != ((self.batches() * ROWS_PER_BATCH) as i32 + 2, 1)
                {
                    return Err("Redo replayed an obsolete branch".into());
                }
                eprintln!("PASS mapped caret, scroll range and typing after Undo");
                eprintln!(
                    "PASS dense and scattered Replace All, concurrent edit, line counts, Undo and Redo"
                );
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn find_large(&self, editor: &mut Editor) -> Result<bool, String> {
        let buffer = editor.document().buffer.clone();
        let hit = CUT as i32;
        match self.review_step {
            0 => {
                editor.action(Action::Replace);
                search(editor, "awaiting");
                if !editor.find.qa_busy() || !editor.find.hits.is_empty() {
                    return Err("Large search ran inline".into());
                }
                editor.pump_find();
                buffer.replace(hit + 6..hit + 8, "47");
                editor.action(Action::Regex);
                search(editor, r"東京(\d+)");
                editor.action(Action::NextMatch);
            }
            1 => {
                if editor.find.hits.len() != 2
                    || editor.find.active != Some(0)
                    || buffer.selection() != Some(hit..hit + 8)
                {
                    return Err(format!(
                        "Wrong first result {:?} {:?}",
                        editor.find.active,
                        buffer.selection()
                    ));
                }
                editor.ui.replace.set_value("wrong");
                editor.action(Action::ReplaceAll);
                editor.ui.replace.set_value("city-$1");
            }
            2 => {
                if buffer.range(hit..hit + 8) != "東京47" {
                    return Err("Stale replacement changed text".into());
                }
                editor.ui.replace.set_value("$0");
                editor.action(Action::ReplaceAll);
            }
            3 => {
                if buffer.range(hit..hit + 8) != "東京47" || editor.find.hits.len() != 2 {
                    return Err("No-op changed text".into());
                }
                editor.ui.replace.set_value("city-$1");
                editor.action(Action::ReplaceAll);
            }
            4 => {
                if buffer.range(hit..hit + 7) != "city-47"
                    || buffer.range(buffer.len() - 8..buffer.len()) != "city-99\n"
                    || !editor.find.hits.is_empty()
                {
                    return Err("Regex replacement missed an edit".into());
                }
                let start = std::time::Instant::now();
                editor.action(Action::Undo);
                eprintln!(
                    "Undo Replace All {:.3} ms",
                    start.elapsed().as_secs_f64() * 1000.
                );
            }
            _ => {
                if buffer.range(hit..hit + 8) != "東京47" || editor.find.hits.len() != 2 {
                    return Err("Undo failed to restore the original matches".into());
                }
                editor.action(Action::Redo);
                if buffer.range(hit..hit + 7) != "city-47"
                    || buffer.range(buffer.len() - 8..buffer.len()) != "city-99\n"
                {
                    return Err("Redo failed to replay the entire Replace All".into());
                }
                editor.action(Action::Undo);
                editor.action(Action::Undo);
                if buffer.range(hit..hit + 8) != "東京42" {
                    return Err("No-op added an undo step".into());
                }
                editor.action(Action::HideFind);
                check_distant_cursors(editor, hit)?;
                super::sparse_flow::check();
                eprintln!(
                    "PASS large Find cancellation, UTF-8, regex, stale replace, no-op and undo"
                );
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn find_json(&self, editor: &mut Editor) -> Result<bool, String> {
        let tab = editor.document().id;
        match self.review_step {
            0 => {
                editor.action(Action::JsonTools);
                editor.update();
                editor.action(Action::Replace);
                search(editor, "東京");
                editor.ui.replace.set_value("Paris");
                check_selection(editor, 0, "東京", false)?;
                if editor.find.hits.len() != 2 {
                    return Err("Missing JSON matches".into());
                }
                editor.action(Action::NextMatch);
                if editor.find.active != Some(1) {
                    return Err("JSON navigation failed".into());
                }
                editor.action(Action::PreviousMatch);
                editor.action(Action::ReplaceAll);
                editor.choose_find_side(1);
                editor.action(Action::Find);
                editor.action(Action::Replace);
                editor.ui.window.set_size(790, 540);
                editor.update();
                check_selection(editor, 1, "東京", true)?;
                editor.ui.window.set_size(1180, 740);
            }
            1 => {
                check_selection(editor, 1, "東京", true)?;
                editor.action(Action::ReplaceAll);
                editor.action(Action::NextMatch);
            }
            2 => {
                let pad = editor.pages[&tab].json_pad.as_ref().unwrap();
                if pad.input.text() != RAW
                    || pad.output.text().matches("東京").count() != 2
                    || editor.find.active != Some(1)
                {
                    return Err("Read-only JSON or cancelled replacement edited a buffer".into());
                }
                check_selection(editor, 1, "東京", true)?;
                native::capture(&editor.ui.window, &self.capture)?;
                editor.choose_find_side(0);
                editor.action(Action::ReplaceAll);
            }
            _ => {
                let pad = editor.pages[&tab].json_pad.as_ref().unwrap();
                if pad.input.text() != RAW.replace("東京", "Paris") {
                    return Err("JSON replacement missed the input".into());
                }
                editor.action(Action::HideFind);
                if editor.ui.find_open()
                    || !editor.pages[&tab]
                        .json_pad
                        .as_ref()
                        .unwrap()
                        .pane(0)
                        .has_focus()
                {
                    return Err("JSON focus did not return to input".into());
                }
                eprintln!("PASS JSON Find switches panes, survives resize and protects output");
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn find_compare(&self, editor: &mut Editor) -> Result<bool, String> {
        let tab = editor.document().id;
        let view = editor.pages[&tab].comparison.as_ref().unwrap();
        let reading = self.state == "compare-row";
        let unified = reading || self.state == "find-unified";
        match self.review_step {
            0 => {
                if unified {
                    let mut mode = editor.pages[&tab].visual_choice.clone().unwrap();
                    mode.set_value(1);
                    mode.do_callback();
                }
                editor.action(Action::Replace);
                editor.choose_find_side(0);
                search(editor, "Order 150");
                check_selection(editor, 0, "Order 150", unified)?;
                editor.choose_find_side(1);
                search(editor, "shipped");
                editor.ui.replace.set_value("delivered");
                check_selection(editor, 1, "shipped", unified)?;
            }
            1 => {
                check_selection(editor, 1, "shipped", unified)?;
                if unified && view.qa_unified_match() != Some((211, 12, 19)) {
                    return Err(format!(
                        "Incorrect unified hit {:?}",
                        view.qa_unified_match()
                    ));
                }
                if !reading {
                    native::capture(&editor.ui.window, &self.capture)?;
                }
                editor.action(Action::ReplaceOne);
            }
            2 => {
                if !view
                    .source()
                    .before
                    .flat()
                    .unwrap()
                    .contains("Order 150   pending")
                    || !view.source().after.flat().unwrap().contains(if unified {
                        "Order 150   shipped"
                    } else {
                        "Order 150   delivered"
                    })
                {
                    return Err("Comparison replacement affected the wrong buffer".into());
                }
                if !unified {
                    editor.action(Action::Undo);
                }
            }
            _ => {
                if !view
                    .source()
                    .after
                    .flat()
                    .unwrap()
                    .contains("Order 150   shipped")
                {
                    return Err("Compare undo failed".into());
                }
                editor.action(Action::HideFind);
                let view = editor.pages[&tab].comparison.as_ref().unwrap();
                if view.qa_unified_match().is_some()
                    || editor.ui.find_open()
                    || !(if unified {
                        view.unified_target().has_focus()
                    } else {
                        view.editor(1).has_focus()
                    })
                {
                    return Err("Compare Find did not restore the correct focus".into());
                }
                if unified {
                    super::row_flow::unified(editor, reading.then_some(&self.capture))?;
                }
                eprintln!(
                    "PASS Compare Find {} navigation, replacement guard and focus",
                    if unified { "unified" } else { "side by side" }
                );
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn check_distant_cursors(editor: &mut Editor, hit: i32) -> Result<(), String> {
    use crate::multicursor::Edit;
    let buffer = editor.document().buffer.clone();
    let last = buffer.len() - 9;
    editor.select(last..last + 6);
    editor.add_occurrences(false);
    if editor.cursor_ranges() != vec![last..last + 6, hit..hit + 6] {
        return Err("Next occurrence did not wrap at the UTF-8 block edge".into());
    }
    editor.add_occurrences(true);
    if editor.cursor_ranges() != vec![hit..hit + 6, last..last + 6] {
        return Err("Select All Occurrences missed or duplicated a UTF-8 match".into());
    }
    editor.set_multicursor(vec![hit..hit + 8, last..last + 8], None);
    let check = |a: &str, b: &str| -> Result<(), String> {
        if buffer.range(hit..hit + a.len() as i32) != a
            || buffer.range(buffer.len() - 1 - b.len() as i32..buffer.len() - 1) != b
        {
            return Err(format!(
                "Distant edits were not both applied, expected {a} and {b}"
            ));
        }
        Ok(())
    };
    for text in ["Berlin", "!"] {
        let edit = Edit::Insert(text.into(), 0);
        let start = std::time::Instant::now();
        editor.edit_cursors(edit);
        eprintln!(
            "Distant cursor edit {} bytes {:.3} ms",
            text.len(),
            start.elapsed().as_secs_f64() * 1000.
        );
    }
    check("Berlin!", "Berlin!")?;
    editor.action(Action::Undo);
    check("Berlin", "Berlin")?;
    editor.action(Action::Undo);
    check("東京42", "東京99")?;
    editor.action(Action::Redo);
    editor.action(Action::Redo);
    check("Berlin!", "Berlin!")?;
    editor.action(Action::Undo);
    editor.action(Action::Undo);
    check("東京42", "東京99")?;
    use crate::editor::SmartInput;
    let end_a = hit + 8;
    let end_b = last + 8;
    let carets = || vec![end_a..end_a, end_b..end_b];
    let row = buffer.line_and_column(end_b);
    if row != (555002, 5) {
        return Err(format!("Unexpected original location {row:?}"));
    }
    editor.set_multicursor(carets(), None);
    editor.smart_input(SmartInput::Newline);
    if buffer.range(end_a..end_a + 2) != "\n\n"
        || buffer.line_and_column(end_b + 2) != (row.0 + 2, 1)
    {
        return Err("Distant Enter lost a line or caret".into());
    }
    editor.action(Action::Undo);
    check("東京42", "東京99")?;
    if buffer.line_and_column(end_b) != row {
        return Err("Line number stale after undo".into());
    }
    editor.set_multicursor(carets(), None);
    editor.smart_input(SmartInput::Delimiter('('));
    check("東京42()", "東京99()")?;
    editor.smart_input(SmartInput::Delimiter(')'));
    if editor.cursor_ranges() != vec![end_a + 2..end_a + 2, end_b + 4..end_b + 4] {
        return Err("Step over distant closing delimiters failed".into());
    }
    editor.action(Action::Undo);
    check("東京42", "東京99")?;
    let start_a = end_a + 1;
    editor.set_multicursor(vec![start_a..start_a, last..last + 8], None);
    editor.smart_input(SmartInput::Tab(false));
    if !buffer.range(start_a..start_a + 1).trim().is_empty()
        || !buffer
            .range(buffer.len() - 10..buffer.len() - 9)
            .trim()
            .is_empty()
    {
        return Err("Distant Tab failed to indent both rows".into());
    }
    editor.smart_input(SmartInput::Tab(true));
    check("東京42", "東京99")?;
    if buffer.len() != end_b + 1 || buffer.line_and_column(end_b) != row {
        return Err("Distant Shift+Tab did not restore both rows".into());
    }
    editor.action(Action::Undo);
    editor.action(Action::Undo);
    check("東京42", "東京99")?;
    eprintln!("PASS distant Enter, Tab, Shift+Tab, pairing and line counts");
    eprintln!("PASS distant cursors, undo and redo");
    Ok(())
}
