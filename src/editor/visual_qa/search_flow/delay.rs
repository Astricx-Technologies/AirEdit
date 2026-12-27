//! Search a draft in a project with a substantial closed-file scan.
use super::*;

const TERM: &str = "Overnight";
const OPEN: usize = 12;
const CLOSED: usize = 9;

impl Run {
    pub(in crate::editor::visual_qa) fn setup_search_delay(
        &mut self,
        editor: &mut Editor,
    ) -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let row = "2026-01-06  Route ledger   •   Package accepted for delivery\n";
        let body = row.repeat((128 << 10) / row.len());
        if self.state == "search-slow" {
            self.held_reads.push(editor.qa_hold_file_reads());
        } else {
            for index in 0..256 {
                fs::write(root.join(format!("archive-{index:03}.log")), &body)?;
            }
        }
        fs::write(
            root.join("West.log"),
            "Overnight route west\n".repeat(CLOSED),
        )?;
        editor.root = Some(root);
        editor.recent_files.clear();
        self.scratch = Some(dir);
        let draft = (1..=OPEN)
            .map(|i| format!("Route {i:02}    Overnight dispatch    ·    East depot\n"))
            .collect::<String>();
        if !editor.open_draft("East.log".into(), &draft) {
            return Err(io::Error::other("Could not open search test draft"));
        }
        self.issued_at = Instant::now();
        query(editor, "overnight", false);
        Ok(())
    }

    pub(in crate::editor::visual_qa) fn check_search_delay(
        &mut self,
        editor: &mut Editor,
    ) -> Result<bool, String> {
        let (_, waiting, count, running) = editor.qa_search();
        if waiting {
            return Ok(false);
        }
        if self.review_step == 0 {
            eprintln!(
                "First selectable results after {:.2} ms, {count} rows, files pending {running}",
                self.issued_at.elapsed().as_secs_f64() * 1000.
            );
            if count != OPEN && count != OPEN + CLOSED {
                return Err(format!("Expected local or final rows, got {count}"));
            }
            editor.move_palette(9);
            self.review_step = 1;
        }
        if running {
            return Ok(false);
        }
        eprintln!(
            "All results after {:.2} ms, {count} rows",
            self.issued_at.elapsed().as_secs_f64() * 1000.
        );
        if count != OPEN + CLOSED || !editor.ui.qa_picker_row(9) {
            return Err("Expected the tenth draft line to stay visible".into());
        }
        capture_client(&mut editor.ui.window, &self.capture)?;
        editor.pick_palette(usize::MAX);
        selected(editor, TERM)?;
        if editor.document().name != "East.log"
            || editor.document().buffer.text()[..editor.cursor_position() as usize]
                .lines()
                .count()
                != 10
        {
            return Err("Folder scan moved the selected draft match".into());
        }
        eprintln!("PASS folder completion kept the selected draft match");
        Ok(true)
    }

    pub(in crate::editor::visual_qa) fn check_slow_search(
        &mut self,
        editor: &mut Editor,
    ) -> Result<bool, String> {
        let (_, waiting, count, running) = editor.qa_search();
        if !editor.pending.is_empty() {
            return Ok(false);
        }
        let description = |editor: &Editor| {
            editor
                .ui
                .focused_field()
                .map(|(_, s)| s)
                .unwrap_or_default()
        };
        match self.review_step {
            0..=1 | 3..=5 if waiting => return Ok(false),
            0..=1 | 3..=5 if !running || count != OPEN => {
                return Err(format!(
                    "Expected {OPEN} live results during a stalled scan, got {count} at step {}",
                    self.review_step
                ));
            }
            0 => {
                editor.move_palette(9);
                // Leave a partial row above the visible results. Merely
                // keeping the selection in view would snap this back to 64.
                editor.ui.qa_palette_scroll(Some(77.));
            }
            1 => {
                if self.issued_at.elapsed() < Duration::from_millis(460) {
                    return Ok(false);
                }
                let field = description(editor);
                if !field.contains("Reading files")
                    || !field.contains("10 of 12")
                    || !field.contains("Route 10")
                {
                    return Err(format!(
                        "Missing progress or selection in the focused field: {field}"
                    ));
                }
                capture_client(&mut editor.ui.window, &self.capture)?;
                self.held_reads
                    .pop()
                    .unwrap()
                    .send(())
                    .map_err(|e| e.to_string())?;
            }
            2 => {
                if running {
                    return Ok(false);
                }
                let field = description(editor);
                let y = editor.ui.qa_palette_scroll(None);
                if count != OPEN + CLOSED
                    || y != 77.
                    || !editor.ui.qa_picker_row(9)
                    || !field.contains("10 of 21")
                    || !field.contains("Route 10")
                    || field.contains("Reading files")
                {
                    return Err(format!(
                        "File completion shifted the live result at {y}: {field}"
                    ));
                }
                eprintln!(
                    "PASS late file results retained row 10, scroll offset {y}, focus and accessible selection"
                );
                self.held_reads.push(editor.qa_hold_file_reads());
                query(editor, "overnight dispatch", false);
            }
            3 => {
                self.held_reads.push(editor.qa_hold_file_reads());
                query(editor, "east depot", false);
            }
            4 => {
                query(editor, "overnight", false);
            }
            5 => {
                if !editor.qa_files_deferred() {
                    return Err("Allowed a third simultaneous disk read".into());
                }
                editor.move_palette(8);
                editor.pick_palette(usize::MAX);
                selected(editor, TERM)?;
                if editor.document().buffer.text()[..editor.cursor_position() as usize]
                    .lines()
                    .count()
                    != 9
                {
                    return Err("Could not open local match while disk workers were busy".into());
                }
                // A queued Down beyond the local prefix must wait for
                // the thirteenth row, never wrap to the first draft hit.
                query(editor, "overnight", false);
                editor.move_palette(OPEN as i32);
                editor.pick_palette(usize::MAX);
                self.issued_at = Instant::now();
            }
            6 => {
                if self.issued_at.elapsed() < Duration::from_millis(260) {
                    return Ok(false);
                }
                if !running
                    || !waiting
                    || !editor.qa_files_deferred()
                    || !editor.ui.palette_input.has_focus()
                {
                    return Err(
                        "A queued Return selected a temporary result or lost its worker".into(),
                    );
                }
                self.held_reads.clear();
            }
            7 => {
                if running || waiting || editor.ui.palette_input.visible_r() {
                    return Ok(false);
                }
                selected(editor, TERM)?;
                if editor.document().name != "West.log" || editor.cursor_position() != 0 {
                    return Err("A stale search displaced the first folder result".into());
                }
                eprintln!(
                    "PASS two blocked reads, live navigation, supersession and deferred disk selection"
                );
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }
}
