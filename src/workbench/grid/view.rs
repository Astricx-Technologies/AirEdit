//! Views only permute record IDs. A field always writes through the original
//! byte range and the file's quoting, adjacent fields and order stay intact.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum View {
    Ascending,
    Descending,
    Filter,
    Freeze,
    Reset,
}
pub(crate) struct Projection {
    owner: Weak<()>,
    revision: u64,
    rows: Vec<u32>,
    column: i32,
    header: bool,
}
impl Sheet {
    pub(super) fn visible_rows(&self) -> usize {
        self.order.as_ref().map_or(self.rows.len(), Vec::len)
    }
    pub(super) fn source_row(&self, row: i32) -> Option<usize> {
        let index = usize::try_from(row).ok()?;
        match self.order.as_ref() {
            Some(order) => order.get(index).map(|v| *v as usize),
            None => Some(index),
        }
    }
    fn project_rows(&self, mode: View, col: i32, header: bool, query: &str) -> Vec<u32> {
        let all = 0..self.visible_rows() as u32;
        if all.is_empty() {
            return Vec::new();
        }
        let start = usize::from(header);
        // Compare borrowed cell slices. Parsed numbers sort before text.
        let key = |i: u32| {
            self.range(i as i32, col)
                .map_or("", |r| self.text[r].trim().trim_matches('"'))
        };
        // Keep only matching indices. Retaining a full index after each narrow
        // filter otherwise costs four bytes per source row even for one match.
        let mut rows = if mode == View::Filter {
            let matcher = regex::RegexBuilder::new(&regex::escape(query))
                .case_insensitive(true)
                .build()
                .ok();
            all.filter(|&i| {
                (header && i == 0)
                    || matcher.as_ref().is_some_and(|m| {
                        let field = key(i);
                        if field.contains("\"\"") {
                            m.is_match(&field.replace("\"\"", "\""))
                        } else {
                            m.is_match(field)
                        }
                    })
            })
            .collect::<Vec<_>>()
        } else {
            let mut rows: Vec<_> = all.collect();
            rows[start..].sort_unstable_by(|&a, &b| {
                let (x, y) = (key(a), key(b));
                let numeric = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite());
                let order = match (numeric(x), numeric(y)) {
                    (Some(n), Some(m)) => n.total_cmp(&m),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    _ => x.cmp(y),
                };
                (if mode == View::Descending {
                    order.reverse()
                } else {
                    order
                })
                .then_with(|| a.cmp(&b))
            });
            rows
        };
        if let Some(original) = &self.order {
            for r in &mut rows {
                *r = original[*r as usize];
            }
        }
        rows
    }
}
impl Grid {
    pub(crate) fn view(
        &mut self,
        id: u64,
        mode: View,
        query: String,
        sender: app::Sender<Message>,
    ) -> Result<(), &'static str> {
        let revision = self
            .revision
            .ok_or("Wait for the table to finish indexing.")?;
        if self.paste_pending() || self.projection.is_some() {
            return Err("Finish the pending table operation first.");
        }
        let (_, col) = self.cursor.active(&self.table);
        if !(0..self.table.cols()).contains(&col) {
            return Err("Select a column first.");
        }
        if mode == View::Freeze {
            let pin = if self.frozen.get().is_some() {
                None
            } else {
                Some(col)
            };
            self.frozen.set(pin);
            let count = self.sheet.borrow().rows.len();
            self.fit_row_numbers(count);
            self.table.redraw();
            self.focus();
            return Ok(());
        }
        if mode == View::Reset {
            if self.sheet.borrow().order.is_none() {
                self.hint.set_label(&self.help);
                return Ok(());
            }
            self.show_order(None, col);
            return Ok(());
        }
        if query.len() > 1024 || (mode == View::Filter && query.is_empty()) {
            return Err("Enter a filter between 1 and 1,024 bytes.");
        }
        let snapshot = self.sheet.borrow().clone();
        let token = Arc::new(());
        let owner = Arc::downgrade(&token);
        let header = self.headers.value();
        std::thread::Builder::new()
            .name("table-view".into())
            .spawn(move || {
                let rows = snapshot.project_rows(mode, col, header, &query);
                drop(snapshot);
                if owner.strong_count() > 0 {
                    sender.send(Message::TableRows(
                        id,
                        Box::new(Projection {
                            owner,
                            revision,
                            rows,
                            column: col,
                            header,
                        }),
                    ));
                }
            })
            .map_err(|_| "Could not start table view.")?;
        self.projection = Some(token);
        self.view_button.set_label("Working…");
        Ok(())
    }
    pub(crate) fn project(&mut self, result: Projection) {
        if !self
            .projection
            .as_ref()
            .is_some_and(|t| result.owner.ptr_eq(&Arc::downgrade(t)))
        {
            return;
        }
        self.projection = None;
        self.view_button
            .set_label(if self.sheet.borrow().order.is_some() {
                "View •"
            } else {
                "View"
            });
        if self.revision != Some(result.revision) || self.headers.value() != result.header {
            return;
        }
        if result.rows.len() <= usize::from(result.header) {
            self.hint.set_label("No matches · Previous view kept");
            return;
        }
        self.show_order(Some(result.rows), result.column);
    }
    fn show_order(&mut self, order: Option<Vec<u32>>, column: i32) {
        let mut shared = self.sheet.borrow_mut();
        let Some(sheet) = Arc::get_mut(&mut shared) else {
            return;
        };
        let active = order.is_some();
        sheet.order = order;
        let rows = sheet.visible_rows() as i32;
        drop(shared);
        self.view_button
            .set_label(if active { "View •" } else { "View" });
        self.hint.set_label(&self.help);
        self.table.set_rows(rows);
        self.table.set_row_height_all(27);
        self.cursor.clear();
        let first = i32::from(rows > 1 && self.headers.value());
        self.table.set_selection(first, column, first, column);
        self.table.set_row_position(0);
        self.table.redraw();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn narrow_filter_keeps_only_the_matching_indices() {
        let mut text = String::from("Name,Id\n");
        text.push_str(&"A,1\n".repeat(99_998));
        text.push_str("Final,2\n");
        let sheet = Sheet::parse(text, b',').unwrap();
        let result = sheet.project_rows(View::Filter, 0, true, "final");
        assert_eq!(result, [0, 99_999]);
        assert!(result.capacity() <= 8);
        assert!(
            sheet
                .project_rows(View::Filter, 0, false, "absent")
                .is_empty()
        );
    }

    #[test]
    fn projection_composes_preserves_header_and_maps_edits_to_source() {
        let mut s = Sheet::parse("City,Price\nParis,10\nRome,1\nPARIS,2\n".into(), b',').unwrap();
        s.order = Some(s.project_rows(View::Ascending, 1, true, ""));
        assert_eq!(s.order.as_deref(), Some([0, 2, 3, 1].as_slice()));
        s.order = Some(s.project_rows(View::Filter, 0, true, "par"));
        assert_eq!(s.selection((1, 0, 2, 1)).unwrap(), "PARIS\t2\nParis\t10");
        let range = s.range(1, 1).unwrap();
        assert_eq!(&s.text[range.clone()], "2");
        assert_eq!(range.start, s.text.find("2\n").unwrap());
        assert!(s.range(3, 1).is_none());
    }
}
