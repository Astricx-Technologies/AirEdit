//! Keep AppKit and the other native event loops responsive while saving the session.
use super::{Editor, saving};
use fltk::prelude::*;

impl Editor {
    pub(super) fn quit(&mut self) {
        if self.pending_quit.is_some() {
            self.ui
                .notice("Saving the session… Keep editing to cancel quit.");
            return;
        }
        if self.pdf_path.is_some()
            || !self.saves.is_empty()
            || self.writing_page.is_some()
            || self.folder_state.applying
        {
            self.ui
                .notice("Wait for disk changes to finish before quitting.");
            return;
        }
        if let Some(index) = (0..self.documents.len())
            .find(|&i| self.documents[i].dirty() && self.can_autosave_note(i))
        {
            if self.save_note(index, saving::After::quit(self)) {
                return;
            }
            self.note_failures.insert(self.documents[index].id);
        }
        if self.recovery_store().is_none() {
            self.finish_quit(false);
            return;
        }
        // A copy in progress rechecks every buffer before completing. A writer
        // already on disk has frozen its inputs, so follow it with a new copy.
        self.pending_quit = Some((
            self.checkpoint_generation.wrapping_add(1),
            saving::QuitPlan::capture(self),
        ));
        self.ui
            .notice("Saving the session… Keep editing to cancel quit.");
        if self.checkpoint_writer.is_none() {
            self.background_checkpoint();
        }
    }

    pub(super) fn after_checkpoint(&mut self, generation: u64, saved: bool) {
        let Some((target, _)) = self.pending_quit.as_ref() else {
            return;
        };
        if *target == generation {
            self.finish_pending_quit(saved);
        } else {
            self.background_checkpoint();
        }
    }

    pub(super) fn finish_pending_quit(&mut self, saved: bool) {
        let Some((_, plan)) = self.pending_quit.take() else {
            return;
        };
        if self.pdf_path.is_some()
            || !self.saves.is_empty()
            || self.writing_page.is_some()
            || self.folder_state.applying
            || plan != saving::QuitPlan::capture(self)
        {
            self.ui.notice("Quit cancelled · your workspace changed.");
            self.schedule_checkpoint();
            return;
        }
        self.finish_quit(saved);
    }

    fn finish_quit(&mut self, checkpoint: bool) {
        if checkpoint {
            self.ui.notice("");
        }
        // Unsaved tools still need a decision unless their editable input
        // was included in this successful checkpoint.
        for index in 0..self.documents.len() {
            let doc = &self.documents[index];
            if self.is_tab_dirty(doc)
                && (!checkpoint || !self.in_session(doc))
                && !self.confirm_close(index, saving::After::quit)
            {
                return;
            }
        }
        // Ask only after the checkpoint succeeded and any unrecoverable
        // tabs have had their normal Save / Discard / Cancel decision.
        if checkpoint
            && (self.preferences.ask_before_quit.get() || self.secondary_store.is_some())
            && self.documents.iter().any(|doc| self.is_tab_dirty(doc) && self.in_session(doc))
            && !self.ui.confirm_change(
                "Quit with unsaved changes?",
                if self.secondary_store.is_some() {"Use File → Recover Closed Window to reopen these drafts. Files on disk stay unchanged."}else{"AirEdit will reopen your edits as local drafts. Your files on disk will stay unchanged. Cancel to save them first."},
                "Keep Drafts and Quit",
                false,
            )
        {
            self.ui.notice("Quit cancelled · Save writes your edits to disk.");
            return;
        }
        self.ui.window.hide();
    }
}
