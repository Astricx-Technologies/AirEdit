//! Prepare a rectangular spreadsheet edit away from the UI thread. Only the
//! original table, selection and document snapshot may accept its result.
use super::*;
use std::{ffi::CString, ops::Range};

type Bounds = (i32, i32, i32, i32);
struct Change {
    sheet: Sheet,
    selection: Bounds,
    runs: Vec<(Range<usize>, CString)>,
}

pub(crate) struct Ticket {
    sheet: Arc<Sheet>,
    revision: u64,
    selection: Bounds,
    pending: Arc<()>,
}

pub(crate) struct Prepared {
    ticket: Ticket,
    result: Result<Change, String>,
}

impl Sheet {
    fn plan(&self, bounds: Bounds, input: &str) -> Result<Change, String> {
        if input.len() > crate::tools::MAX_BYTES || input.contains('\0') {
            return Err("Paste up to 2 MiB of text without null bytes.".into());
        }
        let text = input.replace("\r\n", "\n").replace('\r', "\n");
        let incoming = rows(&text, b'\t', 100_000)?;
        let width = incoming
            .first()
            .ok_or("Copy cells before pasting.")?
            .3
            .len();
        if incoming.iter().any(|row| row.3.len() != width) {
            return Err("Copy a rectangle with the same number of columns in each row.".into());
        }
        let (top, left, bottom, right) = bounds;
        if self.range(top, left).is_none() {
            return Err("Select a starting cell.".into());
        }
        let height = incoming.len() as i32;
        let selection = (top, left, top + height - 1, left + width as i32 - 1);
        if (top, left) != (bottom, right) && bounds != selection {
            return Err(format!(
                "Select one starting cell or a range of {height} × {width} cells."
            ));
        }
        if self.range(selection.2, selection.3).is_none() {
            return Err("The pasted cells extend beyond the table.".into());
        }

        // Retain the raw bytes of all untouched fields. Batch large pastes
        // into a bounded number of buffer callbacks, even for 100,000 rows.
        let mut result = String::with_capacity(self.text.len());
        let mut cursor = 0;
        let mut runs = Vec::new();
        let batch = incoming.len().div_ceil(32);
        for (group, chunk) in incoming.chunks(batch).enumerate() {
            let mut start = None;
            for (i, row) in chunk.iter().enumerate() {
                let r = top + (group * batch + i) as i32;
                for (j, field) in row.3.iter().enumerate() {
                    let span = self
                        .range(r, left + j as i32)
                        .ok_or("The destination has missing cells.")?;
                    if field.len() > 2 * 65536 + 2 || span.len() > 2 * 65536 + 2 {
                        return Err("Edit fields larger than 64 KiB in the source tab.".into());
                    }
                    let new = value(&text, field);
                    let old = value(&self.text, &span);
                    if new.len() > 65536 || old.len() > 65536 {
                        return Err("Edit fields larger than 64 KiB in the source tab.".into());
                    }
                    if new == old {
                        continue;
                    }
                    result.push_str(&self.text[cursor..span.start]);
                    start.get_or_insert((span.start, result.len()));
                    cursor = span.end;
                    result.push_str(&self.encoded(span, &new)?);
                    if result.len() > LIMIT {
                        return Err("Paste exceeds the 128 MiB document limit.".into());
                    }
                }
            }
            if let Some((from, at)) = start {
                let bytes =
                    CString::new(&result.as_bytes()[at..]).map_err(|_| "Unsupported null byte.")?;
                runs.push((from..cursor, bytes));
            }
        }
        if runs.is_empty() {
            return Err("Cells already match.".into());
        }
        result.push_str(&self.text[cursor..]);
        let sheet = Self::parse(result, self.separator)?;
        Ok(Change {
            sheet,
            selection,
            runs,
        })
    }
}

impl Grid {
    // Single-cell inspection returns text. Clipboard interchange also needs
    // to quote embedded tabs and newlines so they cannot overwrite neighbors.
    pub(crate) fn clipboard_text(&self) -> Result<String, &'static str> {
        let text = self.selected_text()?;
        let (r, c, last, right) = self.table.get_selection();
        if r == last && c == right && (text.is_empty() || text.contains(['\n', '\t', '\r', '"'])) {
            Ok(format!("\"{}\"", text.replace('"', "\"\"")))
        } else {
            Ok(text)
        }
    }

    pub(crate) fn paste_pending(&self) -> bool {
        self.pending.strong_count() != 0
    }

    pub(crate) fn request(&mut self) -> Result<Ticket, &'static str> {
        if self.sheet.borrow().order.is_some() || self.projection.is_some() {
            return Err("Choose View → Show source order before pasting a rectangle.");
        }
        if self.paste_pending() {
            return Err("Waiting for the previous paste.");
        }
        let revision = self
            .revision
            .ok_or("Reopen the table to refresh its contents.")?;
        let selection = self
            .table
            .try_get_selection()
            .ok_or("Select a starting cell.")?;
        self.focus();
        let pending = Arc::new(());
        self.pending = Arc::downgrade(&pending);
        Ok(Ticket {
            sheet: self.sheet.borrow().clone(),
            revision,
            selection,
            pending,
        })
    }

    pub(crate) fn finish_paste(
        &mut self,
        prepared: Prepared,
        buffer: &crate::buffer::Buffer,
    ) -> Result<String, String> {
        let Prepared { ticket, result } = prepared;
        if !self.pending.ptr_eq(&Arc::downgrade(&ticket.pending))
            || !self.table.has_focus()
            || self.table.get_selection() != ticket.selection
            || self.revision != Some(ticket.revision)
            || !Arc::ptr_eq(&ticket.sheet, &self.sheet.borrow())
            || buffer.revision() != ticket.revision
            || !buffer.matches_text(&ticket.sheet.text)
        {
            return Err("Paste cancelled because the destination changed.".into());
        }
        let Change {
            sheet,
            selection: (top, left, bottom, right),
            runs,
        } = result?;
        buffer.apply_review(&runs, runs[0].0.start);
        self.install(sheet, buffer.revision());
        self.cursor.clear();
        self.table.set_selection(top, left, bottom, right);
        self.table.redraw();
        Ok(format!(
            "Pasted {} × {} cells",
            bottom - top + 1,
            right - left + 1
        ))
    }
}

