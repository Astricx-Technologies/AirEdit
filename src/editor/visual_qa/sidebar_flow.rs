//! Inactive AppKit tests. No global event tap or mouse movement.
use super::*;
use fltk::prelude::*;
use objc2_app_kit::NSEventType as Mouse;

fn check_folder(editor: &Editor, folder: &Path, replace: bool) -> Result<(), String> {
    let view = editor
        .folder_state
        .view
        .as_ref()
        .ok_or("Missing scoped search panel")?;
    if view.folder_path.value() != folder.to_string_lossy()
        || view.replace_mode != replace
        || view.apply.active()
        || !view.query.has_focus()
    {
        return Err(format!(
            "Unexpected scope {}, mode {}, Apply {}, focus {}",
            view.folder_path.value(),
            view.replace_mode,
            view.apply.active(),
            view.query.has_focus()
        ));
    }
    Ok(())
}

impl Run {
    pub(super) fn start_docked_tool(&mut self, editor: &mut Editor) -> Result<(), String> {
        if !native::background() {
            return Err("Dock checks require an inactive window".into());
        }
        editor.ui.set_project_open(true);
        match self.state.as_str() {
            "dock-history" | "dock-changes" => {
                let root =
                    crate::workbench::git::worktree(&self.root).ok_or("Missing Git fixture")?;
                editor.trusted_repositories.insert(root);
                editor.open_git(self.state == "dock-history");
            }
            "dock-json" | "file-chooser" => {
                let source = std::fs::read_to_string(self.root.join("tracking.json"))
                    .map_err(|e| e.to_string())?;
                let id = editor.next_id();
                let page = crate::workbench::Page::json(
                    id,
                    &editor.ui.window,
                    &editor.ui.colors,
                    editor.sender,
                    &source,
                    editor.preferences.clone(),
                );
                editor.mount_identified_page(id, "JSON Tools".into(), page);
            }
            _ => {
                editor.compare_document(editor.documents[1].id);
            }
        }
        Ok(())
    }

    pub(super) fn check_docked_tool(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.issued_at.elapsed() < Duration::from_millis(350) || editor.index_loading {
            return Ok(false);
        }
        let Some(page) = editor.pages.get(&editor.document().id) else {
            return Ok(false);
        };
        if page.git.as_ref().is_some_and(|g| !g.has_loaded_content()) {
            return Ok(false);
        }
        if self.review_step == 0 {
            editor.open_folder_replace(true);
            editor
                .folder_state
                .view
                .as_mut()
                .unwrap()
                .replacement
                .set_value("orderId");
            editor.qa_search_folder(&self.root, "shipmentId");
            self.issued_at = Instant::now();
            self.review_step = 1;
            return Ok(false);
        }
        if !editor.qa_folder_has_results(&self.root) {
            return Ok(false);
        }
        let panel = editor.folder_state.view.as_ref().unwrap();
        let end = page.group.y() + page.group.h();
        if !panel.group.visible()
            || end != panel.group.y()
            || panel.group.h() < crate::folder_ui::MIN_PANEL_HEIGHT
            || page.group.w() > 600
            || !panel.apply.active()
        {
            return Err(format!(
                "Docked tool ends at {end}, width {}, panel starts at {}, height {}, Apply {}",
                page.group.w(),
                panel.group.y(),
                panel.group.h(),
                panel.apply.active()
            ));
        }
        panel.qa_check_header()?;
        if let Some(git) = &page.git {
            git.qa_compact(end)?;
        } else {
            for side in 0..2 {
                let pane = if let Some(pad) = &page.json_pad {
                    pad.pane(side)
                } else {
                    page.comparison
                        .as_ref()
                        .ok_or("Missing editor")?
                        .editor(side)
                };
                if pane.h() < 40 || pane.h() + pane.y() > end {
                    return Err(format!("Docked editor {side} clipped"));
                }
            }
        }
        eprintln!("PASS {} and folder preview at minimum size", self.state);
        capture_client(&mut editor.ui.window, &self.capture)?;
        Ok(true)
    }

