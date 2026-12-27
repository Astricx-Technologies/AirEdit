//! Exercise the real Find overlay where it can cover a match at the right edge.
use super::{Action, Editor, Run, native};
use fltk::prelude::*;
use std::fmt::Write;

const QUERY: &str = "requires_review";

impl Run {
    pub(super) fn setup_edge_find(&self, editor: &mut Editor) {
        let mut orders = String::new();
        let mut routes = String::from("# Dispatch review\n\n");
        for i in 1..=120 {
            let city = ["London", "San Diego", "Mumbai", "Osaka"][(i - 1) % 4];
            let status = if matches!(i, 1 | 2 | 118) {
                QUERY
            } else {
                "confirmed"
            };
            writeln!(
                orders,
                "2026-12-24 09:{:02}:{:02}   INFO    Dispatch   AE-{}   Destination: {city:<12}     Status: {status}",
                i / 60, i % 60, 10248 + i
            ).unwrap();
            writeln!(routes, "- AE-{}   {city}", 10248 + i).unwrap();
        }
        assert!(editor.open_draft("routes.md".into(), &routes));
        assert!(editor.open_draft("dispatch.log".into(), &orders));
        if self.state == "find-split" {
            editor.activate(editor.active - 1);
            editor.toggle_split();
            editor.focus_pane(true);
        }
    }

    pub(super) fn check_edge_find(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let split = self.state == "find-split";
        let check = |i: usize| -> Result<(), String> {
            let span = editor.selection().ok_or("No selected match")?;
            if editor.document().buffer.range(span.clone()) != QUERY
                || editor.find.active != Some(i - 1)
            {
                return Err(format!("Lost match {i}"));
            }
            editor.ui.qa_find_count(&format!("{i} of 3"))?;
            editor.ui.qa_find_placement(true)?;
            editor.ui.qa_visible_find_match(span)?;
            Ok(())
        };
        match self.review_step {
            0 => {
                if editor.ui.check_strip()? {
                    return Ok(false);
                }
                editor.unselect();
                editor.move_cursor(0);
                editor.action(if split { Action::Replace } else { Action::Find });
                editor.ui.find.set_value(QUERY);
                editor.refresh_find(true);
                editor.ui.replace.set_value("approved");
            }
            1 => {
                check(1)?;
                editor.action(Action::NextMatch);
            }
            2 => {
                check(2)?;
                editor.action(Action::NextMatch);
            }
            3 => {
                check(3)?;
                editor.action(Action::NextMatch);
            }
            4 => {
                check(1)?;
                editor.ui.window.set_size(790, 425);
            }
            5 => {
                check(1)?;
                editor.action(Action::PreviousMatch);
            }
            6 => {
                check(3)?;
                editor.action(Action::NextMatch);
            }
            7 => {
                check(1)?;
                if !split {
                    editor.ui.window.set_size(1180, 740);
                }
            }
            8 => {
                check(1)?;
                native::render(&editor.ui.window)?;
                super::capture_client(&mut editor.ui.window, &self.capture)?;
                editor.action(Action::HideFind);
            }
            9 => {
                if editor.ui.find_open()
                    || !editor.ui.editor.has_focus()
                    || editor.selection().is_none()
                {
                    return Err("Escape lost the match or editor focus".into());
                }
                eprintln!(
                    "PASS editable Find reveals complete matches at both edges, across resize, wrap and Escape"
                );
                editor.open_folder_replace(true);
                let panel = editor.folder_state.view.as_mut().unwrap();
                panel.query.set_value("separate folder query");
                editor.action(Action::Replace);
                editor.ui.replace.set_value("approved");
                editor.refresh_find(true);
            }
            10 => {
                check(1)?;
                let pane = &editor.ui.editor;
                let panel = editor.folder_state.view.as_ref().unwrap();
                if !panel.group.visible()
                    || panel.group.h() < crate::folder_ui::MIN_PANEL_HEIGHT
                    || pane.h() < 48
                    || pane.y() + pane.h() != panel.group.y()
                    || panel.query.value() != "separate folder query"
                {
                    return Err(format!(
                        "Docked Find leaves {} pt of editor, {} pt of folder preview",
                        pane.h(),
                        panel.group.h()
                    ));
                }
                editor.action(Action::ReplaceOne);
            }
            11 => {
                let buf = editor.document().buffer.text();
                if buf.matches(QUERY).count() != 2
                    || !buf.lines().next().unwrap().ends_with("approved")
                    || split
                        && editor
                            .ui
                            .editor_at(false)
                            .buffer()
                            .unwrap()
                            .text()
                            .contains("approved")
                {
                    return Err("Replace One reached the wrong field".into());
                }
                editor.action(Action::Undo);
            }
            12 => {
                if editor.document().buffer.text().matches(QUERY).count() != 3
                    || editor.folder_state.view.as_ref().unwrap().query.value()
                        != "separate folder query"
                {
                    return Err(
                        "Undo did not restore the three statuses and separate folder query".into(),
                    );
                }
                eprintln!("PASS separate folder query, full preview row, Replace One and Undo");
                editor.action(Action::HideFind);
                editor.folder_event(crate::folder_ui::Event::Close);
                editor.unselect();
                editor.move_cursor(0);
                editor.action(Action::ToggleWrap);
                editor.action(Action::Find);
                editor.ui.find.set_value(QUERY);
                editor.refresh_find(true);
            }
            13 => {
                if !editor.ui.wrap_modes()[0] {
                    return Err("Word wrap disabled".into());
                }
                check(1)?;
                editor.action(Action::NextMatch);
            }
            14 => {
                check(2)?;
                eprintln!("PASS first and second wrapped selection stay clear of Find");
                editor.action(Action::HideFind);
                editor.action(Action::ToggleWrap);
                if split {
                    editor.focus_pane(false);
                }
                editor.unselect();
                editor.move_cursor(0);
                editor
                    .ui
                    .find
                    .set_value(if split { "AE-10249" } else { "London" });
                editor.action(Action::Find);
            }
            15 | 16 => {
                let span = editor
                    .selection()
                    .ok_or("Missing match after reopening Find")?;
                editor.ui.qa_visible_find_match(span)?;
                editor
                    .ui
                    .qa_find_placement(split || self.review_step == 16)?;
                if !split {
                    let w = if self.review_step == 15 { 790 } else { 1180 };
                    editor
                        .ui
                        .window
                        .set_size(w, if w == 790 { 425 } else { 740 });
                }
            }
            17 => {
                editor
                    .ui
                    .qa_visible_find_match(editor.selection().ok_or("Lost selection on resize")?)?;
                editor.ui.qa_find_placement(true)?;
                eprintln!("PASS stationary navigation buttons during reveal and after resize");
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }
}
