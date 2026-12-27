//! An edit near the right edge of a wide record must be visible after
//! jumping with the toolbar, even after independent horizontal scrolling.
use super::*;
use fltk::enums::Damage;
use fltk::text::TextEditor;

const PRICES: [&str; 2] = ["124.95", "187.95"];

fn orders(side: usize) -> String {
    let mut text = String::from("Order     Destination      Price USD   Qty   Service\n");
    let routes = [
        "Osaka", "Mumbai", "London", "Berlin", "Lisbon", "Boston", "Seoul", "Miami",
    ];
    for i in 0..10000 {
        let raised = side == 1 && matches!(i % 12, 2..=4 | 8);
        let cost = 100 + i % 30 + if raised { 56 } else { 0 };
        let units = 10 + i % 40 + if raised { 43 } else { 0 };
        let service = if i % 4 < 2 { "Standard" } else { "Express" };
        text.push_str(&format!(
            "SE-{}  {:<17}{cost}.95      {units}   {service}\n",
            31040 + i,
            routes[i % routes.len()]
        ));
    }
    text
}

impl Run {
    pub(super) fn setup_wide_panes(&self, editor: &mut Editor) {
        editor.set_theme(self.theme);
        for (side, price) in PRICES.into_iter().enumerate() {
            if self.state.starts_with("compare-prices") || self.state == "compare-parts" {
                let text = orders(side);
                let id = editor.next_id();
                let name = ["Orders.txt", "Revised.txt"][side].into();
                editor
                    .documents
                    .push(Document::untitled(id, name, &text, false));
                continue;
            }
            let name = ["catalog", "revised"][side];
            let first_wide = self.state == "compare-wide-unified";
            let version = format!("Inventory snapshot {}\n", side + 1);
            let mut text = if first_wide {
                String::from("Inventory snapshot\n")
            } else {
                version.clone()
            };
            for i in 0..58 {
                let rate = if i == 39 {
                    price.to_string()
                } else {
                    format!("{}.{:02}", 100 + i, (17 * i) % 100)
                };
                let quantity = if i == 39 && side == 1 { 96 } else { 5 + i };
                let city = ["San Francisco", "Amsterdam", "Zürich", "São Paulo"][i % 4];
                text.push_str(&format!("item: FT-{:04}   location: {city:<15}   route: central   category: hardware   class: standard   warehouse: Pacific   estimated dispatch: 2 business days   order: SE-{}   unit price: {rate} USD   quantity: {:02}   stock: available   shipment: ground   contact: sales   service: weekday   updated by: warehouse team\n",2500+i,31040+i,quantity));
            }
            if first_wide {
                text.push_str(&version);
            }
            let id = editor.next_id();
            editor
                .documents
                .push(Document::untitled(id, format!("{name}.txt"), &text, false));
        }
        let last = editor.documents.len() - 1;
        editor.activate(last);
        editor.compare_document(editor.documents[last - 1].id);
        self.schedule_tick(editor);
    }

