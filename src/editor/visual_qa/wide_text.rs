use super::*;
use crate::buffer::Buffer;
use fltk::prelude::*;
use fltk::text::{PositionType, TextEditor};

const PRICE: [&str; 2] = ["218.95", "136.00"];

fn source(state: &str, side: usize) -> String {
    let mixed = state.contains("mixed");
    let small = state.contains("small") || mixed;
    let mut doc = String::new();
    let pad = "A43,B18,C72,".repeat(if small { 3650 } else { 19400 });
    let pad = if mixed {
        format!("{}{}", "東京\tपुणे 👩🏾‍💻 ".repeat(100), pad)
    } else {
        pad
    };
    let after = if mixed {
        "\t東京 · पुणे"
    } else {
        "tracking active"
    };
    for row in 0..if small { 4 } else { 12 } {
        let price = if row == 2 { PRICE[side] } else { "110.50" };
        let city = ["Osaka", "London", "Mumbai", "Lisbon"][row % 4];
        doc.push_str(&format!("{pad} Shipment {:04} | {city:<8} | USD {price} | ready for pickup | hub {} | dock 8 | {after} | {}\n", row+1,row+14,"box,parcel,".repeat(13)));
    }
    doc
}

impl Run {
    pub(super) fn open_wide_text(&self, editor: &mut Editor) {
        editor.set_theme(self.theme);
        let compare = self.state.ends_with("compare") || self.state == "window-wide";
        let split = self.state.ends_with("split");
        for side in 0..=usize::from(compare || split) {
            let text = source(&self.state, side);
            let id = editor.next_id();
            let name = ["Dispatch.txt", "Revised.txt"][side];
            editor
                .documents
                .push(Document::untitled(id, name.into(), &text, false));
        }
        let last = editor.documents.len() - 1;
        editor.activate(last - usize::from(split));
        if split {
            editor.toggle_split();
        } else if compare {
            editor.compare_document(editor.documents[last - 1].id);
        }
        self.schedule_tick(editor);
    }

    pub(super) fn wide_window(&self, editor: &Editor, setup: bool) -> Result<bool, String> {
        let Some(view) = editor
            .pages
            .get(&editor.document().id)
            .and_then(|p| p.comparison.as_ref())
        else {
            return Ok(false);
        };
        if view.pending || !view.is_current() {
            return Ok(false);
        }
        if setup {
            native::render(&editor.ui.window)?;
            view.selected.set(1);
        }
        for (side, price) in PRICE.iter().enumerate() {
            let mut pane = view.editor(side);
            let mut b = pane.buffer().ok_or("No wide pane")?;
            if setup {
                let at = b.text().find(price).ok_or("No price")? as i32;
                let left = pane.x() + pane.linenumber_width() + 3;
                let col = pane.scroll_col() + pane.position_to_xy(at).0 - left - 110;
                pane.set_insert_position(at + 6);
                b.select(at, at + 6);
                crate::motion::scroll_to(&mut pane, 1, col);
                if side == 1 {
                    pane.take_focus().map_err(|e| e.to_string())?;
                }
            } else {
                let (from, to) = b.selection_position().ok_or("Lost selection")?;
                let (x, y) = pane.position_to_xy(from);
                if b.selection_text() != *price
                    || pane.insert_position() != to
                    || (side == 1 && !pane.has_focus())
                    || Buffer::hit(&pane, x + 1, y + 8, PositionType::Cursor) != from
                {
                    return Err(format!("Lost price or focus in pane {side}"));
                }
                check_position(&pane, x, y, side)?;
            }
        }
        Ok(true)
    }

