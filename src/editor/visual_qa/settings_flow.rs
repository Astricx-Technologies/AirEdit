//! Client-area checks on disposable fixtures. Never post events to the system.
use super::*;
use fltk::{group::Group, prelude::*, widget::Widget};

fn control(group: &Group, name: &str) -> Option<Widget> {
    for index in 0..group.children() {
        let child = group.child(index)?;
        if !child.visible() {
            continue;
        }
        if child.label() == name {
            return Some(child);
        }
        if let Some(nested) = child.as_group()
            && let Some(found) = control(&nested, name)
        {
            return Some(found);
        }
    }
    None
}

fn click_setting(editor: &Editor, name: &str) -> Result<(), String> {
    let panel = &editor
        .settings_overlay
        .as_ref()
        .ok_or("Settings disappeared")?
        .group;
    let b = control(panel, name).ok_or_else(|| format!("Missing {name}"))?;
    native::click(&editor.ui.window, (b.x() + b.w() / 2, b.y() + b.h() / 2))
}

fn picker_open(editor: &Editor) -> bool {
    crate::ui::visible_in_window(&editor.ui.palette_input, &editor.ui.window)
}

fn expect_appearance(editor: &Editor, control: &str) -> Result<(), String> {
    if picker_open(editor)
        || editor.settings_overlay.is_none()
        || app::focus().is_none_or(|f| {
            f.label() != control || !crate::ui::visible_in_window(&f, &editor.ui.window)
        })
    {
        return Err(format!(
            "Expected Settings focus on {control}, found {:?}",
            app::focus().map(|f| f.label())
        ));
    }
    Ok(())
}

impl Run {
    pub(super) fn check_appearance(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.settings_slide.fraction < 1. {
            return Ok(false);
        }
        let (x, y, _, _) = editor.preferences.region.get();
        native::render(&editor.ui.window)?;
        match self.review_step {
            0 => click_setting(editor, "Editor font")?,
            1 => {
                if !picker_open(editor) || !editor.ui.palette_input.has_focus() {
                    return Err("No font picker focus".into());
                }
                for (delta, row) in [(40, 40), (-40, 0)] {
                    editor.move_palette(delta);
                    native::render(&editor.ui.window)?;
                    if !editor.ui.qa_picker_row(row) {
                        return Err(format!("Missing scroll thumb or clipped font row {row}"));
                    }
                }
                eprintln!("PASS font list thumb and full-row reveal in both directions");
                // An empty search should present the full list. Cancelling
                // after filtering must preserve both the family and focus.
                editor.ui.palette_input.set_value("monaco");
                editor.refresh_palette(true);
                native::click(&editor.ui.window, (x + 26, y + 30))?;
            }
            2 => {
                expect_appearance(editor, "Editor font")?;
                if editor.editor_font.is_some() {
                    return Err("Cancel changed the family".into());
                }
                click_setting(editor, "Editor font")?;
            }
            3 => {
                editor.ui.palette_input.set_value("monaco");
                editor.refresh_palette(true);
            }
            4 => {
                if !picker_open(editor) {
                    return Err("Filter closed the chooser".into());
                }
                native::click(&editor.ui.window, (x + 84, y + 95))?;
            }
            5 => {
                expect_appearance(editor, "Editor font")?;
                if editor.editor_font.as_deref() != Some("Monaco")
                    || app::get_font(EDITOR_FONT) != "Monaco"
                {
                    return Err(format!(
                        "Font row failed to select Monaco: {:?}",
                        editor.editor_font
                    ));
                }
                click_setting(editor, "Increase font size")?;
            }
            6 => {
                if editor.editor_size != EDITOR_SIZE + 1 {
                    return Err("Size button had no effect".into());
                }
                click_setting(editor, "Increase line height")?;
            }
            7 => {
                if editor.preferences.spacing.get() != 1 {
                    return Err("Height button had no effect".into());
                }
                click_setting(editor, "Theme options…")?;
            }
            8 => {
                if !picker_open(editor) {
                    return Err("Missing theme chooser".into());
                }
                if self.state == "theme-list" {
                    return Ok(true);
                }
                editor.close_palette();
                expect_appearance(editor, "Theme options…")?;
                eprintln!(
                    "PASS pointer font filtering, Cancel, apply, focus return, type size, line height and theme picker"
                );
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }

    pub(super) fn check_compare_spacing(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let id = editor.document().id;
        let Some(view) = editor.pages.get(&id).and_then(|p| p.comparison.as_ref()) else {
            return Ok(false);
        };
        if !view.is_current() {
            return Ok(false);
        }
        native::render(&editor.ui.window)?;
        let source = view.source();
        let mut heights = [0; 2];
        for (i, height) in heights.iter_mut().enumerate() {
            let pane = view.editor(i);
            let text = if i == 0 {
                &source.before
            } else {
                &source.after
            };
            let second = text
                .flat()
                .unwrap()
                .find('\n')
                .ok_or("Expected multiline example")? as i32
                + 1;
            *height = pane.position_to_xy(second).1 - pane.position_to_xy(0).1;
            let (expected, top) =
                crate::appearance::row_geometry(&pane, editor.preferences.spacing.get());
            if *height != expected || pane.text_size() != editor.editor_size || *height <= 0 {
                return Err(format!(
                    "Pane {i} actual rows {height} expected {expected} at stage {}",
                    self.review_step
                ));
            }
            if i == 0 {
                let arrow = view.qa_arrow(0)?.1;
                let target = pane.position_to_xy(second).1 + (expected + top) / 2;
                if arrow != target {
                    return Err(format!("Arrow at {arrow} instead of {target}"));
                }
            }
        }
        if heights[0] != heights[1] || !view.qa_styles_current() {
            return Err("Inconsistent comparison typography".into());
        }
        drop(source);
        match self.review_step {
            0 => {
                editor.action(Action::Settings);
                editor.action(Action::SelectFont);
                editor.ui.palette_input.set_value("monaco");
                editor.refresh_palette(true);
                editor.pick_palette(0);
                if editor.settings_overlay.is_none() || app::get_font(EDITOR_FONT) != "Monaco" {
                    return Err("Compare font selection failed".into());
                }
                editor.set_editor_size(18);
                editor.action(Action::LineSpacing(6));
                editor.dismiss_settings(false);
            }
            1 => {
                if editor.preferences.spacing.get() != 6 || heights[0] < 24 {
                    return Err("Compare leading was ignored".into());
                }
                editor.action(Action::LineSpacing(-6));
            }
            2 => {
                if heights[0] >= 24 {
                    return Err("Compare leading did not reset".into());
                }
                editor.action(Action::LineSpacing(6));
            }
            3 => {
                eprintln!(
                    "PASS Compare font, size, line height and arrow alignment in both panes at {} pt row height",
                    heights[0]
                );
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }
}
