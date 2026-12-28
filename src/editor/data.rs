use super::*;
use palette::Choice;
impl Editor {
    pub(super) fn new_comparison(&mut self) {
        if self.documents.len() + self.pending.len() + 3 > documents::MAX_TABS {
            self.ui
                .notice("Close tabs to make room for two inputs and their comparison.");
            return;
        }
        let left = self.next_id();
        let right = self.next_id();
        self.documents
            .push(Document::untitled(left, "Left input".into(), "", false));
        self.documents
            .push(Document::untitled(right, "Right input".into(), "", false));
        self.activate(self.documents.len() - 1);
        self.compare_document(left);
    }

    pub(super) fn open_grid(&mut self) {
        let source = self.document().id;
        if let Some(i) = self
            .documents
            .iter()
            .position(|d| self.grids.get(&d.id).is_some_and(|g| g.source == source))
        {
            self.activate(i);
            return;
        }
        let d = self.document();
        let reason = if d.private {
            Some("Table editing is unavailable in private tabs.")
        } else if d.large.is_some() {
            Some("Use Edit Entire File before opening a paged table.")
        } else if self.documents.len() + self.pending.len() >= documents::MAX_TABS {
            Some("Close a tab to make room for the table.")
        } else {
            None
        };
        if let Some(reason) = reason {
            self.ui.notice(reason);
            return;
        }
        let name = format!("Table · {}", d.name);
        let first = d.buffer.range(0..d.buffer.len().min(1024));
        let sep = crate::workbench::grid::detect_separator(&d.name, &first);
        let read_only = d.read_only;
        let id = self.next_id();
        let (page, mut grid) = crate::workbench::grid::create(
            &self.ui.window,
            &self.ui.colors,
            self.sender,
            id,
            source,
            sep,
            read_only,
        );
        if let Err(e) = grid.refresh(id, &self.document().buffer, self.sender) {
            // Leave the separator chooser available after a parse error.
            // The empty grid is guarded by its missing source revision.
            self.ui.notice(&e);
        }
        self.grids.insert(id, grid);
        self.mount_identified_page(id, name, page);
    }
    pub(super) fn refresh_grid(&mut self, id: u64) {
        let Some(g) = self.grids.get_mut(&id) else {
            return;
        };
        let before = g.summary();
        if let Some(d) = self.documents.iter().find(|d| d.id == g.source)
            && let Err(e) = g.refresh(id, &d.buffer, self.sender)
        {
            self.ui.notice(&e)
        }
        // Small tables finish synchronously and never send TableIndexed.
        if g.summary() != before && self.document().id == id {
            self.update_status();
        }
    }
    pub(super) fn finish_table_index(&mut self, id: u64, result: crate::workbench::grid::Indexed) {
        let Some(grid) = self.grids.get_mut(&id) else {
            return;
        };
        let Some(d) = self.documents.iter().find(|d| d.id == grid.source) else {
            return;
        };
        let parsed = grid.finish_index(id, &d.buffer, self.sender, result);
        if self.document().id == id {
            self.update_status();
            if let Err(message) = parsed {
                self.ui.notice(&message);
            }
        }
    }
    pub(super) fn copy_cells(&mut self, id: u64) {
        if self.document().id != id {
            return;
        }
        if let Some(grid) = self.grids.get_mut(&id) {
            match grid.clipboard_text() {
                Ok(text) => {
                    app::copy(&text);
                    self.ui.notice("Copied table selection");
                }
                Err(e) => self.ui.notice(e),
            }
            grid.focus();
        }
    }

    pub(super) fn paste_cells(&mut self, id: u64, input: Option<String>) {
        if self.document().id != id {
            return;
        }
        let Some(grid) = self.grids.get_mut(&id) else {
            return;
        };
        if self
            .documents
            .iter()
            .find(|d| d.id == grid.source)
            .is_none_or(|d| d.read_only || d.private)
        {
            self.ui.notice("This table is read-only.");
            return;
        }
        let ticket = match grid.request() {
            Ok(ticket) => ticket,
            Err(message) => {
                self.ui.notice(message);
                return;
            }
        };
        let sender = self.sender;
        if let Some(text) = input {
            ticket.dispatch(id, sender, text);
            return;
        }
        Self::request_clipboard(sender, crate::tools::MAX_BYTES, move |text| {
            ticket.dispatch(id, sender, text);
        });
    }

    pub(super) fn finish_cell_paste(
        &mut self,
        id: u64,
        prepared: crate::workbench::grid::Prepared,
    ) {
        if self.document().id != id {
            return;
        }
        let Some(grid) = self.grids.get_mut(&id) else {
            return;
        };
        let Some(d) = self
            .documents
            .iter()
            .find(|d| d.id == grid.source && !d.read_only && !d.private && d.large.is_none())
        else {
            self.ui.notice("This document is unavailable for editing.");
            return;
        };
        match grid.finish_paste(prepared, &d.buffer) {
            Ok(message) => {
                self.refresh_tabs();
                self.update_status();
                self.schedule_checkpoint();
                self.ui.notice(&message);
            }
            Err(message) => self.ui.notice(&message),
        }
    }