    fn check_zoom(&self, editor: &mut Editor, mut panes: Vec<TextEditor>) -> Result<bool, String> {
        let window = editor.ui.window.clone();
        native::render(&window)?;
        let mut targets = Vec::new();
        for (side, pane) in panes.iter_mut().enumerate() {
            let mut b = pane.buffer().ok_or("Missing pane")?;
            let at = b.text().find(PRICE[side]).ok_or("Missing price")? as i32;
            pane.set_insert_position(at + 6);
            b.select(at, at + 6);
            let (x, _) = pane.position_to_xy(at);
            let left = pane.x() + pane.linenumber_width() + 3;
            let col = pane.scroll_col() + x - left - (pane.w() - pane.linenumber_width()) / 2;
            let shift = if self.state.ends_with("split") && side == 1 {
                100
            } else {
                0
            };
            crate::motion::scroll_to(pane, 1, col + shift);
            targets.push(at);
        }
        panes
            .last_mut()
            .unwrap()
            .take_focus()
            .map_err(|e| e.to_string())?;
        if self.state.ends_with("split") {
            editor.handle(Message::FocusPane(true));
        }
        fltk::app::flush();
        editor.update();
        let origins: Vec<i32> = panes
            .iter()
            .map(|p| p.position_to_xy(p.insert_position()).0)
            .collect();
        let mut moved = 0;
        for stage in [
            "start", "larger", "spaced", "mono", "sans", "default", "reset",
        ] {
            let now = Instant::now();
            match stage {
                "larger" => editor.action(Action::FontIncrease),
                "spaced" => editor.action(Action::LineSpacing(2)),
                "mono" => editor.apply_font(Some("Menlo".into())),
                "sans" => editor.apply_font(Some("Arial".into())),
                "default" => editor.apply_font(None),
                "reset" => {
                    editor.action(Action::LineSpacing(-2));
                    editor.action(Action::FontReset);
                }
                _ => {}
            }
            fltk::app::flush();
            let flush = now.elapsed().as_secs_f64() * 1000.;
            let image = native::render(&window)?;
            eprintln!(
                "Zoom {stage} flush {flush:.2} ms, capture {:.2} ms",
                now.elapsed().as_secs_f64() * 1000.
            );
            native::save_bitmap(&image, &self.capture.with_extension(format!("{stage}.png")))?;
            if !panes.last().unwrap().has_focus() {
                return Err(format!("Font change took focus from the editor at {stage}"));
            }
            for (side, pane) in panes.iter().enumerate() {
                let at = targets[side];
                let (x, y) = pane.position_to_xy(at);
                let (end, _) = pane.position_to_xy(at + 6);
                let left = pane.x() + pane.linenumber_width() + 3;
                let right = pane.x() + pane.w() - 10;
                let size = pane.text_size();
                eprintln!(
                    "Price {stage} {side} {x}..{end} at {y}, area {left}..{right} size {size} scroll {}",
                    pane.scroll_col()
                );
                if size != editor.editor_size
                    || pane.insert_position() != at + 6
                    || pane.buffer().unwrap().selection_position() != Some((at, at + 6))
                {
                    return Err(format!("Lost selection or size in {stage} {side}"));
                }
                if x < left || end > right || x >= end || end.abs_diff(origins[side]) > 1 {
                    moved += 1;
                } else if Buffer::hit(pane, x + 1, y + 7, PositionType::Cursor) != at {
                    return Err(format!("Incorrect pointer mapping in {stage} {side}"));
                }
                // In the wider editor the next tab stop is also visible.
                // Check both sides of it, including fractional-width fonts.
                if self.state == "record-zoom-mixed" {
                    let text = pane.buffer().unwrap().text();
                    let suffix =
                        at + text[at as usize..].find("東京").ok_or("Missing suffix")? as i32;
                    let (tx, _) = pane.position_to_xy(suffix);
                    if tx < end
                        || tx + 14 > right
                        || Buffer::hit(pane, tx + 1, y + 7, PositionType::Cursor) != suffix
                        || Buffer::hit(pane, tx - 1, y + 7, PositionType::Character) != suffix - 1
                    {
                        return Err(format!("Incorrect tab boundary at {tx} in {stage}"));
                    }
                    eprintln!("After tab {stage} at {tx} {y}");
                }
            }
            Self::check_repaint_from(editor, stage, panes[0].y())?;
        }
        if moved > 0 {
            return Err(format!("{moved} views lost the selected price"));
        }
        native::capture(&window, &self.capture)?;
        eprintln!("PASS changing font, size and spacing kept each selection in view");
        // Leave the caret at the start of the file while reading a distant
        // column. Zoom should follow the visible glyph, not the caret.
        let mut reading = Vec::new();
        for pane in &mut panes {
            pane.buffer().unwrap().unselect();
            pane.set_insert_position(0);
        }
        fltk::app::flush();
        for pane in &panes {
            let byte = Buffer::viewport_hit(
                pane,
                pane.x() + pane.linenumber_width() + 11,
                pane.y() + 6,
                PositionType::Cursor,
            )
            .ok_or("Missing visible text anchor")?;
            if byte == 0 || pane.scroll_col() < 4096 {
                return Err("Reading test did not start in a distant column".into());
            }
            reading.push((byte, pane.position_to_xy(byte).0));
        }
        editor.action(Action::FontIncrease);
        fltk::app::flush();
        for (pane, (byte, x)) in panes.iter().zip(reading) {
            if pane.insert_position() != 0 || pane.position_to_xy(byte).0.abs_diff(x) > 1 {
                return Err("Zoom moved the reading position toward an offscreen cursor".into());
            }
        }
        Self::check_repaint_from(editor, "reading", panes[0].y())?;
        eprintln!("PASS changing size with an offscreen caret kept the reading position");
        Ok(true)
    }

