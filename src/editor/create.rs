use super::*;
use crate::workspace::create::{self, Kind};

impl Editor {
    pub(super) fn begin_create(&mut self, parent: Option<PathBuf>, kind: Kind) {
        if self.folder_state.applying {
            return;
        }
        if self.ui.writing.get() {
            self.toggle_writing();
        }
        if self.root.is_none() {
            let Some(root) = self.pick_workspace("Choose a destination folder") else {
                return;
            };
            self.root = Some(root);
            self.schedule_checkpoint();
        }
        if !self.index_loading && self.index.files.is_empty() {
            self.start_index();
        }
        let Some(root) = self.root.as_deref() else {
            return;
        };
        // A folder menu always wins. Commands use the focused tree row,
        // then the active file's folder, with the workspace as fallback.
        let parent = parent
            .or_else(|| self.ui.create_parent())
            .or_else(|| {
                self.document()
                    .path
                    .as_deref()?
                    .parent()
                    .filter(|p| p.starts_with(root))
                    .map(ToOwned::to_owned)
            })
            .unwrap_or_else(|| root.to_owned());
        if !parent.starts_with(root) || self.is_state_path(&parent) {
            self.ui.notice("Choose a folder inside the active project.");
            return;
        }
        self.ui.start_name(parent, kind);
    }

    pub(super) fn submit_create(&mut self, id: u64) {
        let Some((parent, kind, name)) = self.ui.naming(id) else {
            return;
        };
        let Some(root) = self.root.clone() else {
            return;
        };
        let path = match create::destination(&parent, &name) {
            Ok(path) => path,
            Err(error) => return self.ui.name_error(id, error),
        };
        if self.is_state_path(&path)
            || self.saving_to(&path)
            || self.pending.contains_key(&path)
            || self
                .documents
                .iter()
                .any(|d| d.path.as_ref() == Some(&path))
        {
            return self.ui.name_error(id, "Name already in use");
        }
        if kind == Kind::File && self.documents.len() + self.pending.len() >= documents::MAX_TABS {
            return self.ui.name_error(id, "Close a tab first");
        }
        self.ui.submitting_name();
        let sender = self.sender;
        std::thread::spawn(move || {
            let result = create::create(&root, &path, kind);
            sender.send(Message::Created(id, path, kind, result));
        });
    }

    pub(super) fn finish_create(
        &mut self,
        id: u64,
        path: PathBuf,
        kind: Kind,
        result: Result<(), &'static str>,
    ) {
        if let Err(error) = result {
            self.ui.name_error(id, error);
            return;
        }
        let focused = self.ui.end_name(id, Some(&path));
        if !self
            .root
            .as_ref()
            .is_some_and(|root| path.starts_with(root))
        {
            return;
        }
        self.start_index();
        if focused && kind == Kind::File {
            self.open(path);
        } else {
            self.ui.notice(&format!("Created {}", path.display()));
        }
    }
}
