//! Actual palette input, asynchronous workers and selection in a disposable workspace.
use super::*;
mod delay;
use crate::{files, history};
use std::fs;

const NAME: &str = "Daily report.txt";
const NEEDLE: &str = "Routed_東京";

fn query(editor: &mut Editor, text: &str, enter: bool) {
    editor.search_all();
    editor.ui.palette_input.set_value(text);
    editor.refresh_palette(true);
    if enter {
        editor.pick_palette(usize::MAX);
    }
}

fn selected(editor: &Editor, expected: &str) -> Result<(), String> {
    let selection = editor.selection();
    let value = selection.clone().map(|r| editor.document().buffer.range(r));
    if value.as_deref() != Some(expected)
        || !editor.ui.editor.has_focus()
        || selection.map(|s| s.start) != Some(editor.cursor_position())
    {
        return Err(format!(
            "Expected {expected} in {}, got {value:?} at {} with focus {}",
            editor.document().name,
            editor.cursor_position(),
            editor.ui.editor.has_focus()
        ));
    }
    Ok(())
}

impl Run {
    pub(super) fn setup_locations(&mut self, editor: &mut Editor) -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let storage = Storage::open_in(root.join("state"))?;
        let path = root.join("Routes.txt");
        fs::write(&path, "Saved version\n\t  मुंबई  Archive_東京\n")?;
        let saved = files::load(&path, None)?;
        history::capture(
            &storage.history_dir(),
            &path,
            &saved.stamp,
            saved.format.encoding,
        )?;
        fs::write(&path, "\u{feff}Current routes\r\n\t  मुंबई  Fresh_東京\r\n")?;
        fs::write(root.join("Rerouted.txt"), "Before\n\t  Old_東京\n")?;
        self.scratch = Some(dir);
        editor.root = Some(root);
        editor.storage = Some(storage);
        editor.new_private();
        editor.document().buffer.replace(0..0, NEEDLE);
        let row = "Transit update • Montréal → 東京 • en route\n";
        let mut text = row.repeat((16 << 20) / row.len());
        text.push_str("\t   ग्राहक tracking  Routed_東京  delivered\n");
        if !editor.open_draft(NAME.into(), &text) {
            return Err(io::Error::other("Could not open a 16 MiB search draft"));
        }
        // Supersede a live copy after its first turn. The Return on that
        // query and the remaining timeout must not activate anything.
        query(editor, "open:Montréal", true);
        let old = editor.qa_search().0;
        editor.begin_search(old);
        if !editor.qa_search().3 {
            return Err(io::Error::other("Live snapshot did not yield"));
        }
        editor.ui.palette_input.set_value("open:routed_東京");
        editor.refresh_palette(true);
        editor.begin_search(old);
        if editor.qa_search().3 {
            return Err(io::Error::other("Cancelled search resumed"));
        }
        Ok(())
    }

    pub(super) fn check_locations(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let (_, waiting, count, _) = editor.qa_search();
        if waiting || !editor.pending.is_empty() {
            return Ok(false);
        }
        match self.review_step {
            0 => {
                if count != 1 || !editor.ui.palette_input.visible_r() {
                    return Err(format!("Expected one public match, got {count}"));
                }
                editor.pick_palette(usize::MAX);
                selected(editor, NEEDLE)?;
                if editor.document().name != NAME || editor.cursor_position() < 15 << 20 {
                    return Err("Search left the large draft or revealed private text".into());
                }
                eprintln!(
                    "PASS 16 MiB live UTF-8 draft, cancellation, private exclusion and selection after {:.2} ms",
                    self.issued_at.elapsed().as_secs_f64() * 1000.
                );
                query(editor, "open:routed_東京", false);
            }
            1 => {
                // Even a change after the match invalidates the revision.
                let end = editor.document().buffer.len();
                editor.document().buffer.replace(end..end, "new");
                editor.pick_palette(usize::MAX);
                if editor.selection().is_some() || editor.ui.palette_input.visible_r() {
                    return Err("Changed draft accepted an obsolete range".into());
                }
                query(editor, "folder:Old_東京", false);
            }
            2 => {
                let path = self.scratch.as_ref().unwrap().path().join("Rerouted.txt");
                fs::write(path, "After\n\t  Changed_東京\n").map_err(|e| e.to_string())?;
                editor.pick_palette(usize::MAX);
            }
            3 => {
                if editor.document().name != "Rerouted.txt" || editor.selection().is_some() {
                    return Err("Changed file accepted an obsolete range".into());
                }
                query(editor, "folder:Fresh_東京", true);
            }
            4 => {
                selected(editor, "Fresh_東京")?;
                query(editor, "history:Archive_東京", true);
            }
            5 => {
                selected(editor, "Archive_東京")?;
                if !editor.document().read_only || !editor.document().private {
                    return Err("Search exposed a writable history version".into());
                }
                editor.activate(0);
                let header = editor
                    .document()
                    .buffer
                    .text()
                    .find("    public Shipment getShipment")
                    .ok_or("Expected a foldable method")? as i32;
                editor.toggle_gutter(header);
                if editor.editor_buffer().text().contains("Hidden café") {
                    return Err("Expected a hidden match".into());
                }
                query(editor, "commands:open", false);
            }
            6 => {
                // Simulate native input changing before its notification.
                editor.ui.palette_input.set_value("open:CAFÉ");
                editor.pick_palette(usize::MAX);
                if !editor.qa_search().1 {
                    return Err("Old command list accepted Return for a new query".into());
                }
            }
            7 => {
                selected(editor, "café")?;
                if !editor.editor_buffer().text().contains("Hidden café") {
                    return Err("Exact result stayed inside the fold".into());
                }
                self.issued_at = Instant::now();
            }
            _ => {
                if self.issued_at.elapsed() < Duration::from_millis(350) {
                    return Ok(false);
                }
                selected(editor, "café")?;
                capture_client(&mut editor.ui.window, &self.capture)?;
                eprintln!(
                    "PASS Search Everywhere exact ranges, stale live and disk checks, CRLF, private history, input race and automatic unfolding"
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}

// Keep the only matching text outside the old 32 MiB snapshot allowance.
// A second result belongs to the *loaded* page of a multi-page file.
impl Run {
    pub(super) fn setup_search_stream(&mut self, editor: &mut Editor) -> io::Result<()> {
        use std::io::Write;
        let dir = tempfile::tempdir()?;
        let path = dir.path().canonicalize()?.join("Shipping.log");
        let mut file = fs::File::create(&path)?;
        let page = "Delivered order\n".repeat(crate::large::PAGE_BYTES as usize / 16);
        assert_eq!(page.len(), crate::large::PAGE_BYTES as usize);
        file.write_all(page.as_bytes())?;
        file.write_all(
            page.replace("Delivered order", "Available order")
                .replacen("Available order", "Page2_東京   ", 1)
                .as_bytes(),
        )?;
        for _ in 0..169 {
            file.write_all(page.as_bytes())?;
        }
        file.write_all(b"pending\nID.[42] confirmed\nIDx4 decoy\n")?;
        drop(file);
        let stamp = crate::large::require_stamp(&path)?;
        let id = editor.next_id();
        editor.documents.push(Document::large(
            id,
            crate::large::open_page(&path, &stamp, 1)?,
        ));
        editor.new_private();
        editor
            .document()
            .buffer
            .replace(0..0, "Page2_東京\nRouted_東京");
        let text = "Order confirmed for delivery  •  production\n";
        let text = text.repeat((40 << 20) / text.len());
        if !editor.open_draft(NAME.into(), &text) {
            return Err(io::Error::other("Could not open a 40 MiB draft"));
        }
        let end = editor.document().buffer.len();
        editor
            .document()
            .buffer
            .replace(end..end, "Pending · Routed_東京\n");
        self.scratch = Some(dir);
        // Interleave a live edit with two requests from the same query.
        // The second must drop the sender and start a new generation.
        query(editor, "open:confirmed", true);
        let request = editor.qa_search().0;
        editor.begin_search(request);
        let read = |editor: &mut Editor, from| {
            let (tx, rx) = std::sync::mpsc::channel();
            editor.handle(Message::SearchRead(request, 0, from, tx));
            rx.try_recv().ok()
        };
        let block = read(editor, 0).ok_or_else(|| io::Error::other("First read failed"))?;
        if block.len() > 512 << 10 {
            return Err(io::Error::other("Unexpectedly large search copy"));
        }
        editor.document().buffer.replace(0..0, "Late edit\n");
        if read(editor, block.len()).is_some() || editor.qa_search().0 == request {
            return Err(io::Error::other(
                "Search mixed different document revisions",
            ));
        }
        eprintln!("PASS interrupted live read rejected after an edit");
        self.issued_at = Instant::now();
        query(editor, "open:routed_東京", false);
        Ok(())
    }

    pub(super) fn check_search_stream(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let (_, waiting, count, _) = editor.qa_search();
        if waiting || !editor.pending.is_empty() {
            return Ok(false);
        }
        match self.review_step {
            0 => {
                if count != 2 {
                    return Err(format!(
                        "Expected a file action and one unsaved match after 39 MiB, got {count}"
                    ));
                }
                editor.pick_palette(usize::MAX);
                selected(editor, NEEDLE)?;
                if editor.document().name != NAME
                    || editor.cursor_position() < 39 << 20
                    || !editor.document().dirty()
                {
                    return Err(
                        "The live match did not reveal the end of the unsaved document".into(),
                    );
                }
                eprintln!(
                    "PASS 40 MiB UTF-8 draft, live edit and privacy after {:.2} ms",
                    self.issued_at.elapsed().as_secs_f64() * 1000.
                );
                query(editor, "open:page2_東京", false);
            }
            1 => {
                if count != 2 {
                    return Err(format!(
                        "Expected a file action and one match on the loaded page, got {count}"
                    ));
                }
                capture_client(&mut editor.ui.window, &self.capture)?;
                editor.pick_palette(usize::MAX);
                selected(editor, "Page2_東京")?;
                if editor.document().large.as_ref().map(|page| page.index) != Some(1) {
                    return Err("Search changed the selected page".into());
                }
                query(editor, "open:page2_東京", false);
            }
            2 => {
                if count != 2 {
                    return Err("Lost the page result".into());
                }
                let doc = editor.document();
                let page = crate::large::open_page(
                    doc.path.as_ref().unwrap(),
                    doc.stamp.as_ref().unwrap(),
                    0,
                )
                .map_err(|err| err.to_string())?;
                editor.documents[editor.active].show_page(page);
                editor.pick_palette(usize::MAX);
                if editor.selection().is_some()
                    || editor.document().large.as_ref().map(|page| page.index) != Some(0)
                {
                    return Err("Search used stale offsets on another page".into());
                }
                eprintln!("PASS loaded page selection and page change rejection");
                editor.find.options.regex = true;
                editor.find.options.case_sensitive = true;
                query(editor, "open:id.[42]", true);
            }
            3 => {
                if count != 1 || !editor.ui.palette_input.visible_r() || editor.ui.find_open() {
                    return Err("A delayed Return began a background log scan".into());
                }
                editor.pick_palette(usize::MAX);
                if !editor.ui.find_open()
                    || editor.ui.find.value() != "id.[42]"
                    || editor.find.options != Default::default()
                {
                    return Err("Whole-file lookup lost the literal search".into());
                }
            }
            4 => {
                if editor.large_state.qa_search().1
                    || editor.large_state.qa_page_motion() != (None, None)
                {
                    return Ok(false);
                }
                let doc = editor.document();
                if doc.large.as_ref().map(|p| p.index) != Some(171)
                    || doc
                        .buffer
                        .selection()
                        .map(|r| doc.buffer.range(r))
                        .as_deref()
                        != Some("ID.[42]")
                    || !editor.ui.find.has_focus()
                {
                    return Err(
                        "Full-file lookup missed the literal on the last page or lost focus".into(),
                    );
                }
                editor.ui.qa_find_count("1 of 1")?;
                eprintln!(
                    "PASS explicit whole-file lookup, literal selection on page 172 and Find focus"
                );
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }
}

impl Run {
    pub(super) fn setup_search_limits(&mut self, editor: &mut Editor) -> Result<(), String> {
        const SIZE: usize = 128 << 20;
        let mut row = String::from(
            "2026-12-24 09:00:04   INFO    account ledger   •   posting approved entries",
        );
        row.push_str(&" ".repeat(127 - row.len()));
        row.push('\n');
        for (name, note) in [("Singapore.log", "Accepted"), ("Berlin.log", "Pending")] {
            let mut text = row.repeat(SIZE / 128);
            text.truncate(SIZE - 128);
            text.push_str(&format!("2026-12-24 09:00:06   INFO    account ledger   •   run 0287   {note}   Ref AE-90542"));
            text.push_str(&" ".repeat(SIZE - text.len()));
            let id = editor.next_id();
            editor.documents.push(Document::with_indent(
                id,
                name.into(),
                text,
                true,
                Default::default(),
            ));
        }
        editor.activate(editor.documents.len() - 1);
        self.issued_at = Instant::now();
        Ok(())
    }

    pub(super) fn check_search_limits(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.review_step == 0 {
            if self.issued_at.elapsed() < Duration::from_millis(400) {
                return Ok(false);
            }
            native::log_peak_rss("before live search");
            self.issued_at = Instant::now();
            query(editor, "open:ae-90542", false);
            self.review_step = 1;
            return Ok(false);
        }
        let (_, waiting, count, _) = editor.qa_search();
        if waiting {
            return Ok(false);
        }
        if count != 2 {
            return Err(format!("Expected two full-size results, got {count}"));
        }
        native::log_peak_rss("after live search");
        eprintln!(
            "Results appeared after {:.2} ms",
            self.issued_at.elapsed().as_secs_f64() * 1000.
        );
        for (i, name) in ["Berlin.log", "Singapore.log"].into_iter().enumerate() {
            if i > 0 {
                editor.move_palette(1);
            }
            let Some(super::super::palette::Choice::Hit(
                crate::universal::Target::Live(id, Some(found)),
                1048576,
            )) = editor.selected_choice()
            else {
                return Err("Expected the last line in each tab".into());
            };
            if found.range.start <= 127 << 20
                || !editor
                    .documents
                    .iter()
                    .any(|d| d.id == *id && d.name == name)
            {
                return Err(format!("Expected a match near the end of {name}"));
            }
        }
        capture_client(&mut editor.ui.window, &self.capture)?;
        editor.pick_palette(usize::MAX);
        selected(editor, "AE-90542")?;
        if editor.document().name != "Singapore.log" || editor.cursor_position() < 127 << 20 {
            return Err("Could not activate the second 128 MiB match".into());
        }
        eprintln!(
            "PASS two 128 MiB live tabs, line 1048576, source order, keyboard selection and focus"
        );
        Ok(true)
    }
}
