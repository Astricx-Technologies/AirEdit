//! Hit the visible destination row using widget coordinates, independent of
//! the arrow layout code. Verify the exact edit in each source and undo it.
use super::*;

const SHIFT: [&str; 2] = [
    "Heading\none\ntwo\n111\nfour\n555\nend\n",
    "Heading\ninsert A\ninsert B\none\ntwo\n222\nfour\n666\nend\n",
];
const FIELDS: [&str; 2] = [
    r#"{"orders":[{"orderId":1,"count":10,"price":111}]}"#,
    r#"{"orders":[{"orderId":1,"count":20,"price":222}]}"#,
];
const ORDER: [&str; 2] = [
    "orderId,price\n1,111\n2,500\n3,555\n",
    "orderId,price\n3,666\n2,500\n1,222\n",
];
const PRICES: [&str; 2] = ["111", "222"];

impl Run {
    pub(super) fn is_transfer_test(&self) -> bool {
        matches!(
            self.state.as_str(),
            "compare-shift"
                | "pixel-compare"
                | "compare-fields"
                | "compare-order"
                | "compare-import"
                | "compare-rewrite"
        )
    }

    fn transfer_inputs(&self) -> ([String; 2], &'static str, usize) {
        match self.state.as_str() {
            "compare-shift" => (SHIFT.map(str::to_owned), "txt", 3),
            "pixel-compare" => {
                let files = PRICES.map(|price| {
                    let mut lines = String::from("Order        Destination        Amount\n\n");
                    for n in 1..=80 {
                        let value = match n {
                            6 => price,
                            15 | 23 => {
                                if price == "111" {
                                    "420"
                                } else {
                                    "580"
                                }
                            }
                            _ => "360",
                        };
                        lines.push_str(&format!("AE-{n:04}      New Delhi          {value}\n"));
                    }
                    lines
                });
                (files, "txt", 3)
            }
            "compare-rewrite" => {
                let tail = "Order sent\n".repeat(130_000);
                (
                    [
                        format!(
                            "{}Order number 42\n111\n{tail}",
                            "Legacy item\n".repeat(1711)
                        ),
                        format!(
                            "{}Order number 42\n222\n{tail}",
                            "Revised item\n".repeat(23_770)
                        ),
                    ],
                    "txt",
                    2,
                )
            }
            "compare-import" => {
                let shared = "Shipment confirmed\n".repeat(97_855);
                let tail = "Receipt archived\n".repeat(41_874);
                let header = "Order received\n".repeat(270);
                let import = "Line imported from the new system\n".repeat(25_300);
                (
                    [
                        format!("{header}{shared}111\n{tail}"),
                        format!("{header}{import}{shared}222\n{tail}"),
                    ],
                    "txt",
                    2,
                )
            }
            "compare-fields" => (FIELDS.map(str::to_owned), "json", 2),
            "compare-order" => {
                let mut files = ORDER.map(str::to_owned);
                for (side, body) in files.iter_mut().enumerate() {
                    for line in 4..=140 {
                        let id = if side == 0 { line } else { 144 - line };
                        let value = if id == 42 {
                            ["821", "970"][side]
                        } else {
                            "500"
                        };
                        body.push_str(&format!("{id},{value}\n"));
                    }
                }
                (files, "csv", 3)
            }
            _ => unreachable!(),
        }
    }

    pub(super) fn start_transfer_test(&self, editor: &mut Editor) {
        editor.set_theme(self.theme);
        let (inputs, ext, _) = self.transfer_inputs();
        for (side, body) in inputs.into_iter().enumerate() {
            let id = editor.next_id();
            editor.documents.push(Document::untitled(
                id,
                format!("prices-{side}.{ext}"),
                &body,
                false,
            ));
        }
        let last = editor.documents.len() - 1;
        editor.activate(last);
        editor.compare_document(editor.documents[last - 1].id);
        self.schedule_tick(editor);
    }

