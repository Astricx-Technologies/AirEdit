//! A transfer must not reach a change outside the reviewer's viewport.
//! Exercise actual key dispatch in an isolated window using disposable buffers.
use super::*;

pub(super) fn ledger(side: usize, distant: bool) -> String {
    let mut rows = String::from("Account      Plan         Cost USD     Seats\n");
    for i in 1..=220 {
        let (price, seats) = if [6, 88, 166].contains(&i) {
            [("129", "24"), ("157", "38")][if distant && i == 6 { 0 } else { side }]
        } else {
            ("106", "12")
        };
        rows.push_str(&format!(
            "AC-{i:04}      Standard     {price}.00       {seats}\n"
        ));
    }
    rows
}

impl Run {
    pub(super) fn viewport_test(&self) -> bool {
        matches!(
            self.state.as_str(),
            "compare-focus-menu"
                | "compare-focus-move"
                | "compare-focus-undo"
                | "compare-focus-ready"
                | "compare-focus-pane"
                | "compare-focus-arrow"
                | "compare-focus-drag"
                | "compare-focus-unified"
                | "compare-focus-pattern"
                | "compare-across-delay"
                | "compare-across-visible"
                | "compare-across-block"
                | "compare-across-part"
                | "compare-across-paired"
                | "compare-gap"
                | "compare-removed"
                | "compare-first"
                | "compare-key-edge"
                | "compare-keys"
                | "compare-key-readonly"
        )
    }

    pub(super) fn start_viewport_test(&self, editor: &mut Editor) {
        if self.state.starts_with("compare-across-") {
            self.start_across(editor);
            return;
        }
        editor.set_theme(self.theme);
        for (side, name) in ["Plans.txt", "Revised.txt"].into_iter().enumerate() {
            let id = editor.next_id();
            let mut doc = Document::untitled(
                id,
                name.into(),
                &ledger(side, self.state == "compare-first"),
                false,
            );
            doc.read_only = side == 0 && self.state == "compare-key-readonly";
            editor.documents.push(doc);
        }
        let last = editor.documents.len() - 1;
        editor.activate(last);
        editor.compare_document(editor.documents[last - 1].id);
        self.schedule_tick(editor);
    }

