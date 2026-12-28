use super::*;
use crate::workbench::{LogResult, Page, Utility};
use fltk::dialog::{FileDialog, FileDialogAction, FileDialogType};

impl Editor {
    pub(super) fn is_scratchpad(&self, index: usize) -> bool {
        self.scratch_path.as_ref().is_some_and(|main| {
            self.documents[index].path.as_ref().is_some_and(|p| {
                p == main
                    || p.parent() == Some(main.with_file_name("Scratchpads").as_path())
                        && p.extension().is_some_and(|s| s == "md")
            })
        })
    }

    pub(super) fn scratchpad(&mut self) {
        if let Some(path) = self.primary_note() {
            self.open_resolved(path, None, None, true);
        }
    }

    pub(super) fn primary_note(&mut self) -> Option<PathBuf> {
        let Some(path) = self.scratch_path.clone() else {
            self.ui
                .notice("The local scratchpad needs access to your session folder.");
            return None;
        };
        // An open note may have been removed on disk. Do not recreate it
        // behind the external change review or replace its unsaved buffer.
        if self
            .documents
            .iter()
            .any(|doc| doc.path.as_ref() == Some(&path))
        {
            return Some(path);
        }
        let resolve = || -> std::io::Result<PathBuf> {
            match path.symlink_metadata() {
                Ok(meta) if meta.is_file() => {}
                Ok(_) => {
                    return Err(std::io::Error::other(
                        "Use a regular file in the session folder.",
                    ));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    crate::files::write_checked(&path, None, b"", true)?;
                }
                Err(e) => return Err(e),
            }
            path.canonicalize()
        };
        match resolve() {
            Ok(path) => {
                self.scratch_path = Some(path.clone());
                Some(path)
            }
            Err(error) => {
                self.error("Could not open Scratchpad", error);
                None
            }
        }
    }

    pub(super) fn can_autosave_note(&self, index: usize) -> bool {
        let doc = &self.documents[index];
        self.is_scratchpad(index)
            && !doc.read_only
            && !doc.format.mixed
            && doc.large.is_none()
            && !self.note_failures.contains(&doc.id)
            && !self.saves.contains_key(&doc.id)
    }

    pub(super) fn save_scratchpad(&mut self) {
        for index in 0..self.documents.len() {
            if self.documents[index].dirty() && self.can_autosave_note(index) {
                self.save_note(index, saving::After::Stay);
            }
        }
    }

    pub(super) fn save_note(&mut self, index: usize, after: saving::After) -> bool {
        let doc = &self.documents[index];
        let Some(path) = doc.path.as_deref() else {
            return false;
        };
        if doc.read_only || doc.large.is_some() || doc.format.mixed || path.is_symlink() {
            return false;
        }
        if let Some(job) = self.saves.get_mut(&doc.id) {
            return job.queue(doc, after);
        }
        self.start_stream_save(index, path.to_owned(), doc.stamp.clone(), after)
    }

    pub(super) fn markdown_preview(&mut self) {
        let doc = self.document();
        if self.pages.contains_key(&doc.id)
            || doc.read_only
            || doc.large.is_some()
            || doc.buffer.len() > 1024 * 1024
        {
            self.ui
                .notice("Select an editable Markdown document up to 1 MiB.");
            return;
        }
        let id = doc.id;
        if let Some(index)=self.documents.iter().position(|d|matches!(self.pages.get(&d.id).and_then(|p|p.utility.as_ref()),Some(Utility::Preview(preview)) if preview.source==id && std::rc::Rc::ptr_eq(&preview.input,&doc.buffer))){
            self.activate(index);
            return;
        }
        let name = format!("Preview · {}", doc.name);
        let page = Page::markdown(
            &self.ui.window,
            &self.ui.colors,
            self.sender,
            id,
            doc.buffer.clone(),
            doc.name.to_ascii_lowercase().ends_with(".mdx"),
        );
        self.mount_page(name, page);
    }