    pub(super) fn check_transfer_test(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.state == "compare-import" && self.review_step > 6 {
            return self.check_import_copy(editor);
        }
        let id = editor.document().id;
        let Some(view) = editor
            .pages
            .get_mut(&id)
            .and_then(|p| p.comparison.as_mut())
        else {
            return Ok(false);
        };
        if !view.is_current() || view.pending {
            return Ok(false);
        }
        let (originals, ext, count) = self.transfer_inputs();
        if ext != "txt" && view.source().keyed.is_none() {
            view.qa_by_key(ext == "csv");
            return Ok(false);
        }
        // Copy to the right first. The wrong destination matches another
        // change on the left in both the shifted and reordered fixtures.
        let scrolled = self.review_step >= 6 && ext == "csv";
        let side = usize::from(self.review_step < 3 || scrolled);
        let prices = if scrolled { ["821", "970"] } else { PRICES };
        let end = if ext == "csv" { 9 } else { 6 };
        if self.review_step == end + 1 {
            native::render(&editor.ui.window)?;
            let source = view.source();
            let expected = originals[0].find(prices[0]).unwrap() as i32;
            if source.before.flat() != Some(originals[1].as_str())
                || source.after.flat() != Some(originals[0].as_str())
                || view.selected.get() != 0
                || view.edit(1).is_none_or(|(range, value)| {
                    range.start != expected || value.trim() != prices[1]
                })
                || (scrolled
                    && (view.editor(0).get_absolute_top_line_number() != 97
                        || view.editor(1).get_absolute_top_line_number() != 1))
            {
                return Err(format!(
                    "{} lost the selected field or viewport after swap, selected {:?}, edit {:?}",
                    self.state,
                    view.selected_change(),
                    view.edit(1)
                ));
            }
            eprintln!(
                "PASS swapped keyed comparison retained the exact price and independent viewports"
            );
            return Ok(true);
        }
        let copied = self.review_step % 3 == 2;
        let mut expected = originals.clone();
        if copied {
            expected[side] = originals[side].replacen(prices[side], prices[1 - side], 1);
        }
        let source = view.source();
        for (i, text) in [&source.before, &source.after].iter().enumerate() {
            if text.flat() != Some(expected[i].as_str()) {
                return Err(format!(
                    "{} wrong change on side {i}, step {}. Expected {} bytes, got {}",
                    self.state,
                    self.review_step,
                    expected[i].len(),
                    text.len()
                ));
            }
        }
        if view.qa_count() != count - usize::from(copied) {
            return Err(format!("Unexpected diff count {}", view.qa_count()));
        }
        let target = source.ids[side];
        drop(source);
        if self.review_step == 6 && scrolled {
            native::render(&editor.ui.window)?;
            let pane = view.editor(1);
            let spacing = editor.preferences.spacing.get();
            let pitch = crate::appearance::row_geometry(&pane, spacing).0;
            let mut wheel = crate::motion::Wheel::default();
            if !wheel.scroll_points(&pane, 0., f64::from(pitch * 96), false, spacing) {
                return Err("Keyed pane didn't scroll".into());
            }
            self.review_step += 1;
            return Ok(false);
        }
        if self.review_step == end {
            if scrolled {
                eprintln!(
                    "PASS scrolled keyed file independently, selected the visible price, copied and undid it"
                );
            }
            eprintln!(
                "PASS {} both pointer transfers changed only the intended price and Undo restored both inputs",
                self.state
            );
            if self.state == "compare-import" {
                let from = view.source().ids[1];
                let request = view.qa_import_copy(0)?;
                let source = editor.tab_index(from).ok_or("Missing import")?;
                editor.handle(request);
                if !editor.comparisons.preparing_transfer {
                    return Err("Bulk copy blocked the UI thread".into());
                }
                // Still in the same event dispatch. The worker cannot have
                // installed its response, even on a very fast machine.
                let start = originals[1].find("Line imported").unwrap() as i32;
                editor.documents[source]
                    .buffer
                    .replace(start..start + 13, "Line updated");
                editor.refresh_comparison(id);
                self.review_step += 1;
                return Ok(false);
            }
            if ext == "txt" {
                return Ok(true);
            }
            native::render(&editor.ui.window)?;
            view.selected.set(1);
            let pos = originals[1].find(prices[1]).unwrap() as i32;
            view.editor(1).set_insert_position(pos + 1);
            view.update(id, editor.sender);
            if view
                .edit(0)
                .is_none_or(|(_, value)| value.trim() != prices[1])
            {
                return Err("Keyed swap fixture did not start on the expected price".into());
            }
            editor.swap_sides(id);
            self.review_step += 1;
            return Ok(false);
        }
        let distant = matches!(self.state.as_str(), "compare-import" | "compare-rewrite");
        if distant && self.review_step.is_multiple_of(3) {
            view.qa_import_jump(self.state == "compare-rewrite")?;
        }
        if copied {
            editor.handle(Message::CompareAction(id, target, Action::Undo));
        } else {
            native::render(&editor.ui.window)?;
            if self.state == "pixel-compare" && self.review_step.is_multiple_of(3) {
                let spacing = editor.preferences.spacing.get();
                let panes = [view.editor(0), view.editor(1)];
                let before = [view.qa_location(0, 0)?.1, view.qa_location(1, 0)?.1];
                let arrows = [view.qa_arrow(0)?.1, view.qa_arrow(1)?.1];
                let mut wheel = crate::motion::Wheel::default();
                let delta: i32 = if side == 1 { 13 } else { -7 };
                let mut total = 0;
                for _ in 0..delta.abs() {
                    total += delta.signum();
                    wheel.scroll_points(
                        &panes[side],
                        0.,
                        f64::from(delta.signum()),
                        false,
                        spacing,
                    );
                    view.update(id, editor.sender);
                    if total == delta || total.abs() == 1 {
                        Self::check_window_repaint(
                            &editor.ui.window,
                            "partial price rows",
                            panes[0].y(),
                        )?;
                    }
                    let image = native::render(&editor.ui.window)?;
                    for i in 0..2 {
                        let top = view.qa_location(i, 0)?.1;
                        let arrow = view.qa_arrow(i)?.1;
                        if top != before[i] - total || arrow != arrows[i] - total {
                            return Err(format!(
                                "Pane {i}, move {total}: origin {before:?} {arrows:?}, now {top} {arrow}"
                            ));
                        }
                    }
                    if total == 13 {
                        native::save_bitmap(&image, &self.capture)?;
                    }
                }
                eprintln!(
                    "PASS both panes and arrows followed {delta} one-point moves from side {side}"
                );
            }
            let pane = view.editor(side);
            if scrolled
                && (pane.get_absolute_top_line_number() != 97
                    || view.editor(0).get_absolute_top_line_number() != 1)
            {
                return Err("Expected independent keyed viewports".into());
            }
            let price = originals[side].find(prices[side]).unwrap() as i32;
            let (x, y) = pane.position_to_xy(price);
            let (pitch, leading) =
                crate::appearance::row_geometry(&pane, editor.preferences.spacing.get());
            let y = y + (pitch + leading) / 2;
            if distant && !(pane.y()..pane.y() + pane.h()).contains(&y) {
                return Err(format!("Price not visible in pane {side}, y={y}"));
            }
            let x = if self.review_step % 3 == 0 {
                x + 4
            } else {
                let expected = if self.state == "pixel-compare" {
                    originals[1 - side]
                        .lines()
                        .nth(7)
                        .ok_or("Missing price record")?
                } else {
                    prices[1 - side]
                };
                let selected = view.edit(side);
                if selected.as_ref().is_none_or(|(_, s)| s.trim() != expected) {
                    return Err(format!(
                        "{} did not select the price on side {side}, expected {expected:?}, found {selected:?}",
                        self.state
                    ));
                }
                if side == 1 {
                    pane.x() - 14
                } else {
                    pane.x() + pane.w() + 14
                }
            };
            native::click(&editor.ui.window, (x, y))?;
        }
        self.review_step += 1;
        Ok(false)
    }