    pub(super) fn check_viewport_test(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if !native::background() {
            return Err("Use the isolated client".into());
        }
        if self.state.starts_with("compare-focus-") {
            return self.check_menu_focus(editor);
        }
        if self.state.starts_with("compare-across-") {
            return self.check_across(editor);
        }
        let id = editor.document().id;
        let Some(view) = editor
            .pages
            .get(&id)
            .and_then(|p| p.comparison.as_ref())
            .filter(|v| !v.pending && v.is_current())
        else {
            return Ok(false);
        };
        let window = editor.ui.window.clone();
        native::render(&window)?;
        let ids = view.source().ids;
        let step = self.review_step;
        let state = self.state.as_str();
        let mut expected = [0, 1].map(|side| ledger(side, state == "compare-first"));
        if state == "compare-gap" && step >= 8 {
            expected.swap(0, 1);
        }
        let amount = expected
            .each_ref()
            .map(|text| text.find("AC-0088").unwrap() + 27);
        if state == "compare-first" && matches!(step, 1 | 3) {
            let side = usize::from(step == 1);
            expected[side].insert(amount[side], '9');
        }
        match (state, step) {
            ("compare-removed", 1..=3) => {
                expected[1] = expected[1].replacen("157.00       38", "129.00       24", 1);
            }
            ("compare-keys" | "compare-key-readonly", 1) => {
                expected[1] = expected[1].replacen("157.00", "129.00", 1);
            }
            ("compare-keys", 3) => {
                expected[0] = expected[0].replacen("       24\n", "       38\n", 1);
            }
            _ => {}
        }
        for side in 0..2 {
            let doc = &editor.documents[editor.tab_index(ids[side]).ok_or("Missing source")?];
            let body = doc.buffer.text();
            if body != expected[side] {
                let row = body
                    .lines()
                    .zip(expected[side].lines())
                    .position(|(a, b)| a != b);
                return Err(format!(
                    "{state} step {step} unexpected edit on side {side}, row {row:?}, counter {}",
                    view.qa_ordinal()
                ));
            }
        }
        let key = |right, copy| native::compare_key(&window, right, copy);
        let scroll = |side, delta| {
            if !crate::motion::Wheel::default().scroll(&view.editor(side), delta) {
                return Err(String::from("Missing wheel response"));
            }
            Ok(())
        };
        let check = |index: Option<usize>, label: &str| {
            if view.selected_change() != index || view.qa_ordinal() != label {
                return Err(format!(
                    "{state} step {step} expected {label}, got {} at {:?}",
                    view.qa_ordinal(),
                    view.selected_change()
                ));
            }
            Ok(())
        };
        if matches!(
            (state, step),
            ("compare-gap", 2 | 3 | 5 | 6) | ("compare-removed", 2 | 3)
        ) {
            let blocked = matches!(step, 2 | 5);
            if (editor.ui.qa_notice() == crate::ui::TRANSFER_HINT) != blocked {
                return Err(format!(
                    "{state} step {step} incorrect copy hint, {:?}",
                    editor.ui.qa_notice()
                ));
            }
        }
        match (state, step) {
            ("compare-first", _) => {
                check(Some(0), "1 of 2")?;
                for (i, &position) in amount.iter().enumerate() {
                    let pane = view.editor(i);
                    let (_, y) = pane.position_to_xy(position as i32);
                    if !(pane.y()..pane.y() + pane.h() - 15).contains(&y) {
                        return Err(format!(
                            "Step {step} side {i} lost first change, top {} and y={y}",
                            pane.get_absolute_top_line_number()
                        ));
                    }
                }
                let side = usize::from(step < 2);
                match step {
                    0 | 2 => {
                        let mut pane = view.editor(side);
                        let _ = pane.take_focus();
                        pane.set_insert_position(amount[side] as i32);
                        native::printable(&window, "9")?;
                    }
                    1 | 3 => {
                        let pane = view.editor(side);
                        if !pane.has_focus() || pane.insert_position() != amount[side] as i32 + 1 {
                            return Err("Rediff moved caret or focus".into());
                        }
                        editor.handle(Message::CompareAction(id, ids[side], Action::Undo));
                    }
                    _ => {
                        native::capture(&window, &self.capture)?;
                        eprintln!(
                            "PASS distant first change stayed visible through edits on both sides and Undo"
                        );
                        return Ok(true);
                    }
                }
            }
            ("compare-key-edge", 0) => {
                let _ = view.editor(1).take_focus();
                scroll(0, 21)?;
            }
            ("compare-key-edge", 1) => {
                check(Some(1), "2 of 3")?;
                let mut pane = view.editor(1);
                pane.set_insert_position(amount[1] as i32);
            }
            ("compare-key-edge", _) => {
                let pane = view.editor(1);
                let (_, y) = pane.position_to_xy(amount[1] as i32);
                if y < pane.y() + pane.h() - 124 || y + 16 > pane.y() + pane.h() {
                    return Err(format!("Row too far from edge: {y}"));
                }
                native::filter_key(&window, 109)?;
                native::attach_menu(&mut editor.ui.window)?;
                native::capture(&window, &self.capture)?;
                eprintln!("PASS last visible price stays unobscured by the transfer menu");
                return Ok(true);
            }
            ("compare-gap", 0) => {
                check(Some(0), "1 of 3")?;
                let _ = view.editor(0).take_focus();
                self.transfer_bridge.qa_scroll_context(editor, true)?;
                scroll(1, 11)?;
            }
            ("compare-gap", 1) => {
                for side in 0..2 {
                    let top = view.editor(side).get_absolute_top_line_number();
                    if top != 34 {
                        return Err(format!("Side {side} expected top 34, got {top}"));
                    }
                }
                check(None, "3 changes")?;
                self.transfer_bridge.qa_scroll_context(editor, false)?;
                eprintln!("Gap between rows 7 and 89, counter {}", view.qa_ordinal());
                key(true, true)?;
            }
            ("compare-gap", 2) => {
                check(None, "3 changes")?;
                native::select_menu_item("Copy Underlined Text to Right");
                native::filter_key(&window, 109)?;
                check(None, "3 changes")?;
                key(true, false)?;
            }
            ("compare-gap", 3) => {
                check(Some(1), "2 of 3")?;
                scroll(0, 11)?;
            }
            ("compare-gap", 4) => {
                check(None, "3 changes")?;
                key(false, true)?;
            }
            ("compare-gap", 5) => key(false, false)?,
            ("compare-gap", 6) => {
                check(Some(1), "2 of 3")?;
                native::capture(&window, &self.capture)?;
                scroll(1, 11)?;
            }
            ("compare-gap", 7) => {
                check(None, "3 changes")?;
                editor.swap_sides(id);
            }
            ("compare-gap", 8) => {
                check(None, "3 changes")?;
                let _ = view.editor(1).take_focus();
                if view.editor(1).get_absolute_top_line_number() != 119 {
                    return Err("Swap lost the scroll position between rows 89 and 167".into());
                }
                key(false, false)?;
            }
            ("compare-gap", 9) => {
                check(Some(1), "2 of 3")?;
                key(false, false)?;
            }
            ("compare-gap", _) => {
                check(Some(0), "1 of 3")?;
                eprintln!(
                    "PASS scroll gap blocked both transfer keys and navigation followed the viewport through Swap Sides"
                );
                return Ok(true);
            }
            ("compare-removed", 0) => {
                let _ = view.editor(1).take_focus();
                key(true, true)?;
            }
            ("compare-removed", 1) => {
                eprintln!("Resolved row 7, counter {}", view.qa_ordinal());
                key(true, true)?;
            }
            ("compare-removed", 2) => {
                check(None, "2 changes")?;
                native::capture(&window, &self.capture)?;
                key(true, false)?;
            }
            ("compare-removed", 3) => {
                check(Some(0), "1 of 2")?;
                editor.handle(Message::CompareAction(id, ids[1], Action::Undo));
            }
            ("compare-removed", _) => {
                eprintln!(
                    "PASS resolving a change left no hidden copy target, Next and Undo worked"
                );
                return Ok(true);
            }
            (_, 1 | 3) => {
                let side = usize::from(step == 1);
                if view.selected.get() != side {
                    return Err("Wrong undo pane".into());
                }
                editor.handle(Message::CompareAction(id, ids[side], Action::Undo));
            }
            (_, 2) if state == "compare-key-readonly" => {
                let _ = view.editor(1).take_focus();
                key(false, true)?;
                self.review_step = 3;
            }
            _ => {
                let side = usize::from(step == 2);
                let mut pane = view.editor(side);
                let pos = if side == 0 {
                    expected[0].find("129.00").unwrap() + 1
                } else {
                    expected[1].find("       38\n").unwrap() + 7
                };
                let _ = pane.take_focus();
                pane.set_insert_position(pos as i32);
                if step < 4 {
                    native::select_menu_item(if side == 0 {
                        "Copy Underlined Text to Right"
                    } else {
                        "Copy Underlined Text to Left"
                    });
                }
                native::filter_key(&window, 109)?;
                if step >= 4 {
                    native::attach_menu(&mut editor.ui.window)?;
                    native::capture(&window, &self.capture)?;
                    eprintln!(
                        "PASS keyboard partial transfers and Undo respected writable destinations"
                    );
                    return Ok(true);
                }
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}
