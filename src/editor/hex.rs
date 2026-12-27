use super::*;
use crate::workbench::hex::{self, EventKind};
use fltk::dialog::{FileDialog, FileDialogAction, FileDialogType};

impl Editor {
    pub(super) fn choose_hex(&mut self) {
        let mut dialog = FileDialog::new(FileDialogType::BrowseFile);
        dialog.set_title("Open Hex Viewer");
        if let Some(root) = &self.root {
            let _ = dialog.set_directory(root);
        }
        match dialog.try_show() {
            Ok(FileDialogAction::Success) => self.open_hex(dialog.filename()),
            Ok(FileDialogAction::Cancelled) => {}
            Err(error) => self.error("Could not open the file picker", error),
        }
    }

    pub(super) fn open_hex(&mut self, path: PathBuf) {
        if let Some((&id, _)) = self
            .pages
            .iter()
            .find(|(_, page)| page.hex.as_ref().is_some_and(|v| v.path() == path))
            && let Some(index) = self.tab_index(id)
        {
            self.activate(index);
            return;
        }
        if self.documents.len() + self.pending.len() >= documents::MAX_TABS {
            self.ui.notice("Close a tab to open the hex viewer.");
            return;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = format!("Hex · {name}");
        let id = self.next_id();
        let page = hex::create(
            &self.ui.window,
            &self.ui.colors,
            self.sender,
            id,
            path,
            self.editor_size,
        );
        self.mount_identified_page(id, name, page);
    }

    pub(super) fn hex_action(&mut self, action: Action) -> bool {
        let id = self.document().id;
        let Some(view) = self.pages.get_mut(&id).and_then(|p| p.hex.as_mut()) else {
            return false;
        };
        if matches!(action, Action::GoToLine | Action::LargeJump) {
            let (current, len) = view.current();
            if len == 0 {
                self.ui.notice("No bytes to navigate.");
            } else if let Some(value) = self.ui.prompt(
                "Go to Byte",
                &format!("0 to {} in decimal, or hex with 0x", len - 1),
                &format!("0x{current:X}"),
                "Go",
            ) {
                view.jump(&value);
            } else {
                view.focus()
            }
            self.ui.set_status(&view.status(), "", "", "");
            return true;
        }
        let handled = view.action(action);
        if handled {
            self.ui.set_status(&view.status(), "", "", "");
        }
        handled
    }

    pub(super) fn hex_event(&mut self, id: u64, event: EventKind) {
        let active = id == self.document().id
            && self.settings_overlay.is_none()
            && !crate::ui::visible_in_window(&self.ui.palette_input, &self.ui.window);
        let Some(view) = self.pages.get_mut(&id).and_then(|p| p.hex.as_mut()) else {
            return;
        };
        if let EventKind::Command(action) = event {
            if active {
                self.action(action)
            }
            return;
        }
        if let Some(text) = view.handle(event, active) {
            self.report_tab("Hex dump.txt".into(), Ok(text));
        } else if id == self.documents[self.active].id {
            self.ui.set_status(&view.status(), "", "", "");
        }
    }
}
