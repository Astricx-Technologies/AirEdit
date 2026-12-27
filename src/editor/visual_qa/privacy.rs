use super::*;

pub(super) fn check(editor: &mut Editor) -> Result<(), String> {
    let initial = editor.active;
    let mut issues = Vec::new();
    editor.new_private();
    let index = editor.active;
    let id = editor.document().id;
    if !editor.document().private || editor.document().dirty() {
        return Err("Expected a new empty private tab".into());
    }
    editor.activate(initial);
    editor.toggle_split();
    if editor
        .parked_pane
        .as_ref()
        .is_some_and(|pane| pane.id == id)
    {
        issues.push("Split revealed a background private tab");
    }
    editor.close_split();
    editor.show_find(true);
    editor.ui.find.set_value("shipment");
    editor.ui.replace.set_value("cargo");
    editor.find.options.case_sensitive = true;
    editor.refresh_find(true);
    let selected = editor.find.active.ok_or("Expected an ordinary match")?;
    let selection = editor.selection().ok_or("Expected an ordinary selection")?;
    editor.close(index);
    if editor.find.active != Some(selected) || editor.selection() != Some(selection) {
        issues.push("Background close moved the active match");
    }
    if editor.ui.find.value() != "shipment" || editor.ui.replace.value() != "cargo" {
        issues.push("Closing a background private tab cleared ordinary Find");
    }
    editor.new_private();
    if !editor.ui.find.value().is_empty() || !editor.ui.replace.value().is_empty() {
        issues.push("Regular Find appeared in a private tab");
    }
    if editor.find.options.case_sensitive {
        issues.push("Private tab inherited ordinary search options");
    }
    editor
        .ui
        .find
        .insert("confidential")
        .map_err(|e| e.to_string())?;
    editor
        .ui
        .replace
        .insert("local-only")
        .map_err(|e| e.to_string())?;
    editor.refresh_find(false);
    editor.toggle_split();
    if editor.parked_pane.is_some() {
        issues.push("Split from a private draft chose another file");
    }
    editor.focus_pane(!editor.ui.active_on_right());
    if editor.ui.find.value() != "confidential" || editor.ui.replace.value() != "local-only" {
        issues.push("Same-document split lost private Find");
    }
    editor.focus_pane(!editor.ui.active_on_right());
    editor.close_split();
    if !editor.document().private || editor.document().dirty() {
        return Err("Private split lost its original document".into());
    }
    let first = editor.active;
    editor.new_private();
    if editor.documents[first].name == editor.document().name
        || !editor.ui.find.value().is_empty()
        || !editor.ui.replace.value().is_empty()
    {
        issues.push("Two private drafts shared a name or search");
    }
    editor.close(editor.active);
    if editor.active != first || !editor.document().private || editor.document().dirty() {
        return Err("Expected to return to an empty private tab".into());
    }
    editor.ui.find.insert("hidden").map_err(|e| e.to_string())?;
    editor
        .ui
        .replace
        .insert("other")
        .map_err(|e| e.to_string())?;
    editor.close(editor.active);
    let _ = editor.ui.find.undo();
    let _ = editor.ui.replace.undo();
    if !editor.find.options.case_sensitive || editor.ui.qa_notice() == crate::ui::PRIVATE_NOTICE {
        issues.push("Leaving private tab retained its options or notice");
    }
    editor.find.options = Default::default();
    if editor.ui.find.value() != "shipment" || editor.ui.replace.value() != "cargo" {
        issues.push("Regular Find was not restored after private tab closed");
    }
    editor.dismiss_find();
    editor.ui.find.set_value("");
    editor.ui.replace.set_value("");
    editor.activate(initial);
    if !issues.is_empty() {
        return Err(issues.join(", "));
    }
    eprintln!("PASS private split, independent Find and background close");
    Ok(())
}

pub(super) fn start_recording(editor: &mut Editor) -> Result<(), String> {
    let private = editor.active;
    editor.activate(0);
    editor.action(Action::StartMacro);
    editor.activate(private);
    if !editor.recorder.active || !editor.document().private {
        return Err("Recording setup failed".into());
    }
    editor.show_find(true);
    editor.ui.find.set_value("Confidential");
    editor.ui.replace.set_value("obsolete");
    editor.refresh_find(true);
    editor.replace_matches(true);
    let buffer = editor.document().buffer.clone();
    buffer.replace(12..12, " revised");
    editor.update();
    if editor.ui.qa_notice() != "Replacement cancelled after an edit." {
        return Err("An edit failed to invalidate the pending replacement".into());
    }
    buffer.replace(12..20, "");
    editor.ui.notice("");
    editor.refresh_find(true);
    editor.replace_matches(true);
    editor.ui.replace.set_value("Private");
    let edited = editor.ui.find_generation();
    editor.handle(Message::ReplacementChanged(edited));
    if editor.ui.qa_notice() != "Replacement cancelled after an edit." {
        return Err("A new template failed to cancel replacement".into());
    }
    editor.ui.notice("");
    editor.replace_matches(true);
    // Deliver the old field callbacks after the next request has started.
    editor.handle(Message::FindChanged(edited));
    editor.handle(Message::ReplacementChanged(edited));
    editor.update();
    if editor.ui.qa_notice() == "Replacement cancelled after an edit." {
        return Err("Update cancelled a replacement on the same revision".into());
    }
    eprintln!("PASS stale Find events ignored, new edits cancel replacement");
    Ok(())
}

impl Run {
    pub(super) fn check_private_recording(&mut self, editor: &mut Editor) -> Result<bool, String> {
        match self.review_step {
            0 => {
                if editor.document().buffer.text() != "Private draft" {
                    return Ok(false);
                }
                if !editor.recorder.steps.is_empty() || !editor.recorder.active {
                    return Err("Private replacement recorded or ended the macro".into());
                }
                editor.activate(0);
                editor.ui.find.set_value("shipment");
                editor.ui.replace.set_value("parcel");
                editor.refresh_find(true);
                editor.replace_matches(true);
                self.review_step = 1;
                Ok(false)
            }
            1 => {
                if editor.recorder.steps.is_empty() {
                    return Ok(false);
                }
                editor.action(Action::StopMacro);
                if !matches!(editor.recorder.steps.as_slice(),
                    [crate::recipe::Step::Replace(query, replacement, _)] if query == "shipment" && replacement == "parcel")
                {
                    return Err("Expected only the ordinary replacement in the macro".into());
                }
                editor.dismiss_find();
                editor.action(Action::Undo);
                editor.activate(editor.documents.len() - 1);
                if !editor.document().private
                    || editor.ui.qa_notice() != crate::ui::PRIVATE_NOTICE
                    || !matches!(
                        editor
                            .ui
                            .tab_info(editor.active, editor.document().id)
                            .map(|t| t.icon),
                        Some(crate::icons::PaletteIcon::Control(
                            crate::icons::Control::Lock
                        ))
                    )
                {
                    return Err("Missing private tab indicator or recovery warning".into());
                }
                editor.move_cursor(0);
                self.review_step = 2;
                eprintln!(
                    "PASS private replacement excluded from active macro, ordinary replacement recorded"
                );
                Ok(true)
            }
            _ => Ok(true),
        }
    }
}
