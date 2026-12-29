//! Use only the disposable preview workspace and the test window's responder.
use super::{Document, Duration, Editor, Instant, Run, native};
use fltk::{
    enums::{Key, Shortcut},
    prelude::*,
};

impl Run {
    pub(super) fn check_path_open(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use crate::actions::{self, Action};
        if self.issued_at.elapsed() < Duration::from_millis(160) {
            return Ok(false);
        }
        let caption = |e: &Editor| e.ui.focused_field().map(|(_, s)| s).unwrap_or_default();
        let expect = |e: &Editor, text: &str| {
            let label = caption(e);
            if !label.contains(text) {
                return Err(format!("Expected {text}, got '{label}'"));
            }
            Ok(())
        };
        let query = |e: &mut Editor, term: &str| {
            e.ui.palette_input.set_value(term);
            e.refresh_palette(true);
        };
        match self.review_step {
            0 => native::click(&editor.ui.window, editor.ui.qa_path_point("java")?)?,
            1 => {
                expect(editor, "Open File in src/main/java, 1 of 2")?;
                query(editor, "query.sql");
                expect(editor, "No matches")?;
                query(editor, "CargoService");
                expect(editor, "1 of 1, CargoService.java")?;
                editor.pick_palette(usize::MAX);
            }
            2 => {
                if editor.document().name != "CargoService.java" || !editor.ui.editor.has_focus() {
                    return Err(
                        "Scoped Quick Open did not open CargoService.java with focus".into(),
                    );
                }
                editor.action(Action::QuickOpen);
                query(editor, "index.jsp");
                expect(editor, "1 of 1, index.jsp")?;
                editor.close_palette();
                let key = actions::shortcuts::resolve(
                    editor.ui.profile.get(),
                    Key::from_char('j'),
                    Shortcut::Command | Shortcut::Shift,
                    "J",
                )
                .ok_or("Missing path binding")?;
                if key != Action::BrowsePath {
                    return Err("Wrong path command".into());
                }
                editor.action(key);
                expect(editor, "Browse Current Path, 1 of 4, java")?;
                editor.move_palette(1);
                expect(editor, "2 of 4, main")?;
                editor.pick_palette(usize::MAX);
                query(editor, "query.sql");
                expect(editor, "1 of 1, query.sql")?;
                editor.close_palette();
            }
            3 => {
                if !editor.ui.editor.has_focus() || !editor.documents[3].dirty() {
                    return Err("Dismissal lost editor focus or modified the dirty tab".into());
                }
                native::select_menu_item("Quick Open Here…");
                native::control_click(&editor.ui.window, editor.ui.qa_path_point("main")?)?;
            }
            4 => {
                expect(editor, "Open File in src/main, 1 of 4")?;
                self.review_step += 1;
                eprintln!(
                    "PASS scoped file results, activation, global reset, path shortcut, dirty tab, focus and folder menu"
                );
                return Ok(true);
            }
            _ => return Ok(true),
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }

    pub(super) fn check_navigation(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.issued_at.elapsed() < Duration::from_millis(130) {
            return Ok(false);
        }
        let dirty = if self.review_step < 7 { 3 } else { 2 };
        let (tab, line, expected) = match self.review_step {
            0 | 6 => (3, 2, [true, false]),
            1 | 5 => (3, 1, [true, true]),
            2 | 4 | 7 => (0, 15, [true, true]),
            3 => (0, 1, [false, true]),
            _ => return Ok(true),
        };
        let controls = editor.ui.qa_location_controls();
        let enabled = controls.each_ref().map(|button| button.active());
        let pos = editor.cursor_position();
        if editor.active != tab
            || pos != editor.documents[tab].buffer.start_of_line(line - 1)
            || !editor.ui.editor.has_focus()
            || enabled != expected
            || !editor.documents[dirty].dirty()
        {
            return Err(format!(
                "Navigation step {} expected tab {tab}, line {line}, {expected:?}, got tab {}, byte {pos}, buttons {enabled:?}, focus {}",
                self.review_step,
                editor.active,
                editor.ui.editor.has_focus()
            ));
        }
        for (b, name) in controls.iter().zip(["Navigate Back", "Navigate Forward"]) {
            if !b.visible()
                || !b
                    .tooltip()
                    .is_some_and(|s| s.contains(name) && s.contains('⌘'))
            {
                return Err(format!(
                    "Missing {name} control or shortcut hint {:?}",
                    b.tooltip()
                ));
            }
        }
        let click = |idx: usize| {
            let b = &controls[idx];
            native::click(&editor.ui.window, (b.x() + b.w() / 2, b.y() + b.h() / 2))
        };
        match self.review_step {
            0 | 1 => click(0)?,
            2 | 5 => {
                let (label, key, code) = if self.review_step == 2 {
                    ("Navigate Back", '[', 33)
                } else {
                    ("Navigate Forward", ']', 30)
                };
                if native::background() {
                    let action = crate::actions::shortcuts::resolve(
                        editor.ui.profile.get(),
                        Key::from_char(key),
                        Shortcut::Command,
                        &key.to_string(),
                    )
                    .ok_or_else(|| format!("No shortcut for {label}"))?;
                    editor.action(action);
                } else {
                    native::check_menu_key("Find", label, &format!("⌘{key}"))?;
                    native::key(&editor.ui.window, &key.to_string(), code, true)?;
                }
            }
            3 | 4 => click(1)?,
            6 => {
                // A new jump must drop the old forward chain. Remove its clean
                // destination and make sure it cannot be reopened by Back.
                editor.navigate(false);
                editor.activate(2);
                editor.activate(0);
                editor.close(2);
                if editor.ui.qa_location_controls()[1].active() {
                    return Err("Forward enabled after a fresh jump".into());
                }
                editor.navigate(false);
                if editor.active != 2 || !editor.document().dirty() {
                    return Err("Back lost the modified tab after closing SQL".into());
                }
                editor.navigate(false);
                if editor.active != 0 {
                    return Err("Missing Java location after closing SQL".into());
                }
            }
            _ => {
                // Closing SQL shifts the dirty tab. Check the hit targets during
                // motion, then record the coordinates of the final captured frame.
                if editor.ui.check_strip()? {
                    return Ok(false);
                }
                let close = editor
                    .ui
                    .qa_tab_button(dirty)
                    .ok_or("Missing close target")?;
                eprintln!(
                    "Dirty tab controls x={} y={}",
                    close.x(),
                    close.y() + close.h() / 2
                );
                eprintln!(
                    "PASS location controls, bracket shortcuts, focus, dirty document and closed tab history"
                );
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }

    pub(super) fn check_tab_new(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.ui.check_strip()? {
            return Ok(false);
        }
        let window = &editor.ui.window;
        let blank = (editor.ui.qa_tab_edges().1 - 20, 18);
        match self.review_step {
            0 => {
                let tab = editor.ui.qa_tab_button(0).ok_or("Missing first tab")?;
                let point = (tab.x() - 24, 18);
                native::click(window, point)?;
                native::click_count(window, point, 2)?;
            }
            1 => {
                if editor.documents.len() != 5 {
                    return Err("Double-click on an existing tab opened a draft".into());
                }
                native::click(window, blank)?;
            }
            2 => {
                if editor.documents.len() != 5 {
                    return Err("Single click opened a draft".into());
                }
                native::click_count(window, blank, 2)?;
            }
            3 => {
                if editor.documents.len() != 6
                    || editor.document().name != "Untitled"
                    || editor.document().dirty()
                    || !editor.ui.editor.has_focus()
                {
                    return Err("Blank strip double-click did not focus a new untitled tab".into());
                }
                eprintln!("PASS only double-clicking blank tab space opened a focused draft");
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }

    // Deliver a single drag at the edge and hold it there across event-loop turns.
    // FLTK must keep the mouse even after the pressed slot has been recycled.
    pub(super) fn check_tab_drag(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use objc2_app_kit::NSEventType as Mouse;
        if self.issued_at.elapsed() < Duration::from_millis(85) || editor.ui.check_strip()? {
            return Ok(false);
        }
        let (left, right) = editor.ui.qa_tab_edges();
        let button = |index| {
            editor.ui.qa_tab_button(index).ok_or_else(|| {
                format!(
                    "Offscreen tab {index} during drag step {}",
                    self.review_step
                )
            })
        };
        let body = |index| button(index).map(|b| (b.x() - 24, 18));
        let pointer = |point, kind| native::client_pointer(&editor.ui.window, point, kind, 1);
        let down = |index| pointer(body(index)?, Mouse::LeftMouseDown);
        let drag = |point| pointer(point, Mouse::LeftMouseDragged);
        let up = |point| pointer(point, Mouse::LeftMouseUp);
        let last = editor.documents.len() - 1;
        match self.review_step {
            0 => {
                if !editor.documents[0].pinned {
                    return Err("Missing pinned fixture".into());
                }
                down(1)?;
                drag(body(0)?)?;
                up(body(0)?)?;
            }
            1 => {
                if editor.active != 1 || editor.document().name != "index.jsp" {
                    return Err("Drag crossed pin boundary".into());
                }
                down(1)?;
                drag((right, 18))?;
            }
            2 => {
                if editor.ui.tab_offset < 4 {
                    return Ok(false);
                }
                drag((left, 18))?;
            }
            3 => {
                if editor.ui.tab_offset != 0 {
                    return Ok(false);
                }
                drag((right, 90))?;
                up((right, 90))?;
            }
            4 => {
                if editor.active != 1 || editor.document().name != "index.jsp" {
                    return Err("Release outside the strip moved a tab".into());
                }
                down(1)?;
                drag((right, 18))?;
            }
            5 => {
                if !editor
                    .ui
                    .qa_tab_button(last)
                    .is_some_and(|b| b.x() + 26 <= right + 3)
                {
                    return Ok(false);
                }
                if editor.ui.qa_tab_button(1).is_some() {
                    return Err("Pressed tab never scrolled away".into());
                }
                up((right, 18))?;
            }
            6 => {
                if editor.active != last
                    || editor.document().name != "index.jsp"
                    || editor.documents[last - 1].name != "Report-12.csv"
                {
                    return Err(format!(
                        "Right edge drop reached {} at {} instead of {}",
                        editor.document().name,
                        editor.active,
                        last
                    ));
                }
                down(last)?;
                drag((left, 18))?;
            }
            7 => {
                if editor.ui.tab_offset != 0 {
                    return Ok(false);
                }
                let before = (button(0)?.x() + 50, 18);
                drag(before)?;
                up(before)?;
            }
            8 => {
                if editor.active != 1
                    || editor.document().name != "index.jsp"
                    || editor.documents[2].name != "query.sql"
                {
                    return Err("Left edge insert did not restore document order".into());
                }
                native::click(&editor.ui.window, body(3)?)?;
            }
            9 => {
                if editor.active != 3 || !editor.document().dirty() || !editor.ui.editor.has_focus()
                {
                    return Err("Click after drag did not focus dirty tab".into());
                }
                let close = button(1)?;
                native::click(&editor.ui.window, (close.x() + 10, 18))?;
            }
            10 => {
                if editor.active != 2
                    || !editor.document().dirty()
                    || editor.document().name != "processor.py"
                    || editor.documents.iter().any(|d| d.name == "index.jsp")
                {
                    return Err("Wrong close after tab drag".into());
                }
                // Move SQL in the background. The drop stays in view until
                // typing or a new selection asks for the active file again.
                down(1)?;
                drag((right, 18))?;
            }
            11 => {
                if !editor
                    .ui
                    .qa_tab_button(last)
                    .is_some_and(|b| b.x() + 26 <= right + 3)
                {
                    return Ok(false);
                }
                up((right, 18))?;
            }
            12 => {
                if editor.documents[last].name != "query.sql"
                    || editor.ui.qa_tab_button(last).is_none()
                    || editor.ui.qa_tab_button(editor.active).is_some()
                    || editor.document().name != "processor.py"
                    || !editor.document().dirty()
                {
                    return Err(
                        "Background drop lost the destination or switched the active file".into(),
                    );
                }
                editor.activate(editor.active);
            }
            13 => {
                if editor.ui.qa_tab_button(editor.active).is_none() || !editor.ui.editor.has_focus()
                {
                    return Err("Active file could not be revealed after reorder".into());
                }
                // Hold over a different file for the image check. The right
                // half of main.rs marks the gap after it, beside Report-1.
                down(4)?;
                drag(body(2)?)?;
                let x = button(2)?.x() + 23;
                eprintln!("Tab drop indicator x={x}");
                eprintln!(
                    "PASS native tab drag held across both edges, reversed, cancelled, respected pins and closed the intended file"
                );
                eprintln!(
                    "PASS background tab moved to the end without losing the active dirty document"
                );
            }
            _ => return Ok(true),
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }

    pub(super) fn prepare_tab_switch(&mut self, editor: &mut Editor) -> Result<(), String> {
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let root = temp.path().canonicalize().map_err(|e| e.to_string())?;
        for folder in ["api", "web"] {
            let path = root.join(folder).join("src/Orders.java");
            std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
            std::fs::write(
                &path,
                format!(
                    "package {folder};\n\npublic record Orders(String id, int quantity) {{}}\n"
                ),
            )
            .map_err(|e| e.to_string())?;
            let id = editor.next_id();
            let mut doc = Document::loaded(
                id,
                crate::files::load(&path, None).map_err(|e| e.to_string())?,
            );
            doc.pinned = folder == "api";
            editor.documents.push(doc);
        }
        editor.root = Some(root.clone());
        for name in [
            "Scratch",
            "Shipments.java",
            "metrics.py",
            "routes.ts",
            "CargoService.java",
            "Inventory.java",
            "warehouse.sql",
            "config.json",
            "Forecast.java",
        ] {
            let id = editor.next_id();
            let mut doc = Document::untitled(id, name.into(), "", false);
            if name == "Scratch" {
                doc.private = true;
                doc.path = Some(root.join("confidential/Scratch"));
            }
            editor.documents.push(doc);
        }
        self.scratch = Some(temp);
        editor.activate(editor.documents.len() - 1);
        native::click(&editor.ui.window, editor.ui.qa_tab_switch_point()?)
    }

    pub(super) fn check_tab_switch(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.review_step == 0 {
            if !editor.ui.palette_input.has_focus() {
                if self.issued_at.elapsed() > Duration::from_secs(2) {
                    return Err("Click did not open and focus Switch Tab".into());
                }
                return Ok(false);
            }
            let caption = |e: &Editor| e.ui.focused_field().map(|(_, s)| s).unwrap_or_default();
            let initial = caption(editor);
            if !initial.contains("Switch Tab")
                || !initial.contains("Current")
                || !editor.ui.qa_picker_row(editor.active)
            {
                return Err(format!(
                    "Current tab not selected in the viewport: {initial}"
                ));
            }
            editor.move_palette(1);
            if !caption(editor).contains("Application.java") || !editor.ui.qa_picker_row(0) {
                return Err("Next did not wrap into view".into());
            }
            for (query, expected) in [
                ("confidential", "No matches"),
                ("scratch", "No recovery"),
                ("orders api", "Pinned"),
                ("web orders", "web/src"),
            ] {
                editor.ui.palette_input.set_value(query);
                editor.refresh_palette(true);
                let label = caption(editor);
                if !label.contains(expected) || label.contains("confidential") {
                    return Err(format!("Unexpected Switch Tab result for {query}: {label}"));
                }
            }
            editor.pick_palette(usize::MAX);
            if !editor
                .document()
                .path
                .as_ref()
                .is_some_and(|p| p.ends_with("web/src/Orders.java"))
                || !editor.ui.editor.has_focus()
                || editor.ui.qa_tab_button(editor.active).is_none()
            {
                return Err("Tab choice did not reveal and focus the right file".into());
            }
            let switch = crate::actions::shortcuts::resolve(
                editor.ui.profile.get(),
                Key::from_char('a'),
                Shortcut::Command | Shortcut::Shift,
                "A",
            )
            .ok_or("Switch Tab shortcut missing")?;
            editor.action(switch);
            editor.ui.palette_input.set_value("orders");
            editor.refresh_palette(true);
            if !caption(editor).contains("1 of 2") {
                return Err(format!("Expected two matching tabs: {}", caption(editor)));
            }
            editor.move_palette(1);
            if !caption(editor).contains("Current") {
                return Err("Could not select the current match".into());
            }
            eprintln!(
                "PASS Switch Tab button, shortcut, wrap, private path exclusion, folder matches and focus return"
            );
            self.review_step = 1;
            self.issued_at = Instant::now();
            return Ok(false);
        }
        if self.issued_at.elapsed() <= Duration::from_millis(250) || editor.ui.check_strip()? {
            return Ok(false);
        }
        editor.ui.qa_tab_caption("Orders.java · web")?;
        Ok(true)
    }
}
