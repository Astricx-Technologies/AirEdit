//! Compare two generated, unsaved JSON drafts. No files or clipboard access.
use super::*;
use std::fmt::Write as _;

fn orders(side: usize) -> String {
    sample(side, 350)
}

fn sample(side: usize, rows: usize) -> String {
    let mut text = String::from("{\n  \"customer\": \"東京\",\n  \"orders\": [\n");
    for n in 0..rows {
        let comma = if n == 0 { "" } else { ",\n" };
        let price = if n + 33 == rows {
            ["185.30", "217.45"][side]
        } else {
            ["18", "25"][side]
        };
        write!(text, r#"{comma}    {{"id": {n}, "price": {price}}}"#).unwrap();
    }
    let branch = ["billing", "shipping"][side];
    let city = ["Zürich", "मुंबई"][side];
    write!(text, "\n  ],\n  \"{branch}\": {{\n    \"address\": {{\n      \"city\": \"{city}\",\n      \"region\": \"East\"\n    }}\n  }}\n}}\n").unwrap();
    text
}

impl Run {
    pub(super) fn start_branches(&self, editor: &mut Editor) {
        editor.set_theme(self.theme);
        let rows = if self.state == "json-diff-volume" || self.state.starts_with("json-diff-value-")
        {
            10_000
        } else {
            350
        };
        for (side, name) in ["orders.json", "revised.json"].into_iter().enumerate() {
            let body = if self.state.starts_with("json-diff-branch-") {
                invoice(side, side)
            } else {
                sample(side, rows)
            };
            let id = editor.next_id();
            editor
                .documents
                .push(Document::untitled(id, name.into(), &body, false));
        }
        let right = editor.documents.len() - 1;
        editor.activate(right);
        editor.compare_document(editor.documents[right - 1].id);
        self.schedule_tick(editor);
    }

    pub(super) fn check_branches(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if !native::background() {
            return Err("Requires an inactive test window".into());
        }
        if editor.json_waiting()
            || editor.ui.check_strip()?
            || self.issued_at.elapsed() < Duration::from_millis(90)
        {
            return Ok(false);
        }
        let id = editor.document().id;
        let Some(view) = editor.pages.get(&id).and_then(|p| p.comparison.as_ref()) else {
            return Ok(false);
        };
        if view.pending || !view.is_current() {
            return Ok(false);
        }
        let label = editor
            .ui
            .focused_field()
            .map(|(_, label)| label)
            .unwrap_or_default();
        let filter = |editor: &mut Editor, text| {
            editor.ui.palette_input.set_value(text);
            editor.refresh_palette(true);
        };
        let state = self.state.trim_start_matches("json-diff-");
        if let Some(direction) = state.strip_prefix("branch-") {
            let direction = direction.to_owned();
            return self.check_branch_copy(editor, &direction);
        }
        let memory = matches!(state, "value-memory" | "value-bitmaps");
        let bitmap = state != "value-memory";
        let cycle = self.review_step / 6;
        let step = self.review_step % 6;
        let copy = if memory {
            // Sample the displayed comparison before opening the JSON browser.
            // Give the compositor time to retire the initial window surfaces.
            if self.review_step == 0 && self.issued_at.elapsed() < Duration::from_secs(1) {
                return Ok(false);
            }
            native::check_inactive(native::native(&editor.ui.window)?)?;
            if cycle == 5 {
                if self.issued_at.elapsed() < Duration::from_secs(1) {
                    return Ok(false);
                }
                native::log_peak_rss("settled");
                eprintln!("PASS 5 cycles of search, transfer and Undo, bitmaps {bitmap}");
                return Ok(true);
            }
            native::log_peak_rss(&format!("cycle {cycle} step {step}"));
            Some(if cycle.is_multiple_of(2) {
                "left"
            } else {
                "right"
            })
        } else {
            state.strip_prefix("value-")
        };
        let state = if copy.is_some() { "volume" } else { state };
        let check = |expected: &str| {
            if !editor.ui.palette_input.has_focus() || !label.contains(expected) {
                Err(format!(
                    "Expected {expected} in focused picker, got {label}"
                ))
            } else {
                Ok(())
            }
        };
        let capture = |editor: &mut Editor| {
            capture_client(&mut editor.ui.window, &self.capture)?;
            Ok(true)
        };
        let key = |code| native::filter_key(&editor.ui.window, code);
        match (state, if memory { step } else { self.review_step }) {
            ("cancel", 0) => {
                editor.action(Action::JsonChanges);
                editor.close_palette();
                editor.action(Action::Commands);
                filter(editor, "bookmark");
            }
            ("cancel", 1) => {
                check("Bookmark")?;
                if editor.ui.palette_input.value() != "bookmark" {
                    return Err("Late result replaced the query".into());
                }
                eprintln!("PASS closing a pending comparison kept the next command focused");
                return capture(editor);
            }
            ("rapid", 0) => {
                editor.action(Action::JsonChanges);
                for query in ["other", "price", "217", "Zürich", "ORDERS[317].price"] {
                    filter(editor, query);
                }
                editor.pick_palette(usize::MAX);
            }
            (_, 0) => editor.action(Action::JsonChanges),
            ("added" | "removed" | "browse" | "whole", 1) => {
                check("billing")?;
                if state == "removed" {
                    key(124)?;
                } else {
                    editor.pick_palette(2);
                }
            }
            ("added" | "removed" | "browse" | "whole", 2) => {
                check("address")?;
                key(124)?;
            }
            ("added" | "removed" | "browse" | "whole", 3) => {
                check("city")?;
                check(if state == "removed" {
                    "Removed"
                } else {
                    "Added"
                })?;
                key(123)?;
            }
            ("added" | "removed" | "browse" | "whole", 4) => {
                check("address")?;
                key(124)?;
            }
            ("added" | "removed" | "browse" | "whole", 5) => {
                check("city")?;
                check(if state == "removed" {
                    "billing.address"
                } else {
                    "shipping.address"
                })?;
                eprintln!(
                    "PASS expanded a one-sided branch, navigated back and restored the focused field"
                );
                if state == "browse" {
                    return capture(editor);
                }
                if state == "whole" {
                    editor.pick_palette(3);
                } else {
                    key(36)?;
                }
            }
            ("added" | "removed" | "whole", 6) => {
                let side = usize::from(state != "removed");
                let expected = if state == "whole" {
                    "{\n      \"city\": \"मुंबई\",\n      \"region\": \"East\"\n    }"
                } else {
                    ["\"Zürich\"", "\"मुंबई\""][side]
                };
                if !view.editor(side).has_focus()
                    || view.selected.get() != side
                    || view.editor(side).buffer().unwrap().selection_text() != expected
                    || view.editor(1 - side).buffer().unwrap().selected()
                {
                    return Err(format!("Selection or focus on wrong side of {state}"));
                }
                if state != "whole"
                    && (view.selected_change() != Some(2) || view.qa_ordinal() != "3 of 3")
                {
                    return Err(format!(
                        "Expected third difference under the city selection, got {}",
                        view.qa_ordinal()
                    ));
                }
                if state != "whole" {
                    let (range, replacement) =
                        view.edit(1 - side).ok_or("Missing city transfer")?;
                    let other = orders(1 - side);
                    if !replacement.contains(expected)
                        || !other[range.start as usize..range.end as usize].contains("city")
                    {
                        return Err("Wrong target for the pending transfer".into());
                    }
                    eprintln!("PASS 3 of 3 and a pending transfer of the city line only");
                }
                for i in 0..2 {
                    if view.editor(i).buffer().unwrap().text() != orders(i) {
                        return Err("Changed an input".into());
                    }
                }
                eprintln!(
                    "PASS selected only the {state} value and focused its pane, inputs unchanged"
                );
                if state == "whole" {
                    return capture(editor);
                }
                let request = view.qa_copy(1 - side)?;
                capture_client(&mut editor.ui.window, &self.capture)?;
                editor.handle(request);
            }
            ("added" | "removed", 7 | 8) => {
                let dest = usize::from(state == "removed");
                let cities = ["Zürich", "मुंबई"];
                for i in 0..2 {
                    let mut expected = orders(i);
                    if self.review_step == 7 && dest == i {
                        expected = expected.replace(cities[i], cities[1 - i]);
                    }
                    if view.editor(i).buffer().unwrap().text() != expected {
                        return Err(format!(
                            "Incorrect bytes after city transfer or Undo on side {i}"
                        ));
                    }
                }
                if self.review_step == 8 {
                    eprintln!(
                        "PASS city transfer to side {dest} and Undo, all other bytes untouched"
                    );
                    return Ok(true);
                }
                let target = view.source().ids[dest];
                editor.handle(Message::CompareAction(id, target, Action::Undo));
            }
            ("volume", 1) => {
                check("billing")?;
                filter(editor, "price");
            }
            ("volume", 2) => {
                check("1–100 of 10000")?;
                check("orders[0].price")?;
                for query in ["p", "pr", "pri", "price", "no such field", "217.45"] {
                    filter(editor, query);
                }
                editor.pick_palette(usize::MAX);
            }
            ("volume", 3) => {
                for side in 0..2 {
                    let pane = view.editor(side);
                    let buffer = pane.buffer().unwrap();
                    let price = ["185.30", "217.45"][side];
                    let original = sample(side, 10_000);
                    if buffer.text() != original
                        || buffer.selection_text() != price
                        || pane.insert_position() != original.find(price).unwrap() as i32
                    {
                        return Err(format!("Latest query lost its target on side {side}"));
                    }
                }
                eprintln!(
                    "PASS 10,000 JSON changes, latest of six overlapping filters revealed order 9967 in both panes"
                );
                let Some(direction) = copy else {
                    return capture(editor);
                };
                let window = editor.ui.window.clone();
                if bitmap {
                    native::render(&window)?;
                } else {
                    app::flush();
                }
                match direction {
                    "stale" | "away" => {
                        let request = view.qa_delayed_value()?;
                        if direction == "away" {
                            if !crate::motion::Wheel::default().scroll(&view.editor(1), -18) {
                                return Err("Could not scroll away".into());
                            }
                            native::render(&window)?;
                        } else {
                            view.editor(0).buffer().unwrap().unselect();
                        }
                        editor.handle(request);
                    }
                    "left" => {
                        native::select_menu_item("Copy JSON Value to Left");
                        native::filter_key(&window, 109)?;
                    }
                    "right" => {
                        native::select_menu_item("Copy JSON Value to Right");
                        let pane = view.editor(0);
                        let (x, y) = pane.position_to_xy(pane.insert_position() + 1);
                        native::control_click(&window, (x + 3, y + 9))?;
                    }
                    "menu" => {
                        self.transfer_bridge.qa_transfer_hint(editor, false)?;
                        self.transfer_bridge.qa_transfer_hint(editor, true)?;
                        native::filter_key(&window, 109)?;
                        native::attach_menu(&mut editor.ui.window)?;
                        native::capture(&window, &self.capture)?;
                        return Ok(true);
                    }
                    _ => return Err("Unknown JSON transfer".into()),
                }
            }
            ("volume", 4) if matches!(copy, Some("stale" | "away")) => {
                let expected = if copy == Some("away") {
                    "out of view"
                } else {
                    "Select the JSON value"
                };
                if !editor.ui.qa_notice().contains(expected)
                    || (0..2).any(|i| view.editor(i).buffer().unwrap().text() != sample(i, 10_000))
                {
                    return Err(format!(
                        "Expected {expected} after delayed JSON transfer, got {}",
                        editor.ui.qa_notice()
                    ));
                }
                eprintln!(
                    "PASS rejected delayed JSON transfer after selection or viewport changed"
                );
                return capture(editor);
            }
            ("volume", 4 | 5) => {
                let dest = usize::from(copy == Some("right"));
                let amounts = ["185.30", "217.45"];
                for side in 0..2 {
                    let mut expected = sample(side, 10_000);
                    if step == 4 && side == dest {
                        expected = expected.replacen(amounts[dest], amounts[1 - dest], 1);
                    }
                    if view.editor(side).buffer().unwrap().text() != expected {
                        return Err(format!(
                            "Wrong result on side {side} after JSON value transfer at step {}",
                            self.review_step
                        ));
                    }
                }
                if step == 5 {
                    eprintln!(
                        "PASS exact JSON transfer to side {dest}, 9,999 adjacent changes intact, Undo verified byte for byte"
                    );
                    if memory {
                        self.issued_at = Instant::now();
                        self.review_step += 1;
                        return Ok(false);
                    }
                    return Ok(true);
                }
                if view.selected.get() != dest {
                    return Err("Wrong JSON destination for undo".into());
                }
                if !editor.ui.qa_notice().is_empty() {
                    return Err(format!(
                        "Stale JSON guidance after copying: {}",
                        editor.ui.qa_notice()
                    ));
                }
                if view.selected_change().is_some() || view.qa_can_copy(dest) {
                    return Err(format!(
                        "Resolving one value armed an unrelated block at {}",
                        view.qa_ordinal()
                    ));
                }
                let doc = view.source().ids[dest];
                if bitmap {
                    capture_client(&mut editor.ui.window, &self.capture)?;
                } else {
                    app::flush();
                }
                editor.handle(Message::CompareAction(id, doc, Action::Undo));
            }
            ("stale", 1) => filter(editor, "217.45"),
            ("stale", 2) => {
                check("orders[317].price")?;
                let mut pane = view.editor(0).buffer().unwrap();
                pane.insert(0, " ");
                editor.pick_palette(usize::MAX);
                if editor.ui.palette_input.visible_r()
                    || !editor.ui.qa_notice().contains("JSON changed")
                    || pane.selected()
                {
                    return Err("Stale spans applied after an edit".into());
                }
                eprintln!("PASS rejected stale result after a pane edit");
                return capture(editor);
            }
            ("pages", 1) => filter(editor, "price"),
            ("pages", 2) => {
                check("1–100 of 350")?;
                editor.pick_palette(100);
            }
            ("pages", 3) => {
                check("101–200 of 350")?;
                check("orders[100].price")?;
                if editor.ui.palette_input.value() != "price" {
                    return Err("Paging cleared the query".into());
                }
                eprintln!("PASS next page retained query and selected the first data row");
                return capture(editor);
            }
            ("locate" | "search", 1) => filter(editor, "217.45"),
            ("locate" | "search", 2) => {
                for part in ["orders[317].price", "185.30", "217.45"] {
                    check(part)?;
                }
                if state == "search" {
                    return capture(editor);
                }
                key(36)?;
            }
            ("locate", 3) | ("rapid", 1) => {
                for (side, price) in ["185.30", "217.45"].iter().enumerate() {
                    let pane = view.editor(side);
                    let buffer = pane.buffer().ok_or("Missing JSON pane")?;
                    let y = pane.position_to_xy(pane.insert_position()).1 - pane.y();
                    if buffer.selection_text() != *price
                        || buffer.text() != orders(side)
                        || !(pane.h() / 3..pane.h() * 2 / 3).contains(&y)
                    {
                        return Err(format!(
                            "Incorrect JSON selection or placement on side {side} at {y}/{}",
                            pane.h()
                        ));
                    }
                }
                eprintln!(
                    "PASS found and centered a price beyond three pages, original drafts unchanged"
                );
                return capture(editor);
            }
            _ => return Err("Unexpected JSON navigation state".into()),
        }
        self.issued_at = Instant::now();
        self.review_step += 1;
        Ok(false)
    }
}

// The brace, route and closing brace stay unchanged. The selected object
// crosses two independent text differences and has a different height.
fn delivery(side: usize) -> &'static str {
    [
        r#"{
    "city": "München",
    "route": "A",
    "stops": [
      "東京",
      "京都"
    ]
  }"#,
        r#"{
    "city": "मुंबई",
    "route": "A",
    "stops": ["दिल्ली"]
  }"#,
    ][side]
}

