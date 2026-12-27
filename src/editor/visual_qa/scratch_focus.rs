//! Hold the reader's response while driving the normal UI message handler.
use super::*;
use crate::{capture::chord, files, large};
use std::fs;

impl Run {
    pub(super) fn check_scratch_focus(&mut self, editor: &mut Editor) -> Result<(), String> {
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let root = temp.path().canonicalize().map_err(|e| e.to_string())?;
        let primary = root.join("Scratchpad.md");
        let named = root.join("Scratchpads/Planning.md");
        fs::create_dir(root.join("Scratchpads")).map_err(|e| e.to_string())?;
        fs::write(&primary, "Meeting notes\n").map_err(|e| e.to_string())?;
        fs::write(&named, "Keep this selection").map_err(|e| e.to_string())?;
        self.scratch = Some(temp);
        editor.scratch_path = Some(primary.clone());
        let source = editor.next_id();
        let file = files::load(&named, None).map_err(|e| e.to_string())?;
        editor.documents.push(Document::loaded(source, file));
        let idx = editor.documents.len() - 1;
        editor.activate(idx);
        editor.move_cursor(9);
        editor.select(5..9);

        // Use a synthetic dispatch and a private channel. No OS key is registered.
        let (tx, requests) = std::sync::mpsc::channel();
        editor.loader = tx;
        editor.capture.key = Some('J');
        let key = chord('J')?.id();
        let begin = |ed: &mut Editor| -> Result<(), String> {
            ed.handle(Message::Capture(key));
            if !ed.ui.capturing.get() || requests.try_recv().ok() != Some((primary.clone(), None)) {
                return Err("Expected one read of the primary note".into());
            }
            if ed.document().id != source
                || ed.selection() != Some(5..9)
                || ed.cursor_position() != 9
            {
                return Err(
                    "Capture moved the caret or cleared the selection in a named note".into(),
                );
            }
            Ok(())
        };
        let finish = |ed: &mut Editor| {
            ed.handle(Message::LoadFinished(
                primary.clone(),
                large::open(&primary, None),
            ));
        };
        begin(editor)?;
        editor.handle(Message::EndCapture);
        finish(editor);
        if editor.document().id != source
            || editor.ui.capturing.get()
            || editor.selection() != Some(5..9)
            || editor
                .documents
                .iter()
                .any(|d| d.path.as_ref() == Some(&primary))
        {
            return Err("Late read reopened the cancelled capture".into());
        }
        eprintln!("PASS Escape during read kept the named note, its caret and selection");
        begin(editor)?;
        editor.activate(0);
        let chosen = editor.document().id;
        finish(editor);
        if editor.document().id != chosen || editor.ui.capturing.get() {
            return Err("Late capture stole focus after a tab switch".into());
        }
        eprintln!("PASS switching tabs during the read cancels capture");
        editor.activate(idx);
        editor.move_cursor(9);
        editor.select(5..9);
        begin(editor)?;
        editor.handle(Message::Capture(key));
        if requests.try_recv().is_ok() || editor.selection() != Some(5..9) {
            return Err(
                "Repeating capture while opening duplicated the read or lost selection".into(),
            );
        }
        finish(editor);
        if editor.document().path.as_ref() != Some(&primary)
            || !editor.ui.capturing.get()
            || editor.cursor_position() != editor.document().buffer.len()
        {
            return Err("Primary scratchpad did not open at the append position".into());
        }
        editor.move_cursor(7);
        editor.select(0..7);
        editor.handle(Message::Capture(key));
        if editor.selection() != Some(0..7)
            || editor.cursor_position() != 7
            || editor.capture.previous_tab != Some(source)
        {
            return Err("Repeating capture moved the selection or changed the return tab".into());
        }
        eprintln!(
            "PASS repeated capture reused the pending read and preserved the active selection"
        );
        editor.handle(Message::EndCapture);
        if editor.document().id != source
            || editor.selection() != Some(5..9)
            || editor.cursor_position() != 9
            || editor.ui.capturing.get()
        {
            return Err("Capture did not restore the named note and selection".into());
        }
        if editor.ui.qa_notice().contains("Esc to") {
            return Err("Clean Escape left the capture instruction on the original file".into());
        }
        eprintln!("PASS capture appends to the primary note and returns to the selected text");
        editor.handle(Message::Capture(key));
        if !editor.ui.qa_notice().contains("Esc to save and return") {
            return Err("Capture lost its Escape instruction".into());
        }
        editor.activate(0);
        editor.update();
        if editor.ui.qa_notice().contains("Esc to") {
            return Err("Switching tabs left the capture instruction on another file".into());
        }
        eprintln!("PASS Escape and tab switches removed obsolete capture instructions");
        if editor.ui.capturing.get() {
            return Err("Leaving the capture left Escape bound to a stale note".into());
        }
        editor.capture.key = None;
        if requests.try_recv().is_ok()
            || fs::read(&named).map_err(|e| e.to_string())? != b"Keep this selection"
            || fs::read(&primary).map_err(|e| e.to_string())? != b"Meeting notes\n"
        {
            return Err("A warm capture reread or changed the notes".into());
        }
        eprintln!("PASS warm capture and explicit navigation kept both notes intact");
        Ok(())
    }
}

