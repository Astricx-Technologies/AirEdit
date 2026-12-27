//! Exercise the mounted binary viewer in an isolated native client.
use super::{Action, Editor, Run, native};
use crate::workbench::hex::{EventKind, View};
use fltk::prelude::*;
use std::io::{self, Seek, Write};

const CUT: u64 = 256 * 1024 - 2;
const END: u64 = 1024 * 1024 + 3;
const MARK: &[u8] = b"AIR\0\xff";

fn viewer(editor: &mut Editor) -> Result<&mut View, String> {
    let id = editor.document().id;
    editor
        .pages
        .get_mut(&id)
        .and_then(|p| p.hex.as_deref_mut())
        .ok_or("Binary viewer lost focus".into())
}

impl Run {
    pub(super) fn open_hex(&mut self, editor: &mut Editor) -> io::Result<()> {
        editor.set_theme(self.theme);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("dispatch.bin");
        let mut f = std::fs::File::create(&path)?;
        f.set_len(END)?;
        for at in [CUT - 256, CUT + 5] {
            f.seek(io::SeekFrom::Start(at))?;
            for i in 0..14_u32 {
                f.write_all(&(1007 + i).to_le_bytes())?;
                f.write_all([b"ARRIVED ", b"TRANSIT ", b"PENDING "][i as usize % 3])?;
                f.write_all(&(40190 + i * 79).to_le_bytes())?;
            }
        }
        for at in [CUT, END - 100] {
            f.seek(io::SeekFrom::Start(at))?;
            f.write_all(MARK)?;
        }
        f.seek(io::SeekFrom::Start(END - 3))?;
        f.write_all("雪".as_bytes())?;
        drop(f);
        self.scratch = Some(dir);
        assert!(editor.open_draft("pending.txt".into(), "Preserve this draft."));
        if self.state != "hex-open" {
            editor.open_hex(path);
        }
        self.schedule_tick(editor);
        Ok(())
    }

    fn check_binary_offer(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use fltk::app;
        use std::{cell::Cell, rc::Rc};
        let folder = self.scratch.as_ref().unwrap().path();
        let encoded = folder.join("coffee.txt");
        if self.review_step == 0 {
            std::fs::write(&encoded, b"caf\xe9").map_err(|e| e.to_string())?;
            let original = editor.document().id;
            for action in ["Cancel", "Open Hex Viewer", "Open with Encoding…"] {
                let path = if action == "Open with Encoding…" {
                    encoded.clone()
                } else {
                    folder.join("dispatch.bin")
                };
                let path = path.canonicalize().map_err(|e| e.to_string())?;
                let result = crate::large::open(&path, None);
                if !matches!(&result, Err(e) if e.kind() == io::ErrorKind::InvalidData) {
                    return Err("Binary sample unexpectedly opened as text".into());
                }
                let checked = Rc::new(Cell::new(false));
                let done = checked.clone();
                let capture = self.capture.clone();
                app::add_timeout3(0.1, move |_| {
                    let Some(mut w) = app::modal() else { return };
                    let button = |name: &str| {
                        (0..w.children())
                            .filter_map(|i| w.child(i))
                            .find(|c| c.visible() && c.label() == name)
                    };
                    if let (Some(encoding), Some(cancel), Some(open), Some(mut selected)) = (
                        button("Open with Encoding…"),
                        button("Cancel"),
                        button("Open Hex Viewer"),
                        button(action),
                    ) && encoding.x() + encoding.w() < cancel.x()
                        && cancel.x() + cancel.w() < open.x()
                        && open.x() + open.w() <= w.w()
                    {
                        app::flush();
                        done.set(
                            action == "Open with Encoding…"
                                || super::capture_client(&mut w, &capture).is_ok(),
                        );
                        selected.do_callback();
                    } else {
                        w.hide()
                    }
                });
                editor.open_resolved(path.clone(), None, Some(result), true);
                if !checked.get() || (editor.document().id == original) != (action == "Cancel") {
                    return Err(format!("Binary file dialog failed on {action}"));
                }
                if action == "Open with Encoding…" {
                    editor.ui.palette_input.set_value("Latin-1");
                    editor.refresh_palette(true);
                    editor.pick_palette(0);
                    if !editor.pending.contains_key(&path) {
                        return Err("The encoding chooser lost the selected file".into());
                    }
                }
            }
            self.review_step += 1;
            return Ok(false);
        }
        if self.review_step == 1 {
            if !editor.pending.is_empty() {
                return Ok(false);
            }
            if editor.document().buffer.text() != "café"
                || editor.document().format.encoding != crate::files::Encoding::Latin1
            {
                return Err("The file did not re-open in Latin-1".into());
            }
            editor.close(editor.active);
            self.review_step += 1;
            return Ok(false);
        }
        if viewer(editor)?.qa_busy() {
            return Ok(false);
        }
        viewer(editor)?.qa_check(0..1, Some(16))?;
        editor.close(editor.active);
        if editor.document().buffer.text() != "Preserve this draft." {
            return Err("Lost draft after binary file offer".into());
        }
        eprintln!(
            "PASS Binary open offers Cancel, Hex Viewer and Latin-1 retry and preserves the draft"
        );
        Ok(true)
    }