    pub(super) fn edit_cell(&mut self, id: u64, r: i32, c: i32, input: Option<String>) {
        if self.document().id != id {
            return;
        }
        let Some(g) = self.grids.get_mut(&id) else {
            return;
        };
        let Some(d) = self
            .documents
            .iter()
            .find(|d| d.id == g.source && !d.read_only && !d.private && d.large.is_none())
        else {
            self.ui.notice("This document is unavailable for editing.");
            return;
        };
        match g.edit(r, c, &d.buffer, |old| {
            input.or_else(|| self.ui.cell_prompt(r, c, old))
        }) {
            Ok(true) => {
                self.refresh_grid(id);
                self.refresh_tabs();
                self.schedule_checkpoint();
            }
            Ok(false) => {}
            Err(e) => {
                self.ui.notice(&e);
                self.refresh_grid(id)
            }
        }
        if let Some(grid) = self.grids.get_mut(&id) {
            grid.focus();
        }
    }
    pub(super) fn grid_action(&mut self, action: Action) -> bool {
        let id = self.document().id;
        let Some(g) = self.grids.get(&id) else {
            return false;
        };
        let Some(index) = self.documents.iter().position(|d| d.id == g.source) else {
            return false;
        };
        match action {
            Action::Save | Action::SaveAs => {
                self.save(index, action == Action::SaveAs);
            }
            Action::Undo | Action::Redo => {
                let d = &mut self.documents[index];
                if !d.read_only && d.buffer.undo(action == Action::Redo).is_some() {
                    d.clean_after_undo();
                    self.refresh_grid(id);
                    self.refresh_tabs();
                    self.schedule_checkpoint();
                }
            }
            Action::Table => self.activate(index),
            _ => return false,
        }
        true
    }

    pub(super) fn json_tree(&mut self, id: u64, rev: u64, path: Vec<usize>) {
        let d = self.document();
        if let Some(view) = self
            .pages
            .get(&d.id)
            .and_then(|page| page.comparison.as_ref())
        {
            let ids = view.source().ids;
            if id == d.id {
                let mut options: Vec<_> = ids
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, source)| {
                        let doc = self.documents.iter().find(|doc| doc.id == source)?;
                        Some((
                            format!("{} · {}", if i == 0 { "Left" } else { "Right" }, doc.name),
                            Choice::Branch(source, doc.buffer.revision(), vec![]),
                        ))
                    })
                    .collect();
                options.insert(
                    0,
                    (
                        "Browse changed fields on both sides".into(),
                        Choice::Action(Action::JsonChanges),
                    ),
                );
                self.choices("Browse JSON · Choose a side", options);
                return;
            }
        }
        let Some((buffer, current)) = self.json_source(id) else {
            self.ui.notice("Choose a JSON document up to 2 MiB.");
            return;
        };
        if current != rev {
            self.ui
                .notice("JSON changed. Reopen the tree to refresh it.");
            return;
        }
        self.browse_json(id, rev, path, buffer.text());
    }

    pub(super) fn json_source(&self, id: u64) -> Option<(&Buffer, u64)> {
        let active = self.document();
        if let Some(pad) = self.pages.get(&active.id).and_then(|p| p.json_pad.as_ref()) {
            let buffer = pad.active().0;
            return (id == active.id
                && buffer.len() as usize <= crate::tools::MAX_BYTES
                && (pad.selected() == 0 || pad.can_export_output()))
            .then(|| (buffer, pad.pane_revision()));
        }
        let d = if active.id == id {
            active
        } else {
            let view = self.pages.get(&active.id)?.comparison.as_ref()?;
            if !view.source().ids.contains(&id) {
                return None;
            }
            self.documents.get(self.tab_index(id)?)?
        };
        (d.large.is_none()
            && !d.private
            && d.buffer.len() as usize <= crate::tools::MAX_BYTES
            && !self.pages.contains_key(&id))
        .then(|| (d.buffer.as_ref(), d.buffer.revision()))
    }
}

impl Editor {
    pub(super) fn apply_project_style(&mut self) {
        if self.style_pending {
            self.ui
                .notice("An EditorConfig preview is already running.");
            return;
        }
        let doc = self.document();
        let Some(path) = doc.path.as_deref().filter(|_| {
            !doc.private && doc.large.is_none() && doc.buffer.len() as usize <= 2 << 20
        }) else {
            self.ui.notice("Choose a saved file up to 2 MiB.");
            return;
        };
        let (id, revision, path, format, source) = (
            doc.id,
            doc.buffer.revision(),
            path.to_owned(),
            doc.format,
            doc.buffer.text(),
        );
        let indent = doc.buffer.indent();
        self.style_pending = true;
        let sender = self.sender;
        std::thread::spawn(move || {
            let result = crate::project_style::preview(&path, &source, format, indent).and_then(
                |(out, next, rules)| {
                    if out == source && next == format && rules == indent {
                        Err("No formatting changes from EditorConfig.".into())
                    } else {
                        Ok((out, next, rules))
                    }
                },
            );
            sender.send(Message::ProjectStyleReady(Box::new(
                crate::project_style::Preview {
                    id,
                    revision,
                    path,
                    format,
                    indent,
                    result,
                },
            )));
        });
    }
    pub(super) fn project_style_ready(&mut self, preview: crate::project_style::Preview) {
        self.style_pending = false;
        let doc = self.document();
        if doc.id != preview.id
            || doc.private
            || doc.path.as_ref() != Some(&preview.path)
            || doc.format != preview.format
            || doc.buffer.indent() != preview.indent
            || doc.buffer.revision() != preview.revision
        {
            self.ui
                .notice("Source changed. Run EditorConfig again to refresh the preview.");
            return;
        }
        match preview.result {
            Ok((text, format, indent)) => {
                if self.open_draft(format!("Preview · {}", doc.name), &text) {
                    self.documents[self.active].format = format;
                    self.change_indent(self.document().id, indent);
                    self.document_settings_changed();
                    self.ui
                        .notice("EditorConfig preview · Original file unchanged");
                }
            }
            Err(e) => self.ui.notice(&e),
        }
    }
}