    pub(super) fn check_wide_text(&mut self, editor: &mut Editor) -> Result<bool, String> {
        editor.update();
        let compare = self.state.ends_with("compare");
        let panes = if compare {
            let Some(view) = editor
                .pages
                .get(&editor.document().id)
                .and_then(|p| p.comparison.as_ref())
                .filter(|v| v.is_current() && !v.pending)
            else {
                return Ok(false);
            };
            vec![view.editor(0), view.editor(1)]
        } else if self.state.ends_with("split") {
            vec![
                editor.ui.editor_at(false).clone(),
                editor.ui.editor_at(true).clone(),
            ]
        } else {
            vec![editor.ui.editor.clone()]
        };
        if editor.ui.check_strip()? || editor.find.qa_busy() {
            return Ok(false);
        }
        if self.state.starts_with("record-zoom-") {
            return self.check_zoom(editor, panes);
        }
        let window = editor.ui.window.clone();
        if self.review_step == 0 {
            native::render(&window)?;
            let pan_start = Instant::now();
            for (side, mut pane) in panes.into_iter().enumerate() {
                let text = pane.buffer().unwrap().text();
                let at = text.find(PRICE[side]).ok_or("No test price")? as i32;
                let (x, _) = pane.position_to_xy(at);
                let left = pane.x() + pane.linenumber_width() + 3;
                let col = pane.scroll_col() + x - left - (pane.w() - pane.linenumber_width()) / 2;
                crate::motion::scroll_to(&mut pane, 1, col);
            }
            flush_and_measure(&window, pan_start, "Reveal including lookup")?;
        } else if self.review_step == 1 {
            let start = Instant::now();
            for mut pane in panes.iter().cloned() {
                pane.redraw();
            }
            fltk::app::flush();
            native::render(&window)?;
            eprintln!(
                "Redraw and capture in {:.2} ms",
                start.elapsed().as_secs_f64() * 1000.
            );
            for (side, pane) in panes.iter().enumerate() {
                let text = pane.buffer().unwrap().text();
                let at = text.find(PRICE[side]).ok_or("No test price")? as i32;
                let (x, y) = pane.position_to_xy(at);
                check_position(pane, x, y, side)?;
                let left = pane.x() + pane.linenumber_width() + 3;
                let edge = Buffer::hit(pane, pane.x() + 4, y + 8, PositionType::Cursor);
                let far = Buffer::hit(pane, pane.x() + pane.w(), y + 8, PositionType::Cursor);
                if pane.position_to_xy(edge).0.abs_diff(left) > 6 || edge >= at || far <= at {
                    return Err(format!(
                        "Pane {side} failed at the edges {edge}..{far} around {at}"
                    ));
                }
                for ptr in [at - 15, at, at + 5, at + 17] {
                    let (px, py) = pane.position_to_xy(ptr);
                    for kind in [PositionType::Cursor, PositionType::Character] {
                        let found = Buffer::hit(pane, px + 1, py + 8, kind);
                        if found != ptr {
                            return Err(format!("Pane {side} expected byte {ptr}, found {found}"));
                        }
                    }
                }
            }
            scroll_frames(&window, &panes, Some(&self.capture))?;
            scroll_frames(&window, &panes, None)?;
            native::capture(&window, &self.capture)?;
        } else {
            let side = usize::from(self.review_step - 2) / 2;
            if side >= panes.len() {
                // Include each actual AppKit insertion and the first captured
                // client frame. Verify bytes independently of the timings.
                let side = panes.len() - 1;
                let mut pane = panes[side].clone();
                pane.take_focus().map_err(|e| e.to_string())?;
                let mut b = pane.buffer().unwrap();
                let mut expected = source(&self.state, side);
                let at = expected
                    .find(PRICE[side])
                    .ok_or("Price did not survive Undo")?;
                b.unselect();
                pane.set_insert_position(at as i32);
                fltk::app::flush();
                for (i, ch) in ["3", "1", "7"].iter().enumerate() {
                    let key = Instant::now();
                    native::input_text(&window, ch, false)?;
                    flush_and_measure(&window, key, "Insert")?;
                    expected.insert_str(at + i, ch);
                    if b.text() != expected || pane.insert_position() != (at + i + 1) as i32 {
                        return Err(format!("Character {i} landed in the wrong column"));
                    }
                }
                native::capture(&window, &self.capture.with_extension("typed.png"))?;
                check_edge_edit(&window, &mut pane, &mut expected, at)?;
                eprintln!("PASS long records, pointer, editing and Undo");
                return Ok(true);
            }
            let pane = &panes[side];
            let text = source(&self.state, side);
            let at = text.find(PRICE[side]).ok_or("No test price")? as i32;
            if self.review_step.is_multiple_of(2) {
                let (x, y) = pane.position_to_xy(at);
                let start = Instant::now();
                native::click(&window, (x + 1, y + 8))?;
                eprintln!(
                    "Pane {side} click in {:.2} ms",
                    start.elapsed().as_secs_f64() * 1000.
                );
                if pane.insert_position() != at || !pane.has_focus() {
                    return Err(format!(
                        "Pane {side} click at {x}/{y} left byte {} instead of {at}, focus {}",
                        pane.insert_position(),
                        pane.has_focus()
                    ));
                }
                flush_and_measure(&window, start, "Click")?;
                let mut b = pane.buffer().unwrap();
                let select = Instant::now();
                b.select(at, at + 6);
                flush_and_measure(&window, select, "Select")?;
                native::capture(
                    &window,
                    &self.capture.with_extension(format!("selection-{side}.png")),
                )?;
                let replace = Instant::now();
                native::input_text(&window, "321.45", false)?;
                flush_and_measure(&window, replace, "Replace")?;
                if b.text() != text.replacen(PRICE[side], "321.45", 1) {
                    return Err(format!("Pane {side} edit changed the wrong text"));
                }
                if compare {
                    let id = editor.document().id;
                    let target = editor.pages[&id].comparison.as_ref().unwrap().source().ids[side];
                    editor.handle(Message::CompareAction(id, target, Action::Undo));
                } else {
                    editor.action(Action::Undo);
                }
            } else if pane.buffer().unwrap().text() != text {
                return Err(format!("Pane {side} Undo did not restore the record"));
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}

// The test price is now three characters wider than every other row.
// Reveal its end, extend it again and verify both the thumb and the caret.
fn check_edge_edit(
    window: &fltk::window::Window,
    pane: &mut TextEditor,
    expected: &mut String,
    price: usize,
) -> Result<(), String> {
    let end = price + expected[price..].find('\n').ok_or("No record end")?;
    let mut buffer = pane.buffer().ok_or("No editor buffer")?;
    let [bar, _] = crate::appearance::text_scrollbars(pane).ok_or("No horizontal scrollbar")?;
    pane.set_insert_position(end as i32);
    pane.show_insert_position();
    fltk::app::flush();
    let (edge, _) = pane.position_to_xy(end as i32);
    let previous = bar.maximum();
    native::input_text(window, "!", false)?;
    fltk::app::flush();
    expected.insert(end, '!');
    let (caret, _) = pane.position_to_xy(end as i32 + 1);
    if buffer.text() != *expected
        || pane.insert_position() != end as i32 + 1
        || edge != caret
        || bar.maximum() != previous + 9.
        || bar.value() != bar.maximum()
        || pane.scroll_col() != bar.value() as i32
    {
        return Err(format!(
            "Right edge {edge} -> {caret}, thumb {} of {} from {previous}, scroll {}",
            bar.value(),
            bar.maximum(),
            pane.scroll_col()
        ));
    }
    type_at_edge(window, pane, expected, end + 1, edge)?;
    if let Some(tab) = expected[price..end].find('\t') {
        let tab = (price + tab) as i32;
        let (x, _) = pane.position_to_xy(tab);
        let left = pane.x() + pane.linenumber_width() + 3;
        crate::motion::scroll_to(pane, 1, pane.scroll_col() + x - left - 90);
        fltk::app::flush();
        let (x, y) = pane.position_to_xy(tab);
        let (next, _) = pane.position_to_xy(tab + 1);
        let suffix = expected[tab as usize..]
            .find("box,")
            .ok_or("Missing tail")?;
        let tail = tab + suffix as i32;
        let (after, _) = pane.position_to_xy(tail);
        // A fractional-width prefix can leave a tab only two points wide.
        let inset = (next - x) / 4;
        for (point, pos) in [
            (x + inset, tab),
            (next - inset, tab + 1),
            (next + 1, tab + 1),
            (after + 1, tail),
        ] {
            let found = Buffer::hit(pane, point, y + 8, PositionType::Cursor);
            if found != pos {
                return Err(format!(
                    "Tab hit {point} at {x}..{next} expected {pos} got {found}"
                ));
            }
        }
    }
    // A short row completely outside a distant viewport must not force
    // every other record down the native, full-line hit testing path.
    let short = "x".repeat(1100);
    let last = buffer.length();
    buffer.append(&short);
    fltk::app::flush();
    let (x, y) = pane.position_to_xy(last + 1100);
    let left = pane.x() + pane.linenumber_width() + 3;
    if x >= left || Buffer::hit(pane, left + 24, y + 8, PositionType::Cursor) != last + 1100 {
        return Err("Panned short row missed its end".into());
    }
    crate::motion::scroll_to(pane, 1, 9500);
    fltk::app::flush();
    let (x, y) = pane.position_to_xy(last + 1095);
    if x < left || Buffer::hit(pane, x + 1, y + 8, PositionType::Cursor) != last + 1095 {
        return Err("Returning to a shorter row missed its glyphs".into());
    }
    eprintln!("PASS right edge, scrollbar range, tab stops and shorter rows");
    Ok(())
}

// Keep the caret at the right edge so each event requires a new scroll
// range and an actual paint. Check the complete buffer after the series.
fn type_at_edge(
    window: &fltk::window::Window,
    pane: &TextEditor,
    expected: &mut String,
    start: usize,
    edge: i32,
) -> Result<(), String> {
    let mut flush = [0.; 32];
    let mut capture = [0.; 32];
    let input = "0123456789abcdef".repeat(2);
    let before = pane.scroll_col();
    for i in 0..input.len() {
        let time = Instant::now();
        native::input_text(window, &input[i..i + 1], false)?;
        fltk::app::flush();
        flush[i] = time.elapsed().as_secs_f64() * 1000.;
        native::render(window)?;
        capture[i] = time.elapsed().as_secs_f64() * 1000.;
        if pane.scroll_col() != before + 9 * (i as i32 + 1)
            || pane.insert_position() != (start + i + 1) as i32
        {
            return Err(format!(
                "The caret stopped following input at character {i}"
            ));
        }
    }
    expected.insert_str(start, &input);
    if pane.buffer().unwrap().text() != *expected
        || pane.position_to_xy(pane.insert_position()).0 != edge
    {
        return Err("Typing at the edge changed another row or displaced the caret".into());
    }
    flush.sort_by(f64::total_cmp);
    capture.sort_by(f64::total_cmp);
    eprintln!(
        "PASS 32 edge inserts p95 flush {:.2} ms, capture {:.2} ms, max capture {:.2} ms",
        flush[30], capture[30], capture[31]
    );
    Ok(())
}

fn check_position(pane: &TextEditor, x: i32, y: i32, side: usize) -> Result<(), String> {
    let left = pane.x() + pane.linenumber_width() + 3;
    let right = pane.x() + pane.w() - 10;
    eprintln!(
        "Row {side} at {left}..{right} y={y} price x={x} scroll={}",
        pane.scroll_col()
    );
    if x < left || x + 55 > right || y < pane.y() || y + 20 > pane.y() + pane.h() {
        return Err("Price outside viewport".into());
    }
    Ok(())
}

// Move each pane through the same horizontal gesture path as the scroll wheel.
// Include invalidation, toolkit flush and Mac client capture in the sample.
fn scroll_frames(
    window: &fltk::window::Window,
    panes: &[TextEditor],
    path: Option<&std::path::Path>,
) -> Result<(), String> {
    let mut wheels: Vec<_> = panes
        .iter()
        .map(|_| crate::motion::Wheel::default())
        .collect();
    let mut columns: Vec<_> = panes.iter().map(|p| p.scroll_col()).collect();
    let mut samples = Vec::new();
    // Also traverse more than 5,000 points in each direction to exercise
    // repeated anchor changes. The original short gesture remains comparable.
    let frames = if path.is_some() { 24 } else { 48 };
    for frame in 0..frames {
        let delta = if path.is_none() {
            if frame < 24 { -223 } else { 223 }
        } else if frame < 4 {
            17
        } else if frame < 12 {
            -103
        } else if frame < 20 {
            103
        } else {
            -17
        };
        let now = Instant::now();
        for (i, pane) in panes.iter().enumerate() {
            if !wheels[i].scroll_across(pane, f64::from(delta)) {
                return Err(format!("Pane {i} wheel ignored"));
            }
            columns[i] += delta;
        }
        fltk::app::flush();
        let image = native::render(window)?;
        samples.push(now.elapsed().as_secs_f64() * 1000.);
        if let Some(path) = path.filter(|_| frame == 3) {
            native::save_bitmap(&image, &path.with_extension("across.png"))?;
        }
        for (i, pane) in panes.iter().enumerate() {
            if pane.scroll_col() != columns[i] {
                return Err(format!(
                    "Pane {i} frame {frame} expected {}, got {}",
                    columns[i],
                    pane.scroll_col()
                ));
            }
        }
    }
    samples.sort_by(f64::total_cmp);
    eprintln!(
        "PASS {frames} {} moves through capture in {:.2} ms median, {:.2} ms p95, {:.2} ms max",
        if path.is_some() {
            "horizontal"
        } else {
            "sustained"
        },
        samples[frames / 2 - 1],
        samples[(95 * frames).div_ceil(100) - 1],
        samples[frames - 1]
    );
    Ok(())
}

fn flush_and_measure(
    window: &fltk::window::Window,
    start: Instant,
    operation: &str,
) -> Result<(), String> {
    let dispatch = start.elapsed().as_secs_f64() * 1000.;
    fltk::app::flush();
    let flush = start.elapsed().as_secs_f64() * 1000.;
    native::render(window)?;
    eprintln!(
        "{operation} dispatch {dispatch:.2} ms, flush {flush:.2} ms, capture {:.2} ms",
        start.elapsed().as_secs_f64() * 1000.
    );
    Ok(())
}
