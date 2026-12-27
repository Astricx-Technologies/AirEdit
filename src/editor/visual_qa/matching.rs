//! Select a suggested rule through the menu, locate one price among
//! 10,000 reordered records, then copy it each way and undo each copy.
use super::*;
use std::fmt::Write as _;

const PRICE: [&str; 2] = ["19.95", "24.99"];

fn sample(format: &str, side: usize, variant: &str) -> String {
    let json = format == "json";
    let mut body = if json {
        "{\n  \"alerts\": [],\n  \"data\": {\n    \"orders\": [\n".to_string()
    } else {
        "orderId,sku,price,timestamp\n".into()
    };
    let stamp = ["08:15", "14:30"][side];
    for row in 0..10000 {
        let id = if side == 0 { row + 1 } else { 10000 - row };
        let sku = if variant == "matching-picker" && id == 203 && side == 1 {
            20003
        } else {
            id
        };
        let price = if id == 4361 { PRICE[side] } else { "12.50" };
        if json {
            let comma = if row == 9999 { "" } else { "," };
            let extra = if matches!(variant, "matching-long" | "matching-pan") && id == 4361 {
                format!(r#""description": "{}", "#, "x".repeat(36_000))
            } else {
                String::new()
            };
            writeln!(body, r#"      {{"orderId": {id}, "sku": "AE-{sku:05}", {extra}"price": {price}, "timestamp": "{stamp}"}}{comma}"#).unwrap();
        } else {
            writeln!(body, "{id},AE-{sku:05},{price},{stamp}").unwrap();
        }
    }
    if json {
        body.push_str("    ]\n  }\n}\n");
    }
    if format == "tsv" {
        body = body.replace(',', "\t");
    }
    body
}

impl Run {
    fn matching_format(&self) -> &'static str {
        match self.state.as_str() {
            "matching-tsv" => "tsv",
            "matching-csv" | "matching-menu" => "csv",
            _ => "json",
        }
    }
    pub(super) fn start_matching(&self, editor: &mut Editor) {
        let ext = self.matching_format();
        editor.set_theme(self.theme);
        for (side, name) in ["orders", "revised"].into_iter().enumerate() {
            let id = editor.next_id();
            let text = sample(ext, side, &self.state);
            editor.documents.push(Document::untitled(
                id,
                format!("{name}.{ext}"),
                &text,
                false,
            ));
        }
        let right = editor.documents.len() - 1;
        editor.activate(right);
        editor.compare_document(editor.documents[right - 1].id);
        self.schedule_tick(editor);
    }

    pub(super) fn check_matching(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if !native::background() {
            return Err("Requires an inactive test window".into());
        }
        if editor.qa_keys_pending()
            || editor.ui.check_strip()?
            || self.issued_at.elapsed() < Duration::from_millis(80)
        {
            return Ok(false);
        }
        let id = editor.document().id;
        let Some(page) = editor.pages.get_mut(&id) else {
            return Ok(false);
        };
        let view = page.comparison.as_mut().ok_or("Expected comparison")?;
        if view.pending || !view.is_current() {
            return Ok(false);
        }
        match self.review_step {
            0 if self.state == "matching-menu" => {
                page.preview_choice(&editor.ui.colors);
                native::attach_menu(&mut editor.ui.window)?;
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
            0 => {
                editor.action(Action::SuggestKeys);
                if !editor.qa_keys_pending() {
                    return Err("No background lookup".into());
                }
                editor.close_palette();
                editor.action(Action::Commands);
                editor.ui.palette_input.set_value("bookmark");
                editor.refresh_palette(true);
            }
            1 => {
                if editor.ui.palette_input.value() != "bookmark"
                    || !editor.ui.palette_input.has_focus()
                {
                    return Err("Cancelled lookup displaced the next command".into());
                }
                editor.close_palette();
                native::select_menu_item("Suggest matching keys…");
                editor
                    .pages
                    .get_mut(&id)
                    .unwrap()
                    .preview_choice(&editor.ui.colors);
            }
            2 => {
                if view.source().keyed.is_some() || view.options().is_some() {
                    return Err("A suggestion applied automatically".into());
                }
                let label = editor
                    .ui
                    .focused_field()
                    .map(|(_, label)| label)
                    .unwrap_or_default();
                if !label.contains("orderId")
                    || !label.contains("10,000 of 10,000 paired")
                    || label.contains("Ignore")
                {
                    return Err(format!(
                        "Incorrect first key {label}, {}",
                        editor.ui.qa_notice()
                    ));
                }
                editor.move_palette(2);
                let second = editor
                    .ui
                    .focused_field()
                    .map(|(_, s)| s)
                    .unwrap_or_default();
                let coverage = if self.state == "matching-picker" {
                    "9,999 of 10,000 paired"
                } else {
                    "10,000 of 10,000 paired"
                };
                if !second.contains(coverage) || !second.contains("sku") {
                    return Err(format!("Incorrect second key {second}"));
                }
                editor.move_palette(-2);
                eprintln!(
                    "PASS canceled worker, menu dispatch, ranked coverage, no implicit exclusions"
                );
                if self.state == "matching-picker" {
                    capture_client(&mut editor.ui.window, &self.capture)?;
                    return Ok(true);
                }
                editor.ui.palette_input.set_value("orderId · Ignore");
                editor.pick_palette(usize::MAX);
            }
            3..=7 => {
                let rule = view.options().ok_or("Missing rule")?;
                if rule.key != "orderId"
                    || rule.ignore != "timestamp"
                    || (self.matching_format() == "json" && rule.path != "/data/orders")
                {
                    return Err("Unexpected mode, path, key or ignored fields".into());
                }
                let side = usize::from(self.review_step < 5);
                let copied = matches!(self.review_step, 4 | 6);
                let expected_count = usize::from(!copied);
                if view.qa_count() != expected_count {
                    return Err(format!(
                        "Expected {expected_count} changes, got {} at step {}",
                        view.qa_count(),
                        self.review_step
                    ));
                }
                let src = view.source();
                for (i, input) in [&src.before, &src.after].into_iter().enumerate() {
                    let mut expected = sample(self.matching_format(), i, &self.state);
                    if copied && i == side {
                        expected = expected.replace(PRICE[i], PRICE[1 - i]);
                    }
                    if input.flat() != Some(expected.as_str()) {
                        return Err("Incorrect bytes after edit or Undo".into());
                    }
                }
                let target = src.ids[side];
                drop(src);
                if copied {
                    editor.handle(Message::CompareAction(id, target, Action::Undo));
                } else {
                    if view
                        .selected_report()
                        .is_none_or(|s| !s.contains("4361") || !s.contains("price"))
                    {
                        return Err("Price was not the only active change".into());
                    }
                    if self.review_step == 3 || self.review_step == 7 {
                        app::flush();
                        for (i, price) in PRICE.iter().enumerate() {
                            let editor = view.editor(i);
                            let (span, _) = view.edit(i).ok_or("Missing changed field")?;
                            let start = editor.position_to_xy(span.start);
                            let end = editor.position_to_xy(span.end);
                            let left = editor.x() + editor.linenumber_width();
                            let right = editor.x() + editor.w() - editor.scrollbar_size();
                            if start.0 < left
                                || end.0 > right
                                || start.0 >= end.0
                                || start.1 < editor.y()
                                || end.1 >= editor.y() + editor.h()
                                || start.1 != end.1
                            {
                                return Err(format!(
                                    "Clipped {price} on side {i} at step {} from {start:?} to {end:?} in {left}..{right}",
                                    self.review_step
                                ));
                            }
                        }
                        eprintln!(
                            "PASS both complete prices on screen after step {}",
                            self.review_step
                        );
                    }
                    if self.review_step == 7 {
                        eprintln!(
                            "PASS one changed price, both directions and both undos across 10000 reordered records"
                        );
                        capture_client(&mut editor.ui.window, &self.capture)?;
                        return Ok(true);
                    }
                    let request = crate::actions::Transfer::block(
                        id,
                        side,
                        view.selected_change().ok_or("Missing price")?,
                        view.generation(),
                    );
                    if self.state == "matching-pan" && self.review_step == 3 {
                        if !self.tested_key {
                            let pane = view.editor(side);
                            let (span, _) = view.edit(side).ok_or("Missing price")?;
                            crate::motion::Wheel::default().scroll_across(&pane, -1_000_000.);
                            native::render(&editor.ui.window)?;
                            let x = pane.position_to_xy(span.start).0;
                            if x < pane.x() + pane.w() {
                                return Err(format!("Failed to hide the price at {x}"));
                            }
                            self.tested_key = true;
                            editor.handle(Message::Transfer(request));
                            self.issued_at = Instant::now();
                            return Ok(false);
                        }
                        if !editor.ui.qa_notice().contains("review") {
                            return Err("No review after revealing a hidden JSON field".into());
                        }
                        eprintln!(
                            "PASS first request revealed the hidden JSON price with both full inputs unchanged"
                        );
                    }
                    editor.handle(Message::Transfer(request));
                }
            }
            _ => unreachable!(),
        }
        self.issued_at = Instant::now();
        self.review_step += 1;
        Ok(false)
    }
}
