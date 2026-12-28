//! Virtual cells backed by byte ranges in one source snapshot. A cell edit
//! goes through the document buffer and shares its undo and save semantics.
use super::*;
use delimited::{rows, value};
use fltk::enums::{Event, Key};
use std::sync::{Arc, Weak};
mod index;
pub(crate) use index::Indexed;
mod navigation;
mod paste;
pub(crate) use paste::Prepared;

// Keep the same document budget as the editor. Each cell occupies one
// 32-bit starting offset. A row stores its first field number, not a Vec.
const LIMIT: usize = crate::files::MAX_EDIT_BYTES as usize;
const MAX_ROWS: usize = 1_000_000;
const MAX_CELLS: usize = 8_000_000;
const MAX_COLUMNS: usize = 1_024;
const _: () = assert!(LIMIT < u32::MAX as usize && MAX_ROWS * MAX_COLUMNS < i32::MAX as usize);

pub(crate) fn is_delimited(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("csv") || e.eq_ignore_ascii_case("tsv"))
}

struct Sheet {
    text: String,
    rows: Vec<u32>,
    starts: Vec<u32>,
    columns: usize,
    separator: u8,
}
impl Sheet {
    fn parse(text: String, separator: u8) -> Result<Self, String> {
        if text.len() > LIMIT {
            return Err("This table exceeds the editor’s 128 MiB document limit.".into());
        }
        let mut rows = Vec::new();
        let mut starts = Vec::new();
        let mut columns = 0;
        delimited::visit_rows(
            &text,
            separator,
            MAX_CELLS,
            MAX_COLUMNS,
            |_, _, _, cells| {
                if rows.len() == MAX_ROWS {
                    return Err("This table exceeds 1,000,000 rows. Use the source tab.".into());
                }
                columns = columns.max(cells.len());
                rows.push(starts.len() as u32);
                starts.extend(cells.iter().map(|field| field.start as u32));
                Ok(())
            },
        )
        .map_err(|e| {
            if e == "Too many cells for this operation." {
                "This table exceeds 8,000,000 cells. Use the source tab.".to_owned()
            } else {
                e
            }
        })?;
        if rows.is_empty() {
            return Err("Enter a CSV or TSV row before opening the table.".into());
        }
        Ok(Self {
            text,
            rows,
            starts,
            columns,
            separator,
        })
    }

    fn index(&self, row: i32, col: i32) -> Option<usize> {
        let r = usize::try_from(row).ok()?;
        let i = *self.rows.get(r)? as usize + usize::try_from(col).ok()?;
        let end = self
            .rows
            .get(r + 1)
            .map_or(self.starts.len(), |n| *n as usize);
        (i < end).then_some(i)
    }

    fn range(&self, row: i32, col: i32) -> Option<std::ops::Range<usize>> {
        let i = self.index(row, col)?;
        // Delimiters and normalized record terminators are one byte. Embedded
        // quoted newlines are part of the field and never enter this index.
        let end = self.starts.get(i + 1).map_or_else(
            || self.text.len() - usize::from(self.text.ends_with('\n')),
            |next| *next as usize - 1,
        );
        Some(self.starts[i] as usize..end)
    }

