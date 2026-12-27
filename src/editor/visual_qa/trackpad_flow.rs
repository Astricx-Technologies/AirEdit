//! Feed logical trackpad points through the real editor and linked panes.
//! Wheel routing uses synthetic FLTK events inside the inactive test window.
use super::{Action, Editor, Run, native};
use crate::{appearance, motion::Wheel};
use fltk::prelude::*;

const WIDTH: usize = 300;

fn check_position(editor: &Editor, row: i32, x: i32) -> Result<(), String> {
    let pane = &editor.ui.editor;
    let [across, down] = appearance::text_scrollbars(pane).ok_or("No scrollbars")?;
    let seen = (
        pane.get_absolute_top_line_number(),
        down.value() as i32,
        across.value() as i32,
    );
    if seen != (row, row, x) {
        return Err(format!("Expected row {row}, x {x}, saw {seen:?}"));
    }
    Ok(())
}

impl Run {
    // A sequence of individually flushed gestures, down the right pane and
    // back up the left. Capture outside the timing interval. The dedicated
    // trackpad case tests coalescing several deltas before a single paint.
    #[cfg(pixel_scroll)]
    pub(super) fn price_glide(
        editor: &mut Editor,
        id: u64,
        panes: &[fltk::text::TextEditor; 2],
    ) -> Result<(), String> {
        let spacing = editor.preferences.spacing.get();
        let pitch = appearance::row_geometry(&panes[0], spacing).0;
        let mut samples = Vec::with_capacity(40);
        let anchor = panes.each_ref().map(|p| p.clone().skip_lines(0, 16, true));
        let start = [0, 1].map(|i| panes[i].position_to_xy(anchor[i]));
        let mut prior = 0;
        for step in 1..=40 {
            let side = usize::from(step <= 20);
            // Twelve rows each way. Alternate within-row and row-crossing
            // movements, including exact boundaries at rows 7 and 13.
            let points = step.min(40 - step) * 12 * pitch / 20;
            let then = std::time::Instant::now();
            if !Wheel::default().scroll_points(
                &panes[side],
                0.,
                f64::from(points - prior),
                false,
                spacing,
            ) {
                return Err("Precise price gesture ignored".into());
            }
            editor.update();
            fltk::app::flush();
            samples.push(then.elapsed().as_secs_f64() * 1000.);
            for i in 0..2 {
                let pos = panes[i].position_to_xy(anchor[i]);
                if pos != (start[i].0, start[i].1 - points)
                    || panes[i].scroll_row() != 1 + points / pitch
                {
                    return Err(format!(
                        "Price step {step}, pane {i} at {pos:?}, expected displacement {points} from {:?}",
                        start[i]
                    ));
                }
            }
            if matches!(step, 10 | 20 | 30 | 40) {
                let view = editor.pages[&id].comparison.as_ref().unwrap();
                let change = (points / (6 * pitch)) as usize;
                if view.selected_change() != Some(change)
                    || view.qa_ordinal() != format!("{} of 1667", change + 1)
                {
                    return Err(format!(
                        "Price counter at step {step} shows {}",
                        view.qa_ordinal()
                    ));
                }
            }
            if matches!(step, 1 | 11 | 20 | 21 | 40) {
                let y = editor.ui.workbench_bounds().1;
                let partial = native::render(&editor.ui.window)?;
                Self::check_repaint_from(editor, "precise linked scroll", y)?;
                let full = native::render(&editor.ui.window)?;
                super::plain_flow::compare_pixels(&partial, &full, y, editor.ui.window.h())
                    .map_err(|e| format!("Compare step {step}: {e}"))?;
            }
            prior = points;
        }
        samples.sort_by(f64::total_cmp);
        eprintln!("PASS 40 precise price steps, both panes, counter and reversal");
        eprintln!(
            "Precise price steps through flush: median {:.3} ms, p95 {:.3} ms, max {:.3} ms, over 8.33 ms {}, over 16.67 ms {}",
            samples[20],
            samples[37],
            samples[39],
            samples.iter().filter(|&&ms| ms > 1000. / 120.).count(),
            samples.iter().filter(|&&ms| ms > 1000. / 60.).count()
        );
        Ok(())
    }

    pub(super) fn setup_trackpad(&self, editor: &mut Editor) {
        editor.set_theme(self.theme);
        editor.open_draft(
            "events.txt".into(),
            &format!("{}\n", "A".repeat(WIDTH)).repeat(300),
        );
        editor.action(Action::LineSpacing(6));
        self.schedule_tick(editor);
    }

