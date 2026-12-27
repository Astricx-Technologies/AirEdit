//! Pan two panes so a different underlined number is visible in each.
//! The initial copy should line up the pair. Only a second request may write.
use super::*;

fn sample(side: usize) -> String {
    let price = ["129", "157"][side];
    let units = ["24", "38"][side];
    let notes = "Current pricing for the standard annual plan from the regional office in Zürich";
    let details =
        "Central office     Service renewal for the next quarter     Consolidated payment on file";
    let mut text = "Account\tNotes\tCost\tBilling\tSeats\n".to_owned();
    for i in 1..=90 {
        let (p, q) = if i == 47 {
            (price, units)
        } else {
            ("105", "11")
        };
        text.push_str(&format!("AC-{i:04}\t{notes}   Cost USD {p}.00\t{details}      Seats {q}      allocation for the primary office\n"));
    }
    text
}

fn regions(side: usize) -> String {
    let price = ["129", "157"][side];
    let qty = ["24", "38"][side];
    let mut rows = "ACCOUNT       COST USD      SEATS\n".to_owned();
    for row in 0..140 {
        rows.push_str(&format!("AC-{row:04}       {price}.00         {qty}\n"));
    }
    rows
}

impl Run {
    fn queued_part(&self) -> bool {
        matches!(
            self.state.as_str(),
            "compare-across-delay" | "compare-across-visible"
        )
    }

    pub(super) fn start_across(&self, editor: &mut Editor) {
        editor.set_theme(self.theme);
        for (side, name) in ["Annual.txt", "Renewal.txt"].into_iter().enumerate() {
            let id = editor.next_id();
            let text = if self.queued_part() {
                regions(side)
            } else {
                sample(side)
            };
            editor
                .documents
                .push(Document::untitled(id, name.into(), &text, false));
        }
        let last = editor.documents.len() - 1;
        editor.activate(last);
        editor.compare_document(editor.documents[last - 1].id);
        self.schedule_tick(editor);
    }