fn invoice(side: usize, value: usize) -> String {
    format!(
        "{{\n  \"delivery\": {},\n  \"price\": {}\n}}\n",
        delivery(value),
        ["18.50", "99.95"][side]
    )
}

impl Run {
    fn check_branch_copy(&mut self, editor: &mut Editor, direction: &str) -> Result<bool, String> {
        let id = editor.document().id;
        let view = editor.pages[&id].comparison.as_ref().unwrap();
        let window = editor.ui.window.clone();
        let dest = usize::from(direction == "right");
        match self.review_step {
            0 => editor.action(Action::JsonChanges),
            1 => native::filter_key(&window, 124)?,
            2 => editor.pick_palette(3), // Up, city, stops, Select this branch
            3 => {
                if editor.ui.palette_input.visible_r()
                    || (0..2)
                        .any(|i| view.editor(i).buffer().unwrap().selection_text() != delivery(i))
                    || !view.has_json_pair()
                {
                    return Err("The highlighted multiline JSON branch cannot be copied".into());
                }
                native::render(&window)?;
                self.transfer_bridge.qa_transfer_hint(editor, false)?;
                self.transfer_bridge.qa_transfer_hint(editor, true)?;
                match direction {
                    "stale" => {
                        let pending = view.qa_delayed_value()?;
                        view.editor(1).buffer().unwrap().unselect();
                        editor.handle(pending);
                    }
                    "left" => {
                        native::select_menu_item("Copy JSON Branch to Left");
                        native::filter_key(&window, 109)?;
                    }
                    "right" | "menu" => {
                        let pane = view.editor(0);
                        let position = invoice(0, 0).find("route").unwrap();
                        let (x, y) = pane.position_to_xy(position as i32);
                        if direction == "right" {
                            native::select_menu_item("Copy JSON Branch to Right");
                        }
                        native::control_click(&window, (x + 2, y + 9))?;
                        if direction == "menu" {
                            native::attach_menu(&mut editor.ui.window)?;
                            native::capture(&window, &self.capture)?;
                            return Ok(true);
                        }
                    }
                    _ => return Err("Unexpected branch direction".into()),
                }
            }
            4 | 5 => {
                let copied = self.review_step == 4 && direction != "stale";
                for side in 0..2 {
                    let other = copied && side == dest;
                    let expected = invoice(side, if other { 1 - side } else { side });
                    if view.editor(side).buffer().unwrap().text() != expected {
                        return Err(format!(
                            "Unexpected branch edit in pane {side} at step {}: {}",
                            self.review_step,
                            editor.ui.qa_notice()
                        ));
                    }
                }
                if direction == "stale" {
                    if !editor.ui.qa_notice().contains("Select the JSON value") {
                        return Err("Stale branch copy did not report a changed selection".into());
                    }
                    eprintln!("PASS cancelled a stale JSON branch copy");
                    capture_client(&mut editor.ui.window, &self.capture)?;
                    return Ok(true);
                }
                if !copied {
                    eprintln!(
                        "PASS copied a multiline JSON branch to {direction}, preserved neighboring price and verified Undo byte for byte"
                    );
                    return Ok(true);
                }
                if view.selected.get() != dest
                    || !view.editor(dest).has_focus()
                    || view.has_json_pair()
                {
                    return Err("The destination is not ready for Undo".into());
                }
                let doc = view.source().ids[dest];
                capture_client(&mut editor.ui.window, &self.capture)?;
                editor.handle(Message::CompareAction(id, doc, Action::Undo));
            }
            _ => return Err("Unexpected branch step".into()),
        }
        self.issued_at = Instant::now();
        self.review_step += 1;
        Ok(false)
    }
}