    fn check_import_copy(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.comparisons.preparing_transfer {
            return Ok(false);
        }
        let id = editor.document().id;
        let view = editor
            .pages
            .get_mut(&id)
            .and_then(|p| p.comparison.as_mut())
            .ok_or("Missing import comparison")?;
        if view.pending || !view.is_current() {
            return Ok(false);
        }
        let ([left, right], _, _) = self.transfer_inputs();
        let right = right.replacen("Line imported", "Line updated", 1);
        let expected = match self.review_step {
            8 => [right.replacen("222", "111", 1), right],
            10 => [left.clone(), left.replacen("111", "222", 1)],
            _ => [left, right],
        };
        let data = view.source();
        let ids = data.ids;
        if data.before.flat() != Some(expected[0].as_str())
            || data.after.flat() != Some(expected[1].as_str())
            || view.qa_count()
                != if matches!(self.review_step, 8 | 10) {
                    1
                } else {
                    2
                }
        {
            return Err(format!(
                "Wrong bytes after import copy step {}",
                self.review_step
            ));
        }
        drop(data);
        match self.review_step {
            7 | 9 => {
                let dest = usize::from(self.review_step == 9);
                let request = view.qa_import_copy(dest)?;
                editor.handle(request);
                if dest == 0 && !editor.comparisons.preparing_transfer {
                    return Err("Import ran inline".into());
                }
            }
            8 | 10 => {
                let dest = usize::from(self.review_step == 10);
                editor.handle(Message::CompareAction(id, ids[dest], Action::Undo));
            }
            _ => {
                eprintln!(
                    "PASS stale bulk copy rejected, updated import transferred, deleted and undone in both panes"
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}