    pub(super) fn follow_log(&mut self) {
        if let Some(path) = self.document().path.clone() {
            self.follow_path(path);
            return;
        }
        let mut dialog = FileDialog::new(FileDialogType::BrowseFile);
        dialog.set_title("Follow a text log");
        if let Ok(FileDialogAction::Success) = dialog.try_show() {
            self.follow_path(dialog.filename());
        }
    }

    pub(super) fn follow_path(&mut self, path: PathBuf) {
        if let Some(index)=self.documents.iter().position(|doc|matches!(self.pages.get(&doc.id).and_then(|p|p.utility.as_ref()),Some(Utility::Log(log)) if log.path==path)) {
            self.activate(index);return;
        }
        let name = format!(
            "Live · {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        let id = self.next_id();
        let page = Page::live_log(&self.ui.window, &self.ui.colors, self.sender, id, path);
        self.mount_identified_page(id, name, page);
    }

    pub(super) fn reading_action(&mut self, action: Action) -> bool {
        let Some(utility) = self
            .pages
            .get(&self.document().id)
            .and_then(|page| page.utility.as_ref())
        else {
            return false;
        };
        if !matches!(
            action,
            Action::Save | Action::SaveAs | Action::Undo | Action::Redo
        ) {
            return false;
        }
        if let Utility::Preview(view) = utility
            && let Some(index) = self.documents.iter().position(|doc| {
                doc.id == view.source && std::rc::Rc::ptr_eq(&doc.buffer, &view.input)
            })
        {
            match action {
                Action::Save | Action::SaveAs => {
                    self.save(index, action == Action::SaveAs);
                }
                _ => {
                    let mut editor = view.editor.clone();
                    if !self.documents[index].read_only
                        && let Some(pos) = self.documents[index].buffer.undo(action == Action::Redo)
                    {
                        self.documents[index].clean_after_undo();
                        editor.set_insert_position(pos);
                        editor.show_insert_position();
                    }
                }
            }
        } else {
            self.ui.notice("Log views are read-only.");
        }
        true
    }

    pub(super) fn update_reading(&mut self) {
        let id = self.document().id;
        match self
            .pages
            .get_mut(&id)
            .and_then(|page| page.utility.as_mut())
        {
            Some(Utility::Preview(view)) => {
                if !self.documents.iter().any(|doc| {
                    doc.id == view.source
                        && !doc.read_only
                        && std::rc::Rc::ptr_eq(&doc.buffer, &view.input)
                }) {
                    self.close(self.active);
                    return;
                }
                if view.update(id, self.sender) {
                    self.refresh_tabs();
                    self.schedule_checkpoint();
                }
            }
            Some(Utility::Log(log)) => log.update(id, self.sender),
            None => {}
        }
    }

    pub(super) fn reading_tick(&mut self, id: u64) {
        let active = self.document().id == id;
        if let Some(tool) = self
            .pages
            .get_mut(&id)
            .and_then(|page| page.utility.as_mut())
        {
            tool.tick(id, self.sender, active);
        }
    }

    fn log_view(&mut self, id: u64) -> Option<&mut crate::workbench::LiveLog> {
        let Utility::Log(log) = self.pages.get_mut(&id)?.utility.as_mut()? else {
            return None;
        };
        Some(log)
    }

    pub(super) fn log_ready(&mut self, id: u64, result: Result<Option<LogResult>, String>) {
        if let Some(log) = self.log_view(id) {
            log.finish(result);
        }
    }

    pub(super) fn inspect_log(&mut self, id: u64) {
        if self.document().id != id {
            return;
        }
        let Some(log) = self.log_view(id) else {
            return;
        };
        if log.problems.is_empty() {
            self.ui.notice("No errors or stack frames in this view.");
            return;
        }
        let rev = log.output.revision();
        let rows = log
            .problems
            .iter()
            .map(|(name, line)| {
                (
                    format!("{name}    ·    Line {line}"),
                    palette::Choice::LogLine(id, rev, *line),
                )
            })
            .collect();
        self.choices("Error groups and stack frames", rows);
    }

    pub(super) fn goto_log_line(&mut self, id: u64, rev: u64, line: i32) {
        if self.document().id != id || !self.log_view(id).is_some_and(|log| log.jump(rev, line)) {
            self.ui
                .notice("The live view changed. Reopen Errors to refresh.");
        }
    }
    pub(super) fn pin_log(&mut self, id: u64) {
        if let Some(log) = self.log_view(id) {
            log.pin();
        }
    }

    pub(super) fn copy_new_matches(&mut self, id: u64) {
        if self.document().id != id {
            return;
        }
        let Some(lines) = self.log_view(id).and_then(|log| log.new_matches()) else {
            self.ui
                .notice("Return to the pinned filter or update the baseline.");
            return;
        };
        if lines.is_empty() {
            self.ui
                .notice("No new matching lines in the current window.");
            return;
        }
        app::copy(&lines);
        self.ui.notice(&format!(
            "Copied {} new matching lines",
            lines.lines().count()
        ));
    }

    pub(super) fn evidence_action(&mut self, action: Action) {
        let id = self.document().id;
        let sender = self.sender;
        if action == Action::LogCounts {
            let Some(pair) = self.log_view(id).and_then(|log| log.snapshots()) else {
                self.ui.notice("Pin a filtered log baseline first.");
                return;
            };
            std::thread::spawn(move || {
                sender.send(Message::Report(
                    "Log count changes.txt".into(),
                    Ok(crate::evidence::frequencies(pair)),
                ))
            });
            return;
        }
        let Some(report) = self
            .pages
            .get(&id)
            .and_then(|page| page.comparison.as_ref())
            .and_then(|view| view.selected_report())
        else {
            self.ui
                .notice("Select a difference up to 512 KiB per side in Compare.");
            return;
        };
        if action == Action::ExplainChange {
            self.report_tab("Selected change.txt".into(), Ok(report));
            return;
        }
        let Some(pattern) = self.ui.prompt(
            "Redact Difference",
            "Mask matching values (regular expression)",
            r"[\w.+-]+@[\w.-]+\.\w+",
            "Preview",
        ) else {
            return;
        };
        std::thread::spawn(move || {
            sender.send(Message::Report(
                "Redacted review.txt".into(),
                crate::evidence::redact(&report, &pattern),
            ))
        });
    }

    pub(super) fn report_tab(&mut self, name: String, result: Result<String, String>) {
        let text = match result {
            Ok(value) => value,
            Err(e) => {
                self.error("Report unavailable", e);
                return;
            }
        };
        if self.documents.len() + self.pending.len() >= documents::MAX_TABS
            || self
                .documents
                .iter()
                .map(|d| d.buffer.len() as usize)
                .sum::<usize>()
                + text.len()
                > documents::MAX_OPEN_BYTES
        {
            self.ui.notice("Close some tabs to open this report.");
            return;
        }
        let id = self.next_id();
        let mut report = Document::untitled(id, name, &text, false);
        report.read_only = true;
        self.documents.push(report);
        self.activate(self.documents.len() - 1);
        self.ui
            .notice("Local preview · Check for sensitive text before copying or using Save As.");
    }

    pub(super) fn compare_log(&mut self, id: u64) {
        if self.document().id != id {
            return;
        }
        let Some([old, current]) = self.log_view(id).and_then(|log| log.snapshots()) else {
            self.ui
                .notice("Use the same filter as the pinned baseline or pin another baseline.");
            return;
        };
        if old == current {
            self.ui.notice("No changes since the baseline.");
            return;
        }
        if self.documents.len() + self.pending.len() + 3 > documents::MAX_TABS
            || self
                .documents
                .iter()
                .map(|d| d.buffer.len() as usize)
                .sum::<usize>()
                + old.len()
                + current.len()
                > documents::MAX_OPEN_BYTES
        {
            self.ui
                .notice("Close some tabs before comparing log snapshots.");
            return;
        }
        let ids = [self.next_id(), self.next_id()];
        for (side, content) in [old, current].into_iter().enumerate() {
            let mut snapshot = Document::untitled(
                ids[side],
                ["Baseline.log", "Current.log"][side].into(),
                &content,
                false,
            );
            snapshot.read_only = true;
            self.documents.push(snapshot);
        }
        self.activate(self.documents.len() - 1);
        self.compare_document(ids[0]);
    }
}