impl Run {
    pub(super) fn shortcut_settings(&mut self, editor: &mut Editor) -> Result<(), String> {
        use crate::{actions::shortcuts, session::Profile, workbench::Setting};
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let storage = Storage::open_in(temp.path().join("state")).map_err(|e| e.to_string())?;
        editor.scratch_path = Some(storage.scratchpad());
        editor.storage = Some(storage);
        self.scratch = Some(temp);
        editor.capture.key = Some('J');
        let control = Setting::all()
            .find(|s| s.name == "Global scratchpad shortcut…")
            .ok_or("Missing scratchpad shortcut control")?;
        editor.preferences.reveal.set(Some(control));
        editor.open_settings();
        let group = editor
            .settings_overlay
            .as_ref()
            .ok_or("Missing Settings")?
            .group
            .clone();
        let same_page = |ed: &Editor| {
            if ed
                .settings_overlay
                .as_ref()
                .is_none_or(|view| view.group != group)
                || !ed.ui.settings_open.get()
            {
                Err("Shortcut edit dismissed or rebuilt Settings".to_string())
            } else {
                Ok(())
            }
        };
        editor.action(Action::CaptureKey);
        same_page(editor)?;
        if !editor.ui.palette_input.visible() {
            return Err("No shortcut picker".into());
        }
        if !matches!(
            editor.selected_choice(),
            Some(palette::Choice::Capture(Some('J')))
        ) {
            return Err("Global picker did not preselect J".into());
        }
        if self.state == "scratch-picker" {
            return Ok(());
        }
        if self.state == "scratch-busy" {
            // An unsupported key exercises the same error return as a
            // registration refusal without registering a system hotkey.
            if editor.bind_capture(Some('Q'))
                || !editor.ui.palette_input.visible()
                || editor.capture.key != Some('J')
                || editor.recovery_snapshot().capture_key != Some('J')
            {
                return Err("Unavailable shortcut closed picker or changed preference".into());
            }
            same_page(editor)?;
            eprintln!("PASS rejected binding left picker open and original shortcut intact");
            return Ok(());
        }
        // Enter should confirm the currently selected J, so configure()
        // short-circuits without registering anything on the host.
        editor.pick_palette(usize::MAX);
        same_page(editor)?;
        if editor.capture.key != Some('J') || editor.preferences.capture_key.get() != Some('J') {
            return Err("Picker didn't select the enabled shortcut".into());
        }
        eprintln!("PASS active global key selected, Enter returns to the same Settings overlay");
        if self.state == "scratch-keys" {
            return Ok(());
        }

        // Simulate startup with an occupied key. No active key may
        // dispatch, yet checkpoints should retain the user's preference.
        editor.capture.key = None;
        editor.capture.unavailable = Some('J');
        if editor.recovery_snapshot().capture_key != Some('J')
            || editor.capture.matches(chord('J')?.id())
        {
            return Err("Startup conflict forgot or activated unavailable shortcut".into());
        }
        editor.action(Action::CaptureKey);
        editor.pick_palette(0);
        if editor.recovery_snapshot().capture_key.is_some() {
            return Err("Off failed to clear pending preference".into());
        }
        eprintln!("PASS unavailable key remained saved and inactive until disabled");
        editor.action(Action::SelectProfile);
        editor.pick_palette(1);
        same_page(editor)?;
        let profile = editor.ui.profile.get();
        if profile != Profile::Notepad
            || !editor.preferences.lists_shortcut(
                shortcuts::name(Action::Duplicate),
                Action::Duplicate.hint(profile),
            )
        {
            return Err("Stale shortcut list after changing profile".into());
        }
        eprintln!("PASS profile and shortcut list updated in place");
        let pick = |editor: &mut Editor, filter: &str| {
            editor.ui.palette_input.set_value(filter);
            editor.refresh_palette(true);
            editor.pick_palette(0);
        };
        let before = Action::QuickOpen.hint(profile);
        editor.action(Action::Remap);
        pick(editor, "Quick Open");
        pick(editor, Action::Find.hint(profile));
        if Action::QuickOpen.hint(profile) != before || !editor.ui.palette_input.visible() {
            return Err("An occupied chord changed the mapping or closed the picker".into());
        }
        let (_, available, _) = shortcuts::options()
            .into_iter()
            .find(|(_, _, owner)| owner.is_none())
            .ok_or("No available chord")?;
        pick(editor, available);
        same_page(editor)?;
        if Action::QuickOpen.hint(profile) != available
            || !editor
                .preferences
                .lists_shortcut(shortcuts::name(Action::QuickOpen), available)
        {
            return Err("Quick Open remap missing from shortcut reference".into());
        }
        editor.action(Action::Remap);
        pick(editor, "Quick Open");
        editor.pick_palette(usize::MAX);
        if Action::QuickOpen.hint(profile) != available {
            return Err("Enter reset a previously remapped key".into());
        }
        editor.action(Action::Remap);
        pick(editor, "Quick Open");
        editor.pick_palette(0);
        if Action::QuickOpen.hint(profile) != before
            || !editor
                .preferences
                .lists_shortcut(shortcuts::name(Action::QuickOpen), before)
        {
            return Err("Profile key failed to reset in Settings".into());
        }
        same_page(editor)?;
        eprintln!("PASS shortcut conflict, remap, reference and reset stayed in Settings");
        editor.action(Action::Remap);
        pick(editor, "Quick Open");
        same_page(editor)
    }
}

