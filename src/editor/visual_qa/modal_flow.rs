use super::*;
use fltk::{prelude::*, text::TextDisplay, window::Window};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityButtonRole, NSAccessibilityStaticTextRole,
    NSAccessibilityTextFieldRole, NSEventModifierFlags as Flags,
};
use std::{cell::RefCell, fs, rc::Rc};

impl Run {
    pub(super) fn check_modal_flow(&self, editor: &mut Editor) -> Result<(), String> {
        if !native::background() {
            return Err("Use an isolated background process".into());
        }
        if self.state == "prompt-keys"
            || self.state == "warning-detail"
            || self.state == "warning-private"
            || self.state == "warning-untitled"
        {
            return self.check_dialog_keys(editor);
        }
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let name = if self.state == "warning-duplicate" {
            "Orders.java".to_owned()
        } else {
            format!("{}_東京_FinalController.java", "Customer".repeat(17))
        };
        let root = temp.path().canonicalize().map_err(|e| e.to_string())?;
        editor.root = Some(root.clone());
        let first = editor.documents.len();
        for folder in ["staging", "production"] {
            let dir = root.join(folder).join("src");
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let path = dir.join(&name);
            fs::write(&path, "on disk\n").map_err(|e| e.to_string())?;
            let file = crate::files::load(&path, None).map_err(|e| e.to_string())?;
            let doc = Document::loaded(editor.next_id(), file);
            doc.buffer.replace(0..0, "edits\n");
            editor.documents.push(doc);
        }
        editor.activate(first + 1);
        let mut pane = editor.ui.editor.clone();
        pane.take_focus().map_err(|e| e.to_string())?;
        let capture = self.capture.clone();
        let outcome = observe(move |window, later| {
            if !later {
                let label = button(window, "Save")?;
                if !label.contains(&format!("{name} · staging")) || label.contains("production") {
                    return Err(format!("Wrong close target in {label}"));
                }
                capture_client(window, &capture)?;
                return tab(window, false);
            }
            let view = native::native(window)?
                .contentView()
                .ok_or("Missing dialog")?;
            if view.accessibilityRole().as_deref() != Some(unsafe { NSAccessibilityStaticTextRole })
            {
                return Err("Tab missed dialog detail".into());
            }
            let target = app::focus().ok_or("No focus on notice")?;
            // The only focusable non-button in the notice is its TextDisplay.
            let body = unsafe { target.into_widget::<TextDisplay>() };
            let buffer = body.buffer().ok_or("No detail buffer")?;
            let (x, y) = body.position_to_xy(buffer.length());
            if !buffer.text().starts_with(&name)
                || x < body.x()
                || y < body.y()
                || y + body.text_size() > body.y() + body.h()
                || window.h() > 240
            {
                return Err(format!(
                    "Clipped or oversized detail at {x},{y} with {}x{} body and {}pt window",
                    body.w(),
                    body.h(),
                    window.h()
                ));
            }
            tab(window, true)?;
            tab(window, true)?;
            if app::focus().is_none_or(|f| f.label() != "Cancel") {
                return Err("Reverse tab missed Cancel".into());
            }
            native::review_return(window)
        });
        editor.close(first);
        outcome.borrow().clone()?;
        if editor.documents.len() != first + 2
            || editor.document().id != editor.documents[first + 1].id
            || !pane.has_focus()
        {
            return Err("Cancel changed the open tabs or lost editor focus".into());
        }
        for doc in &editor.documents[first..] {
            if !doc.dirty()
                || doc.buffer.text() != "edits\non disk\n"
                || fs::read_to_string(doc.path.as_ref().unwrap()).map_err(|e| e.to_string())?
                    != "on disk\n"
            {
                return Err("Cancel changed a saved file or an edit".into());
            }
        }
        if self.state == "warning-duplicate" {
            // A batch close removes the first file before the next prompt.
            // That remaining file should still identify its project folder.
            let first_id = editor.documents[first].id;
            let second_id = editor.documents[first + 1].id;
            let checked = Rc::new(RefCell::new(Err("Missing second confirmation".to_string())));
            let result = checked.clone();
            when_modal_ready(0.08, app::modal, move |mut window| {
                let Some(mut discard) = (0..window.children())
                    .filter_map(|i| window.child(i))
                    .find(|w| w.label() == "Don’t Save")
                else {
                    window.do_callback();
                    return;
                };
                let result = result.clone();
                when_modal_ready(0.08, app::modal, move |mut second| {
                    let view = native::native(&second).ok().and_then(|w| w.contentView());
                    let label = view
                        .and_then(|view| view.accessibilityLabel())
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    *result.borrow_mut() = if label.contains("Orders.java · production / src") {
                        Ok(())
                    } else {
                        Err(format!("Missing remaining project path in {label}"))
                    };
                    second.do_callback();
                });
                discard.do_callback();
            });
            editor.close_tabs(vec![second_id, first_id]);
            checked.borrow().clone()?;
            if editor.tab_index(first_id).is_some()
                || editor.document().id != second_id
                || !editor.document().dirty()
            {
                return Err("Batch close discarded the wrong tab".into());
            }
            eprintln!("PASS batch close retained the distinguishing project path and second edit");
        }
        eprintln!(
            "PASS folder-qualified save, wrapped detail, reverse Tab and Cancel kept both edits, disk files and active pane"
        );
        Ok(())
    }

