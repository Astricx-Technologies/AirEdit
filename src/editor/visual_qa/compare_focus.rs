//! Invoke our actual AppKit menu items inside an inactive, isolated QA client.
//! No keystrokes or menu events leave this process.
use super::compare_viewport::ledger;
use super::*;
use crate::actions::{CompareCommand, Transfer};
use objc2_app_kit::{NSApplication, NSEventType};
use objc2_foundation::NSString;

pub(super) fn menu(section: &str, label: &str) -> Result<(), String> {
    let mtm = objc2::MainThreadMarker::new().ok_or("No main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    if !native::background() || app.isActive() {
        return Err("Use an inactive test process".into());
    }
    let submenu = app
        .mainMenu()
        .and_then(|menu| menu.itemWithTitle(&NSString::from_str(section)))
        .and_then(|item| item.submenu())
        .ok_or_else(|| format!("Missing {section} menu"))?;
    let index = submenu.indexOfItemWithTitle(&NSString::from_str(label));
    if index < 0 {
        return Err(format!("Missing {section} / {label}"));
    }
    submenu.performActionForItemAtIndex(index);
    eprintln!("Invoked AppKit {section} / {label}");
    Ok(())
}

impl Run {
    pub(super) fn check_menu_focus(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let id = editor.document().id;
        let Some(view) = editor
            .pages
            .get_mut(&id)
            .and_then(|p| p.comparison.as_mut())
            .filter(|v| !v.pending && v.is_current())
        else {
            return Ok(false);
        };
        let case = self.state.as_str();
        let step = self.review_step;
        let window = editor.ui.window.clone();
        native::render(&window)?;
        let ids = view.source().ids;
        let (mut left, mut right) = (view.editor(0), view.editor(1));
        let selected = view.selected_change();
        let generation = view.generation();
        if case == "compare-focus-move" && step == 0 {
            left.take_focus().map_err(|e| e.to_string())?;
            menu("Compare", "Copy to Right")?;
            // Navigate before queued menu messages are drained.
            if !view.command(CompareCommand::Next) || view.selected_change() != Some(1) {
                return Err("Next change failed before menu dispatch".into());
            }
        }
        let mut expected = [ledger(0, false), ledger(1, false)];
        if matches!(
            (case, step),
            ("compare-focus-pane", 1 | 3)
                | ("compare-focus-undo", 1..=6)
                | ("compare-focus-arrow", 2)
                | ("compare-focus-drag", 4)
        ) {
            expected[1] = expected[1].replacen("157.00       38", "129.00       24", 1);
        }

        if case == "compare-focus-drag" && step == 6 {
            expected[0] = expected[0].replacen("129.00       24", "157.00       38", 1);
        }
        for side in 0..2 {
            let doc = editor
                .documents
                .iter()
                .find(|doc| doc.id == ids[side])
                .ok_or("Missing comparison source")?;
            if doc.buffer.text() != expected[side] {
                return Err(format!(
                    "{case} unexpected contents on side {side} at step {step}"
                ));
            }
        }
        let account = expected[0].find("AC-0006").unwrap() as i32;
        if case == "compare-focus-drag" {
            let tops = [&left, &right].map(|e| e.get_absolute_top_line_number());
            let copied = matches!(step, 4 | 6);
            let counter = if copied { "2 changes" } else { "1 of 3" };
            if tops != [if step < 3 { 1 } else { 4 }; 2]
                || view.qa_ordinal() != counter
                || selected != (!copied).then_some(0)
            {
                return Err(format!(
                    "Pointer step {step} top rows {tops:?}, selected {selected:?}, counter {}",
                    view.qa_ordinal()
                ));
            }
        }
        match (case, step) {
            ("compare-focus-move", 0) => {}
            ("compare-focus-move", _) if selected != Some(1) || !left.has_focus() => {
                return Err("Delayed menu action disrupted navigation".into());
            }
            ("compare-focus-drag", 0..=2) => {
                left.take_focus().map_err(|e| e.to_string())?;
                left.buffer().unwrap().select(account, account + 7);
                let point = view.qa_arrow(1)?;
                let outside = (point.0 + 75, point.1);
                let opposite = view.qa_arrow(0)?;
                native::client_pointer(&window, point, NSEventType::LeftMouseDown, 1)?;
                match step {
                    0 => {
                        native::client_pointer(&window, outside, NSEventType::LeftMouseDragged, 1)?
                    }
                    1 => {
                        native::client_pointer(&window, opposite, NSEventType::LeftMouseDragged, 1)?
                    }
                    _ => {
                        if !native::wheel_over(&window, point.0, point.1, 0, 1) {
                            return Err("Wheel ignored while pressing a copy arrow".into());
                        }
                    }
                }
                let end = [outside, opposite, point][usize::from(step)];
                native::client_pointer(&window, end, NSEventType::LeftMouseUp, 1)?;
            }
            ("compare-focus-drag", 3 | 5) => {
                let side = usize::from(step == 3);
                let mut source = view.editor(1 - side);
                source.take_focus().map_err(|e| e.to_string())?;
                source.buffer().unwrap().select(account, account + 7);
                let point = view.qa_arrow(side)?;
                native::click(&window, point)?;
            }
            ("compare-focus-drag", 4 | 6) => {
                let side = usize::from(step == 4);
                if !view.editor(side).has_focus()
                    || view.editor(1 - side).buffer().unwrap().selection_position()
                        != Some((account, account + 7))
                {
                    return Err(format!(
                        "Transfer lost source selection or target focus at {step}"
                    ));
                }
                let end = expected[side].find("AC-0007").unwrap() as i32 - 1;
                let caret = view.editor(side).insert_position();
                if caret != end {
                    return Err(format!(
                        "Copy to side {side} moved the caret to byte {caret}, expected end of copied row at {end}"
                    ));
                }
                menu("Edit", "Undo")?;
            }
            ("compare-focus-arrow", 0) => {
                left.take_focus().map_err(|e| e.to_string())?;
                editor.action(Action::Find);
            }
            ("compare-focus-arrow", 1) => {
                if !editor.ui.find.has_focus() {
                    return Err("Expected Find before pointer click".into());
                }
                let point = editor.pages[&id].comparison.as_ref().unwrap().qa_arrow(1)?;
                native::click(&window, point)?;
            }
            ("compare-focus-arrow", 2) => {
                if !right.has_focus() || !editor.ui.find_open() {
                    return Err("Arrow failed to transfer keyboard focus to the destination".into());
                }
                menu("Edit", "Undo")?;
            }
            ("compare-focus-unified", 0) => {
                left.take_focus().map_err(|e| e.to_string())?;
                let mode = editor
                    .pages
                    .get_mut(&id)
                    .unwrap()
                    .visual_choice
                    .as_mut()
                    .unwrap();
                mode.set_value(1);
                mode.do_callback();
            }
            ("compare-focus-unified", 1..=3) => {
                let view = editor.pages[&id].comparison.as_ref().unwrap();
                if !view.unified_target().has_focus() || selected != Some(usize::from(step == 2)) {
                    return Err(format!(
                        "Unified lost focus or target at {step}, change {selected:?}"
                    ));
                }
                match step {
                    1 => menu("Compare", "Next Change")?,
                    2 => menu("Compare", "Previous Change")?,
                    _ => menu("Compare", "Copy to Right")?,
                }
            }
            ("compare-focus-pattern", 0) => {
                left.take_focus().map_err(|e| e.to_string())?;
                editor.action(Action::Replace);
                editor.ui.find.set_value("AC-00[0-9]{2}");
                editor.ui.replace.set_value("Account");
                let binding = crate::actions::shortcuts::options()
                    .into_iter()
                    .find(|(_, hint, owner)| *hint == "⌘B" && owner.is_none())
                    .ok_or("Expected an unused shortcut")?
                    .0;
                crate::actions::shortcuts::bind(Action::Regex, Some(binding))
                    .map_err(str::to_owned)?;
                editor.update_shortcuts();
                editor.action(Action::Regex);
            }
            ("compare-focus-pattern", 1) => {
                if !editor.ui.find.has_focus() || editor.find.hits.len() != 99 {
                    return Err(format!(
                        "Unexpected pattern result count {}",
                        editor.find.hits.len()
                    ));
                }
                editor.ui.qa_find_controls("⌘B")?;
                editor.ui.window.set_size(790, 540);
                editor.ui.set_project_open(true);
            }
            ("compare-focus-pattern", 2) => {
                if editor.ui.workbench_bounds().2 > 600 {
                    return Ok(false);
                }
                editor.ui.qa_find_controls("⌘B")?;
                crate::actions::shortcuts::bind(Action::Regex, None).map_err(str::to_owned)?;
                editor.update_shortcuts();
                editor.ui.qa_find_controls("")?;
            }
            ("compare-focus-menu", 0) => {
                left.take_focus().map_err(|e| e.to_string())?;
                editor.action(Action::Find);
                if !editor.ui.find.has_focus() {
                    return Err("Find lost focus".into());
                }
                menu("Compare", "Copy to Right")?;
                editor.action(Action::HideFind);
                if !left.has_focus() {
                    return Err("Find did not return to the left pane".into());
                }
            }
            ("compare-focus-ready", 0) => {
                left.take_focus().map_err(|e| e.to_string())?;
                let view = editor.pages[&id].comparison.as_ref().unwrap();
                let request = Transfer::block(id, 1, selected.ok_or("No target")?, generation);
                let result = view.replacement(1, None)?.prepare();
                editor.action(Action::Find);
                editor.handle(Message::TransferReady(request, result));
            }
            ("compare-focus-ready", _) if !editor.ui.find.has_focus() => {
                return Err("Delayed operation moved focus from Find".into());
            }
            ("compare-focus-undo" | "compare-focus-pane", 0) => {
                right.take_focus().map_err(|e| e.to_string())?;
                menu("Compare", "Copy to Right")?;
            }
            ("compare-focus-pane", 1..=3) => {
                right.take_focus().map_err(|e| e.to_string())?;
                menu("Edit", if step == 2 { "Redo" } else { "Undo" })?;
                // The queued edit belongs to the right document even when
                // the left one acquires focus before the operation runs.
                left.take_focus().map_err(|e| e.to_string())?;
            }
            ("compare-focus-undo", 1) => {
                editor.action(Action::Replace);
                editor.ui.find.set_value("AC-");
                editor.ui.find.append("0006").map_err(|e| e.to_string())?;
                if !editor.ui.find.has_focus() {
                    return Err("Find lost focus before Undo".into());
                }
                menu("Edit", "Undo")?;
            }
            ("compare-focus-undo", 2..=6) => {
                let (field, expected) = match step {
                    2 | 3 => (&editor.ui.find, "AC-"),
                    4 => (&editor.ui.find, "AC-0006"),
                    5 => (&editor.ui.replace, "Plan "),
                    _ => (&editor.ui.replace, "Plan Đ"),
                };
                if field.value() != expected || !field.has_focus() {
                    return Err(format!(
                        "{case} step {step} expected {expected}, got {:?}, focus {}",
                        field.value(),
                        field.has_focus()
                    ));
                }
                match step {
                    2 => menu("Edit", "Undo")?, // Empty field history must never undo a document.
                    3 | 5 => menu("Edit", "Redo")?,
                    4 => {
                        editor.ui.replace.take_focus().map_err(|e| e.to_string())?;
                        editor.ui.replace.set_value("Plan ");
                        editor.ui.replace.append("Đ").map_err(|e| e.to_string())?;
                        menu("Edit", "Undo")?;
                    }
                    _ => {
                        native::capture(&window, &self.capture)?;
                        editor.action(Action::HideFind);
                        menu("Edit", "Undo")?;
                    }
                }
            }
            _ => {
                if case != "compare-focus-undo" {
                    native::capture(&window, &self.capture)?;
                }
                eprintln!(
                    "PASS {case} checked both full documents after native menu and focus handling"
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}