// The toolkit receives Escape inside this inactive window. No event is
// posted to the OS, and the global shortcut is never registered.
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
impl Run {
    pub(super) fn start_escape(&mut self, editor: &mut Editor) -> Result<(), String> {
        if !native::background() {
            return Err("Use inactive windows for this check".into());
        }
        self.setup_return(editor)?;
        editor.handle(Message::Capture(chord('J')?.id()));
        Ok(())
    }

    pub(super) fn setup_return(&mut self, editor: &mut Editor) -> Result<(), String> {
        self.setup_saves(editor).map_err(|e| e.to_string())?;
        let note = editor.scratch_path.as_ref().ok_or("Missing scratchpad")?;
        fs::write(note, "Saved\n").map_err(|e| e.to_string())?;
        editor.activate(0);
        editor.move_cursor(9);
        editor.select(5..9);
        editor.capture.key = Some('J');
        Ok(())
    }

    // This optional foreground check only switches to the test process that
    // launched us. The shortcut and Escape messages stay inside the editor.
    pub(super) fn check_return(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication as App};
        let parent = std::env::var("AIREDIT_CAPTURE_PEER")
            .ok()
            .and_then(|s| s.parse::<i32>().ok())
            .filter(|&pid| pid > 1 && pid == unsafe { libc::getppid() })
            .ok_or("Use check-capture.swift with a fresh Mac profile")?;
        // An unbundled peer may not appear in the workspace on the first
        // event-loop turn. Only allow a brief wait before the test begins.
        let Some(peer) = App::runningApplicationWithProcessIdentifier(parent) else {
            if self.review_step == 0 && self.started.elapsed() < Duration::from_secs(2) {
                return Ok(false);
            }
            return Err("Missing Mac capture peer".into());
        };
        let front = crate::capture::platform::remember().ok_or("Missing foreground application")?;
        let ours = App::currentApplication();
        if front != ours && front != peer {
            return Err("Focus left the two test windows, stopping.".into());
        }
        let key = chord('J')?.id();
        let window = native::native(&editor.ui.window)?;
        let ready = front == ours
            && ours.isActive()
            && window.isKeyWindow()
            && !window.isMiniaturized()
            && editor.ui.editor.has_focus();
        if self.started.elapsed() > Duration::from_secs(8) {
            return Err(format!(
                "Step {} stalled. AirEdit front {}, active {}, key {}, minimized {}, editor focus {}, visible {}",
                self.review_step,
                front == ours,
                ours.isActive(),
                window.isKeyWindow(),
                window.isMiniaturized(),
                editor.ui.editor.has_focus(),
                editor.ui.window.visible_r()
            ));
        }
        match self.review_step {
            0 | 2 if ready => {
                if self.review_step == 2 {
                    if editor.capture.target.is_none() {
                        return Ok(false);
                    }
                    editor.document().buffer.replace(6..6, "Test");
                    editor.move_cursor(10);
                    editor.select(6..10);
                    eprintln!("PASS initial capture brought AirEdit in front of the Mac peer");
                }
                if !peer.activateWithOptions(NSApplicationActivationOptions::empty()) {
                    return Err("Could not bring test peer forward".into());
                }
            }
            1 if front == peer && peer.isActive() => {
                editor.handle(Message::Capture(key));
            }
            3 if front == peer && peer.isActive() => {
                window.miniaturize(None);
                self.issued_at = Instant::now();
            }
            4 if front == peer
                && peer.isActive()
                && window.isMiniaturized()
                && self.issued_at.elapsed() >= Duration::from_millis(700) =>
            {
                eprintln!("PASS confirmed the Mac window minimized in the background");
                editor.handle(Message::Capture(key));
            }
            5 if ready => {
                editor.handle(Message::Capture(key));
                if editor.selection() != Some(6..10)
                    || editor.capture.previous_app.as_ref() != Some(&peer)
                {
                    return Err("Repeat changed selection or return app".into());
                }
                eprintln!("PASS restored key window and text focus in the selected note");
                editor.handle(Message::EndCapture);
            }
            6 if !editor.ui.capturing.get() && front == peer && peer.isActive() => {
                let note = editor.scratch_path.as_ref().ok_or("Missing note")?;
                if editor.active != 0
                    || editor.selection() != Some(5..9)
                    || fs::read(note).map_err(|e| e.to_string())? != b"Saved\nTest"
                {
                    return Err("Lost selection or note during handoff".into());
                }
                eprintln!("PASS saved note, restored selection and returned focus to the Mac peer");
                return Ok(true);
            }
            _ => return Ok(false),
        }
        self.review_step += 1;
        eprintln!("Mac foreground step {}", self.review_step);
        Ok(false)
    }

    pub(super) fn check_escape(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if !editor.saves.is_empty() {
            return Ok(false);
        }
        let read = |ed: &Editor| {
            fs::read_to_string(ed.scratch_path.as_ref().ok_or("Missing note")?)
                .map_err(|e| e.to_string())
        };
        let restored = |ed: &Editor| {
            ed.active == 0 && ed.selection() == Some(5..9) && ed.cursor_position() == 9
        };
        match self.review_step {
            0 => {
                if editor.capture.target.is_none() {
                    return Ok(false);
                }
                if editor.document().path != editor.scratch_path || editor.cursor_position() != 6 {
                    return Err("Capture did not load the primary note at its end".into());
                }
                editor.document().buffer.replace(6..6, "Captured 東京");
                native::filter_key(&editor.ui.window, 53)?;
            }
            1 => {
                if editor.ui.capturing.get() {
                    return Ok(false);
                }
                if !restored(editor) || read(editor)? != "Saved\nCaptured 東京" {
                    return Err("Escape failed to save or restore selected text".into());
                }
                eprintln!("PASS Escape saved the loaded UTF-8 note and returned to selected text");
                let key = chord('J')?.id();
                editor.handle(Message::Capture(key));
                let end = editor.document().buffer.len();
                editor.document().buffer.replace(end..end, " extra");
                editor.handle(Message::EndCapture);
                if !editor.saves.contains_key(&editor.document().id) {
                    return Err("Expected a pending capture save".into());
                }
                // Leave and start a new capture of the same document before
                // dispatching the first save's completion message.
                editor.activate(0);
                editor.update();
                editor.handle(Message::Capture(key));
            }
            2 => {
                if !editor.ui.capturing.get()
                    || editor.capture.target != Some(editor.document().id)
                    || editor.document().dirty()
                    || read(editor)? != "Saved\nCaptured 東京 extra"
                {
                    return Err("Earlier save interrupted the new capture".into());
                }
                if editor.ui.qa_notice() != crate::capture::RETURN_HINT {
                    return Err("Earlier save hid the current Escape instruction".into());
                }
                native::filter_key(&editor.ui.window, 53)?;
            }
            3 => {
                if editor.ui.capturing.get() {
                    return Ok(false);
                }
                if !restored(editor) {
                    return Err("Warm capture lost original focus".into());
                }
                if editor.ui.qa_notice().contains("Esc to") {
                    return Err("Obsolete Escape instruction after resuming a capture".into());
                }
                eprintln!("PASS earlier save kept new capture active until Escape");
                editor.handle(Message::Capture(chord('J')?.id()));
                let end = editor.document().buffer.len();
                editor.document().buffer.replace(end..end, " autosave");
                editor.save_scratchpad();
                editor.activate(0);
                editor.update();
                editor.ui.notice("Original document");
            }
            4 => {
                if editor.ui.qa_notice() != "Original document"
                    || editor.ui.capturing.get()
                    || read(editor)? != "Saved\nCaptured 東京 extra autosave"
                {
                    return Err("Background note save disturbed the active document".into());
                }
                editor.ui.notice("");
                editor.capture.key = None;
                eprintln!("PASS background autosave left the active document status intact");
            }
            _ => return Ok(true),
        }
        self.review_step += 1;
        Ok(self.review_step > 4)
    }
}