    fn check_dialog_keys(&self, editor: &mut Editor) -> Result<(), String> {
        let capture = self.capture.clone();
        let case = self.state.clone();
        if case == "warning-private" {
            editor.new_private();
        } else if case == "warning-untitled" {
            editor.new_tab();
        }
        if matches!(case.as_str(), "warning-private" | "warning-untitled") {
            editor.document().buffer.replace(0..0, "draft content");
        }
        let mut pane = editor.ui.editor.clone();
        pane.take_focus().map_err(|e| e.to_string())?;
        let outcome = observe(move |window, later| {
            if !later {
                capture_client(window, &capture)?;
            }
            match (case.as_str(), later) {
                ("prompt-keys", false) => {
                    let view = native::native(window)?.contentView().ok_or("No prompt")?;
                    if view.accessibilityRole().as_deref()
                        != Some(unsafe { NSAccessibilityTextFieldRole })
                        || view
                            .accessibilitySelectedText()
                            .is_none_or(|s| s.to_string() != "Report 東京")
                        || view
                            .accessibilityLabel()
                            .is_none_or(|s| !s.to_string().contains("Workspace name"))
                    {
                        return Err("Prompt field label or selection missing".into());
                    }
                    tab(window, true)?;
                    tab(window, false)?;
                    tab(window, false)
                }
                ("prompt-keys", true) => {
                    button(window, "Cancel")?;
                    native::review_return(window)
                }
                ("warning-private" | "warning-untitled", false) => {
                    let name = button(window, "Save")?;
                    if name.contains("draft content")
                        || (case == "warning-private" && !name.contains("No recovery"))
                        || (case == "warning-untitled" && !name.contains("Untitled"))
                    {
                        return Err("Draft warning missing its label or showing content".into());
                    }
                    tab(window, true)
                }
                ("warning-private" | "warning-untitled", true) => {
                    button(window, "Cancel")?;
                    native::review_key(window, "\u{1b}", 53, Flags::empty())
                }
                (_, false) => {
                    button(window, "Cancel")?;
                    tab(window, true)?;
                    native::review_key(window, "\u{f72b}", 119, Flags::Function)
                }
                (_, true) => {
                    let target = app::focus()
                        .filter(|item| item.label().is_empty())
                        .ok_or("Focus left long notice")?;
                    // The same read-only control as in the save notice.
                    let body = unsafe { target.into_widget::<TextDisplay>() };
                    let buffer = body.buffer().ok_or("No body")?;
                    if body.position_to_xy(buffer.length()).0 < body.x() {
                        return Err("End missed last detail line".into());
                    }
                    native::review_return(window)
                }
            }
        });
        match self.state.as_str() {
            "prompt-keys" => {
                if editor
                    .ui
                    .prompt(
                        "Save Workspace",
                        "Workspace name",
                        "Report 東京",
                        "Save Workspace",
                    )
                    .is_some()
                {
                    return Err("Enter on Cancel returned an edit".into());
                }
            }
            "warning-private" | "warning-untitled" => {
                let id = editor.document().id;
                editor.close(editor.documents.len() - 1);
                if editor.document().id != id || editor.document().buffer.text() != "draft content"
                {
                    return Err("Escape lost the unsaved draft".into());
                }
            }
            _ => {
                let lines = (1..=40)
                    .map(|i| format!("Source file {i} with pending changes"))
                    .collect::<Vec<_>>()
                    .join("\n");
                if editor
                    .ui
                    .confirm_change("Discard pending changes?", &lines, "Discard", true)
                {
                    return Err("Return selected a destructive action".into());
                }
            }
        }
        outcome.borrow().clone()?;
        if self.state == "warning-private" {
            let test = observe(|window, later| {
                let view = native::native(window)?
                    .contentView()
                    .ok_or("Missing private prompt")?;
                if view.accessibilityValue().is_some()
                    || view
                        .accessibilitySelectedText()
                        .is_some_and(|s| !s.is_empty())
                    || view
                        .accessibilityLabel()
                        .is_none_or(|s| s.to_string().contains("secret"))
                {
                    return Err("Private prompt exposed field content".into());
                }
                if later {
                    return native::review_key(window, "\u{1b}", 53, Flags::empty());
                }
                tab(window, false)
            });
            if editor
                .ui
                .prompt("Private input", "Label secret", "Visible secret", "Save")
                .is_some()
            {
                return Err("Accepted cancelled private input".into());
            }
            test.borrow().clone()?;
            eprintln!("PASS private prompt exposed neither field text nor selection");
        }
        if !pane.has_focus() {
            return Err("Lost focus after dialog".into());
        }
        eprintln!(
            "PASS modal keyboard, AppKit labels, safe dismissal and focus {}",
            self.state
        );
        Ok(())
    }
}

