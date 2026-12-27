//! Run with scripts/check-file-compare.py in a disposable project.
use super::*;
use crate::actions::FileIntent;
use fltk::prelude::*;

impl Run {
    pub(super) fn pair_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if !native::background() {
            return Err("Use the inactive test client".into());
        }
        if editor.index_loading
            || !editor.pending.is_empty()
            || self.issued_at.elapsed() < Duration::from_millis(220)
        {
            return Ok(false);
        }
        if self.state == "pair-charset" {
            return self.project_pair(editor);
        }
        let left = self.root.join("archive/PlanService.java");
        let right = self.root.join("src/main/java/PlanService.java");
        let query = self.root.join("src/main/resources/query.sql");
        let script = self.root.join("processor.py");
        let menu = |path: &Path, item| -> Result<(), String> {
            let point = editor.ui.qa_project_row(path)?;
            if let Some(name) = item {
                native::select_menu_item(name);
            }
            native::control_click(&editor.ui.window, point)
        };
        let initial = editor.document().name == "Application.java";
        match (self.state.as_str(), self.review_step) {
            ("pair-blank", 0) => {
                editor.ui.bind_buffer(None);
                let id = editor.next_id();
                editor.documents = vec![Document::untitled(id, "Untitled".into(), "", false)];
                editor.active = 0;
                editor.bind_active();
                if !editor.document().is_placeholder() {
                    return Err("Expected a replaceable starter tab".into());
                }
            }
            ("pair-blank", 1) => menu(&right, Some("Compare with…"))?,
            ("pair-blank", _) => {
                if editor.documents.len() != 1
                    || editor.document().path.as_ref() != Some(&right)
                    || !editor.ui.palette_input.has_focus()
                {
                    return Err(
                        "Compare did not replace the empty starter with the target file".into(),
                    );
                }
                eprintln!("PASS compare from an empty tab replaced only the starter");
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
            ("pair-delay", 0) => {
                // Queue a file read then edit before the event loop can deliver it.
                editor.handle(Message::FileTarget(
                    right.clone(),
                    FileIntent::Beside(editor.document().id),
                ));
                if !editor.pending.contains_key(&right) {
                    return Err("No read pending".into());
                }
                editor.ui.editor.set_insert_position(0);
                editor.ui.editor.insert("// Keep this draft\n");
            }
            ("pair-delay", _) => {
                if !initial
                    || editor.ui.split()
                    || !editor.ui.editor.has_focus()
                    || !editor
                        .document()
                        .buffer
                        .text()
                        .starts_with("// Keep this draft\n")
                    || editor.documents.len() != 6
                    || editor.documents[5].path.as_ref() != Some(&right)
                {
                    return Err("A late open interrupted an edit".into());
                }
                eprintln!("PASS delayed open kept focus without splitting the draft");
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
            ("pair-folder", 0) => menu(right.parent().unwrap(), None)?,
            ("pair-folder", _) => {
                let point = editor.ui.qa_project_row(right.parent().unwrap())?;
                native::attach_menu_at(&mut editor.ui.window, point)?;
                eprintln!("PASS folder menu opened");
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
            ("pair-active", 0) => menu(&right, Some("Compare with Active File"))?,
            ("pair-active", _) => {
                let Some(view) = editor
                    .pages
                    .get(&editor.document().id)
                    .and_then(|p| p.comparison.as_ref())
                else {
                    return Ok(false);
                };
                let [a, b] = view.source().ids;
                if editor
                    .tab_index(a)
                    .and_then(|i| editor.documents[i].path.as_ref())
                    != Some(&right)
                    || b != editor.documents[0].id
                    || editor.documents.len() != 7
                {
                    return Err("Active file or clicked file on the wrong side".into());
                }
                eprintln!("PASS Compare with Active File kept the original on the right");
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
            ("pair-picker", 0) => menu(&script, Some("Select for Compare"))?,
            ("pair-picker", 1) => {
                if !initial || editor.ui.selected_for_compare().as_ref() != Some(&script) {
                    return Err("Marking moved the current tab".into());
                }
                editor.action(Action::CompareFile);
            }
            ("pair-picker", 2) => {
                if !editor.ui.palette_input.has_focus()
                    || !editor
                        .ui
                        .qa_language_icon(0, crate::icons::FileIcon::for_name("processor.py"))
                {
                    return Err("Chooser missing focus or Python icon".into());
                }
                let label = editor.ui.focused_field().ok_or("No focused picker")?.1;
                if !label.contains("processor.py")
                    || !label.contains("Unsaved")
                    || !label.contains("Selected for compare")
                {
                    return Err(format!("Missing picker context: {label}"));
                }
                capture_client(&mut editor.ui.window, &self.capture)?;
                native::review_return(&editor.ui.window)?;
            }
            ("pair-picker", _) => {
                let Some(view) = editor
                    .pages
                    .get(&editor.document().id)
                    .and_then(|p| p.comparison.as_ref())
                else {
                    return Ok(false);
                };
                if view.source().ids != [editor.documents[3].id, editor.documents[0].id]
                    || !view
                        .source()
                        .before
                        .flat()
                        .unwrap()
                        .ends_with("# Track deliveries\n")
                    || editor.documents.len() != 6
                {
                    return Err("Return ignored marked file, duplicated it or lost edits".into());
                }
                editor.ui.begin_project_index(&self.root);
                if editor.ui.selected_for_compare().as_ref() != Some(&script) {
                    return Err("Refreshing the same folder reset the mark".into());
                }
                editor.ui.begin_project_index(&self.root.join("archive"));
                if editor.ui.selected_for_compare().is_some() {
                    return Err("Switching projects retained the old mark".into());
                }
                eprintln!(
                    "PASS Return opened the marked live tab, same folder retained the mark, new folder cleared it"
                );
                return Ok(true);
            }
            ("file-side", 0) => {
                editor.move_cursor(8);
                let point = editor.ui.qa_project_row(&right)?;
                native::select_menu_item("Open to the Side");
                native::control_click(&editor.ui.window, point)?;
            }
            ("file-side", 1) => {
                if !editor.ui.active_on_right()
                    || editor.document().path.as_ref() != Some(&right)
                    || editor.parked_pane.as_ref().map(|p| p.id) != Some(editor.documents[0].id)
                    || editor.documents[0].cursor != 8
                {
                    return Err("First split did not preserve the active file and caret".into());
                }
                native::select_menu_item("Open to the Side");
                editor.tab_menu(3);
            }
            ("file-side", _) => {
                let parked = editor
                    .parked_pane
                    .as_ref()
                    .and_then(|p| editor.tab_index(p.id));
                if editor.ui.active_on_right()
                    || editor.document().path.as_ref() != Some(&script)
                    || parked.and_then(|i| editor.documents[i].path.as_ref()) != Some(&right)
                    || !editor
                        .document()
                        .buffer
                        .text()
                        .ends_with("# Track deliveries\n")
                    || !editor.ui.editor.has_focus()
                    || editor.documents.len() != 6
                {
                    return Err("Replacing the opposite pane lost an edit, focus or a file".into());
                }
                eprintln!(
                    "PASS Open to the Side kept the first caret, reused the dirty tab and retained its peer"
                );
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
            ("pair-focus", 0) => {
                native::select_menu_item("Select for Compare");
                editor.tab_menu(3);
            }
            ("pair-focus", 1) => {
                if editor.ui.selected_for_compare() != Some(script.clone()) || !initial {
                    return Err("Selecting a background tab moved focus or lost its path".into());
                }
                // No event processing between requesting a comparison and typing.
                editor.handle(Message::FileTarget(query, FileIntent::CompareWith(script)));
                editor.ui.editor.set_insert_position(0);
                editor.ui.editor.insert("// Review pricing\n");
            }
            ("pair-focus", 2) => {
                let Some(view) = editor.pages.values().find_map(|p| p.comparison.as_ref()) else {
                    return Ok(false);
                };
                if !initial
                    || !editor.ui.editor.has_focus()
                    || editor.documents.len() != 6
                    || !editor
                        .document()
                        .buffer
                        .text()
                        .starts_with("// Review pricing\n")
                    || !view
                        .source()
                        .before
                        .flat()
                        .unwrap()
                        .ends_with("# Track deliveries\n")
                    || view.source().ids != [editor.documents[3].id, editor.documents[2].id]
                {
                    return Err(
                        "Queued compare stole focus, duplicated a source or ignored live edits"
                            .into(),
                    );
                }
                menu(&script, Some("Clear Compare Selection"))?;
            }
            ("pair-focus", _) => {
                if !initial || editor.ui.selected_for_compare().is_some() {
                    return Err(
                        "Clear Compare Selection lost the editor or retained the mark".into(),
                    );
                }
                eprintln!("PASS Compare preserved focus, read live edits and cleared the mark");
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
            (_, 0) => menu(&left, Some("Select for Compare"))?,
            (_, 1) => {
                if editor.ui.selected_for_compare().as_ref() != Some(&left)
                    || editor.documents.len() != 5
                    || !initial
                {
                    return Err("Selecting a left source opened a tab or lost the selection".into());
                }
                let choice = (self.state == "file-pair")
                    .then_some("Compare with “archive / PlanService.java”");
                menu(&right, choice)?;
            }
            ("pair-menu", _) => {
                let point = editor.ui.qa_project_row(&right)?;
                native::attach_menu_at(&mut editor.ui.window, point)?;
                eprintln!("PASS left selection marked, other file menu open");
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
            ("file-pair", step) => {
                let page = editor.document().id;
                let Some(view) = editor.pages.get(&page).and_then(|p| p.comparison.as_ref()) else {
                    if !initial || editor.pages.values().any(|p| p.comparison.is_some()) {
                        return Err(format!(
                            "Comparison did not replace the original view directly. Active {}",
                            editor.document().name
                        ));
                    }
                    return Ok(false);
                };
                if !view.is_current() || view.pending {
                    return Ok(false);
                }
                let ids = view.source().ids;
                let paths = if step == 7 {
                    [&right, &left]
                } else {
                    [&left, &right]
                };
                for (side, path) in paths.into_iter().enumerate() {
                    let doc =
                        &editor.documents[editor.tab_index(ids[side]).ok_or("Missing source")?];
                    let mut expected = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
                    if step == 3 && side == 1 {
                        expected = expected.replace("return 12;", "return 8;");
                    }
                    if step == 5 && side == 0 {
                        expected = expected.replace("return 8;", "return 12;");
                    }
                    if doc.path.as_ref() != Some(path)
                        || doc.read_only
                        || doc.buffer.text() != expected
                    {
                        return Err(format!(
                            "Unexpected source or text on side {side}, step {step}"
                        ));
                    }
                }
                if editor.documents.len() != 8
                    || view.qa_count() != if matches!(step, 3 | 5) { 2 } else { 3 }
                {
                    return Err(format!(
                        "Expected two editable source tabs and one comparison. Found {} changes at step {step}",
                        view.qa_count()
                    ));
                }
                match step {
                    2 | 4 => {
                        native::render(&editor.ui.window)?;
                        native::click(&editor.ui.window, view.qa_arrow(usize::from(step == 2))?)?;
                    }
                    3 | 5 => editor.handle(Message::CompareAction(
                        page,
                        ids[usize::from(step == 3)],
                        Action::Undo,
                    )),
                    6 | 7 => editor.swap_sides(page),
                    _ => {
                        eprintln!(
                            "PASS unopened same-name files in order, three changes, both transfers and undos and two swaps"
                        );
                        capture_client(&mut editor.ui.window, &self.capture)?;
                        return Ok(true);
                    }
                }
            }
            _ => return Err("Unknown file menu step".into()),
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}

impl Run {
    fn project_pair(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use crate::files::{Encoding, LineEnding};
        const BEFORE: &str =
            "Café du marché\n\nLivraison   Bordeaux\nRéférence   1138\nPrix        125.00\n";
        let after = BEFORE.replace("125.00", "129.00");
        let latin1 = |text: &str| {
            text.replace('\n', "\r\n")
                .chars()
                .map(|c| u8::try_from(c).unwrap())
                .collect::<Vec<_>>()
        };
        let utf16: Vec<_> = after
            .replace('\n', "\r\n")
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        if self.review_step == 0 {
            let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
            let dir = tmp.path().join("Invoices");
            std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(".editorconfig"),
                "root=true\n[*.txt]\nindent_size=3\n[Original.txt]\ncharset=latin1\n[Revised.txt]\ncharset=utf-16be\n")
                .and_then(|_|std::fs::write(dir.join("Original.txt"),latin1(BEFORE)))
                .and_then(|_|std::fs::write(dir.join("Revised.txt"),&utf16))
                .map_err(|e|e.to_string())?;
            editor.start_open(dir.join("Original.txt"), None);
            self.scratch = Some(tmp);
        } else {
            let dir = self
                .scratch
                .as_ref()
                .ok_or("Missing project fixture")?
                .path()
                .join("Invoices")
                .canonicalize()
                .map_err(|e| e.to_string())?;
            let left = dir.join("Original.txt");
            let right = dir.join("Revised.txt");
            if self.review_step == 1 {
                let doc = editor.document();
                if doc.path.as_ref() != Some(&left) || doc.buffer.text() != BEFORE || doc.dirty() {
                    return Err("Auto-open failed to decode the project file".into());
                }
                editor.choices(
                    "Compare folders",
                    vec![("Price".into(), palette::Choice::Pair(left, right))],
                );
                editor.pick_palette(0);
            } else {
                let page = editor.document().id;
                let Some(view) = editor.pages.get(&page).and_then(|p| p.comparison.as_ref()) else {
                    return Ok(false);
                };
                if view.pending || !view.is_current() || !editor.saves.is_empty() {
                    return Ok(false);
                }
                let ids = view.source().ids;
                let step = self.review_step;
                for (side, (path, encoding)) in
                    [(&left, Encoding::Latin1), (&right, Encoding::Utf16Be)]
                        .into_iter()
                        .enumerate()
                {
                    let doc =
                        &editor.documents[editor.tab_index(ids[side]).ok_or("Missing source")?];
                    let expected = if side == 0 && step == 2 {
                        BEFORE
                    } else {
                        after.as_str()
                    };
                    if doc.path.as_ref() != Some(path)
                        || doc.buffer.text() != expected
                        || doc.format.encoding != encoding
                        || doc.format.line_ending != LineEnding::CrLf
                        || doc.format.utf16_no_bom != (side == 1)
                        || doc.buffer.indent().step != 3
                        || doc.dirty() != (side == 0 && step == 3)
                    {
                        return Err(format!(
                            "Wrong encoding, contents, indentation or save state on side {side} at step {step}"
                        ));
                    }
                }
                if view.qa_count() != usize::from(step == 2) {
                    return Err("Expected only the price to differ before transfer".into());
                }
                let original = if step == 4 { &after } else { BEFORE };
                if std::fs::read(&left).map_err(|e| e.to_string())? != latin1(original)
                    || std::fs::read(&right).map_err(|e| e.to_string())? != utf16
                {
                    return Err("Compare changed unexpected bytes on disk".into());
                }
                match step {
                    2 => {
                        let arrow = view.qa_arrow(0)?;
                        capture_client(&mut editor.ui.window, &self.capture)?;
                        native::click(&editor.ui.window, arrow)?;
                    }
                    3 => editor.handle(Message::CompareAction(page, ids[0], Action::Save)),
                    _ => {
                        eprintln!("PASS project encodings in Open, Compare, transfer and Save");
                        return Ok(true);
                    }
                }
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}
