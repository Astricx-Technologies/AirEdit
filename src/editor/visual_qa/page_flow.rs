use super::{Action, Editor, Run};
use crate::files::{Encoding, LineEnding};
use fltk::prelude::WidgetExt;
use std::io::{self, Write};

const WORD: &str = "東京";
const PREFIX: &str = "दिल्ली ";
const ROW: i32 = 1540;

impl Run {
    pub(super) fn open_page_fixture(&mut self, editor: &mut Editor) -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        if self.state == "page-boundary" {
            let path = temp.path().join("transfers.log");
            let mut out = std::fs::File::create(&path)?;
            // Each nominal page ends on CR, the next starts on LF.
            // The last byte must stay with its preceding line.
            out.write_all(b"\n")?;
            let mut chunk = String::new();
            for i in 0..2048 {
                let message = match i % 4 {
                    0 => "Checking manifest",
                    1 => "Reading destination",
                    2 => "Transferring records",
                    _ => "Transfer complete",
                };
                let row = format!(
                    "09:{:02}:{:02}.{:03}    INFO    archive    {message:<26}   batch={:04}",
                    i / 60,
                    i % 60,
                    i % 1000,
                    i / 4 + 1
                );
                chunk.push_str(&format!("{row:<94}\r\n"));
            }
            assert_eq!(chunk.len(), crate::large::PAGE_BYTES as usize);
            // End the first chunk with a UTF-8 scalar across the boundary.
            // Later boundaries split CRLF instead.
            out.write_all(&chunk.as_bytes()[..chunk.len() - "雪".len()])?;
            out.write_all("雪".as_bytes())?;
            for _ in 1..176 {
                out.write_all(chunk.as_bytes())?;
            }
            drop(out);
            self.scratch = Some(temp);
            editor.set_theme(self.theme);
            editor.open(path);
            self.schedule_tick(editor);
            return Ok(());
        }
        if matches!(
            self.state.as_str(),
            "page-preview" | "page-find" | "page-find-small"
        ) {
            let path = temp.path().join("dispatch.log");
            let mut out = std::fs::File::create(&path)?;
            let mut chunk = String::with_capacity(1024 * 1024);
            for i in 0..8192 {
                let event = [
                    "INFO   dispatch    Queued shipment for pickup",
                    "INFO   inventory   Reserved stock",
                    "INFO   routing     Assigned regional carrier",
                    "INFO   warehouse   Packed and labeled",
                    "INFO   manifest    Added parcel to manifest",
                    "INFO   tracking    Notified customer",
                    "INFO   billing     Invoice created",
                    "INFO   dispatch    Released shipment",
                ][i % 8];
                let row = format!(
                    "2026-12-24 09:{:02}:{:02}.{:03}   {event:<52}   order=AE-{}",
                    i / 600,
                    i / 10 % 60,
                    i % 10 * 100,
                    48020 + i / 8
                );
                chunk.push_str(&format!("{row:<126}\r\n"));
            }
            for _ in 0..129 {
                out.write_all(chunk.as_bytes())?;
            }
            drop(out);
            editor.set_theme(self.theme);
            self.scratch = Some(temp);
            editor.open(path);
            self.schedule_tick(editor);
            return Ok(());
        }
        let path = temp.path().join("logs.txt");
        let mut out = std::fs::File::create(&path)?;
        out.write_all(b"\xef\xbb\xbf")?;
        let mut line = format!("{PREFIX}{WORD} server ready ");
        line.push_str(&".".repeat(126 - line.len()));
        line.push_str("\r\n");
        let chunk = line.repeat(8192);
        for _ in 0..33 {
            out.write_all(chunk.as_bytes())?;
        }
        drop(out);
        self.scratch = Some(temp);
        editor.set_theme(self.theme);
        editor.open(path);
        self.schedule_tick(editor);
        Ok(())
    }

    fn check_page_boundary(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.document().large.is_none()
            || editor.large_state.qa_page_motion() != (None, None)
            || editor.ui.check_strip()?
        {
            return Ok(false);
        }
        let page = editor.document().large.as_ref().unwrap();
        match self.review_step {
            0 => editor.action(Action::LargeEnd),
            1 => {
                let end = 176 * crate::large::PAGE_BYTES + 1;
                super::capture_client(&mut editor.ui.window.clone(), &self.capture)?;
                if page.index != 175
                    || page.end != end
                    || page.disk_offset(editor.cursor_position()) != end
                    || editor.ui.qa_page_arrows() != (true, false)
                    || !editor
                        .document()
                        .buffer
                        .text()
                        .contains("Transfer complete")
                {
                    return Err(format!(
                        "End landed on page {} with {} displayed bytes at {}..{}",
                        page.index + 1,
                        editor.document().buffer.len(),
                        page.start,
                        page.end
                    ));
                }
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                editor
                    .ui
                    .qa_page_status("Page 176 of 176  ·  Byte 34,603,009")?;
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                super::super::accessibility::qa_label(
                    editor,
                    "transfers.log, read only, page 176 of 176",
                )?;
                editor.action(Action::LargeNext);
                if editor.large_state.qa_page_motion() != (None, None) {
                    return Err("Next moved past the last record".into());
                }
                editor.action(Action::LargePrevious);
            }
            2 => {
                if page.index != 174 || editor.ui.qa_page_arrows() != (true, true) {
                    return Err("Previous did not return to the preceding records".into());
                }
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                super::super::accessibility::qa_label(
                    editor,
                    "transfers.log, read only, page 175 of 176",
                )?;
                editor.action(Action::LargeNext);
            }
            3 => {
                if page.index != 175
                    || editor.ui.qa_page_arrows() != (true, false)
                    || editor.cursor_position() != 0
                {
                    return Err("Next did not return to the final readable page".into());
                }
                eprintln!("PASS End, Previous, Next and byte count at a split final CRLF");
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                {
                    let at = page.start;
                    Self::byte_prompt(editor, at, Some("393,216"))?;
                }
                #[cfg(not(all(target_os = "macos", feature = "desktop-qa")))]
                return Ok(true);
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            4 => {
                // The LF maps to the beginning of its CRLF on page two.
                let at = page.disk_offset(editor.cursor_position());
                if page.index != 1 || at != 393_215 || editor.ui.qa_page_arrows() != (true, true) {
                    return Err(format!(
                        "Jump inside a CRLF landed on page {} at {at}",
                        page.index + 1
                    ));
                }
                editor.ui.qa_page_status("Page 2 of 176  ·  Byte 393,215")?;
                Self::byte_prompt(editor, at, Some("196608"))?;
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            5 => {
                // The last UTF-8 byte belongs to the character on page one.
                let pos = editor.cursor_position();
                if page.index != 0
                    || page.disk_offset(pos) != 196_606
                    || editor.document().buffer.range(pos..pos + 3) != "雪"
                    || editor.ui.qa_page_arrows() != (false, true)
                {
                    return Err(format!(
                        "Jump inside a scalar landed on page {} at {}",
                        page.index + 1,
                        page.disk_offset(pos)
                    ));
                }
                editor.ui.qa_page_status("Page 1 of 176  ·  Byte 196,606")?;
                eprintln!("PASS Go to Byte landed at the start of both split CRLF and UTF-8 text");
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }

    pub(super) fn check_page_caret(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.state == "page-boundary" {
            return self.check_page_boundary(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state.starts_with("page-find") {
            return self.check_page_find(editor);
        }
        let background = self.state == "page-tab";
        let start = ROW * 127 + PREFIX.len() as i32;
        let end = start + WORD.len() as i32;
        match self.review_step {
            0 if editor.document().large.is_some() => {
                editor.action(Action::LargeNext);
                if self.state == "page-preview" {
                    let (read, target) = editor.large_state.qa_page_motion();
                    if read.is_none()
                        || target != Some(1)
                        || editor.ui.qa_page_arrows() != (true, true)
                    {
                        return Err("First page did not allow an immediate reversal".into());
                    }
                    editor.action(Action::LargePrevious);
                    if editor.large_state.qa_page_motion() != (read, None)
                        || editor.ui.qa_page_arrows() != (false, true)
                        || !editor.ui.qa_notice().is_empty()
                    {
                        return Err("Reversing left stale page controls".into());
                    }
                    for index in 1..=6 {
                        editor.action(Action::LargeNext);
                        if editor.large_state.qa_page_motion() != (read, Some(index)) {
                            return Err(
                                "Repeated Next lost a turn or started a duplicate read".into()
                            );
                        }
                    }
                    editor.action(Action::LargePrevious);
                    self.review_step = 6;
                    return Ok(false);
                }
                self.review_step = 1;
            }
            6 if editor.large_state.qa_page_motion() == (None, None) => {
                if editor.document().large.as_ref().map(|p| p.index) != Some(5) {
                    return Err("Rapid page turns did not reach the final requested page".into());
                }
                for _ in 0..4 {
                    editor.action(Action::LargePrevious);
                }
                self.review_step = 1;
                eprintln!(
                    "PASS rapid page turns kept one read, respected reversals and skipped intermediate pages"
                );
            }
            1 if editor
                .document()
                .large
                .as_ref()
                .is_some_and(|p| p.index == 1) =>
            {
                if self.state == "page-preview" {
                    if !editor
                        .ui
                        .qa_page_controls("Page 2 of 688  ·  Byte 196,608", true)
                    {
                        return Err(
                            "Missing page count, page format or edit-page toolbar target".into(),
                        );
                    }
                    editor.move_cursor(9 * 127);
                    self.review_step = 3;
                    return Ok(false);
                }
                if !editor
                    .ui
                    .qa_page_controls("Page 2 of 177  ·  Byte 196,608", false)
                {
                    return Err("Missing full-file control, page count or CRLF status".into());
                }
                let doc = editor.document();
                if doc.format.encoding != Encoding::Utf8Bom
                    || doc.format.line_ending != LineEnding::CrLf
                    || doc.format.mixed
                {
                    return Err("Page lost its BOM or CRLF format".into());
                }
                // The page starts one byte before CRLF in the preceding record.
                let local = (ROW - 1536) * 127 + 2 + PREFIX.len() as i32;
                let range = local..local + WORD.len() as i32;
                if doc.buffer.range(range.clone()) != WORD {
                    return Err("Expected multibyte marker on the second page".into());
                }
                editor.select(range.clone());
                editor.move_cursor(range.start);
                editor.action(Action::EditLargePage);
                if editor.selection() != Some(range.clone())
                    || editor.cursor_position() != range.start
                    || !editor.page_edits.contains_key(&editor.document().id)
                {
                    return Err("Page draft lost its selection or caret".into());
                }
                editor.close(editor.active);
                editor.action(if background {
                    Action::CompareFile
                } else {
                    Action::EditLargeFile
                });
                // Change the caret after the read starts. The final position wins.
                editor.select(range.clone());
                editor.move_cursor(range.end);
                if background {
                    editor.open_draft("Notes.txt".into(), "Leave this tab active.\n");
                }
                self.review_step = 2;
            }
            3 => {
                if editor.ui.check_strip()? {
                    return Ok(false);
                }
                fltk::app::flush();
                super::capture_client(&mut editor.ui.window, &self.capture)?;
                editor.ui.qa_edit_page();
                self.review_step = 4;
            }
            4 if editor.page_edits.contains_key(&editor.document().id) => {
                if editor.cursor_position() != 9 * 127
                    || editor.document().name != "Page 2 · dispatch.log"
                {
                    return Err("Edit Page did not keep the active record".into());
                }
                eprintln!("PASS 129 MiB page count, line endings and Edit Page action");
                return Ok(true);
            }
            2 if editor.pending.is_empty() => {
                if background {
                    if editor.document().name != "Notes.txt" || editor.ui.palette_input.has_focus()
                    {
                        return Err("A background Compare load interrupted the active tab".into());
                    }
                    eprintln!("PASS inactive paged Compare left the current tab and focus alone");
                    let index = editor
                        .documents
                        .iter()
                        .position(|doc| doc.name == "logs.txt")
                        .ok_or("Missing full file")?;
                    editor.activate(index);
                }
                if editor.document().large.is_some()
                    || editor.cursor_position() != end
                    || editor.selection() != Some(start..end)
                    || editor.document().buffer.range(start..end) != WORD
                {
                    return Err(format!(
                        "Expected {start}..{end}, found {:?} caret {}",
                        editor.selection(),
                        editor.cursor_position()
                    ));
                }
                editor.document().buffer.replace(start..end, "changed");
                editor.action(Action::Undo);
                if editor.document().buffer.range(start..end) != WORD {
                    return Err("Undo lost multibyte text".into());
                }
                // Outgrow the edit gap, including the space recovered by
                // compacting 270,336 CRLF pairs. Exercise native reallocation.
                let paste = "दिल्ली 東京\n".repeat(24_576);
                let len = editor.document().buffer.len();
                let after = start + paste.len() as i32;
                editor.document().buffer.replace(start..start, &paste);
                for action in [Action::Undo, Action::Redo, Action::Undo] {
                    let redo = matches!(action, Action::Redo);
                    editor.action(action);
                    let at = if redo { after } else { start };
                    let buffer = &editor.document().buffer;
                    if buffer.len() != len + at - start
                        || buffer.range(at..at + WORD.len() as i32) != WORD
                        || (redo && buffer.range(start..after) != paste)
                    {
                        return Err("Reallocating the edit gap damaged text or Undo".into());
                    }
                }
                eprintln!("PASS growing the imported buffer, multilingual paste, undo and redo");
                // Move the first byte of a Japanese character to the end of
                // a block. No UTF-8, BOM, or newline bytes may change.
                let pad = ".".repeat((65535 - start % 65536) as usize);
                editor.document().buffer.replace(start..start, &pad);
                let now = std::time::Instant::now();
                editor.action(Action::Save);
                eprintln!(
                    "Save 33 MiB CRLF first UI turn {:.2} ms",
                    now.elapsed().as_secs_f64() * 1000.
                );
                if editor.saves.is_empty() {
                    return Err("Expected a background CRLF save".into());
                }
                self.review_step = 5;
                self.issued_at = now;
            }
            5 if editor.saves.is_empty() => {
                let pad = ".".repeat((65535 - start % 65536) as usize);
                eprintln!(
                    "Save 33 MiB CRLF observed completion {:.2} ms",
                    self.issued_at.elapsed().as_secs_f64() * 1000.
                );
                if editor.document().dirty() {
                    return Err("Multilingual save left the file dirty".into());
                }
                let path = self.scratch.as_ref().unwrap().path().join("logs.txt");
                let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                let mut row = format!("{PREFIX}{WORD} server ready ");
                row.push_str(&".".repeat(126 - row.len()));
                row.push_str("\r\n");
                let mut expected = format!("\u{feff}{}", row.repeat(33 * 8192));
                expected.insert_str(3 + ROW as usize * 128 + PREFIX.len(), &pad);
                if bytes != expected.as_bytes() {
                    return Err("UTF-8 BOM, CRLF, or block boundary changed on disk".into());
                }
                eprintln!("PASS byte-exact 33 MiB UTF-8 BOM and CRLF save");
                eprintln!(
                    "PASS page draft and 33 MiB editor retained BOM/CRLF offsets, selection, caret, and undo. Background {background}"
                );
                return Ok(true);
            }
            _ => {}
        }
        Ok(false)
    }
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
impl Run {
    fn byte_prompt(
        editor: &mut Editor,
        offset: u64,
        entry: Option<&'static str>,
    ) -> Result<(), String> {
        use fltk::{app, input::Input, prelude::*};
        use std::{cell::RefCell, rc::Rc};
        let result = Rc::new(RefCell::new(None));
        let record = result.clone();
        super::when_modal_ready(0.04, app::modal, move |mut window| {
            let attempt = (|| {
                let field = (0..window.children())
                    .filter_map(|i| window.child(i))
                    .find(|w| w.tooltip().as_deref() == Some("Byte offset"))
                    .ok_or("Missing byte offset input")?;
                // SAFETY: Ui::text_prompt creates the labeled widget as an Input.
                let mut input = unsafe { Input::from_widget_ptr(field.as_widget_ptr()) };
                if input.value() != offset.to_string() {
                    return Err(format!(
                        "Go to Byte showed {} instead of {offset}",
                        input.value()
                    ));
                }
                if let Some(value) = entry {
                    input.set_value(value);
                    let mut button = (0..window.children())
                        .filter_map(|i| window.child(i))
                        .find(|w| w.label() == "Go")
                        .ok_or("Missing Go button")?;
                    button.do_callback();
                } else {
                    window.do_callback();
                }
                Ok::<_, String>(())
            })();
            if attempt.is_err() {
                window.do_callback();
            }
            record.replace(Some(attempt));
        });
        editor.action(Action::GoToLine);
        result.take().ok_or("Byte prompt never appeared")?
    }

    fn check_page_find(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use fltk::prelude::InputExt;
        use std::time::Instant;
        const TOTAL: u64 = 129 * 8192;
        const NEEDLE: &str = "2026-12-24";
        editor.update();
        let check = |editor: &Editor, index: u64| {
            let page = editor.document().large.as_ref().ok_or("Missing page")?;
            let doc = editor.document();
            let span = editor
                .selection()
                .ok_or_else(|| format!("No selection on page {} for {index}", page.index))?;
            if editor.large_state.qa_search().0 != Some(index)
                || page.disk_offset(span.start) != index * 128
                || span.start != editor.cursor_position()
                || doc.buffer.range(span.clone()) != NEEDLE
                || doc.dirty()
            {
                return Err(format!(
                    "Expected match {index} on disk at {}, selection {span:?}, offset {}, cursor {}, actual {:?}",
                    index * 128,
                    page.disk_offset(span.start),
                    editor.cursor_position(),
                    editor.large_state.qa_search()
                ));
            }
            Ok(())
        };
        let (selection, busy) = editor.large_state.qa_search();
        if busy {
            if self.review_step == 1 && !self.switched_commit && selection == Some(0) {
                check(editor, 0)?;
                super::native::render(&editor.ui.window)?;
                eprintln!(
                    "First paged Find selection through client image {:.3} ms",
                    self.issued_at.elapsed().as_secs_f64() * 1000.
                );
                editor.action(Action::NextMatch);
                self.switched_commit = true;
            }
            return Ok(false);
        }
        match self.review_step {
            0 if editor.document().large.is_none() || editor.ui.check_strip()? => return Ok(false),
            0 => {
                editor.action(Action::Find);
                editor.ui.find.set_value("cancelled-query");
                editor.action(Action::NextMatch);
                editor.ui.find.set_value(NEEDLE);
                editor.refresh_find(true);
                self.issued_at = Instant::now();
                editor.action(Action::NextMatch);
            }
            1 => {
                eprintln!(
                    "Full paged Find count observed after {:.3} ms",
                    self.issued_at.elapsed().as_secs_f64() * 1000.
                );
                if self.switched_commit {
                    check(editor, 1)?;
                    editor.action(Action::PreviousMatch);
                    eprintln!("PASS paged preview retained navigation");
                }
                check(editor, 0)?;
                let retained = editor.large_state.qa_find_bytes();
                if retained == 0 || retained > 128 * 1024 {
                    return Err(format!(
                        "Unexpected memory for retained hit ranges and checkpoints: {retained}"
                    ));
                }
                eprintln!("Paged Find retained ranges and checkpoints {retained} bytes");
                editor.ui.qa_find_count("1 of 1,056,768")?;
                self.issued_at = Instant::now();
                editor.action(Action::PreviousMatch);
            }
            2 => {
                check(editor, TOTAL - 1)?;
                editor.ui.qa_find_count("1,056,768 of 1,056,768")?;
                super::capture_client(&mut editor.ui.window, &self.capture)?;
                eprintln!(
                    "Paged backwards wrap through capture {:.3} ms",
                    self.issued_at.elapsed().as_secs_f64() * 1000.
                );
                // Queue another movement before the reader has produced its window.
                editor.action(Action::NextMatch);
                editor.action(Action::NextMatch);
            }
            3 => {
                check(editor, 1)?;
                editor.action(Action::PreviousMatch);
                check(editor, 0)?;
                editor.action(Action::PreviousMatch);
                // Reverse before the worker can return. A late hit must not
                // change the selection or leave the counter on Searching.
                editor.action(Action::NextMatch);
            }
            4 => {
                check(editor, 0)?;
                editor.ui.qa_find_count("1 of 1,056,768")?;
                editor.action(Action::HideFind);
                editor.unselect();
                // Last record on the first page, each CRLF removes one byte.
                editor.move_cursor(1535 * 127);
                editor.action(Action::Find);
                editor.ui.find.set_value(NEEDLE);
                editor.action(Action::NextMatch);
            }
            5 => {
                check(editor, 1535)?;
                editor.action(Action::NextMatch);
                editor.action(Action::PreviousMatch);
                check(editor, 1535)?;
            }
            6 => {
                check(editor, 1535)?;
                if !editor.ui.qa_notice().is_empty() {
                    return Err(format!(
                        "Stale message after reversal: {}",
                        editor.ui.qa_notice()
                    ));
                }
                editor.action(Action::NextMatch);
            }
            7 => {
                check(editor, 1536)?;
                editor.action(Action::PreviousMatch);
                editor.action(Action::HideFind);
            }
            8 => {
                let page = editor
                    .document()
                    .large
                    .as_ref()
                    .ok_or("Lost page on Escape")?;
                if page.index != 1 || editor.ui.find_open() || selection.is_some() {
                    return Err("Stale page after Escape".into());
                }
                editor.action(Action::Find);
                editor.ui.find.set_value("order=AE-");
                editor.action(Action::NextMatch);
            }
            9 | 10 => {
                // A hidden FLTK window can accept a logical resize while
                // the Cocoa view still has the previous bounds. Verify both
                // before judging visibility or writing the compact capture.
                const COMPACT: (i32, i32) = (790, 540);
                let expected = if self.review_step == 9 {
                    (1180, 740)
                } else {
                    COMPACT
                };
                let window = &editor.ui.window;
                let native_size = super::native::native(window)?
                    .contentView()
                    .ok_or("Missing paged Find client")?
                    .bounds()
                    .size;
                let client = (
                    native_size.width.round() as i32,
                    native_size.height.round() as i32,
                );
                let logical = (window.w(), window.h());
                if client != expected || logical != expected || editor.ui.resized() {
                    if self.review_step == 10 && self.issued_at.elapsed().as_secs_f32() < 1.0 {
                        return Ok(false);
                    }
                    return Err(format!(
                        "Paged Find expected {expected:?}, got Cocoa {client:?} and toolkit {logical:?}"
                    ));
                }
                let span = editor.selection().ok_or("Missing order selection")?;
                if editor.document().buffer.range(span.clone()) != "order=AE-"
                    || selection != Some(1536)
                {
                    return Err(format!("Wrong order {selection:?}"));
                }
                editor.ui.qa_find_count("1,537 of 1,056,768")?;
                let offset = 1536 * 128 + span.start as u64;
                editor.ui.qa_page_status(&format!(
                    "Page 2 of 688  ·  Byte {}",
                    super::super::find::ordinal(offset)
                ))?;
                super::native::render(&editor.ui.window)?;
                // Include the five-digit order number following the matched prefix.
                editor.ui.qa_visible_find_match(span.start..span.end + 5)?;
                if self.review_step == 9 {
                    self.issued_at = Instant::now();
                    super::window_flow::resize_to(&editor.ui.window, COMPACT, None);
                    self.review_step += 1;
                    return Ok(false);
                }
                eprintln!("PASS paged Find client and layout at 1180 x 740 and 790 x 540");
                eprintln!(
                    "PASS top-row order remains visible under Find at standard and compact widths"
                );
                if self.state == "page-find-small" {
                    super::capture_client(&mut editor.ui.window, &self.capture)?;
                }
                // Cancel and an out-of-range offset must preserve the cursor
                // and the search index so Previous can still cross a page.
                for entry in [None, Some("135,266,305")] {
                    Self::byte_prompt(editor, offset, entry)?;
                    if editor.selection() != Some(span.clone())
                        || editor.large_state.qa_search() != (Some(1536), false)
                    {
                        return Err("Go to Byte lost the current Find selection".into());
                    }
                    editor.ui.qa_find_count("1,537 of 1,056,768")?;
                }
                eprintln!(
                    "PASS Go to Byte showed the caret and preserved Find on cancel and invalid input"
                );
                // The preceding hit is outside this page. It is on the
                // last row of the preceding page, horizontally scrolled.
                editor.action(Action::PreviousMatch);
            }
            11 => {
                let span = editor.selection().ok_or("Missing preceding order")?;
                if selection != Some(1535)
                    || editor.document().buffer.range(span.clone()) != "order=AE-"
                {
                    return Err("Page navigation lost order field".into());
                }
                super::native::render(&editor.ui.window)?;
                editor.ui.qa_visible_find_match(span.start..span.end + 5)?;
                eprintln!("PASS bottom-row order remains visible after page jump");
                let offset = editor
                    .document()
                    .large
                    .as_ref()
                    .unwrap()
                    .disk_offset(span.start);
                Self::byte_prompt(editor, offset, Some("1,280"))?;
                editor.update();
                if editor.cursor_position() != 1270 || editor.selection().is_some() {
                    return Err("Go to Byte lost the CRLF-adjusted position".into());
                }
                editor.ui.qa_page_status("Page 1 of 688  ·  Byte 1,280")?;
                eprintln!("PASS grouped offset selected the requested CRLF record");
                eprintln!(
                    "PASS 129 MiB paged Find, millionth match, rapid reversal, CRLF offsets, page boundary and Escape"
                );
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }
}
