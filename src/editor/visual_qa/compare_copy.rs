//! Mutate already copied text before the next toolkit callback. All edits
//! happen in temporary buffers and no native keyboard events are posted.
use super::*;

const SPLIT: usize = 256 * 1024 - 1;
const CITY: &str = "東京";

impl Run {
    pub(super) fn start_compare_copy(&mut self, editor: &mut Editor) {
        editor.set_theme(self.theme);
        let row = "record,12345678\n";
        let mut text = row.repeat(16_384);
        text.pop();
        assert_eq!(text.len(), SPLIT);
        text.push_str("東京 हिन्दी\n");
        text.push_str(&row.repeat(524_288));
        for name in ["Original.txt", "Revised.txt"] {
            let id = editor.next_id();
            editor
                .documents
                .push(Document::untitled(id, name.into(), &text, false));
        }
        editor.activate(editor.documents.len() - 1);
        self.schedule_tick(editor);
    }

    pub(super) fn check_compare_copy(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.review_step == 0 {
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            native::render(&editor.ui.window)?;
            let original = editor.documents.len() - 2;
            editor.compare_document(editor.documents[original].id);
            editor.compare_document(editor.documents[original].id);
            if !editor.comparisons.copying() {
                return Err("Large Compare did not yield before the next edit".into());
            }
            // A length check alone would miss this change in the copied prefix.
            editor.documents[original].buffer.replace(0..6, CITY);
            self.review_step = 1;
            return Ok(false);
        }
        let id = editor.document().id;
        let Some(view) = editor.pages.get(&id).and_then(|p| p.comparison.as_ref()) else {
            return Ok(false);
        };
        if !view.is_current() || view.pending {
            return Ok(false);
        }
        if editor.pages.len() != 1 {
            return Err("Repeated Compare opened a duplicate page".into());
        }
        let source = view.source();
        if [&source.before, &source.after]
            .iter()
            .any(|text| text.slice(SPLIT..SPLIT + CITY.len()) != CITY)
        {
            return Err("A multibyte character was split across copy blocks".into());
        }
        match self.review_step {
            1 => {
                if source.before.slice(0..6) != CITY || view.qa_count() != 1 {
                    return Err("Initial comparison used a stale prefix".into());
                }
                let right = editor
                    .tab_index(source.ids[1])
                    .ok_or("Right source closed")?;
                drop(source);
                // Overrun the bounded journal to exercise the full reread
                // and deliberately interrupt it with another same-size edit.
                for i in 0..33 {
                    editor.documents[right]
                        .buffer
                        .replace(0..6, if i % 2 == 0 { "draft!" } else { "draft?" });
                }
                editor.handle(Message::Rescan(id));
                let view = editor.pages[&id].comparison.as_ref().unwrap();
                if !editor.comparisons.copying() || !view.pending || view.edit(0).is_some() {
                    return Err("A stale difference was actionable during copy".into());
                }
                editor.documents[right].buffer.replace(0..6, "latest");
            }
            2 => {
                if source.after.slice(0..6) != "latest" || view.qa_count() != 1 {
                    return Err("Lost a second edit during refresh".into());
                }
                let view_right_id = source.ids[1];
                drop(source);
                editor.swap_sides(id);
                if !editor.pages[&id].comparison.as_ref().unwrap().pending {
                    return Err("Side swap did not start".into());
                }
                let right = editor
                    .tab_index(view_right_id)
                    .ok_or("Right source closed")?;
                editor.documents[right].buffer.replace(0..6, "newest");
            }
            3 => {
                if source.after.slice(0..6) != "newest" || source.modified != "Revised.txt" {
                    return Err("A late swap replaced a newer edit".into());
                }
                eprintln!("PASS duplicate Compare coalesced and obsolete swap rejected");
                drop(source);
                editor.swap_sides(id);
            }
            4 | 6 => {
                if source.before.slice(0..6) != "newest"
                    || source.after.slice(0..6) != CITY
                    || view.qa_count() != 1
                {
                    return Err("Segmented inputs changed before transfer".into());
                }
                let request = view.qa_copy(usize::from(self.review_step == 6))?;
                drop(source);
                editor.handle(request);
            }
            5 | 7 => {
                let side = usize::from(self.review_step == 7);
                let expected = [CITY, "newest"][side];
                if view.qa_count() != 0
                    || view.selected.get() != side
                    || source.before.slice(0..6) != expected
                    || source.after.slice(0..6) != expected
                {
                    return Err("Large-file transfer did not update the destination".into());
                }
                drop(source);
                editor.action(Action::Undo);
            }
            8 => {
                let revisions = source.revisions;
                drop(source);
                editor.handle(Message::Rescan(id));
                editor.handle(Message::Rescan(id));
                let view = editor.pages[&id].comparison.as_ref().unwrap();
                if !view.pending || !view.rescanning || view.current() != revisions {
                    return Err("Rescan did not recheck the current live inputs".into());
                }
            }
            _ => {
                if view.rescanning || view.scan_result() != "Rescan complete · 1 difference" {
                    return Err("Rescan did not confirm the remaining difference".into());
                }
                eprintln!(
                    "PASS manual rescan coalesced on unchanged revisions and rechecked live edits"
                );
                if source.before.slice(0..6) != "newest"
                    || source.after.slice(0..6) != CITY
                    || source.original != "Revised.txt"
                    || source.modified != "Original.txt"
                    || view.qa_count() != 1
                {
                    return Err("Side swap lost the updated inputs".into());
                }
                eprintln!(
                    "PASS Compare yielded, restarted an edited UTF-8 prefix, blocked stale transfers and swapped current inputs"
                );
                eprintln!("PASS segmented transfers and undo in both directions");
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}

// Unique 32-byte records prevent memory measurements from relying on
// compressible repeated lines. Shift a million rows by moving one record.
pub(super) fn records(count: usize) -> String {
    use std::fmt::Write;
    let mut records = String::with_capacity(count * 32);
    for row in 0..count {
        writeln!(records, "record,{row:08},price,000123.45").unwrap();
    }
    assert_eq!(records.len(), count * 32);
    records
}

pub(super) fn move_record(path: &Path, text: &str) -> io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    let early = 8191 * 32;
    let late = 1_100_000 * 32;
    let price = 1_800_000 * 32 + 22;
    for part in [
        &text[..early],
        &text[late..late + 32],
        &text[early..late],
        &text[late + 32..price],
        "000999.99",
        &text[price + 9..],
    ] {
        file.write_all(part.as_bytes())?;
    }
    Ok(())
}

impl Run {
    // Use a late row that the old 100,000-change cutoff grouped into a
    // multi-megabyte replacement. Check the request before mutating anything.
    pub(super) fn dense_transfer(&mut self, editor: &mut Editor, id: u64) -> Result<bool, String> {
        const COUNT: usize = 1 << 18;
        const ORDINAL: usize = COUNT - 7;
        let view = editor
            .pages
            .get_mut(&id)
            .unwrap()
            .comparison
            .as_mut()
            .unwrap();
        let side = usize::from(self.review_step >= 2);
        let copied = self.review_step % 2 == 1;
        if view.qa_count() != COUNT - usize::from(copied) {
            return Err(format!(
                "Dense comparison lost individual changes at step {} ({} shown)",
                self.review_step,
                view.qa_count()
            ));
        }
        let row = ORDINAL * 2;
        let start = 32 * row;
        let prices = ["000123.45", "000999.99"];
        {
            let data = view.source();
            for (i, text) in [&data.before, &data.after].into_iter().enumerate() {
                let expected = if copied && side == i {
                    prices[1 - i]
                } else {
                    prices[i]
                };
                if text.slice(start + 22..start + 31) != expected
                    || text.slice(start + 54..start + 63) != prices[0]
                    || text.slice(start + 86..start + 95) != prices[i]
                {
                    return Err("Copy or Undo touched an unrelated price".into());
                }
            }
        }
        if self.review_step == 4 {
            eprintln!("PASS 262144 independent prices, unified mapping, both transfers and undo");
            self.review_step = 0;
            return Ok(false);
        }
        if copied {
            if view.selected.get() != side {
                return Err("Wrong Undo pane".into());
            }
            editor.action(Action::Undo);
        } else {
            view.qa_select_dense(ORDINAL)?;
            let (range, text) = view.edit(side).ok_or("Missing price edit")?;
            if range != (start as i32..(start + 32) as i32)
                || text != format!("record,{row:08},price,{}\n", prices[1 - side])
            {
                return Err("A price transfer would overwrite unrelated rows".into());
            }
            let message = view.qa_copy(side)?;
            editor.handle(message);
        }
        self.review_step += 1;
        Ok(true)
    }
}