fn tab(window: &Window, reverse: bool) -> Result<(), String> {
    native::review_key(
        window,
        "\t",
        48,
        if reverse {
            Flags::Shift
        } else {
            Flags::empty()
        },
    )
}

fn button(window: &Window, action: &str) -> Result<String, String> {
    let view = native::native(window)?.contentView().ok_or("No dialog")?;
    let label = view
        .accessibilityLabel()
        .ok_or("Missing dialog button label")?
        .to_string();
    if view.accessibilityRole().as_deref() != Some(unsafe { NSAccessibilityButtonRole })
        || !label.starts_with(&format!("{action}, "))
        || view
            .accessibilitySelectedText()
            .is_some_and(|s| !s.is_empty())
    {
        return Err(format!(
            "Expected button {action} with no retained selection, got {label}"
        ));
    }
    Ok(label)
}

// Two event-loop turns so that accessibility updates run between key events.
fn observe(
    mut inspect: impl FnMut(&mut Window, bool) -> Result<(), String> + 'static,
) -> Rc<RefCell<Result<(), String>>> {
    let outcome = Rc::new(RefCell::new(Err("Dialog did not appear".into())));
    let result = outcome.clone();
    let mut later = false;
    app::add_timeout3(0.13, move |timer| {
        let Some(modal) = app::modal().filter(|w| w.shown()) else {
            return;
        };
        // These isolated scenarios only open Ui::modal_window, an FLTK Window.
        let mut window = unsafe { modal.into_widget::<Window>() };
        app::flush();
        let step = inspect(&mut window, later);
        if !later && step.is_ok() && window.shown() {
            later = true;
            app::repeat_timeout3(0.09, timer);
            return;
        }
        *result.borrow_mut() = step.and_then(|()| {
            if later && !window.shown() {
                Ok(())
            } else {
                Err("Unexpected dialog dismissal".into())
            }
        });
        if window.shown() {
            window.do_callback();
        }
    });
    outcome
}