    pub(super) fn hex_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.state == "hex-open" {
            return self.check_binary_offer(editor);
        }
        let compact = self.state == "hex-compact";
        let step = self.review_step;
        if step != 16 && step != 20 && viewer(editor)?.qa_busy() {
            return Ok(false);
        }
        let window = editor.ui.window.clone();
        let path = self.scratch.as_ref().unwrap().path().join("dispatch.bin");
        match step {
            0 => {
                if editor.ui.check_strip()? {
                    return Ok(false);
                }
                viewer(editor)?.qa_check(0..1, Some(16))?;
                native::click(&window, viewer(editor)?.qa_click(false))?;
            }
            1 => {
                viewer(editor)?.qa_check(3..4, None)?;
                super::super::accessibility::qa_label(editor, "Hex viewer, read only")?;
                if native::background() {
                    viewer(editor)?
                        .handle(EventKind::Arrow(fltk::enums::Key::Right, true, false), true);
                } else {
                    native::shift_arrow(&window, false)?;
                }
            }
            2 => {
                viewer(editor)?.qa_check(3..5, None)?;
                native::click(&window, viewer(editor)?.qa_click(true))?;
            }
            3 => {
                viewer(editor)?.qa_check(3..4, None)?;
                if native::background() {
                    viewer(editor)?
                        .handle(EventKind::Arrow(fltk::enums::Key::Left, false, false), true);
                } else {
                    native::key(&window, "\u{f702}", 123, false)?;
                }
            }
            4 => {
                viewer(editor)?.qa_check(2..3, None)?;
                editor.action(Action::Find);
                super::super::accessibility::qa_label(editor, "Find hex bytes")?;
                let view = viewer(editor)?;
                view.qa_query("41 49 52 00 FF", false);
                if native::background() {
                    native::click(&window, view.qa_next())?;
                } else {
                    native::key(&window, "\r", 36, false)?;
                }
            }
            5 => {
                viewer(editor)?.qa_check(CUT..CUT + 5, None)?;
                viewer(editor)?.handle(EventKind::Scroll(8.5), true);
                editor.action(Action::NextMatch);
            }
            6 => {
                viewer(editor)?.qa_check(END - 100..END - 95, None)?;
                editor.action(Action::PreviousMatch);
            }
            7 => {
                viewer(editor)?.qa_check(CUT..CUT + 5, None)?;
                editor.action(Action::HideFind);
                if compact {
                    editor.ui.window.set_size(790, 425);
                    editor.set_editor_size(18);
                }
            }
            8 => {
                viewer(editor)?.qa_check(CUT..CUT + 5, Some(if compact { 8 } else { 16 }))?;
                if !editor.ui.qa_metadata_controls(false)
                    || !editor.ui.qa_position_label().contains("5 bytes selected")
                {
                    return Err(format!(
                        "Unexpected hex controls or status {:?}",
                        editor.ui.qa_position_label()
                    ));
                }
                native::render(&window)?;
                super::capture_client(&mut editor.ui.window, &self.capture)?;
                eprintln!(
                    "PASS Hex paired hit targets, Shift selection, accessible focus, forward and reverse cross-block search"
                );
                let view = viewer(editor)?;
                view.qa_query("雪", true);
                view.action(Action::NextMatch);
            }
            9 => {
                let v = viewer(editor)?;
                v.qa_check(END - 3..END, None)?;
                v.jump("0xF123");
                v.jump("0x34567");
                v.jump("800003");
            }
            10 => {
                let v = viewer(editor)?;
                v.qa_check(800003..800004, None)?;
                v.qa_hold(1.)?;
                Self::check_repaint_from(
                    editor,
                    "Hex pending scroll",
                    editor.ui.workbench_bounds().1,
                )?;
            }
            11 => {
                let v = viewer(editor)?;
                v.qa_scroll(true, 0.)?;
                v.action(Action::LargeEnd);
                Self::check_repaint_from(editor, "Hex last row", editor.ui.workbench_bounds().1)?;
            }
            12 => {
                let v = viewer(editor)?;
                v.qa_check(END - 1..END, None)?;
                v.qa_hold(0.)?;
                v.handle(EventKind::Scroll(0.75), true);
                v.handle(EventKind::Scroll(1.5), true);
            }
            13 => {
                viewer(editor)?.qa_scroll(false, 2.25)?;
                let id = editor.document().id;
                let mut samples = vec![];
                for delta in [6.25, -6.25] {
                    for _ in 0..24 {
                        let start = std::time::Instant::now();
                        editor.hex_event(id, EventKind::Scroll(delta));
                        fltk::app::flush();
                        samples.push(start.elapsed());
                    }
                }
                samples.sort_unstable();
                viewer(editor)?.qa_scroll(false, 2.25)?;
                Self::check_repaint_from(
                    editor,
                    "Hex fractional scroll",
                    editor.ui.workbench_bounds().1,
                )?;
                eprintln!(
                    "PASS Hex retained rows during cache miss, fractional motion and reversal, 48 steps to flush, p95 {:.3} ms, max {:.3} ms",
                    samples[45].as_secs_f64() * 1000.,
                    samples[47].as_secs_f64() * 1000.
                );
                let v = viewer(editor)?;
                v.handle(EventKind::Arrow(fltk::enums::Key::Home, false, true), true);
                v.qa_check(0..1, None)?;
                v.qa_query("A", false);
                v.action(Action::NextMatch);
                if !v.qa_notice().contains("two hex") {
                    return Err("Incomplete pair was accepted".into());
                }
                v.qa_query("FE AB", false);
                v.action(Action::NextMatch);
            }
            14 => {
                let v = viewer(editor)?;
                if !v.qa_notice().contains("No matches") {
                    return Err("No-match feedback missing".into());
                }
                v.qa_query("00", false);
                v.action(Action::NextMatch);
                v.action(Action::HideFind);
            }
            15 => {
                viewer(editor)?.qa_check(0..1, None)?;
                let id = editor.document().id;
                editor.hex_event(id, EventKind::Dump);
            }
            16 => {
                if !editor.document().read_only
                    || !editor
                        .document()
                        .buffer
                        .text()
                        .starts_with("00000000   00 00")
                {
                    return Err("Wrong hex report or writable report".into());
                }
                editor.close(editor.active);
                if std::fs::metadata(&path).unwrap().len() != END {
                    return Err("Source modified".into());
                }
                std::fs::write(&path, b"updated").unwrap();
                viewer(editor)?.jump("32768");
            }
            17 => {
                let v = viewer(editor)?;
                if !v.qa_notice().contains("changed on disk") {
                    return Err(format!("No stale notice: {:?}", v.qa_notice()));
                }
                v.action(Action::ReloadFile);
            }
            18 => {
                let v = viewer(editor)?;
                if v.current() != (0, 7) {
                    return Err("Reload failed".into());
                }
                v.qa_check(0..1, None)?;
                v.jump("6");
            }
            19 => {
                viewer(editor)?.qa_check(6..7, None)?;
                viewer(editor)?.jump("3");
                editor.close(editor.active);
            }
            20 => {
                if !editor.ui.qa_metadata_controls(true)
                    || editor.document().name != "pending.txt"
                    || editor.document().buffer.text() != "Preserve this draft."
                    || std::fs::read(path).unwrap() != b"updated"
                {
                    return Err("Closing the hex view affected another document".into());
                }
                eprintln!(
                    "PASS Hex final UTF-8 bytes, last jump wins, missing, cancel, report, stale read, reload and close"
                );
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }
}