    pub(super) fn check_wide_panes(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.state == "compare-parts" {
            return self.check_marked_copy(editor);
        }
        let id = editor.document().id;
        let Some(view) = editor
            .pages
            .get_mut(&id)
            .and_then(|p| p.comparison.as_mut())
            .filter(|v| !v.pending && v.is_current())
        else {
            return Ok(false);
        };
        native::render(&editor.ui.window)?;
        if self.state.starts_with("compare-prices") {
            let unified = self.state.ends_with("-unified");
            let count = view.qa_count();
            if count != 1667 || view.selected_change() != Some(0) {
                return Err(format!(
                    "Expected first of 1667 price changes, found {:?} of {count}",
                    view.selected_change()
                ));
            }
            if unified {
                view.qa_show_unified();
                native::capture(&editor.ui.window, &self.capture)?;
            } else {
                native::capture(&editor.ui.window, &self.capture)?;
                let panes = [view.editor(0), view.editor(1)];
                Self::price_scroll(editor, id, panes)?;
            }
            eprintln!("PASS 10000 orders in 1667 blocks, three adjacent prices and one separate");
            return Ok(true);
        }
        let unified = self.state == "compare-wide-unified";
        let second = self.review_step % 2 == 1;
        let wide = second != unified;
        if self.review_step == 0 && (view.qa_count() != 2 || view.selected_change() != Some(0)) {
            return Err(format!(
                "Initial price selection {:?} of {}",
                view.selected_change(),
                view.qa_count()
            ));
        }
        if self.review_step == 0 && !unified {
            for side in 0..2 {
                let pane = view.editor(side);
                let [bar, _] =
                    crate::appearance::text_scrollbars(&pane).ok_or("Missing horizontal bar")?;
                if !bar.visible() || bar.maximum() < 200. {
                    return Err(format!("No horizontal scroll range on pane {side}"));
                }
                crate::motion::Wheel::default().scroll_across(&pane, 90. + 50. * side as f64);
            }
            native::render(&editor.ui.window)?;
            if [view.editor(0).scroll_col(), view.editor(1).scroll_col()] != [90, 140] {
                return Err("Compare lost independent horizontal wheel movement".into());
            }
            eprintln!("PASS independent horizontal wheels");
        } else {
            for (side, price) in PRICES.iter().enumerate() {
                let pane = view.editor(side);
                let offset = pane
                    .buffer()
                    .unwrap()
                    .text()
                    .find(price)
                    .ok_or("No test price")? as i32
                    + 1;
                let (x, y) = pane.position_to_xy(offset);
                if wide
                    && (x < pane.x() + pane.linenumber_width() + 6
                        || x + 48 > pane.x() + pane.w()
                        || y < pane.y()
                        || y + 20 > pane.y() + pane.h())
                {
                    return Err(format!(
                        "Digit on side {side} at ({x}, {y}) outside ({}, {}, {}, {}), scroll {}",
                        pane.x(),
                        pane.y(),
                        pane.w(),
                        pane.h(),
                        pane.scroll_col()
                    ));
                }
                if !wide && pane.scroll_col() != 0 {
                    return Err("Short heading remained offscreen".into());
                }
            }
            if unified && self.review_step == 0 {
                eprintln!("PASS first wide change visible on opening");
            }
            if wide && self.review_step >= 2 {
                if unified {
                    view.qa_wide_unified()?;
                }
                native::capture(&editor.ui.window, &self.capture)?;
                eprintln!("PASS wide prices and short headings visible after navigation");
                return Ok(true);
            }
        }
        view.qa_step_change(!second)?;
        self.review_step += 1;
        Ok(false)
    }

    fn price_scroll(editor: &mut Editor, id: u64, panes: [TextEditor; 2]) -> Result<(), String> {
        let mut samples = Vec::with_capacity(40);
        let mut handlers = Vec::with_capacity(40);
        let visible_top = editor.ui.workbench_bounds().1;
        let check_change = |editor: &Editor, index: usize| {
            let current = editor.pages[&id].comparison.as_ref().unwrap();
            if current.selected_change() != Some(index)
                || current.qa_ordinal() != format!("{} of 1667", index + 1)
            {
                return Err(format!(
                    "Expected price block {}, saw {}",
                    index + 1,
                    current.qa_ordinal()
                ));
            }
            Ok(())
        };
        app::flush();
        #[cfg(pixel_scroll)]
        Self::price_glide(editor, id, &panes)?;
        for step in 1..=45 {
            let start = Instant::now();
            if !crate::motion::Wheel::default().scroll(&panes[1], 2) {
                return Err("Missing price scroll".into());
            }
            editor.update();
            if step > 5
                && (editor.ui.window.damage_type().contains(Damage::All)
                    || panes.iter().any(|p| p.damage_type().contains(Damage::All)))
            {
                return Err(format!("Full layout during price scroll at step {step}"));
            }
            app::flush();
            let flushed = start.elapsed().as_secs_f64() * 1000.;
            native::render(&editor.ui.window)?;
            if step > 5 {
                samples.push(start.elapsed().as_secs_f64() * 1000.);
                handlers.push(flushed);
            }
            if panes
                .iter()
                .any(|p| p.get_absolute_top_line_number() != 1 + step * 6)
            {
                return Err(format!("Price panes separated on step {step}"));
            }
            check_change(editor, step as usize)?;
            if matches!(step, 9 | 42) {
                Self::check_repaint_from(editor, "price rows", visible_top)?;
            }
        }
        // Reverse from a two-digit counter to a one-digit counter
        // and inspect the toolbar before requesting another image.
        if !crate::motion::Wheel::default().scroll(&panes[0], -90) {
            return Err("Cannot reverse through orders".into());
        }
        editor.update();
        check_change(editor, 0)?;
        Self::check_repaint_from(editor, "shorter price counter", visible_top)?;
        let size = panes[0].text_size();
        editor.action(Action::FontIncrease);
        if !crate::motion::Wheel::default().scroll(&panes[1], 2) {
            return Err("Cannot scroll after font adjustment".into());
        }
        editor.update();
        if panes.iter().any(|p| !p.damage_type().contains(Damage::All)) {
            return Err("Scroll dropped pending font layout".into());
        }
        Self::check_repaint_from(editor, "concurrent font and price scroll", visible_top)?;
        if panes
            .iter()
            .any(|p| p.text_size() != size + 1 || p.get_absolute_top_line_number() != 7)
        {
            return Err(format!(
                "Font or scroll lost during combined update: {:?}",
                panes
                    .each_ref()
                    .map(|p| (p.text_size(), p.get_absolute_top_line_number()))
            ));
        }
        check_change(editor, 1)?;
        eprintln!("PASS 40 partial price scrolls, counter reversal and concurrent font layout");
        samples.sort_by(f64::total_cmp);
        handlers.sort_by(f64::total_cmp);
        eprintln!(
            "Price scrolling through flush: median {:.3} ms, p95 {:.3} ms",
            handlers[20], handlers[37]
        );
        eprintln!(
            "Price scrolling through client image: median {:.3} ms, p95 {:.3} ms",
            samples[20], samples[37]
        );
        eprintln!(
            "Price scrolls through flush over 8.33 ms: {} of 40, over 16.67 ms: {} of 40, slowest {:.3} ms",
            handlers.iter().filter(|&&ms| ms > 1000. / 120.).count(),
            handlers.iter().filter(|&&ms| ms > 1000. / 60.).count(),
            handlers[39]
        );
        Ok(())
    }