    pub(super) fn trackpad_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let spacing = editor.preferences.spacing.get();
        let pane = editor.ui.editor.clone();
        let mut wheel = Wheel::default();
        editor.update();
        native::render(&editor.ui.window)?;
        match self.review_step {
            0 => {
                check_position(editor, 1, 0)?;
                let pitch = pane.position_to_xy(WIDTH as i32 + 1).1 - pane.position_to_xy(0).1;
                if spacing != 6 || pitch != appearance::row_geometry(&pane, spacing).0 || pitch <= 0
                {
                    return Err(format!(
                        "Unexpected pitch {pitch} with {spacing} points of spacing"
                    ));
                }
                let [across, down] = appearance::text_scrollbars(&pane).ok_or("No scrollbars")?;
                let top = pane.position_to_xy(0).1;
                wheel.scroll_points(&pane, 0., 5., false, spacing);
                native::render(&editor.ui.window)?;
                let moved = top - pane.position_to_xy(0).1;
                if moved != 5 {
                    return Err(format!(
                        "Five trackpad points moved the document by {moved}"
                    ));
                }
                eprintln!("PASS five points of scrolling moved text by five points");
                for _ in 21..4 * pitch {
                    wheel.scroll_points(&pane, 0., 0.25, false, spacing);
                }
                if down.value() != 1. {
                    return Err("Moved before a full styled row".into());
                }
                wheel.scroll_points(&pane, 0., 0.25, false, spacing);
                wheel.scroll_points(&pane, 0., 7. * f64::from(pitch), false, spacing);
                // Both axes change before FLTK paints either one.
                wheel.scroll_points(&pane, 0., 19.5, true, spacing);
                wheel.scroll_points(&pane, 0.5, 0., false, spacing);
                if (down.value(), across.value()) != (2., 20.) {
                    return Err(format!(
                        "First move expected 2 and 20, got {} and {}",
                        down.value(),
                        across.value()
                    ));
                }
            }
            1 => {
                check_position(editor, 9, 20)?;
                wheel.scroll_points(&pane, -10., 0., false, spacing);
                let pitch = f64::from(appearance::row_geometry(&pane, spacing).0);
                wheel.scroll_points(&pane, 0., -pitch, false, spacing);
                native::render(&editor.ui.window)?;
                check_position(editor, 8, 10)?;
                wheel.scroll_points(&pane, 0., 20. * pitch, false, spacing);
                editor.open_draft("new.txt".into(), &"new\n".repeat(300));
            }
            2 => {
                check_position(editor, 1, 0)?;
                Self::open_motion_comparison(editor, true);
            }
            _ => {
                let Some(view) = editor
                    .pages
                    .get(&editor.document().id)
                    .and_then(|p| p.comparison.as_ref())
                    .filter(|v| v.is_current())
                else {
                    return Ok(false);
                };
                let panes = [view.editor(0), view.editor(1)];
                super::check_initial_scroll(&panes, view.selected_change())?;
                for (side, steps, expected, active) in super::COMPARE_SCROLL {
                    let mut wheel = Wheel::default();
                    let pitch = appearance::row_geometry(&panes[side], spacing).0;
                    if !wheel.scroll_points(
                        &panes[side],
                        0.,
                        f64::from(steps * 3 * pitch),
                        false,
                        spacing,
                    ) {
                        return Err("Compare refused trackpad motion".into());
                    }
                    for _ in 0..2 {
                        editor.update();
                        native::render(&editor.ui.window)?;
                        let tops = panes.each_ref().map(|p| p.get_absolute_top_line_number());
                        let change = editor.pages[&editor.document().id]
                            .comparison
                            .as_ref()
                            .unwrap()
                            .selected_change();
                        if tops != expected || change != active {
                            return Err(format!(
                                "Side {side} expected {expected:?}, change {active:?}, got {tops:?}, change {change:?}"
                            ));
                        }
                    }
                }
                let id = editor.document().id;
                let mut last = [0; 2];
                for change in [3, 4, 3] {
                    editor
                        .pages
                        .get_mut(&id)
                        .unwrap()
                        .comparison
                        .as_mut()
                        .unwrap()
                        .qa_tail_jump(change)?;
                    for _ in 0..3 {
                        editor.update();
                        native::render(&editor.ui.window)?;
                    }
                    let tops = panes.each_ref().map(|p| p.get_absolute_top_line_number());
                    let selected = editor.pages[&id]
                        .comparison
                        .as_ref()
                        .unwrap()
                        .selected_change();
                    if selected != Some(change)
                        || (last != [0; 2] && (last[0] != tops[0] || last[1] == tops[1]))
                    {
                        return Err(format!(
                            "Expected change {change}, got {selected:?} across {last:?} -> {tops:?}"
                        ));
                    }
                    last = tops;
                }
                eprintln!("PASS Next and Previous through a one-sided jump at EOF");
                eprintln!(
                    "PASS fractional scroll, mixed axes, tab switch and linked Compare reversal"
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}

// A useful trackpad movement should affect the painted rows immediately,
// even when the new top line is the same. Verify the actual hit target too.
impl Run {
    pub(super) fn setup_pixel_editor(&self, editor: &mut Editor) {
        editor.set_theme(self.theme);
        let mut text = String::from("use crate::cargo::Shipment;\n\n");
        for i in 1..=60 {
            text.push_str(&format!("pub fn load_{i}(shipment: &Shipment) -> bool {{\n    shipment.is_ready() && shipment.weight_kg() > {i}\n}}\n\n"));
        }
        if self.state == "pixel-wrap" {
            text.insert_str(
                0,
                &format!(
                    "// {}\n",
                    "Delivery status for 東京 and New Delhi. ".repeat(13)
                ),
            );
        }
        editor.open_draft("shipments.rs".into(), &text);
        if self.state == "pixel-wrap" {
            editor.action(Action::ToggleWrap);
        }
        self.schedule_tick(editor);
    }

    pub(super) fn check_pixel_editor(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use fltk::text::PositionType;
        let wrapping = self.state == "pixel-wrap";
        let spacing = editor.preferences.spacing.get();
        let pane = editor.ui.editor.clone();
        let insert = editor
            .document()
            .buffer
            .range(0..editor.document().buffer.len())
            .find("weight_kg")
            .ok_or("Missing text")? as i32;
        editor.update();
        native::render(&editor.ui.window)?;
        let pitch = appearance::row_geometry(&pane, spacing).0;
        let displacement = pitch - 2;
        match self.review_step {
            0 => {
                if self.started.elapsed() < std::time::Duration::from_millis(230) {
                    return Ok(false);
                }
                if editor.ui.wrap_modes()[0] != wrapping {
                    return Err("Incorrect wrapping mode".into());
                }
                let (x, y) = pane.position_to_xy(insert);
                let home = pane.position_to_xy(0).1;
                let mut wheel = Wheel::default();
                for step in 1..=displacement {
                    for _ in 0..4 {
                        if !wheel.scroll_points(&pane, 0., 0.25, false, spacing) {
                            return Err("Subrow wheel ignored".into());
                        }
                    }
                    editor.update();
                    let image = native::render(&editor.ui.window)?;
                    let now = pane.position_to_xy(insert);
                    if now != (x, y - step)
                        || pane.position_to_xy(0).1 != home - step
                        || pane.scroll_row() != 1
                    {
                        return Err(format!(
                            "Point {step} moved ({x},{y}) to {now:?}, first row {}",
                            pane.scroll_row()
                        ));
                    }
                    if step == displacement {
                        native::save_bitmap(&image, &self.capture)?;
                    }
                    let (tx, ty) = now;
                    let hit = pane.xy_to_position(tx + 1, ty + pitch / 2, PositionType::Cursor);
                    if hit != insert {
                        return Err(format!("Hit {hit}, expected {insert} at point {step}"));
                    }
                }
                eprintln!(
                    "PASS {displacement} one-point frames and hit positions, wrapping {wrapping}"
                );
                Self::check_repaint_from(editor, "partial first line", pane.y())?;
                // Cross a full-row boundary in both directions, including
                // a soft wrap. Flush each frame before comparing to a
                // complete redraw. This catches stale ink in the margins.
                let mut previous = displacement;
                for point in [pitch - 1, pitch, pitch + 1, pitch - 1, 0, displacement] {
                    let delta = point - previous;
                    if !Wheel::default().scroll_points(&pane, 0., f64::from(delta), false, spacing)
                    {
                        return Err("Gesture across row boundary ignored".into());
                    }
                    editor.update();
                    Self::check_repaint_from(
                        editor,
                        &format!("scroll to point {point}"),
                        pane.y(),
                    )?;
                    let actual = pane.position_to_xy(insert);
                    if actual != (x, y - point)
                        || pane.scroll_row() != point / pitch + 1
                        || pane.xy_to_position(x + 1, actual.1 + pitch / 2, PositionType::Cursor)
                            != insert
                    {
                        return Err(format!(
                            "At point {point} expected ({x},{}), got {actual:?} on row {}",
                            y - point,
                            pane.scroll_row()
                        ));
                    }
                    previous = point;
                }
                eprintln!("PASS row crossings, return to zero and exact pointer position");
                let (x, y) = pane.position_to_xy(insert);
                native::click(&editor.ui.window, (x + 1, y + pitch / 2))?;
                self.review_step = 1;
                Ok(false)
            }
            1 => {
                if pane.insert_position() != insert {
                    return Err(format!(
                        "Pointer selected byte {} instead of {insert}",
                        pane.insert_position()
                    ));
                }
                let before = pane.position_to_xy(insert);
                pane.insert("net_");
                if editor.document().buffer.range(insert..insert + 13) != "net_weight_kg" {
                    return Err("Typing went to the wrong row".into());
                }
                editor.update();
                native::render(&editor.ui.window)?;
                if pane.position_to_xy(insert) != before {
                    return Err("Typing snapped the viewport".into());
                }
                editor.action(Action::Undo);
                self.review_step = 2;
                Ok(false)
            }
            _ => {
                if editor.document().buffer.range(insert..insert + 9) != "weight_kg" {
                    return Err("Undo missed the clicked row".into());
                }
                eprintln!("PASS subrow Cocoa pointer, insertion and Undo on the same text");
                // Detach while a partial final row is visible. The next
                // buffer has only one line and must start completely visible.
                if crate::motion::offset(&pane) == 0 {
                    return Err("Undo unexpectedly moved to a whole line".into());
                }
                editor.open_draft("receipt.txt".into(), "Ready");
                editor.update();
                native::render(&editor.ui.window)?;
                if crate::motion::offset(&pane) != 0
                    || pane.position_to_xy(0).1 != pane.y() + 1
                    || pane.scroll_row() != 1
                {
                    return Err("Partial scroll leaked into the new tab".into());
                }
                eprintln!("PASS one-line tab received a clean viewport");
                Ok(true)
            }
        }
    }
}

impl Run {
    pub(super) fn unified_motion(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use crate::actions::CompareCommand;
        let id = editor.document().id;
        let Some(page) = editor.pages.get_mut(&id) else {
            return Ok(false);
        };
        let Some(view) = page
            .comparison
            .as_mut()
            .filter(|v| !v.pending && v.is_current())
        else {
            return Ok(false);
        };
        if view.qa_count() != 3 {
            return Err("Expected insertion, replacement and deletion".into());
        }
        let mode = page.visual_choice.as_mut().unwrap();
        let step = self.review_step;
        let switch = self.state == "compare-unified-switch";
        let image = native::render(&editor.ui.window)?;
        let (mut down, pitch, height, label) = view.qa_unified_motion();
        let at = down.value() as i32;
        let seek = |bar: &mut fltk::valuator::Scrollbar, desired: i32| -> Result<(), String> {
            let delta = f64::from(desired - at);
            let mut wheel = crate::motion::PixelWheel::default();
            for _ in 0..4 {
                wheel.move_by(None, Some(bar), 0., delta / 4., false);
            }
            if bar.value() as i32 != desired {
                return Err(format!("Expected scroll to {desired}, saw {}", bar.value()));
            }
            Ok(())
        };
        let check = |which: Option<usize>| -> Result<(), String> {
            let expected =
                which.map_or_else(|| "3 changes".to_string(), |i| format!("{} of 3", i + 1));
            if view.selected_change() != which || label != expected {
                return Err(format!(
                    "Unified step {step}, top {} remainder {}, expected {expected}, saw {label}",
                    at / pitch,
                    at % pitch
                ));
            }
            Ok(())
        };
        match step {
            0 => {
                view.editor(1).take_focus().map_err(|e| e.to_string())?;
                mode.set_value(1);
                mode.do_callback();
            }
            1 => {
                check(Some(0))?;
                seek(&mut down, 148 * pitch + 5)?;
            }
            2 => {
                native::save_bitmap(&image, &self.capture.with_extension("gap.png"))?;
                if switch {
                    mode.set_value(0);
                    mode.do_callback();
                } else {
                    check(None)?;
                    view.command(CompareCommand::Next);
                }
            }
            3 if switch => {
                let panes = [view.editor(0), view.editor(1)];
                let tops = panes.each_ref().map(|p| p.get_absolute_top_line_number());
                let insets = panes.each_ref().map(crate::motion::offset);
                if tops != [89, 149] || insets != [5, 5] || !panes[1].has_focus() {
                    return Err(format!(
                        "Lost position returning from Unified, tops {tops:?}, insets {insets:?}, focus {}",
                        panes[1].has_focus()
                    ));
                }
                check(None)?;
                mode.set_value(1);
                mode.do_callback();
            }
            4 if switch => {
                check(None)?;
                if at != 148 * pitch + 5 || !view.unified_target().has_focus() {
                    return Err(format!("Returning to Unified lost gap or focus at {at}"));
                }
                seek(&mut down, 211 * pitch + 2)?;
            }
            5 if switch => {
                check(Some(1))?;
                mode.set_value(0);
                mode.do_callback();
            }
            6 if switch => {
                check(Some(1))?;
                if !view.transfer_in_view() {
                    return Err(
                        "Selected replacement is not visible after switching layouts".into(),
                    );
                }
                native::save_bitmap(&image, &self.capture)?;
                mode.set_value(1);
                mode.do_callback();
            }
            7 if switch => {
                seek(&mut down, 89 * pitch + 5)?;
            }
            8 if switch => {
                check(Some(0))?;
                mode.set_value(0);
                mode.do_callback();
            }
            9 if switch => {
                let panes = [view.editor(0), view.editor(1)];
                let tops = panes.each_ref().map(|p| p.get_absolute_top_line_number());
                let insets = panes.each_ref().map(crate::motion::offset);
                if tops != [61, 90] || insets != [0, 5] {
                    return Err(format!(
                        "Lost position inside insertion, tops {tops:?}, insets {insets:?}"
                    ));
                }
                mode.set_value(1);
                mode.do_callback();
            }
            10 if switch => {
                check(Some(0))?;
                if at != 89 * pitch + 5 {
                    return Err(format!(
                        "Reopening Unified jumped to {} from row 89 in an insertion",
                        at / pitch
                    ));
                }
                seek(&mut down, 148 * pitch + 7)?;
            }
            11 if switch => {
                check(None)?;
                editor.swap_sides(id);
            }
            12 if switch => {
                check(None)?;
                if at != 148 * pitch + 7 || !view.unified_target().has_focus() {
                    return Err(format!(
                        "Swapping sides in an unchanged gap lost the row at {at}"
                    ));
                }
                mode.set_value(0);
                mode.do_callback();
            }
            13 if switch => {
                let panes = [view.editor(0), view.editor(1)];
                let tops = panes.each_ref().map(|p| p.get_absolute_top_line_number());
                let insets = panes.each_ref().map(crate::motion::offset);
                check(None)?;
                if tops != [149, 89]
                    || insets != [7, 7]
                    || !panes[0].has_focus()
                    || view.transfer_in_view()
                {
                    return Err(format!(
                        "Swapped view forgot the scroll, tops {tops:?}, insets {insets:?}, focus {}, copy {}",
                        panes[0].has_focus(),
                        view.transfer_in_view()
                    ));
                }
                view.command(CompareCommand::Next);
            }
            14 if switch => {
                check(Some(1))?;
                if !view.transfer_in_view() {
                    return Err("Next failed to reveal the replacement after a swap".into());
                }
                eprintln!(
                    "PASS reversed the two source rows in an unchanged gap and resumed at the next change"
                );
                eprintln!(
                    "PASS switched layouts at the same source rows and retained the visible transfer"
                );
                return Ok(true);
            }
            3 => {
                check(Some(1))?;
                seek(&mut down, 300 * pitch)?;
            }
            4 => {
                check(None)?;
                view.command(CompareCommand::Previous);
            }
            5 => {
                check(Some(2))?;
                seek(&mut down, 210 * pitch - height)?;
            }
            6 => {
                check(None)?;
                seek(&mut down, at + 1)?;
            }
            7 => {
                check(Some(1))?;
                seek(&mut down, at - 1)?;
            }
            8 => {
                check(None)?;
                seek(&mut down, 119 * pitch + pitch - 1)?;
            }
            9 => {
                check(Some(0))?;
                seek(&mut down, at + 1)?;
            }
            10 => {
                check(None)?;
                view.command(CompareCommand::Next);
            }
            _ => {
                check(Some(1))?;
                native::save_bitmap(&image, &self.capture)?;
                eprintln!(
                    "PASS Unified followed the visible rows across gaps, one-point reversals and both navigation commands"
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}

impl Run {
    // Measure the transfer strip's actual painted targets. Advancing one
    // point can reveal a new arrow before the first visible line changes.
    pub(super) fn precise_change_edge(&self, editor: &mut Editor) -> Result<bool, String> {
        let id = editor.document().id;
        let Some(view) = editor
            .pages
            .get(&id)
            .and_then(|p| p.comparison.as_ref())
            .filter(|v| !v.pending && v.is_current())
        else {
            return Ok(false);
        };
        let panes = [view.editor(0), view.editor(1)];
        let spacing = editor.preferences.spacing.get();
        native::render(&editor.ui.window)?;
        for side in 0..2 {
            let pane = &panes[side];
            let pitch = appearance::row_geometry(pane, spacing).0;
            let line = [150, 210][side];
            for bottom in [true, false] {
                let start = if bottom {
                    (line - (pane.h() - 9) / pitch - 1) * pitch
                } else {
                    (line - 1) * pitch
                };
                let current = || {
                    (pane.get_absolute_top_line_number() - 1) * pitch + crate::motion::offset(pane)
                };
                // Separate frames, as in price_glide. The trackpad case
                // above explicitly exercises multiple deltas per frame.
                let mut first = None;
                let distance = if bottom { 3 * pitch } else { 2 * pitch };
                for point in (0..=distance).chain((0..distance).rev()) {
                    let delta = start + point - current();
                    if !Wheel::default().scroll_points(pane, 0., f64::from(delta), false, spacing) {
                        return Err("Edge motion rejected".into());
                    }
                    editor.update();
                    let frame = native::render(&editor.ui.window)?;
                    let view = editor.pages[&id].comparison.as_ref().unwrap();
                    let arrows = view.qa_visible_transfers();
                    let selected = view.selected_change();
                    let expected = (arrows != 0).then_some(1);
                    if current() != start + point
                        || selected != expected
                        || view.transfer_in_view() != expected.is_some()
                    {
                        return Err(format!(
                            "Pane {side} bottom {bottom} point {point} at {}, expected {}. Arrows {arrows} counter {}",
                            current(),
                            start + point,
                            view.qa_ordinal()
                        ));
                    }
                    if arrows > 0 && first.is_none() {
                        first = Some(point);
                        eprintln!(
                            "First arrows on side {side} at point {point}, remainder {}",
                            crate::motion::offset(pane)
                        );
                    }
                    if bottom && first.is_some_and(|edge| point == edge + pitch) {
                        native::save_bitmap(&frame, &self.capture)?;
                    }
                }
                if first.is_none()
                    || editor.pages[&id]
                        .comparison
                        .as_ref()
                        .unwrap()
                        .selected_change()
                        .is_some()
                        == bottom
                {
                    return Err("Gesture missed change boundary".into());
                }
            }
        }
        eprintln!("PASS first visible transfer and reversal in each pane, one point per paint");
        let origin = panes.each_ref().map(|p| p.get_absolute_top_line_number());
        let gap = panes[1].x() - (panes[0].x() + panes[0].w());
        let focus = || fltk::app::focus().map(|w| w.as_widget_ptr());
        let original_focus = focus();
        for (column, dy) in [(1, 1), (3, -1)] {
            let x = panes[0].x() + panes[0].w() + gap * column / 4;
            let handled = native::wheel_over(&editor.ui.window, x, panes[0].y() + 52, 0, dy);
            editor.update();
            native::render(&editor.ui.window)?;
            let rows = panes.each_ref().map(|p| p.get_absolute_top_line_number());
            let expected = if dy > 0 {
                origin.map(|r| r + 3)
            } else {
                origin
            };
            if !handled || rows != expected || focus() != original_focus {
                return Err(format!(
                    "Wheel over transfer at {x} handled {handled}, expected {expected:?}, got {rows:?}"
                ));
            }
        }
        eprintln!(
            "PASS wheel over both transfer columns moved both documents without changing focus"
        );
        Ok(true)
    }
}
