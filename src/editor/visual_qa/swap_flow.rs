//! Same filename on both sides. Swapping should follow the document under
//! the caret and preserve the pending copy destination, even far from the top.
use super::*;

fn fixture(value: &str) -> String {
    (0..160)
        .map(|row| {
            let value = if [6, 78, 133].contains(&row) { value } else { "default" };
            format!(
                "service_{row:03}.profile = {value}  # Request handler configuration for region {row:03} in this environment\n"
            )
        })
        .collect()
}

impl Run {
    pub(super) fn start_swap_test(&self, editor: &mut Editor) {
        editor.set_theme(self.theme);
        for (folder, value) in [("production", "primary"), ("staging", "preview")] {
            let id = editor.next_id();
            let mut doc =
                Document::untitled(id, "settings.properties".into(), &fixture(value), false);
            doc.path = Some(
                self.capture
                    .with_extension("project")
                    .join(folder)
                    .join("src/config/settings.properties"),
            );
            editor.documents.push(doc);
        }
        let last = editor.documents.len() - 1;
        editor.activate(last);
        editor.compare_document(editor.documents[last - 1].id);
        self.schedule_tick(editor);
    }

    pub(super) fn check_swap_test(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let id = editor.document().id;
        let Some(page) = editor.pages.get_mut(&id) else {
            return Ok(false);
        };
        let Some(view) = page.comparison.as_mut() else {
            return Ok(false);
        };
        if view.pending || !view.is_current() {
            return Ok(false);
        }
        native::render(&editor.ui.window)?;
        let resized = self.state == "compare-resize";
        let right = fixture("preview");
        let pos = right.match_indices("preview").nth(1).unwrap().0 as i32;
        match self.review_step {
            0 => {
                let mut pane = view.editor(1);
                view.selected.set(1);
                let _ = pane.take_focus();
                let panes = [view.editor(0), view.editor(1)];
                let edge = panes[0].x() + panes[0].w();
                let gap = panes[1].x() - edge;
                let offsets = || panes.each_ref().map(|p| p.scroll_col());
                let start = offsets();
                for (side, dx) in [(0, 1), (0, -1), (1, 1), (1, -1)] {
                    let x = edge + gap * (side * 2 + 1) / 4;
                    let handled = native::wheel_over(&editor.ui.window, x, pane.y() + 40, dx, 0);
                    native::render(&editor.ui.window)?;
                    let mut expected = start;
                    if dx > 0 {
                        expected = start.map(|offset| offset + 18);
                    }
                    if !handled || offsets() != expected || !pane.has_focus() {
                        return Err(format!(
                            "Transfer column {side} horizontal scroll {dx}, expected {expected:?}, got {:?}, focus {}",
                            offsets(),
                            pane.has_focus()
                        ));
                    }
                }
                eprintln!(
                    "PASS horizontal motion from either transfer column moved both panes without taking focus"
                );
                // Also exercise the text area and the native scrollbar
                // observer in both directions, with no cursor navigation.
                for side in 0..2 {
                    let x = panes[side].x() + 90;
                    if !native::wheel_over(&editor.ui.window, x, pane.y() + 40, 1, 0) {
                        return Err("Text pane did not handle a horizontal wheel".into());
                    }
                    native::render(&editor.ui.window)?;
                    if offsets() != start.map(|x| x + 18) {
                        return Err(format!(
                            "Text pane {side} failed to pan its peer: {:?}",
                            offsets()
                        ));
                    }
                    let [mut bar, _] = crate::appearance::text_scrollbars(&panes[side])
                        .ok_or("missing horizontal scrollbar")?;
                    bar.set_value(f64::from(start[side]));
                    bar.do_callback();
                    view.update(id, editor.sender);
                    native::render(&editor.ui.window)?;
                    if offsets() != start || !pane.has_focus() {
                        return Err(format!(
                            "Scrollbar {side} failed to return both panes: {:?}",
                            offsets()
                        ));
                    }
                }
                eprintln!(
                    "PASS both text panes and both native horizontal scrollbars moved the peer"
                );
                pane.set_insert_position(pos + 4);
                pane.buffer().unwrap().select(pos, pos + 4);
                crate::motion::scroll_to(&mut pane, 70, 48);
                native::render(&editor.ui.window)?;
                if resized {
                    native::resize_gesture(&editor.ui.window, &view.editor(0), true, -96)?;
                }
            }
            1 | 2 => {
                let side = usize::from(self.review_step == 1);
                let pane = view.editor(side);
                if resized && pane.w() != 658 {
                    return Err(format!(
                        "Swap step {} expected width 658, got {}",
                        self.review_step,
                        pane.w()
                    ));
                }
                let actual = (
                    view.selected.get(),
                    view.selected_change(),
                    pane.insert_position(),
                    pane.buffer().unwrap().selection_position(),
                    pane.get_absolute_top_line_number(),
                    pane.scroll_col(),
                );
                let expected = (side, Some(1), pos + 4, Some((pos, pos + 4)), 70, 48);
                if actual != expected {
                    return Err(format!(
                        "Swap step {} lost position. Expected {expected:?}, got {actual:?}",
                        self.review_step
                    ));
                }
                view.qa_headers()?;
                if side == 1 {
                    editor.swap_sides(id);
                } else {
                    if view.qa_swap_titles()
                        != [
                            "settings.properties · staging",
                            "settings.properties · production",
                        ]
                    {
                        return Err(format!("Ambiguous pane titles {:?}", view.qa_swap_titles()));
                    }
                    native::capture(&editor.ui.window, &self.capture)?;
                    let other = view.editor(1);
                    native::click(&editor.ui.window, (other.x() + 70, other.y() - 16))?;
                }
            }
            3 | 4 => {
                let side = usize::from(self.review_step == 3);
                if view.selected.get() != side || !view.editor(side).has_focus() {
                    return Err(format!("Click did not focus pane {side}"));
                }
                view.qa_headers()?;
                if side == 1 {
                    let other = view.editor(0);
                    native::click(&editor.ui.window, (other.x() + 70, other.y() - 16))?;
                } else {
                    let mode = page.visual_choice.as_mut().unwrap();
                    mode.set_value(1);
                    mode.do_callback();
                    if !view.unified_target().has_focus() {
                        return Err("Entering Unified lost keyboard focus".into());
                    }
                }
            }
            5..=7 => {
                let side = usize::from(self.review_step == 6);
                let expected = if side == 0 {
                    "Removed · Ln 79"
                } else {
                    "Added · Ln 79"
                };
                if !view.unified()
                    || view.selected.get() != side
                    || view.selected_change() != Some(1)
                    || view.unified_status() != (side, expected.to_owned())
                    || !view.unified_target().has_focus()
                {
                    return Err(format!(
                        "Unified step {} selected side {}, expected {side}, row/focus {:?}, {:?}, {}",
                        self.review_step,
                        view.selected.get(),
                        view.unified_status(),
                        view.selected_change(),
                        view.unified_target().has_focus()
                    ));
                }
                if self.review_step == 7 {
                    let mode = page.visual_choice.as_mut().unwrap();
                    mode.set_value(0);
                    mode.do_callback();
                } else {
                    editor.swap_sides(id);
                }
            }
            8 => {
                eprintln!(
                    "PASS Compare pane focus and Unified swap retained the selected source line"
                );
                if resized {
                    if view.editor(0).w() != 658 || view.editor(1).w() != 466 {
                        return Err("Unified toggle lost the preferred widths".into());
                    }
                    eprintln!(
                        "PASS drag kept both scroll axes and pane width followed the swapped file through Unified"
                    );
                }
                view.qa_headers()?;
                eprintln!(
                    "PASS both header positions followed focus, swapping and return from Unified"
                );
                if !view.editor(0).has_focus() {
                    return Err(format!(
                        "Returning from Unified lost the active document, selected {}, focus on right {}, widget {:?}",
                        view.selected.get(),
                        view.editor(1).has_focus(),
                        app::focus().map(|w| w.label())
                    ));
                }
                let pane = view.editor(0);
                let position = (
                    view.selected_change(),
                    pane.get_absolute_top_line_number(),
                    pane.scroll_col(),
                    view.transfer_in_view(),
                );
                if position != (Some(1), 70, 48, true) {
                    return Err(format!(
                        "Returning from Unified lost the transfer target. Change, top, left and visible {position:?}"
                    ));
                }
                eprintln!(
                    "PASS switching back from Unified restored focus, both axes and the copy target"
                );
                native::compare_key(&editor.ui.window, true, true)?;
            }
            _ => {
                let data = view.source();
                let mut left = fixture("primary");
                left.replace_range(pos as usize..pos as usize + 7, "preview");
                if data.before.flat() != Some(right.as_str())
                    || data.after.flat() != Some(left.as_str())
                {
                    return Err("Swap changed the wrong file or wrong difference".into());
                }
                eprintln!(
                    "PASS Compare swap preserved the source, caret, selection, scroll and copy target"
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}