    fn check_marked_copy(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let id = editor.document().id;
        let Some(view) = editor
            .pages
            .get(&id)
            .and_then(|p| p.comparison.as_ref())
            .filter(|v| !v.pending && v.is_current())
        else {
            return Ok(false);
        };
        native::render(&editor.ui.window)?;
        let ids = view.source().ids;
        let mut expected = [0, 1].map(orders);
        let start = expected[0].find("SE-31043").ok_or("Order missing")?;
        let price = start + expected[0][start..].find("103.95").ok_or("Price missing")?;
        let qty = price + "103.95      ".len();
        match self.review_step {
            1 => expected[1].replace_range(price..price + 6, "103.95"),
            3 => expected[0].replace_range(qty..qty + 2, "56"),
            _ => {}
        }
        for side in 0..2 {
            let doc = &editor.documents[editor.tab_index(ids[side]).ok_or("Order tab missing")?];
            if doc.buffer.text() != expected[side] {
                return Err(format!(
                    "Wrong value or unrelated edit on side {side} at step {}",
                    self.review_step
                ));
            }
        }
        match self.review_step {
            1 | 3 => {
                let side = usize::from(self.review_step == 1);
                if view.selected.get() != side {
                    return Err("Undo is not targeting the destination".into());
                }
                editor.handle(Message::CompareAction(id, ids[side], Action::Undo));
            }
            4 => {
                let mut stale =
                    crate::actions::Transfer::block(id, 1, 0, view.generation().wrapping_sub(1));
                stale.mark = Some(crate::actions::TransferPart::Text(
                    crate::actions::Underline { row: 1, part: 0 },
                ));
                editor.handle(Message::Transfer(stale));
            }
            step => {
                let from_right = step == 2;
                let pane = view.editor(usize::from(from_right));
                let pos = if from_right { qty } else { price + 1 };
                let (x, y) = pane.position_to_xy(pos as i32);
                let point = (x + 4, y + 9);
                if step < 4 {
                    native::select_menu_item(if from_right {
                        "Copy Underlined Text to Left"
                    } else {
                        "Copy Underlined Text to Right"
                    });
                }
                native::control_click(&editor.ui.window, point)?;
                if step > 4 {
                    native::attach_menu(&mut editor.ui.window)?;
                    native::capture(&editor.ui.window, &self.capture)?;
                    eprintln!(
                        "PASS isolated price and quantity transfers, Undo both ways and stale action rejection"
                    );
                    return Ok(true);
                }
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}
