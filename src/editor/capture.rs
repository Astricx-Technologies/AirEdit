use super::*;
use crate::capture::{self as system, platform};
impl Editor {
    pub(super) fn capture_choices(&mut self) {
        if self.storage.is_none() {
            self.ui
                .notice("Open a window with local recovery to enable quick capture.");
            return;
        }
        let mut options = vec![("Off".into(), palette::Choice::Capture(None))];
        for key in system::KEYS {
            options.push((
                format!("Capture with {key}"),
                palette::Choice::Capture(Some(key)),
            ));
        }
        self.choices("Global Scratchpad Shortcut", options)
    }
    pub(super) fn bind_capture(&mut self, key: Option<char>) -> bool {
        if self.capture.configure(self.sender, key).is_err() {
            self.ui.palette_warning(if key.is_some() {
                "Shortcut unavailable. Choose another key or try again."
            } else {
                "Could not disable the shortcut. Try again."
            });
            return false;
        }
        self.ui.notice(&key.map_or_else(
            || "System shortcut off".into(),
            |k| format!("Capture to Scratchpad · {}", system::label(k)),
        ));
        self.preferences.capture_key.set(key);
        self.preferences.capture_unavailable.set(false);
        if let Some(page) = &mut self.settings_overlay {
            page.group.redraw();
        }
        self.schedule_checkpoint();
        true
    }
    pub(super) fn capture_text(&mut self, key: u32) {
        if app::modal().is_some()
            || !self.capture.matches(key)
            || self.folder_state.applying
            || self.settings_overlay.is_some()
        {
            return;
        }
        self.check_capture_owner();
        let requester = platform::remember();
        if self.ui.capturing.get() {
            // A repeat in the editor must not discard the selection or replace
            // the return destination. An invocation from another app resumes
            // the same note, even if its original read is still in flight.
            let Some(app) = requester.filter(|a| !platform::is_editor(a, &self.ui.window)) else {
                return;
            };
            self.close_palette();
            self.capture.previous_app = Some(app);
            // A prior Escape may still be waiting for a save to finish.
            self.capture.generation = self.capture.generation.wrapping_add(1);
            if self.capture.target.is_some() {
                self.show_capture();
            }
            return;
        }
        self.close_palette();
        let Some(path) = self.primary_note() else {
            return;
        };
        self.capture.previous_app = requester;
        self.capture.previous_tab = Some(self.document().id);
        self.ui.capturing.set(true);
        if let Some(index) = self
            .documents
            .iter()
            .position(|d| d.path.as_ref() == Some(&path))
        {
            self.focus_capture(index);
            return;
        }
        if self.pending.contains_key(&path)
            && !matches!(
                self.pending.get(&path),
                Some(documents::Pending::Capture(_))
            )
        {
            self.clear_capture();
            self.ui.notice("Scratchpad is already opening.");
            return;
        }
        let anchor = self.open_focus();
        self.open_resolved(path.clone(), None, None, false);
        if let Some(request) = self.pending.get_mut(&path) {
            *request = documents::Pending::Capture(anchor);
            self.ui.notice(system::OPENING_HINT);
        } else {
            self.clear_capture();
        }
    }

    pub(super) fn finish_capture_load(
        &mut self,
        path: PathBuf,
        result: std::io::Result<crate::large::DocumentData>,
    ) {
        let Some(documents::Pending::Capture(anchor)) = self.pending.remove(&path) else {
            return;
        };
        if !self.ui.capturing.get() {
            return;
        }
        // Never reopen a cancelled note, take focus back from a newer
        // interaction or replace an otherwise empty, clean starter tab.
        if !self.may_focus_file(&anchor) || self.capture.previous_app != platform::remember() {
            self.clear_capture();
            self.ui.notice("Quick capture cancelled");
            return;
        }
        match result {
            Ok(crate::large::DocumentData::Text(file)) if !file.format.mixed => {
                self.open_resolved(
                    path.clone(),
                    None,
                    Some(Ok(crate::large::DocumentData::Text(file))),
                    false,
                );
                if let Some(index) = self
                    .documents
                    .iter()
                    .position(|d| d.path.as_ref() == Some(&path))
                {
                    self.focus_capture(index);
                    return;
                }
            }
            Ok(_) => self
                .ui
                .notice("Open Scratchpad manually to review this file before capturing."),
            Err(err) => self.ui.notice(&format!("Could not read Scratchpad. {err}")),
        }
        self.clear_capture();
    }

    fn focus_capture(&mut self, index: usize) {
        let note = &self.documents[index];
        if note.read_only || note.large.is_some() || note.format.mixed {
            self.clear_capture();
            self.ui
                .notice("Open an editable Scratchpad with consistent line endings to capture.");
            return;
        }
        self.activate(index);
        self.capture.target = Some(self.document().id);
        self.unselect();
        self.move_cursor(self.document().buffer.len());
        self.show_capture();
    }

    fn show_capture(&mut self) {
        // FLTK restores a minimized Cocoa window in show(). AppKit can
        // decline activation while all windows are still in the Dock.
        self.ui.window.show();
        #[cfg(target_os = "macos")]
        if self.capture.previous_app.is_some() {
            platform::activate();
        }
        let _ = self.ui.editor.take_focus();
        self.ui.notice(system::RETURN_HINT);
    }

    fn clear_capture(&mut self) {
        self.ui.capturing.set(false);
        self.ui.clear_capture_notice();
        self.capture.target = None;
        self.capture.generation = self.capture.generation.wrapping_add(1);
        self.capture.previous_tab = None;
        self.capture.previous_app = None;
    }

    // Switching to a different tab or using Save As ends the transient
    // return gesture. The normal note autosave still owns any pending edit.
    pub(super) fn check_capture_owner(&mut self) {
        if self.ui.capturing.get()
            && match self.capture.target {
                Some(id) => self.document().id != id || self.document().path != self.scratch_path,
                None => self.capture.previous_tab != Some(self.document().id),
            }
        {
            self.clear_capture();
        }
    }

    pub(super) fn end_capture(&mut self) {
        self.check_capture_owner();
        if !self.ui.capturing.get() {
            return;
        }
        if self.capture.target.is_none() {
            self.clear_capture();
            self.ui.notice("Quick capture cancelled");
            return;
        }
        if self.document().dirty() {
            if !self.save_note(
                self.active,
                saving::After::EndCapture(self.capture.generation),
            ) {
                self.ui
                    .notice("Scratchpad could not be saved. Review the changes before returning.");
            }
            return;
        }
        let previous = self.capture.previous_tab;
        let previous_app = self.capture.previous_app.take();
        self.clear_capture();
        if let Some(previous) = previous
            && let Some(i) = self.documents.iter().position(|d| d.id == previous)
        {
            self.activate(i)
        }
        if let Some(app) = previous_app
            && !platform::restore(app, &self.ui.window)
        {
            self.ui
                .notice("The previous window could not be activated.");
        }
    }
}
