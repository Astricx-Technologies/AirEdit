use super::{Action, Editor, Run, native};
use crate::large::PAGE_BYTES;
use fltk::prelude::{DisplayExt, InputExt, WidgetExt};
use std::io::{self, Write};

const ID: &str = "AER-4087";
const FIRST: u64 = 2 * PAGE_BYTES - 3;
const SECOND: u64 = 9 * PAGE_BYTES + 47;
const SHORT: u64 = 12 * PAGE_BYTES;

impl Run {
    pub(super) fn open_long_find(&mut self, editor: &mut Editor) -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("route-audit.log");
        let mut out = std::fs::File::create(&path)?;
        let mut record = r#"{"batch":"December","routes":["#.to_owned();
        for offset in [FIRST, SECOND] {
            let pad = offset as usize - record.len() - 1;
            record.push_str(&"\"AER-3201\",".repeat(pad / 11));
            record.push_str(&" ".repeat(pad % 11));
            record.push('"');
            assert_eq!(record.len() as u64, offset);
            record.push_str(ID);
            record.push_str("\",");
        }
        let remaining = SHORT as usize - record.len() - 4;
        record.pop();
        record.push(' ');
        record.push_str(&",\"AER-3400\"".repeat(remaining / 11));
        record.push_str(&" ".repeat(remaining % 11));
        record.push_str("]}\r\n");
        assert_eq!(record.len() as u64, SHORT);
        out.write_all(record.as_bytes())?;
        let mut chunk = String::new();
        for i in 0..8192 {
            let event = [
                "Manifest received",
                "Route confirmed",
                "Parcel scanned",
                "Transfer complete",
            ][i % 4];
            let route = if i == 11 { 4087 } else { 3100 + (i / 4) % 710 };
            let row = format!(
                "09:{:02}:{:02}.{:03}    INFO    AER-{route:04}    {event:<24}    batch={:04}",
                i / 240,
                i / 4 % 60,
                i % 4 * 250,
                i / 4 + 1
            );
            chunk.push_str(&format!("{row:<126}\r\n"));
        }
        let filler = chunk.replace(ID, "AER-3200");
        for _ in 0..32 {
            out.write_all(filler.as_bytes())?;
        }
        out.write_all(chunk.as_bytes())?;
        drop(out);
        editor.set_theme(self.theme);
        self.scratch = Some(temp);
        editor.open(path);
        self.schedule_tick(editor);
        Ok(())
    }

    pub(super) fn check_long_find(&mut self, editor: &mut Editor) -> Result<bool, String> {
        editor.update();
        let (selected, busy) = editor.large_state.qa_search();
        if busy || editor.document().large.is_none() || editor.ui.check_strip()? {
            return Ok(false);
        }
        let check = |index: u64, expected: u64| -> Result<(), String> {
            let doc = editor.document();
            let page = doc.large.as_ref().unwrap();
            let span = editor.selection().ok_or("No selected text")?;
            let disk = page.disk_offset(span.start);
            if selected != Some(index)
                || disk != expected
                || doc.buffer.range(span.clone()) != ID
                || doc.dirty()
            {
                return Err(format!(
                    "Expected {index} at {expected}, got {selected:?} at {disk} on page {} with selection {span:?}",
                    page.index
                ));
            }
            editor.ui.qa_find_count(&format!("{} of 3", index + 1))?;
            if !editor.ui.qa_notice().is_empty() {
                return Err(format!("Stale notice: {}", editor.ui.qa_notice()));
            }
            native::render(&editor.ui.window)?;
            if index == 2 {
                let pane = &editor.ui.editor;
                let (_, y) = pane.position_to_xy(span.start);
                if !(pane.h() / 3..=pane.h() * 2 / 3).contains(&(y - pane.y())) {
                    return Err(format!(
                        "Jump left the target at y={} of {} without surrounding rows",
                        y - pane.y(),
                        pane.h()
                    ));
                }
            }
            editor.ui.qa_visible_find_match(span)?;
            eprintln!(
                "PASS full match {} selected and visible at byte {disk} on page {}",
                index + 1,
                page.index + 1
            );
            Ok(())
        };
        let short = SHORT + 32 * 1024 * 1024 + 11 * 128 + 24;
        match self.review_step {
            0 => {
                editor.action(Action::Find);
                editor.action(Action::Regex);
                editor.ui.find.set_value("unknown.*row");
                editor.refresh_find(true);
                editor.action(Action::NextMatch);
            }
            1 => {
                editor.ui.qa_find_count("Incomplete")?;
                if !editor.ui.qa_notice().starts_with("1 line skipped") {
                    return Err("Missing long line notice".into());
                }
                editor.ui.find.set_value("AER-4087.*");
                editor.refresh_find(true);
                editor.action(Action::NextMatch);
            }
            2 => {
                editor.ui.qa_find_count("1 of 1 · Partial")?;
                super::capture_client(
                    &mut editor.ui.window,
                    &self.capture.with_extension("partial.png"),
                )?;
                eprintln!(
                    "PASS unbounded regex reports incomplete search with and without other hits"
                );
                editor.action(Action::Regex);
                editor.ui.find.set_value(ID);
                editor.refresh_find(true);
                self.issued_at = std::time::Instant::now();
                editor.action(Action::NextMatch);
            }
            3 => {
                check(2, short)?;
                eprintln!(
                    "35.25 MiB literal search count and client view after {:.2} ms",
                    self.issued_at.elapsed().as_secs_f64() * 1000.
                );
                editor.action(Action::NextMatch);
            }
            4 => {
                check(0, FIRST)?;
                super::capture_client(
                    &mut editor.ui.window,
                    &self.capture.with_extension("crossing.png"),
                )?;
                editor.action(Action::NextMatch);
            }
            5 => {
                check(1, SECOND)?;
                editor.action(Action::PreviousMatch);
            }
            6 => {
                check(0, FIRST)?;
                editor.action(Action::PreviousMatch);
            }
            7 => {
                check(2, short)?;
                super::capture_client(&mut editor.ui.window, &self.capture)?;
                eprintln!("PASS forward and backward across a long record");
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }
}
