//! Exercise the navigator against a separate temporary workspace.
//! The supplied screenshot fixtures are never a destination.
use super::*;
use crate::workspace::create::Kind;
use std::fs;

impl Run {
    pub(super) fn create_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if !native::background() {
            return Err("Use an inactive test window".into());
        }
        if self.issued_at.elapsed() < Duration::from_millis(150)
            || editor.index_loading
            || editor.ui.qa_name_busy()
            || !editor.pending.is_empty()
        {
            return Ok(false);
        }
        if self.review_step == 0 {
            let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
            let parent = temp.path().canonicalize().map_err(|e| e.to_string())?;
            eprintln!(
                "Temporary folder has alternate spelling: {}",
                temp.path() != parent
            );
            let root = parent.join("delivery");
            fs::create_dir_all(root.join("src/queries")).map_err(|e| e.to_string())?;
            fs::write(root.join("README.md"), "Delivery").map_err(|e| e.to_string())?;
            fs::write(root.join("src/main.rs"), "fn main() {}").map_err(|e| e.to_string())?;
            self.scratch = Some(temp);
            editor.root = Some(root);
            editor.start_index();
            self.review_step = 1;
            self.issued_at = Instant::now();
            return Ok(false);
        }
        let root = self
            .scratch
            .as_ref()
            .unwrap()
            .path()
            .canonicalize()
            .map_err(|e| e.to_string())?
            .join("delivery");
        let src = root.join("src");
        let dir = src.join("reports");
        let file = dir.join("summary.sql");
        let conflict = dir.join("ledger.sql");
        let window = editor.ui.window.clone();
        let key = |id| native::filter_key(&window, id);
        let menu = |ui: &crate::ui::Ui, path: &Path, label: &'static str| -> Result<(), String> {
            let point = ui.qa_project_row(path)?;
            native::select_menu_item(label);
            native::control_click(&window, point)
        };
        match self.review_step {
            1 => {
                editor.ui.qa_project_row(&src.join("queries"))?;
                menu(&editor.ui, &src, "New Folder…")?;
            }
            2 => {
                editor.ui.qa_name_input(&src, Kind::Folder, "reports")?;
                key(36)?;
            }
            3 => {
                if !dir.is_dir() || editor.index.files.len() != 2 {
                    return Err("Unexpected folder or file count".into());
                }
                editor.ui.qa_created_folder(&dir)?;
                editor.action(Action::NewProjectFile);
                editor.ui.qa_name_input(&dir, Kind::File, "../bad")?;
                key(36)?;
            }
            4 => {
                editor
                    .ui
                    .qa_name_error("../bad", "Enter a name, not a path")?;
                key(53)?;
            }
            5 => {
                editor.ui.qa_created_folder(&dir)?;
                if src.join("bad").exists()
                    || dir.read_dir().map_err(|e| e.to_string())?.next().is_some()
                {
                    return Err("Cancel created a file".into());
                }
                eprintln!(
                    "PASS new folder focused, empty folders visible, invalid path and Escape made no changes"
                );
                menu(&editor.ui, &dir, "New File…")?;
            }
            6 => {
                editor.ui.qa_name_input(&dir, Kind::File, "ledger.sql")?;
                fs::write(&conflict, "keep this").map_err(|e| e.to_string())?;
                key(36)?;
            }
            7 => {
                editor
                    .ui
                    .qa_name_error("ledger.sql", "Name already exists")?;
                if fs::read(&conflict).map_err(|e| e.to_string())? != b"keep this" {
                    return Err("Overwrote existing file".into());
                }
                Self::check_repaint(editor, "file name conflict")?;
                let point = editor.ui.qa_name_input(&dir, Kind::File, "summary.sql")?;
                native::click(&window, point)?;
            }
            8 => {
                if editor.document().path.as_deref() != Some(&file)
                    || editor.document().dirty()
                    || !file.is_file()
                    || !editor.index.files.iter().any(|f| f.path == file)
                {
                    return Err(format!(
                        "Expected {file:?}. Active {:?}, dirty {}, indexed {}, exists {}",
                        editor.document().path,
                        editor.document().dirty(),
                        editor.index.files.iter().any(|f| f.path == file),
                        file.is_file()
                    ));
                }
                editor.ui.qa_project_row(&file)?;
                eprintln!("PASS collision retained name and bytes, retry opened the indexed file");
                editor.action(Action::NewProjectFolder);
                editor.ui.qa_name_input(&dir, Kind::Folder, "draft")?;
                key(53)?;
            }
            9 => {
                if dir.join("draft").exists() {
                    return Err("Cancelled creation made a folder".into());
                }
                editor.activate(0);
                menu(&editor.ui, &dir, "New File…")?;
            }
            10 => {
                editor.ui.qa_name_input(&dir, Kind::File, "shipments.sql")?;
                editor.ui.window.set_size(790, 425);
            }
            11 => {
                editor.ui.qa_name_retained("shipments.sql")?;
                Self::check_repaint(editor, "compact file creation")?;
                editor.ui.window.set_size(1180, 740);
            }
            _ => {
                editor.ui.qa_name_retained("shipments.sql")?;
                eprintln!("PASS naming survives narrow and full width with focus");
                Self::check_repaint(editor, "inline file creation")?;
                capture_client(&mut editor.ui.window, &self.capture)?;
                editor.ui.begin_project_index(&src);
                if !editor.ui.qa_name_closed() || dir.join("shipments.sql").exists() {
                    return Err("A stale field survived a folder switch".into());
                }
                eprintln!("PASS file and folder menus, keyboard create and click create");
                return Ok(true);
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}
