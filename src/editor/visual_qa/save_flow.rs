//! Exercise the editor after an accepted path selection without opening a system dialog.
use super::{Document, Editor, Run, Storage, io};
use crate::{
    editor::saving::After,
    files::{self, Encoding, LineEnding},
    history,
};
use std::fs;

const FIRST: &str = "Ready · 東京\n";
const SECOND: &str = "Updated · हिन्दी\n";
const THIRD: &str = "Pending · café\n";

impl Run {
    pub(super) fn setup_saves(&mut self, editor: &mut Editor) -> io::Result<()> {
        editor.set_theme(self.theme);
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let storage = Storage::open_in(root.join("state"))?;
        editor.scratch_path = Some(storage.scratchpad());
        editor.storage = Some(storage);
        self.scratch = Some(temp);
        self.schedule_tick(editor);
        Ok(())
    }

    pub(super) fn check_saves(&mut self, editor: &mut Editor) -> io::Result<bool> {
        if !editor.saves.is_empty() {
            return Ok(false);
        }
        let root = self.scratch.as_ref().unwrap().path().canonicalize()?;
        let alpha = root.join("alpha.txt");
        let beta = root.join("beta.txt");
        let secret = root.join("private.txt");
        let note = editor.scratch_path.as_ref().unwrap().clone();
        let history = editor.storage.as_ref().unwrap().history_dir();
        match self.review_step {
            0 => {
                if !editor.open_draft("draft.txt".into(), FIRST) {
                    return Err(io::Error::other("Missing first document"));
                }
                let i = editor.active;
                editor.documents[i].format.encoding = Encoding::Utf16Le;
                editor.documents[i].format.line_ending = LineEnding::CrLf;
                let buffer = editor.document().buffer.clone();
                if !editor.save_destination(i, alpha, After::Stay) {
                    return Err(io::Error::other("Failed to start Save As"));
                }
                buffer.replace(0..buffer.len(), SECOND);
                editor.save(i, false);
                editor.close(i);
                buffer.replace(0..buffer.len(), THIRD);

                fs::write(&secret, "old file")?;
                editor.new_private();
                editor.document().buffer.replace(0..0, "hidden note");
                editor.save_destination(editor.active, secret, After::Stay);
                editor.document().buffer.replace(0..0, "still ");
                editor.open_draft("export.txt".into(), "発送\n東京");
                editor.documents[editor.active].format.encoding = Encoding::ShiftJis;
                editor.save_destination(editor.active, beta, After::Close(Vec::new()));
                editor.open_draft("stay here".into(), "focus");
                if editor.saves.len() != 3 {
                    return Err(io::Error::other("Expected two writers and one waiting tab"));
                }
            }
            1 => {
                let saved = editor
                    .documents
                    .iter()
                    .find(|doc| doc.path.as_ref() == Some(&alpha))
                    .ok_or_else(|| io::Error::other("Newer edits were closed"))?;
                if !saved.dirty()
                    || saved.buffer.text() != THIRD
                    || saved.saved_text.as_ref().map(|t| t.as_str()) != Some(SECOND)
                    || fs::read(&alpha)? != files::encode(SECOND, saved.format)?.as_ref()
                    || !editor.recent_files.contains(&alpha)
                {
                    return Err(io::Error::other(
                        "Incorrect saved base, file, recents or dirty state",
                    ));
                }
                let versions = history::versions(&history, &alpha)?;
                if versions.len() != 1 || history::read(&versions[0])? != FIRST {
                    return Err(io::Error::other(
                        "Queued save did not keep the prior version",
                    ));
                }
                let private = editor
                    .documents
                    .iter()
                    .find(|doc| doc.private)
                    .ok_or_else(|| io::Error::other("Expected private tab"))?;
                if !private.dirty()
                    || private.path.is_some()
                    || private.saved_text.is_some()
                    || private.buffer.text() != "still hidden note"
                    || fs::read_to_string(&secret)? != "hidden note"
                    || !history::versions(&history, &secret)?.is_empty()
                    || editor.recent_files.contains(&secret)
                    || serde_json::to_string(&editor.recovery_snapshot())?.contains("hidden note")
                {
                    return Err(io::Error::other(
                        "Private export leaked or swallowed an edit",
                    ));
                }
                if editor.document().name != "stay here"
                    || editor
                        .documents
                        .iter()
                        .any(|doc| doc.path.as_ref() == Some(&beta))
                    || files::load(&beta, Some(Encoding::ShiftJis))?.text.as_str() != "発送\n東京"
                {
                    return Err(io::Error::other(
                        "Save on close affected another tab or lost text",
                    ));
                }
                let id = editor.next_id();
                fs::write(&note, "")?;
                editor.capture.previous_tab = Some(editor.document().id);
                editor
                    .documents
                    .push(Document::loaded(id, files::load(&note, None)?));
                editor.activate(editor.documents.len() - 1);
                editor.capture.target = Some(id);
                editor.ui.capturing.set(true);
                editor.document().buffer.replace(0..0, "Captured");
                editor.save_scratchpad();
                editor.document().buffer.replace(8..8, " note");
                editor.end_capture();
                if !editor.ui.capturing.get() || !editor.saves.contains_key(&id) {
                    return Err(io::Error::other("Capture returned before persistence"));
                }
            }
            2 => {
                if editor.ui.capturing.get()
                    || editor.document().name != "stay here"
                    || fs::read_to_string(&note)? != "Captured note"
                    || !history::versions(&history, &note)?.is_empty()
                {
                    return Err(io::Error::other(
                        "Capture return, text or note privacy failed",
                    ));
                }
                let saved = editor
                    .documents
                    .iter()
                    .position(|doc| doc.path.as_ref() == Some(&alpha))
                    .ok_or_else(|| io::Error::other("Lost the edited tab"))?;
                editor.history_paused = true;
                if !editor.save_destination(saved, alpha, After::quit(editor)) {
                    return Err(io::Error::other("Failed to schedule the save before quit"));
                }
                editor.document().buffer.replace(0..0, "keep ");
            }
            3 => {
                if editor.document().buffer.text() != "keep focus"
                    || files::load(&alpha, None)?.text.as_str() != THIRD
                    || history::versions(&history, &alpha)?.len() != 1
                {
                    return Err(io::Error::other(
                        "Deferred quit lost edits or paused history wrote another copy",
                    ));
                }
                eprintln!("PASS Workspace change during quit and paused history");
                eprintln!(
                    "PASS Save As, pending close, queued history, private export and scratchpad return"
                );
                for i in 0..3 {
                    let path = root.join(format!("batch-{i}.txt"));
                    fs::write(&path, "old")?;
                    let id = editor.next_id();
                    let doc = Document::loaded(id, files::load(&path, None)?);
                    doc.buffer.replace(0..3, "saved");
                    editor.documents.push(doc);
                }
                editor.refresh_tabs();
                editor.save_all();
            }
            _ => {
                for i in 0..3 {
                    if fs::read_to_string(root.join(format!("batch-{i}.txt")))? != "saved" {
                        return Err(io::Error::other("Save All skipped an eligible document"));
                    }
                }
                let report = editor.document().buffer.text();
                if !report.contains("Saved 3 files")
                    || report.contains("hidden note")
                    || !editor.documents.iter().any(|d| d.private && d.dirty())
                    || !editor
                        .documents
                        .iter()
                        .any(|d| d.dirty() && d.buffer.text() == "keep focus")
                {
                    return Err(io::Error::other(
                        "Save All lost pending edits or reported the wrong outcome",
                    ));
                }
                eprintln!("PASS Save All and unresolved tabs");
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}
