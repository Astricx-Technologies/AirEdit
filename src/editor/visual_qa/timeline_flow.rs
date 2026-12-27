//! Reopen a real journal and exercise both partial restores through the dock.
use super::*;
use crate::{
    folder::{self, timeline},
    folder_ui::Event,
};
use fltk::enums::Key;
use std::fs;

const BODY: &str = "Order 104 · Munich\nShipment\nStatus: shipped\nDelivery: Friday\n\nOrder 221 · Osaka\nShipment\nStatus: shipped\nDelivery: Friday\n";
const HEADER: &str = "Weekly shipments\n\n";
const BEFORE: &str = "Status: shipped";
const AFTER: &str = "Status: delivered\nConfirmed: yes";

impl Run {
    pub(super) fn setup_timeline(&mut self, editor: &mut Editor) -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let storage = Storage::open_in(root.join("state"))?;
        let path = root.join("shipments.txt");
        let large = self.state == "timeline-many";
        if large {
            use std::fmt::Write;
            let mut input = String::new();
            for id in 1..=10000 {
                writeln!(input, "Order {id}\nShipment\n{BEFORE}\nDelivery: Friday").unwrap();
            }
            fs::write(&path, input)?;
        } else {
            fs::write(&path, BODY)?;
        }
        let request = folder::Request {
            root,
            query: BEFORE.into(),
            replacement: if large { "Status: delivered" } else { AFTER }.into(),
            include: "*.txt".into(),
            options: Default::default(),
        };
        let edits = folder::preview(&request, &Default::default(), &Default::default())?;
        let changed = folder::apply(&request, &edits.files, &[0], None);
        if let Some(reason) = changed.failure {
            return Err(io::Error::other(reason));
        }
        timeline::record(&storage.history_dir(), &changed.undo)?;
        drop(changed);
        fs::write(&path, format!("{HEADER}{}", fs::read_to_string(&path)?))?;
        let picker = self.state == "timeline-picker";
        if picker {
            for (name, rows) in [("routes.csv", 3), ("manifest.md", 1)] {
                fs::write(request.root.join(name), "pending\n".repeat(rows))?;
                let change = folder::Request {
                    root: request.root.clone(),
                    include: name.into(),
                    query: "pending".into(),
                    replacement: "sent".into(),
                    options: Default::default(),
                };
                let preview = folder::preview(&change, &Default::default(), &Default::default())?;
                let applied = folder::apply(&change, &preview.files, &[0], None);
                if let Some(reason) = applied.failure {
                    return Err(io::Error::other(reason));
                }
                timeline::record(&storage.history_dir(), &applied.undo)?;
            }
        }
        self.scratch = Some(temp);
        editor.storage = Some(storage);
        editor.choose_timeline();
        if picker {
            editor.close_palette();
            editor.choose_timeline();
        } else {
            // Return may arrive before the asynchronous list.
            editor.pick_palette(usize::MAX);
        }
        Ok(())
    }

    pub(super) fn check_timeline(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.qa_timeline_loading()
            || editor.qa_timeline_pending()
            || self.issued_at.elapsed() < Duration::from_millis(120)
        {
            return Ok(false);
        }
        let path = self
            .scratch
            .as_ref()
            .ok_or("No timeline folder")?
            .path()
            .join("shipments.txt");
        if self.state == "timeline-many" {
            editor.folder_event(Event::FocusDetails);
            let view = editor
                .folder_state
                .view
                .as_mut()
                .ok_or("Missing review dock")?;
            if view.apply.active() {
                return Err("Moved rows were preselected".into());
            }
            view.qa_find_key(Key::End, editor.sender)?;
            super::accessibility::qa_label(
                editor,
                "Review Undo, shipments.txt, Line 40001  ·  From line 39999  ·  Near “Order 10000”",
            )?;
            let start = Instant::now();
            editor.folder_event(Event::Row(0, 9999));
            let elapsed = start.elapsed().as_secs_f64() * 1000.;
            if editor.folder_state.view.as_ref().is_none_or(|v| {
                !v.apply.active() || v.footer.label() != "1 change selected in 1 file"
            }) {
                return Err("Failed to select one of ten thousand changes".into());
            }
            capture_client(&mut editor.ui.window, &self.capture)?;
            eprintln!(
                "PASS timeline End and single selection in 10000 changes, selection layout {elapsed:.3} ms"
            );
            return Ok(true);
        }
        let check = |expected: String| -> Result<(), String> {
            if fs::read_to_string(&path).map_err(|e| e.to_string())? != expected {
                return Err("Undo restored the wrong occurrence or changed the header".into());
            }
            Ok(())
        };
        if self.state == "timeline-picker" {
            check(format!("{HEADER}{}", BODY.replace(BEFORE, AFTER)))?;
            if editor.folder_state.view.is_some() {
                return Err("A canceled review replaced the picker".into());
            }
            if self.review_step == 0 {
                super::accessibility::qa_label(
                    editor,
                    "Folder Edit Timeline, 1 of 3, manifest.md  ·  1 change",
                )?;
                capture_client(&mut editor.ui.window, &self.capture)?;
                editor.ui.palette_input.set_value("SHIP");
                editor.refresh_palette(true);
                super::accessibility::qa_label(
                    editor,
                    "Folder Edit Timeline, 1 of 1, shipments.txt  ·  2 changes",
                )?;
                editor.pick_palette(usize::MAX);
                editor.ui.palette_input.set_value("routes");
                editor.refresh_palette(true);
                self.review_step += 1;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            super::accessibility::qa_label(
                editor,
                "Folder Edit Timeline, 1 of 1, routes.csv  ·  3 changes",
            )?;
            eprintln!("PASS timeline picker, file filters, accessibility, reopen and cancellation");
            return Ok(true);
        }
        let second = self.review_step >= 2;
        if self.review_step == 4 {
            check(format!("{HEADER}{BODY}"))?;
            if editor.folder_state.view.is_some() {
                return Err("An empty timeline stayed open".into());
            }
            eprintln!(
                "PASS repeated blocks, current and recorded lines, accessible context, two partial restores and automatic refresh"
            );
            return Ok(true);
        }
        let view = editor
            .folder_state
            .view
            .as_ref()
            .ok_or("Missing review dock")?;
        if !view.reviewing || view.apply.active() != (self.review_step % 2 == 1) {
            return Err(format!(
                "Incorrect Undo button state at step {}",
                self.review_step
            ));
        }
        if !second {
            check(format!("{HEADER}{}", BODY.replace(BEFORE, AFTER)))?;
        } else {
            check(format!(
                "{HEADER}{}",
                BODY.replace(BEFORE, AFTER).replacen(AFTER, BEFORE, 1)
            ))?;
        }
        match self.review_step {
            0 | 2 => {
                if !second {
                    editor.qa_check_line_keys([false, false])?;
                }
                editor.folder_event(Event::FocusDetails);
                let expected = if !second {
                    "Review Undo, shipments.txt, Lines 5–6  ·  Restore 1 line  ·  From line 3  ·  Near “Order 104 · Munich”"
                } else {
                    "Review Undo, shipments.txt, Lines 10–11  ·  Restore 1 line  ·  From line 9  ·  Near “Order 221 · Osaka”"
                };
                super::accessibility::qa_label(editor, expected)?;
                if second && self.state == "timeline-remaining" {
                    capture_client(&mut editor.ui.window, &self.capture)?;
                }
                editor
                    .folder_state
                    .view
                    .as_mut()
                    .unwrap()
                    .qa_find_key(Key::from_char(' '), editor.sender)?;
            }
            _ => {
                let button = &view.apply;
                let point = (button.x() + button.w() / 2, button.y() + button.h() / 2);
                if !second {
                    editor.qa_check_line_keys([true, false])?;
                    if self.state == "timeline-repeat" {
                        capture_client(&mut editor.ui.window, &self.capture)?;
                    }
                }
                native::render(&editor.ui.window)?;
                native::click(&editor.ui.window, point)?;
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}