    fn selection(
        &self,
        (top, left, bottom, right): (i32, i32, i32, i32),
    ) -> Result<String, &'static str> {
        if top < 0
            || left < 0
            || bottom < top
            || right < left
            || bottom as usize >= self.rows.len()
            || right >= MAX_COLUMNS as i32
        {
            return Err("Select cells to copy.");
        }
        if (bottom - top + 1) * (right - left + 1) > 100_000 {
            return Err("Copy up to 100,000 cells at once.");
        }
        if top == bottom && left == right {
            return self
                .range(top, left)
                .map(|span| value(&self.text, &span))
                .ok_or("Select a populated cell.");
        }
        let mut result = String::new();
        for row in top..=bottom {
            if row > top {
                result.push('\n');
            }
            for col in left..=right {
                if col > left {
                    result.push('\t');
                }
                let field = self
                    .range(row, col)
                    .map(|span| value(&self.text, &span))
                    .unwrap_or_default();
                // A bare final newline is a terminator, not an empty record.
                if field.is_empty() && row == bottom && left == right {
                    result.push_str("\"\"");
                } else {
                    if field.contains(['\t', '\r', '\n', '"']) {
                        result.push('"');
                        result.push_str(&field.replace('"', "\"\""));
                        result.push('"');
                    } else {
                        result.push_str(&field);
                    }
                }
            }
        }
        Ok(result)
    }

    fn encoded(&self, range: std::ops::Range<usize>, new: &str) -> Result<String, String> {
        if new.contains('\0') {
            return Err("Unsupported null byte.".into());
        }
        // Keep the final one-field record present when its value becomes empty.
        let empty_record = new.is_empty()
            && range.end == self.text.len()
            && (range.start == 0 || self.text[..range.start].ends_with(['\n', '\u{feff}']));
        let quoted = empty_record
            || self.text[range.clone()].starts_with('"')
            || new.contains([self.separator as char, '"', '\n', '\r']);
        let result = if quoted {
            format!("\"{}\"", new.replace('"', "\"\""))
        } else {
            new.to_owned()
        };
        Ok(result)
    }
    fn replacement(&self, range: std::ops::Range<usize>, new: &str) -> Result<String, String> {
        let result = self.encoded(range.clone(), new)?;
        if self.text.len() - range.len() + result.len() > LIMIT {
            return Err("Edit exceeds the table size limit.".into());
        }
        Ok(result)
    }
}
pub struct Grid {
    pub source: u64,
    pub revision: Option<u64>,
    sheet: Rc<RefCell<Arc<Sheet>>>,
    pending: Weak<()>,
    indexing: Option<Arc<()>>,
    hint: Frame,
    help: String,
    table: Table,
    cursor: navigation::Cursor,
}
impl Grid {
    pub fn focus(&mut self) {
        let _ = self.table.take_focus();
    }