    pub(super) fn file_chooser_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.index_loading || self.issued_at.elapsed() < Duration::from_millis(320) {
            return Ok(false);
        }
        let path = self.root.join("src/main/java/PlanService.java");
        if self.review_step == 0 {
            if !editor
                .pages
                .get(&editor.document().id)
                .is_some_and(|page| page.json_pad.is_some())
            {
                return Err("Expected JSON Tools before invoking Compare".into());
            }
            let point = editor.ui.qa_project_row(&path)?;
            native::select_menu_item("Compare with…");
            native::control_click(&editor.ui.window, point)?;
            self.issued_at = Instant::now();
            self.review_step = 1;
            return Ok(false);
        }
        if !editor.pending.is_empty() {
            return Ok(false);
        }
        if editor.document().path.as_ref() != Some(&path)
            || !editor.ui.palette_input.has_focus()
            || editor.pages.values().any(|p| p.comparison.is_some())
        {
            return Err(format!(
                "Compare with… must show a chooser for PlanService.java. Active tab was {}",
                editor.document().name
            ));
        }
        eprintln!(
            "PASS Compare from JSON Tools opened the requested document and focused the chooser"
        );
        capture_client(&mut editor.ui.window, &self.capture)?;
        Ok(true)
    }

    pub(super) fn sidebar_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if !native::background() {
            return Err("The sidebar test requires an inactive test window".into());
        }
        if self.issued_at.elapsed() < Duration::from_millis(130) || editor.index_loading {
            return Ok(false);
        }
        let window = editor.ui.window.clone();
        let width = editor.ui.editor.x();
        let pref = editor.ui.project_preferences();
        let folder = self.root.join("src/main/java");
        let show_folder = |path: &Path, pick: Option<&'static str>| -> Result<(), String> {
            let point = editor.ui.qa_project_row(path)?;
            if let Some(name) = pick {
                native::select_menu_item(name);
            }
            native::control_click(&window, point)
        };
        let edge = (width - 3, 260);
        let step = self.review_step;
        match step {
            0 => {
                if self.issued_at.elapsed() < Duration::from_millis(300) {
                    return Ok(false);
                }
                editor.ui.qa_check_sidebar()?;
                if pref != (None, true) || width != 237 {
                    return Err(format!("Unexpected default {pref:?}, {width}"));
                }
                native::client_pointer(&window, edge, Mouse::LeftMouseDown, 1)?;
                for x in [260, 280, 407, 367] {
                    native::client_pointer(&window, (x, 260), Mouse::LeftMouseDragged, 1)?;
                }
                native::client_pointer(&window, (367, 260), Mouse::LeftMouseUp, 1)?;
            }
            1 => {
                if pref != (Some(370), true) || width != 370 {
                    return Err(format!("Drag missed divider: {pref:?}, {width}"));
                }
                editor.ui.window.set_size(790, 425);
                editor.ui.layout();
            }
            2 => {
                editor.ui.qa_check_sidebar()?;
                if width != 194 || pref.0 != Some(370) {
                    return Err(format!(
                        "Narrow window lost the preferred width: {pref:?}, {width}"
                    ));
                }
                editor.ui.window.set_size(1180, 740);
                editor.ui.layout();
            }
            3 => {
                if width != 370 {
                    return Err(format!("Width after restore {width}"));
                }
                native::client_pointer(&window, edge, Mouse::LeftMouseDown, 2)?;
                native::client_pointer(&window, edge, Mouse::LeftMouseUp, 2)?;
            }
            4 => {
                if width != editor.ui.project_fit_width().clamp(178, 560) {
                    return Err(format!("Fit missed widest file: {pref:?}, {width}"));
                }
                show_folder(&folder, Some("Reset Sidebar Width"))?;
            }
            5 => {
                if width != 237 || pref.0.is_some() {
                    return Err(format!("Reset left width {width}, {pref:?}"));
                }
                eprintln!(
                    "PASS sidebar drag, narrow window clamp, restore, double-click fit and menu reset"
                );
                show_folder(&folder, Some("Replace in Folder…"))?;
            }
            6 => {
                check_folder(editor, &folder, true)?;
                let view = editor.folder_state.view.as_mut().unwrap();
                view.replacement.set_value("orderId");
                editor.qa_search_folder(&folder, "shipmentId");
            }
            7 => {
                if !editor.qa_folder_has_results(&folder) {
                    return Ok(false);
                }
                if !editor.folder_state.view.as_ref().unwrap().apply.active() {
                    return Err("No replacement was selected before switching folders".into());
                }
                show_folder(
                    &self.root.join("src/main/resources"),
                    Some("Replace in Folder…"),
                )?;
            }
            8 => {
                check_folder(editor, &self.root.join("src/main/resources"), true)?;
                let view = editor.folder_state.view.as_ref().unwrap();
                if view.query.value() != "shipmentId"
                    || view.replacement.value() != "orderId"
                    || editor.qa_folder_has_results(&folder)
                {
                    return Err(
                        "Changing the search folder lost text or retained an old preview".into(),
                    );
                }
                show_folder(&folder, Some("Find in Folder…"))?;
            }
            9 => {
                check_folder(editor, &folder, false)?;
                editor.qa_search_folder(&folder, "shipmentId");
            }
            10 => {
                if !editor.qa_folder_has_results(&folder) {
                    return Ok(false);
                }
                eprintln!(
                    "PASS folder menu scopes Find and Replace, retains text and clears previous Apply"
                );
                editor.ui.qa_check_sidebar()?;
                show_folder(&folder, None)?;
            }
            _ => {
                native::attach_menu(&mut editor.ui.window)?;
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}

impl Run {
    pub(super) fn sidebar_scroll_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if !native::background() {
            return Err("Use the inactive test client".into());
        }
        if self.issued_at.elapsed() < Duration::from_millis(150) || editor.index_loading {
            return Ok(false);
        }
        let window = editor.ui.window.clone();
        let load_rows = |editor: &mut Editor| {
            use crate::workspace::{Entry, Index};
            let mut files = editor.index.files.clone();
            for i in 1..=144 {
                files.push(Entry::new(self.root.join(format!(
                    "src/main/java/shipment/validation/rules/ShipmentDeliveryAddressValidator{i:03}.java"
                )),Some(&self.root)));
            }
            let tree = crate::ui::ProjectTree::prepare(
                &self.root,
                &Index {
                    files,
                    limited: false,
                },
                &crate::ui::measure_letters(),
                || true,
            )
            .unwrap();
            editor.ui.index_project(tree);
        };
        let pointer = |from, to| -> Result<(), String> {
            native::client_pointer(&window, from, Mouse::LeftMouseDown, 1)?;
            native::client_pointer(&window, to, Mouse::LeftMouseDragged, 1)?;
            native::client_pointer(&window, to, Mouse::LeftMouseUp, 1)
        };
        let tool = |editor: &Editor| -> Result<(), String> {
            let page = editor
                .pages
                .get(&editor.document().id)
                .ok_or("Missing JSON tool")?;
            let bounds = editor.ui.workbench_bounds();
            let g = &page.group;
            let actual = (g.x(), g.y(), g.w(), g.h());
            if actual != bounds {
                return Err(format!(
                    "Tool failed to follow Files, expected {bounds:?}, got {actual:?}"
                ));
            }
            if let Some(panel) = &editor.folder_state.view {
                let f = &panel.group;
                if f.visible() {
                    if g.y() + g.h() != f.y()
                        || f.y() + f.h() != window.h() - crate::ui::FOOTER
                        || f.h() < crate::folder_ui::MIN_PANEL_HEIGHT
                    {
                        return Err(format!(
                            "Tool ends at {}, folder panel starts at {} with height {}",
                            g.y() + g.h(),
                            f.y(),
                            f.h()
                        ));
                    }
                } else if !editor.ui.find_open() || g.y() + g.h() != window.h() - crate::ui::FOOTER
                {
                    return Err("Unexpected hidden panel or lost space".into());
                }
                for side in 0..2 {
                    let pane = if let Some(pad) = &page.json_pad {
                        pad.pane(side)
                    } else if let Some(compare) = &page.comparison {
                        compare.editor(side)
                    } else {
                        return Err("Expected an editable tool".into());
                    };
                    if pane.h() < 40 || pane.y() + pane.h() > g.y() + g.h() {
                        return Err(format!(
                            "Tool pane {side} clipped at {} with {} points available",
                            pane.y(),
                            pane.h()
                        ));
                    }
                }
            }
            Ok(())
        };
        match self.review_step {
            0 => {
                if self.issued_at.elapsed() < Duration::from_millis(300) {
                    return Ok(false);
                }
                load_rows(editor);
            }
            1 => {
                native::render(&window)?;
                editor.ui.qa_check_sidebar()?;
                let [(h, _, _), (v, vertical, _)] = editor.ui.qa_project_rails()?;
                if vertical < 1000. {
                    return Err(format!("Active file out of view at {vertical}"));
                }
                pointer((v.x() + 5, v.y() + v.h() - 9), (v.x() + 5, v.y() + 1))?;
                Self::check_repaint_from(editor, "vertical file scroll", v.y())?;
                pointer((h.x() + 6, h.y() + 5), (h.x() + h.w() - 2, h.y() + 5))?;
                Self::check_repaint_from(editor, "horizontal file scroll", v.y())?;
            }
            2 => {
                let [(_, across, max), (_, down, _)] = editor.ui.qa_project_rails()?;
                if down != 0. || across != max || max < 120. {
                    return Err(format!(
                        "Both rail drags expected ({max},0), got ({across},{down})"
                    ));
                }
                pointer((234, 236), (290, 236))?;
            }
            3 => {
                editor.ui.qa_check_sidebar()?;
                let [(_, across, max), (_, down, _)] = editor.ui.qa_project_rails()?;
                if down != 0. || across != max {
                    return Err(format!(
                        "Resizing reset browsing position ({across}/{max},{down})"
                    ));
                }
                native::click(&window, editor.ui.qa_project_action(0))?;
            }
            4 => {
                if editor.ui.qa_project_row(&self.root.join("src")).is_ok() {
                    return Err("Collapse did not hide child folders".into());
                }
                load_rows(editor);
                pointer((290, 236), (315, 236))?;
            }
            5 => {
                if editor.ui.qa_project_row(&self.root.join("src")).is_ok() {
                    return Err(
                        "Refreshing or resizing reopened the deliberately collapsed tree".into(),
                    );
                }
                native::click(&window, editor.ui.qa_project_action(0))?;
            }
            6 => {
                let [_, (_, down, _)] = editor.ui.qa_project_rails()?;
                if down < 1000. {
                    return Err("Expansion didn't reveal the pinned file".into());
                }
                eprintln!(
                    "PASS both track drags, retained position and closed folders, then pinned file reveal"
                );
                native::click(&window, editor.ui.qa_project_action(2))?;
            }
            7 => {
                if editor.ui.qa_project_rails().is_ok()
                    || editor
                        .ui
                        .qa_project_row(&self.root.join("src/main/java/Application.java"))
                        .is_err()
                {
                    return Err("Refresh retained synthetic files or lost the active file".into());
                }
                crate::motion::reduce_motion(true);
                editor.open_json_tools();
                tool(editor)?;
                editor.action(Action::ToggleProject);
            }
            8 => {
                tool(editor)?;
                editor.action(Action::ToggleProject);
            }
            9 => {
                tool(editor)?;
                eprintln!("PASS refresh and reduced-motion layout with JSON Tools");
                editor.open_folder_replace(true);
                editor
                    .folder_state
                    .view
                    .as_mut()
                    .unwrap()
                    .query
                    .set_value("shipmentId");
            }
            10 => {
                tool(editor)?;
                editor.show_find(true);
            }
            11 => {
                tool(editor)?;
                if !editor.folder_state.view.as_ref().unwrap().group.visible()
                    || !editor.ui.find.has_focus()
                {
                    return Err("Both searches should fit at full size".into());
                }
                editor.ui.window.set_size(790, 425);
            }
            12 => {
                tool(editor)?;
                if editor.folder_state.view.as_ref().unwrap().group.visible()
                    || !editor.ui.find.has_focus()
                {
                    return Err("Narrow JSON Find lost its focus or overlaps folder search".into());
                }
                editor.dismiss_find();
            }
            13 => {
                tool(editor)?;
                if editor.folder_state.view.as_ref().unwrap().query.value() != "shipmentId" {
                    return Err("Find in Files lost its query".into());
                }
                editor.activate(0);
                editor.compare_document(editor.documents[1].id);
            }
            14 => {
                if !editor
                    .pages
                    .get(&editor.document().id)
                    .is_some_and(|p| p.comparison.is_some())
                {
                    return Ok(false);
                }
                tool(editor)?;
                editor.show_find(true);
            }
            15 => {
                tool(editor)?;
                editor.open_folder_replace(true);
            }
            16 => {
                tool(editor)?;
                if !editor.folder_state.view.as_ref().unwrap().query.has_focus()
                    || editor.ui.find_open()
                {
                    return Err("Folder shortcut did not bring its query back".into());
                }
                editor.ui.window.set_size(1180, 740);
            }
            17 => {
                tool(editor)?;
                eprintln!(
                    "PASS separate folder and tool searches, JSON and Compare at minimum height, retained query and focus"
                );
                editor.show_find(true);
                editor.open_folder_replace(true);
                editor.ui.window.set_size(790, 425);
            }
            18 => {
                tool(editor)?;
                if !editor.folder_state.view.as_ref().unwrap().query.has_focus()
                    || editor.ui.find_open()
                {
                    return Err("Resize hid the focused folder query".into());
                }
                eprintln!("PASS compact resize keeps the focused folder search");
                editor.ui.window.set_size(1180, 740);
            }
            19 => {
                editor.folder_event(crate::folder_ui::Event::Close);
                editor.close(editor.active);
                editor.activate(0);
                editor.close(editor.documents.len() - 1);
                // Inspect the actual first paint. Waiting for the next parser
                // result would miss a flash of plain text after tool tabs.
                editor.update();
                app::flush();
                if editor.document().name != "Application.java"
                    || !editor
                        .rendered_styles
                        .iter()
                        .any(|&s| (syntax::NORMAL + 1..syntax::NORMAL + 8).contains(&s))
                    || editor.styles.text().as_bytes() != editor.rendered_styles
                {
                    return Err("First frame after leaving Compare lost Java highlighting".into());
                }
                eprintln!("PASS first frame after leaving Compare retains Java highlighting");
                editor.handle(Message::ResetProjectWidth);
                load_rows(editor);
            }
            _ => {
                let [_, (_, down, _)] = editor.ui.qa_project_rails()?;
                if down < 1000.
                    || !editor
                        .documents
                        .iter()
                        .any(|d| d.name == "processor.py" && d.dirty())
                {
                    return Err("Lost active file or unsaved buffer".into());
                }
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}

impl Run {
    pub(super) fn sidebar_filter_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use crate::workspace::{Entry, Index};
        if !native::background() {
            return Err("File filter check requires an inactive test window".into());
        }
        if editor.index_loading
            || self.issued_at.elapsed() < Duration::from_millis(125)
            || (!matches!(self.review_step, 13 | 14) && editor.ui.qa_filter_pending())
        {
            return Ok(false);
        }
        let window = editor.ui.window.clone();
        let key = |k| native::filter_key(&window, k);
        let java = self.root.join("src/main/java");
        match self.review_step {
            0 => {
                if self.issued_at.elapsed() < Duration::from_millis(300) {
                    return Ok(false);
                }
                let mut files = editor.index.files.clone();
                for i in 0..2048 {
                    files.push(Entry::new(
                        self.root.join(format!(
                            "test/library/reports/ShipmentDeliveryAddressValidator{i:04}.txt"
                        )),
                        Some(&self.root),
                    ));
                }
                let tree = crate::ui::ProjectTree::prepare(
                    &self.root,
                    &Index {
                        files,
                        limited: false,
                    },
                    &crate::ui::measure_letters(),
                    || true,
                )
                .unwrap();
                editor.ui.index_project(tree);
                native::render(&window)?;
                native::click(&window, editor.ui.qa_project_row(&java)?)?;
                editor.show_find(false);
                key(14)?;
            }
            1 => {
                editor.ui.qa_filter_scroll(true)?;
                editor.ui.qa_filter_text("src/main JAVA")?;
            }
            2 => {
                editor.ui.qa_filter_check(2, Some("Application.java"))?;
                Self::check_repaint(editor, "filtered file tree")?;
                editor.ui.qa_project_row(&java.join("CargoService.java"))?;
                key(53)?;
            }
            3 => {
                if !editor.ui.find_open() {
                    return Err("Escape closed the independent Find field".into());
                }
                editor.ui.qa_filter_scroll(false)?;
                editor.ui.qa_filter_text("no-file-xyz")?;
            }
            4 => {
                let point = editor.ui.qa_filter_check(0, None)?;
                Self::check_repaint(editor, "empty file filter")?;
                native::click(&window, point)?;
            }
            5 => {
                editor.ui.qa_filter_scroll(false)?;
                editor.dismiss_find();
                editor.ui.set_project_open(false);
            }
            6 => {
                if editor.ui.editor.x() > 0 {
                    return Ok(false);
                }
                editor.action(Action::FilterFiles);
                // The first key immediately after the command must go to
                // the filter, even while the sidebar is still animating.
                editor.ui.qa_filter_text("shipment")?;
                editor.ui.filter_project(crate::ui::FilterEvent::Edited);
                editor.ui.qa_filter_text("notes")?;
                editor.ui.filter_project(crate::ui::FilterEvent::Edited);
                editor.ui.qa_filter_text("maIN/RESOURCES query")?;
                key(36)?;
            }
            7 => {
                if editor.document().name != "query.sql" {
                    if self.issued_at.elapsed() < Duration::from_millis(800) {
                        return Ok(false);
                    }
                    return Err(format!("Latest query opened {}", editor.document().name));
                }
                if editor.documents.iter().any(|d| d.name == "notes.md") {
                    return Err("A stale file result was opened".into());
                }
                key(14)?;
            }
            8 => {
                editor.ui.qa_filter_text(".java")?;
            }
            9 => {
                editor.ui.qa_filter_check(3, Some("Application.java"))?;
                key(125)?;
            }
            10 => {
                if !editor
                    .ui
                    .project_target()
                    .is_some_and(|tree| tree.has_focus())
                {
                    return Err("Down failed to focus file list".into());
                }
                key(125)?;
                key(36)?;
            }
            11 => {
                if editor.document().name != "CargoService.java" {
                    if self.issued_at.elapsed() < Duration::from_millis(800) {
                        return Ok(false);
                    }
                    return Err(format!("Browse opened {}", editor.document().name));
                }
                key(14)?;
            }
            12 => {
                editor.ui.begin_project_index(&self.root.join("other"));
                editor.ui.qa_waiting_for_index(false)?;
                editor.ui.qa_filter_text("query.sql")?;
                key(36)?;
            }
            13 => {
                editor.ui.qa_waiting_for_index(true)?;
                editor.ui.begin_project_index(&self.root);
                editor.ui.qa_waiting_for_index(false)?;
                editor.ui.qa_filter_text("Application.java")?;
                key(36)?;
            }
            14 => {
                editor.ui.qa_waiting_for_index(true)?;
                let tree = crate::ui::ProjectTree::prepare(
                    &self.root,
                    &editor.index,
                    &crate::ui::measure_letters(),
                    || true,
                )
                .ok_or("Missing delayed project tree")?;
                editor.ui.index_project(tree);
            }
            15 => {
                if editor.document().name != "Application.java" {
                    if self.issued_at.elapsed() < Duration::from_millis(800) {
                        return Ok(false);
                    }
                    return Err(format!("Delayed folder opened {}", editor.document().name));
                }
                eprintln!(
                    "PASS folder switch cancelled stale Return and delayed index opened the new match"
                );
                key(14)?;
            }
            16 => {
                editor.ui.qa_filter_text("java")?;
            }
            _ => {
                editor.ui.qa_check_sidebar()?;
                editor.ui.qa_filter_check(3, Some("Application.java"))?;
                eprintln!(
                    "PASS sidebar filter focus, closed folders, clear, scroll and independent Find"
                );
                eprintln!(
                    "PASS latest queued query and keyboard navigation opened the correct files"
                );
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}