impl Ticket {
    pub(crate) fn dispatch(self, id: u64, sender: app::Sender<Message>, text: String) {
        if std::thread::Builder::new()
            .name("table-paste".into())
            .spawn(move || {
                let result = self.sheet.plan(self.selection, &text);
                sender.send(Message::CellsPrepared(
                    id,
                    Box::new(Prepared {
                        ticket: self,
                        result,
                    }),
                ));
            })
            .is_err()
        {
            sender.send(Message::InputNotice("Could not start table paste."));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(sheet: &Sheet, bounds: Bounds, text: &str) -> Change {
        let change = sheet.plan(bounds, text).unwrap();
        let mut source = sheet.text.clone();
        for (range, bytes) in change.runs.iter().rev() {
            source.replace_range(range.clone(), bytes.to_str().unwrap());
        }
        assert_eq!(source, change.sheet.text);
        change
    }

    #[test]
    fn anchor_and_equal_range_preserve_source_formatting() {
        let s = Sheet::parse(
            "\u{feff}id,city,note,code\n01,\"Rome\",A,\"x\"\n02,Oslo,B,\"y\"\n".into(),
            b',',
        )
        .unwrap();
        for bounds in [(1, 1, 1, 1), (1, 1, 2, 2)] {
            let change = apply(&s, bounds, "東京\t\"a,\"\"b\"\"\r\nc\"\r\nदिल्ली\t001\r\n");
            assert_eq!(
                change.sheet.text,
                "\u{feff}id,city,note,code\n01,\"東京\",\"a,\"\"b\"\"\nc\",\"x\"\n02,दिल्ली,001,\"y\"\n"
            );
            assert_eq!(change.selection, (1, 1, 2, 2));
        }
    }

    #[test]
    fn unfit_invalid_or_unchanged_input_never_produces_a_partial_edit() {
        let s = Sheet::parse("a,b\n1\n2,3".into(), b',').unwrap();
        for (bounds, input) in [
            ((0, 0, 0, 1), "x"),
            ((0, 0, 0, 0), "a\tb"),
            ((0, 0, 0, 0), "x\ty\nz"),
            ((0, 1, 0, 1), "x\ny\nz"),
            ((0, 1, 0, 1), "x\ty"),
            ((2, 0, 2, 0), "x\ny"),
            ((-1, 0, 0, 0), "x"),
            ((0, 0, 0, 0), "\"bad"),
            ((0, 0, 0, 0), "x\0y"),
            ((0, 0, 0, 0), ""),
        ] {
            assert!(s.plan(bounds, input).is_err(), "{bounds:?} {input:?}");
        }
        for data in [
            "x".repeat(65537),
            "\t".repeat(100_000),
            "x".repeat(crate::tools::MAX_BYTES + 1),
        ] {
            assert!(s.plan((0, 0, 0, 0), &data).is_err());
        }
        let wide = "a,".repeat(MAX_COLUMNS);
        assert!(Sheet::parse(wide, b',').err().unwrap().contains("columns"));
    }

    #[test]
    fn single_column_with_blank_last_record_round_trips() {
        let s = Sheet::parse("1,\"x\ty\"\n2,\"\"".into(), b',').unwrap();
        let text = s.selection((0, 1, 1, 1)).unwrap();
        let base = Sheet::parse("first\nlast".into(), b'\t').unwrap();
        let change = apply(&base, (0, 0, 0, 0), &text);
        assert_eq!(change.sheet.text, "\"x\ty\"\n\"\"");
        assert_eq!(change.sheet.rows.len(), 2);
    }

    #[test]
    fn large_rectangles_keep_buffer_callbacks_bounded() {
        let s = Sheet::parse("a,b,c,d\n".repeat(25_000), b',').unwrap();
        let change = apply(&s, (0, 1, 0, 1), &"x\ty\n".repeat(25_000));
        assert_eq!(change.sheet.text, "a,x,y,d\n".repeat(25_000));
        assert!(change.runs.len() <= 32);
    }
}