    pub fn selected_text(&self) -> Result<String, &'static str> {
        if self.revision.is_none() {
            return Err("Reopen the table to refresh its contents.");
        }
        self.sheet.borrow().selection(self.table.get_selection())
    }

    pub(crate) fn target(&self) -> fltk::widget::Widget {
        self.table.as_base_widget()
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn focused_cell(&self, source_revision: u64) -> Option<(usize, String)> {
        if !self.table.has_focus() || !crate::editor::focus::in_focus_order(&self.table) {
            return None;
        }
        let id = self.table.as_widget_ptr() as usize;
        if self.revision != Some(source_revision) {
            return Some((id, "Table, source changed, reopen to refresh".into()));
        }
        let (r, c) = self.cursor.active(&self.table);
        let (a, b, last, right) = self.table.try_get_selection()?;
        let (rows, cols, kind) = self.summary();
        let range = if a == last && b == right {
            String::new()
        } else {
            format!(
                "{} rows by {} columns selected, ",
                last - a + 1,
                right - b + 1
            )
        };
        let sheet = self.sheet.borrow();
        let text = sheet.range(r, c).map_or_else(
            || "missing cell".into(),
            |span| {
                // Unescape a bounded prefix only, including on multi-megabyte fields.
                let raw = &sheet.text[span];
                if let Some(field) = raw.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
                    let mut end = field.len().min(2060);
                    while !field.is_char_boundary(end) {
                        end -= 1;
                    }
                    spoken_excerpt(&field[..end].replace("\"\"", "\""))
                } else {
                    spoken_excerpt(raw)
                }
            },
        );
        Some((
            id,
            format!(
                "{kind} table, {range}row {} of {rows}, column {} of {cols}, {text}",
                r + 1,
                c + 1
            ),
        ))
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_navigate(&self, key: Key, shift: bool, primary: bool) -> bool {
        self.cursor
            .navigate(&mut self.table.clone(), key, shift, primary)
    }

    pub(crate) fn qa_table(&self) -> Table {
        self.table.clone()
    }
    pub fn summary(&self) -> (i32, i32, &'static str) {
        (
            self.table.rows(),
            self.table.cols(),
            if self.sheet.borrow().separator == b',' {
                "CSV"
            } else {
                "TSV"
            },
        )
    }
    fn install(&mut self, sheet: Sheet, revision: u64) {
        let cols = sheet.columns as i32;
        let rows = sheet.rows.len() as i32;
        // A field edit has identical table dimensions. Retain column widths,
        // current cell and scroll offsets instead of rebuilding the widget.
        let previous = self.table.cols();
        if cols != previous {
            d::set_font(Font::Helvetica, 13);
            let header = d::width(&format!("Column {cols}")).ceil() as i32 + 20;
            self.table.set_col_resize_min(header);
            self.table.set_cols(cols);
            for col in previous..cols {
                self.table.set_col_width(col, 166.max(header));
            }
        }
        if rows != self.table.rows() {
            // Measure at index time, never for individual cells during scroll.
            d::set_font(Font::Helvetica, 13);
            let digits = d::width(&rows.to_string()).ceil() as i32;
            self.table.set_row_header_width((digits + 20).max(58));
            self.table.set_rows(rows);
            self.table.set_row_height_all(27);
        }
        let (r, c, bottom, right) = self.table.get_selection();
        if r < 0 || c < 0 || bottom >= rows || right >= cols {
            self.cursor.clear();
            let (r, c) = (r.clamp(0, rows - 1), c.clamp(0, cols - 1));
            self.table.set_selection(r, c, r, c);
        }
        self.revision = Some(revision);
        *self.sheet.borrow_mut() = Arc::new(sheet);
        self.table.redraw();
    }
    pub fn edit(
        &mut self,
        r: i32,
        c: i32,
        buffer: &crate::buffer::Buffer,
        ask: impl FnOnce(&str) -> Option<String>,
    ) -> Result<bool, String> {
        if self.revision != Some(buffer.revision()) {
            return Err("The source changed. Reopen the table before editing.".into());
        }
        let sheet = self.sheet.borrow();
        let span = sheet.range(r, c).ok_or("Select a populated cell.")?;
        if span.len() > 2 * 65536 + 2 {
            return Err("Edit fields larger than 64 KiB in the source tab.".into());
        }
        let old = value(&sheet.text, &span);
        if old.len() > 65536 {
            return Err("Edit fields larger than 64 KiB in the source tab.".into());
        }
        let Some(new) = ask(&old) else {
            return Ok(false);
        };
        let new = new.replace("\r\n", "\n").replace('\r', "\n");
        if new.len() > 65536 {
            return Err("Use the source tab for fields larger than 64 KiB.".into());
        }
        if old == new {
            return Ok(false);
        }
        let replacement = sheet.replacement(span.clone(), &new)?;
        if self.revision != Some(buffer.revision())
            || !buffer.matches_range(
                span.start as i32..span.end as i32,
                &sheet.text[span.clone()],
            )
        {
            return Err("Source changed during edit.".into());
        }
        let replacement =
            std::ffi::CString::new(replacement).map_err(|_| "Unsupported null byte.")?;
        let start = span.start;
        let index = sheet.index(r, c).ok_or("Select a populated cell.")?;
        drop(sheet);
        let changes = [(span, replacement)];
        buffer.apply_review(&changes, start);
        // Quoting a single field preserves the record structure. Move offsets
        // in the existing snapshot when no paste worker is still reading it.
        if let Some(sheet) = Arc::get_mut(&mut self.sheet.borrow_mut()) {
            let (range, bytes) = &changes[0];
            let inserted = bytes.to_str().expect("encoded UTF-8 cell");
            let delta = inserted.len() as i32 - range.len() as i32;
            sheet.text.replace_range(range.clone(), inserted);
            if delta != 0 {
                for offset in &mut sheet.starts[index + 1..] {
                    *offset = (*offset as i32 + delta) as u32;
                }
            }
            self.revision = Some(buffer.revision());
            self.table.redraw();
        }
        Ok(true)
    }
}
pub fn create(
    window: &Window,
    colors: &Colors,
    sender: app::Sender<Message>,
    id: u64,
    source: u64,
    sep: u8,
) -> (Page, Grid) {
    let (mut group, mut paper) = start(window);
    surface(&mut paper, colors);
    let mut edit = button("Edit Cell", Some(Control::Edit), ButtonLook::Quiet, colors);
    edit.set_tooltip(if cfg!(target_os = "macos") {
        "Edit cell   ↩"
    } else {
        "Edit cell   Enter"
    });
    let mut copy = button("Copy", Some(Control::Copy), ButtonLook::Quiet, colors);
    copy.set_tooltip(&format!(
        "Copy selection   {}",
        crate::actions::shortcuts::CLIPBOARD[0].1
    ));
    copy.set_callback(move |_| sender.send(Message::CopyCells(id)));
    let mut paste = button("Paste", Some(Control::Clipboard), ButtonLook::Quiet, colors);
    paste.set_tooltip(&format!(
        "Paste cells   {}",
        crate::actions::shortcuts::CLIPBOARD[3].1
    ));
    paste.set_callback(move |_| sender.send(Message::PasteCells(id)));
    let mut source_button = action(
        "Source",
        Some(Control::Code),
        ButtonLook::Quiet,
        colors,
        sender,
        Action::Table,
    );
    let mut hint = themed_label(
        if cfg!(target_os = "macos") {
            "Double-click or press Return to edit"
        } else {
            "Double-click or press Enter to edit"
        },
        colors,
    );
    let mut cells = table();
    cells.set_row_header(true);
    cells.set_row_header_width(58);
    cells.set_col_header(true);
    cells.set_col_header_height(28);
    cells.set_tab_cell_nav(true);
    cells.set_col_resize(true);
    cells.set_selection(0, 0, 0, 0);
    let cursor = navigation::Cursor::default();
    let selected = cells.clone();
    let edit_cursor = cursor.clone();
    edit.set_callback(move |_| {
        let (r, c) = edit_cursor.active(&selected);
        sender.send(Message::EditCell(id, r, c));
    });
    let state = Grid {
        source,
        revision: None,
        pending: Weak::new(),
        indexing: None,
        help: hint.label(),
        hint: hint.clone(),
        sheet: Rc::new(RefCell::new(Arc::new(Sheet {
            text: String::new(),
            rows: vec![],
            starts: vec![],
            columns: 0,
            separator: sep,
        }))),
        table: cells.clone(),
        cursor: cursor.clone(),
    };
    let drawing = cursor.clone();
    let sheet = state.sheet.clone();
    let palette = colors.clone();
    appearance::table_cells(&mut cells, move |table, ctx, r, c, x, y, w, h| {
        let p = palette.get();
        let cell = ctx == TableContext::Cell;
        let label = match ctx {
            TableContext::Cell => {
                let s = sheet.borrow();
                s.range(r, c)
                    .map(|span| {
                        let raw = &s.text[span];
                        let truncated: String = raw.chars().take(240).collect();
                        let display = if raw.starts_with('"') {
                            truncated[1..]
                                .strip_suffix('"')
                                .unwrap_or(&truncated[1..])
                                .replace("\"\"", "\"")
                        } else {
                            truncated
                        };
                        display.replace(['\n', '\r', '\t'], " ")
                    })
                    .unwrap_or_default()
            }
            TableContext::RowHeader => format!("{}", r + 1),
            TableContext::ColHeader => format!("Column {}", c + 1),
            _ => return,
        };
        let selected = cell && table.is_selected(r, c);
        let (top, left, bottom, right) = table.get_selection();
        let header = (ctx == TableContext::RowHeader && (top..=bottom).contains(&r))
            || (ctx == TableContext::ColHeader && (left..=right).contains(&c));
        d::push_clip(x, y, w, h);
        let background = if selected {
            p.focus
        } else if cell {
            p.paper
        } else if header {
            Color::color_average(p.chrome, p.focus, 0.42)
        } else {
            p.chrome
        };
        d::set_draw_color(background);
        d::draw_rectf(x, y, w, h);
        d::set_draw_color(p.line);
        d::draw_line(x + w - 1, y, x + w - 1, y + h);
        d::draw_line(x, y + h - 1, x + w, y + h - 1);
        text(
            &label,
            (x + 10, y, w - 14, h),
            Font::Helvetica,
            13,
            if cell {
                p.ink
            } else if header {
                appearance::legible(p.accent, background)
            } else {
                p.muted
            },
        );
        if selected {
            d::set_draw_color(appearance::legible(p.accent, p.focus));
            if (r, c) == drawing.active(table) {
                d::draw_rect(x, y, w, h);
                if appearance::focused(table) {
                    d::draw_rect(x + 1, y + 1, w - 2, h - 2);
                }
            } else {
                if r == top {
                    d::draw_line(x, y, x + w - 1, y);
                }
                if r == bottom {
                    d::draw_line(x, y + h - 1, x + w - 1, y + h - 1);
                }
                if c == left {
                    d::draw_line(x, y, x, y + h - 1);
                }
                if c == right {
                    d::draw_line(x + w - 1, y, x + w - 1, y + h - 1);
                }
            }
        }
        d::pop_clip();
    });
    cells.super_handle_first(false);
    let mut wheel = crate::motion::PixelWheel::default();
    cells.handle(move |table, event| {
        if wheel.table(table, event) {
            return true;
        }
        if event == Event::Push {
            cursor.clear();
        }
        if matches!(event, Event::Focus | Event::Unfocus) {
            table.redraw();
        }
        if event == Event::KeyDown {
            if let Some(action) = crate::actions::shortcuts::workbench_shortcut(true) {
                sender.send(Message::Do(action));
                return true;
            }
            let primary = if cfg!(target_os = "macos") {
                app::is_event_command()
            } else {
                app::is_event_ctrl()
            };
            if !app::is_event_alt()
                && cursor.navigate(table, app::event_key(), app::is_event_shift(), primary)
            {
                return true;
            }
            if primary && !app::is_event_alt() && !app::is_event_shift() {
                let key = app::event_key();
                if key == Key::from_char('c') {
                    sender.send(Message::CopyCells(id));
                    return true;
                }
                if key == Key::from_char('v') {
                    sender.send(Message::PasteCells(id));
                    return true;
                }
                if key == Key::from_char('a') && table.rows() > 0 && table.cols() > 0 {
                    cursor.clear();
                    table.set_selection(0, 0, table.rows() - 1, table.cols() - 1);
                    table.redraw();
                    return true;
                }
            }
        }
        if event == Event::Push
            && app::event_mouse_button() == app::MouseButton::Left
            && app::event_clicks()
            && let Some((TableContext::Cell, r, c, _)) = table.cursor2rowcol()
        {
            table.set_selection(r, c, r, c);
            sender.send(Message::EditCell(id, r, c));
            return true;
        }
        if event == Event::KeyDown
            && matches!(app::event_key(), Key::Enter | Key::KPEnter | Key::F2)
        {
            let (r, c) = cursor.active(table);
            sender.send(Message::EditCell(id, r, c));
            return true;
        }
        false
    });
    end(window, &mut group);
    let colors = colors.clone();
    (
        Page {
            group,
            icon: PaletteIcon::Control(Control::Table),
            git: None,
            json_pad: None,
            utility: None,
            comparison: None,
            hex: None,
            visual_choice: None,
            layout: Box::new(move |x, y, w, h| {
                let p = colors.get();
                paper.resize(x, y, w, h);
                let mut left = x + 8;
                for (widget, width) in [(&mut edit, 93), (&mut copy, 78), (&mut paste, 80)] {
                    let width = if w < 388 { 32 } else { width };
                    widget.resize(left, y + 5, width, 28);
                    left += width + 2;
                }
                if w >= 632 {
                    hint.resize(left + 14, y + 1, w - 397, 36);
                    hint.show();
                } else {
                    hint.hide();
                }
                let width = if w < 388 { 32 } else { 92 };
                source_button.resize(x + w - width - 9, y + 5, width, 28);
                cells.resize(x, y + 38, w, (h - 38).max(1));
                cells.set_color(p.paper);
                appearance::scrollbars([cells.scrollbar(), cells.hscrollbar()], p.paper, p);
            }),
        },
        state,
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_offsets_match_quoted_unicode_ragged_and_empty_fields() {
        for (input, sep) in [
            (
                "\u{feff}name,city,\n\"a,b\",\"東京\n港\",42\n\n\"a\"\"b\",",
                b',',
            ),
            ("a\tb\n\t\n\"abc\"\t\"a\tb\"\n", b'\t'),
        ] {
            let sheet = Sheet::parse(input.to_owned(), sep).unwrap();
            let expected = rows(input, sep, 100).unwrap();
            assert_eq!(sheet.rows.len(), expected.len());
            for (i, (_, _, _, fields)) in expected.into_iter().enumerate() {
                assert_eq!(sheet.range(i as i32, fields.len() as i32), None);
                for (j, span) in fields.into_iter().enumerate() {
                    assert_eq!(sheet.range(i as i32, j as i32), Some(span));
                }
            }
        }
    }

    #[test]
    fn large_csv_supports_the_last_row_without_altering_neighbors() {
        let input = "10015,125.00,In transit,Washington,United States,USD\n".repeat(150_000);
        assert!(input.len() > 7 * 1024 * 1024);
        let sheet = Sheet::parse(input, b',').unwrap();
        assert_eq!(sheet.starts.len(), 900_000);
        assert_eq!(sheet.selection((149_999, 1, 149_999, 1)).unwrap(), "125.00");
        assert_eq!(sheet.range(150_000, 0), None);
        assert!(sheet.selection((0, 0, 149_999, 5)).is_err());
        for name in ["REPORT.CSV", "sheet.TsV"] {
            assert!(is_delimited(std::path::Path::new(name)));
        }
        assert!(!is_delimited(std::path::Path::new("csv.txt")));
    }

    #[test]
    fn rectangular_copy_preserves_tabs_quotes_line_breaks_and_empty_cells() {
        let sheet = Sheet::parse(
            "a,b,c\n1,\"a\"\"b\",4\n2,\"line\nbreak\",9\n3,\"a\tb\"".into(),
            b',',
        )
        .unwrap();
        assert_eq!(sheet.selection((1, 1, 1, 1)).unwrap(), "a\"b");
        let tsv = sheet.selection((1, 1, 3, 2)).unwrap();
        assert_eq!(tsv, "\"a\"\"b\"\t4\n\"line\nbreak\"\t9\n\"a\tb\"\t");
        assert_eq!(
            delimited::matrix(&tsv, b'\t').unwrap()[1],
            ["line\nbreak", "9"]
        );
        assert!(sheet.selection((-1, 0, 0, 1)).is_err());
        let one = Sheet::parse("a\nb".into(), b'\t').unwrap();
        assert_eq!(
            one.replacement(one.range(1, 0).unwrap(), "").unwrap(),
            "\"\""
        );
    }

    #[test]
    fn a_single_field_changes_without_reserializing_neighbors() {
        let sheet =
            Sheet::parse("a,b,c\n1,\"a\"\"b\",4\n2,\"line\nbreak\",9".into(), b',').unwrap();
        let r = sheet.range(1, 1).unwrap();
        assert_eq!(value(&sheet.text, &r), "a\"b");
        let mut t = sheet.text.clone();
        t.replace_range(r.clone(), &sheet.replacement(r, "₹1,000 \"x\"").unwrap());
        assert_eq!(t, "a,b,c\n1,\"₹1,000 \"\"x\"\"\",4\n2,\"line\nbreak\",9");
    }
}