    pub(super) fn check_across(&mut self, editor: &mut Editor) -> Result<bool, String> {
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
        let case = self.state.as_str();
        if self.queued_part() {
            let hidden = case == "compare-across-delay";
            let row = if hidden { 1 } else { 40 };
            let stage = self.review_step;
            let mut expected = [regions(0), regions(1)];
            if !hidden && stage == 2 {
                let offset = expected[1].match_indices("157.00").nth(row).unwrap().0;
                expected[1].replace_range(offset..offset + 3, "129");
            }
            for i in 0..2 {
                if editor.documents[editor.tab_index(ids[i]).ok_or("Missing input")?]
                    .buffer
                    .text()
                    != expected[i]
                {
                    return Err(format!(
                        "{case} changed an unexpected value on side {i} at step {stage}"
                    ));
                }
            }
            match stage {
                0 => {
                    let _ = view.editor(1).take_focus();
                    if !crate::motion::Wheel::default().scroll(&view.editor(1), 11) {
                        return Err("Could not move review".into());
                    }
                }
                1 => {
                    let first = view.editor(1).get_absolute_top_line_number();
                    if first != 34 || view.selected_change() != Some(0) || view.qa_count() != 1 {
                        return Err(format!(
                            "Expected one continuous change with line 34 at top, got {first}"
                        ));
                    }
                    self.transfer_bridge.qa_transfer_hint(editor, false)?;
                    // Simulate a pending menu command. The same hunk and generation
                    // remain active, but the original mark can be far above the view.
                    let mut request = crate::actions::Transfer::block(id, 1, 0, view.generation());
                    request.mark = Some(crate::actions::TransferPart::Text(
                        crate::actions::Underline { row, part: 0 },
                    ));
                    eprintln!(
                        "Top line {first}, target {}, original change still selected",
                        row + 2
                    );
                    editor.handle(Message::Transfer(request));
                }
                2 => {
                    native::capture(&window, &self.capture)?;
                    if hidden {
                        self.transfer_bridge.qa_transfer_hint(editor, true)?;
                        if !editor.ui.qa_notice().contains("underlined") {
                            return Err(format!(
                                "Missing stale action hint {:?}",
                                editor.ui.qa_notice()
                            ));
                        }
                        eprintln!(
                            "PASS rejected a delayed word transfer outside the viewport, kept both inputs"
                        );
                        return Ok(true);
                    }
                    editor.handle(Message::CompareAction(id, ids[1], Action::Undo));
                }
                _ => {
                    eprintln!(
                        "PASS allowed a visible word transfer in a partly hidden block, unchanged quantity and Undo"
                    );
                    return Ok(true);
                }
            }
            self.review_step += 1;
            return Ok(false);
        }
        let part = case == "compare-across-part";
        let paired = case == "compare-across-paired";
        let dest = usize::from(!part);
        let step = self.review_step;
        let mut originals = [sample(0), sample(1)];
        let pos = [0, 1].map(|s| {
            let values = if part || paired {
                ["Seats 24", "Seats 38"]
            } else {
                ["129.00", "157.00"]
            };
            originals[s].find(values[s]).unwrap() as i32 + if part || paired { 6 } else { 1 }
        });
        if step == 3 {
            if part {
                originals[0] = originals[0].replace("Seats 24", "Seats 38");
            } else {
                originals[1] = originals[0].clone();
            }
        }
        for side in 0..2 {
            let doc = &editor.documents[editor.tab_index(ids[side]).ok_or("Missing source")?];
            if doc.buffer.text() != originals[side] {
                return Err(format!(
                    "{case} unexpected buffer on side {side} at step {step}"
                ));
            }
        }
        let visible = |side: usize| {
            let pane = view.editor(side);
            let (x, y) = pane.position_to_xy(pos[side]);
            x >= pane.x() + pane.linenumber_width() + 3
                && x + 12 < pane.x() + pane.w() - 9
                && y >= pane.y()
                && y + 15 < pane.y() + pane.h() - 9
        };
        let copy = || {
            if part {
                native::select_menu_item("Copy Underlined Text to Left");
                native::filter_key(&window, 109)
            } else {
                native::compare_key(&window, true, true)
            }
        };
        match step {
            0 => {
                let mut pane = view.editor(1);
                let _ = pane.take_focus();
                if part {
                    pane.set_insert_position(pos[1]);
                }
                for side in 0..2 {
                    if part && side == 0 {
                        continue;
                    }
                    let amount = if paired || part { 4000. } else { -4000. };
                    if !crate::motion::Wheel::default().scroll_across(&view.editor(side), amount) {
                        return Err("Horizontal gesture missed".into());
                    }
                }
            }
            1 => {
                let actual = [visible(0), visible(1)];
                if actual != [paired, part || paired] || view.selected_change() != Some(0) {
                    return Err(format!(
                        "{case} expected independent pans, got {actual:?}, selected {:?}, offsets {:?}",
                        view.selected_change(),
                        [view.editor(0).scroll_col(), view.editor(1).scroll_col()]
                    ));
                }
                self.transfer_bridge.qa_transfer_hint(editor, false)?;
                eprintln!("Before copy {case}, changed pair visible {actual:?}");
                if !paired {
                    native::capture(&window, &self.capture.with_extension("before.ppm"))?;
                }
                copy()?;
                if paired {
                    self.review_step = 2;
                }
            }
            2 => {
                if !visible(0)
                    || !visible(1)
                    || view.selected_change() != Some(0)
                    || !view.editor(1).has_focus()
                {
                    return Err(format!(
                        "{case} reveal lost target or focus, pair {:?}, notice {}",
                        [visible(0), visible(1)],
                        editor.ui.qa_notice()
                    ));
                }
                let relative = [0, 1].map(|i| {
                    let pane = view.editor(i);
                    pane.position_to_xy(pos[i]).0 - pane.x() - pane.linenumber_width()
                });
                if relative[0].abs_diff(relative[1]) > 1 {
                    return Err(format!("Unaligned fields at {relative:?}"));
                }
                self.transfer_bridge.qa_transfer_hint(editor, true)?;
                eprintln!("PASS values aligned at {relative:?} with original focus");
                if !editor.ui.qa_notice().contains("review") {
                    return Err(format!(
                        "Missing review hint, got {:?}",
                        editor.ui.qa_notice()
                    ));
                }
                native::capture(&window, &self.capture)?;
                copy()?;
            }
            3 => {
                self.transfer_bridge.qa_transfer_hint(editor, false)?;
                if view.selected.get() != dest || editor.ui.qa_notice().contains("review") {
                    return Err("Copy left focus or review hint behind".into());
                }
                if paired {
                    native::capture(&window, &self.capture)?;
                }
                editor.handle(Message::CompareAction(id, ids[dest], Action::Undo));
            }
            _ => {
                eprintln!(
                    "PASS {case} matched visible values, checked both buffers, destination and Undo"
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}
