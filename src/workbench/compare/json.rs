//! JSON values can include several word marks or entire text changes.
//! Keep the two exact parser ranges local to this comparison.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy)]
pub(super) struct Selection {
    token: u64,
    generation: u64,
    index: Option<usize>,
    pub(super) branch: bool,
    spans: [(i32, i32); 2],
}

impl Selection {
    fn from_result(
        data: &PreparedComparison,
        index: Option<usize>,
        spans: &[Option<Range<i32>>; 2],
        branch: bool,
    ) -> Option<Self> {
        let [Some(a), Some(b)] = spans else {
            return None;
        };
        // An array by key can pair entirely different records. Leave its
        // transfer rules alone. The browser pairs arrays by position.
        if data.source.keyed.is_some() {
            return None;
        }
        for (side, span) in [a, b].into_iter().enumerate() {
            let source = [&data.source.before, &data.source.after][side];
            if span.is_empty() || span.start < 0 || span.end as usize > source.len() {
                return None;
            }
            // Only an explicit "Select this branch" from the JSON parser
            // can cross changes or start on an unchanged brace.
            if !branch {
                let block = data.alignment.hunks.get(index?)?;
                let row = data.source_line(side, span.start).0;
                if !block[side].contains(&row) || data.source_line(side, span.end - 1).0 != row {
                    return None;
                }
            }
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Some(Self {
            token: NEXT.fetch_add(1, Ordering::Relaxed),
            generation: data.generation,
            index,
            branch,
            spans: [(a.start, a.end), (b.start, b.end)],
        })
    }
}

impl PreparedComparison {
    // Work in byte positions on a single physical line. Measuring a range
    // across a newline would use the closing bracket's column for every row.
    pub(super) fn json_line_span(
        &self,
        side: usize,
        span: &Range<usize>,
        pos: i32,
    ) -> Option<Range<usize>> {
        let row = self.source_line(side, pos).0;
        let offsets = self.offsets(side);
        let start = span.start.max(offsets.get(row)? as usize);
        let next = offsets.get(row + 1)? as usize;
        let end = if span.end > next {
            next.saturating_sub(1)
        } else {
            span.end
        };
        (start < end).then_some(start..end)
    }
}

impl Model {
    // Called again on dispatch and after an asynchronous copy. A different
    // result in the same block has a different token, even with no new edits.
    pub(super) fn json_ranges(&self, token: u64) -> Result<[Range<usize>; 2], &'static str> {
        const STALE: &str = "Select the JSON value again in Browse JSON Changes.";
        let item = self.json.get().ok_or(STALE)?;
        if item.token != token
            || self.data.borrow().generation != item.generation
            || self.cursor.get() != item.index
            || !self.inputs_current()
            || self.editors.iter().zip(item.spans).any(|(pane, span)| {
                pane.buffer().and_then(|buf| buf.selection_position()) != Some(span)
            })
        {
            return Err(STALE);
        }
        Ok(item.spans.map(|(a, b)| a as usize..b as usize))
    }

    // Keep both short branches readable while the direction menu is open.
    // For a long or partly clipped branch keep the clicked row visible.
    pub(super) fn branch_bounds(&self, token: u64, pitch: i32) -> Option<(i32, i32)> {
        let selection = self.json.get().filter(|s| s.token == token && s.branch)?;
        let data = self.data.borrow();
        let mut top = i32::MAX;
        let mut bottom = 0;
        for (side, (start, end)) in selection.spans.into_iter().enumerate() {
            let pane = &self.editors[side];
            let rows = data.source_line(side, end - 1).0 - data.source_line(side, start).0 + 1;
            if rows > 8 {
                return None;
            }
            let y = pane.position_to_xy(start).1;
            let last = y + rows as i32 * pitch;
            if y < pane.y() || last > pane.y() + pane.h() - 9 {
                return None;
            }
            top = top.min(y);
            bottom = bottom.max(last);
        }
        (bottom - top <= 8 * pitch).then_some((top, bottom - top))
    }

    pub(super) fn json_at(
        &self,
        side: usize,
        pos: i32,
        point: Option<(i32, i32)>,
    ) -> Option<TransferPart> {
        let token = self.json.get()?.token;
        let span = &self.json_ranges(token).ok()?[side];
        if let Some((x, y)) = point {
            let pane = &self.editors[side];
            if pos < 0 || !span.contains(&(pos as usize)) {
                return None;
            }
            let data = self.data.borrow();
            let segment = data.json_line_span(side, span, pos)?;
            let (left, top) = pane.position_to_xy(segment.start as i32);
            let right = pane.position_to_xy(segment.end as i32).0;
            let height = appearance::row_geometry(pane, self.spacing.get()).0;
            if x < pane.x() + pane.linenumber_width() + 3
                || x >= pane.x() + pane.w() - 9
                || !(left..right).contains(&x)
                || !(top..top + height).contains(&y)
            {
                return None;
            }
        } else if !((span.start as i32)..=(span.end as i32)).contains(&pos) {
            return None;
        }
        Some(TransferPart::JsonValue(token))
    }
}

impl CompareView {
    pub(crate) fn has_json_pair(&self) -> bool {
        self.model.json.get().is_some_and(|item| {
            self.model.json_ranges(item.token).is_ok_and(|spans| {
                let data = self.model.data.borrow();
                (0..2).all(|side| {
                    let pane = &self.model.editors[side];
                    let row = data.source_line(side, spans[side].start as i32).0;
                    self.model
                        .viewport(
                            side,
                            (Model::top(pane) - 1) as usize,
                            crate::motion::offset(pane),
                        )
                        .contains(&row)
                })
            })
        })
    }

    // Retain the destination only until the refresh that reflects this edit.
    // A new edit, a different pane or a moved caret takes precedence.
    pub(crate) fn copied_json_value(&self, dest: usize, caret: i32) {
        self.copied_value.set(Some((self.current(), dest, caret)));
        self.model.json.set(None);
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_delayed_value(&self) -> Result<Message, &'static str> {
        let side = self.selected.get();
        let mark = self
            .model
            .json_at(side, self.editor(side).insert_position(), None)
            .ok_or("Missing paired selection")?;
        self.model
            .copy_menu(Some(mark))
            .into_iter()
            .find_map(|(_, request)| {
                matches!(
                    request,
                    Message::Transfer(Transfer {
                        mark: Some(TransferPart::JsonValue(_)),
                        ..
                    })
                )
                .then_some(request)
            })
            .ok_or("Missing JSON transfer")
    }

    pub(crate) fn reveal_json(&mut self, spans: [Option<Range<i32>>; 2], branch: bool) -> bool {
        let preferred = self.selected.get();
        let active = if spans[preferred].is_some() {
            preferred
        } else {
            1 - preferred
        };
        let paired = spans.iter().all(Option::is_some);
        let Some(focus) = spans[active].as_ref() else {
            return false;
        };
        self.selected.set(active);
        self.model.select_line(active, focus.start);
        let snapshot = self.model.data.borrow();
        let selection = Selection::from_result(&snapshot, self.model.cursor.get(), &spans, branch);
        self.model.json.set(selection);
        for (side, span) in spans.into_iter().enumerate() {
            let editor = &mut self.model.editors[side];
            if let Some(range) = span {
                let (line, start) = snapshot.source_line(side, range.start);
                let pitch = appearance::row_geometry(editor, self.model.spacing.get())
                    .0
                    .max(1);
                let context = (editor.h() / pitch / 2).max(0);
                let mut row = (line as i32 + 1 - context).max(1);
                if let Some([_, mut bar]) = appearance::text_scrollbars(editor)
                    && bar.visible()
                {
                    row = row.min((bar.maximum() as i32).max(1));
                    bar.set_value(f64::from(row));
                }
                snapshot.reveal_field(editor, side, line, &(start..range.end as usize), row);
            } else if let Some(mut buffer) = editor.buffer() {
                buffer.unselect();
            }
        }
        drop(snapshot);
        let _ = self.model.editors[active].take_focus();
        self.model
            .carets
            .set(self.model.editors.each_ref().map(|e| e.insert_position()));
        // Paired jumps have independently measured destinations. A one-sided
        // jump should still bring the other pane to the corresponding context.
        if paired {
            self.model
                .scroll
                .set(self.model.editors.each_ref().map(Model::top));
            self.model.insets.set([0, 0]);
        } else {
            self.sync_scroll(true);
        }
        self.transfer.redraw();
        selection.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::{compare::dense_tests::fixture, json_diff};

    #[test]
    fn exact_value_preserves_other_fields_escaping_and_all_surrounding_bytes() {
        let raw = [
            r#"{"city":"東京","price":15, "count":3}"#,
            r#"{"price": 113,"city":"Z\u00fcrich", "count":4}"#,
        ];
        let data = fixture(raw[0].into(), raw[1].into(), false);
        let root = json_diff::compare(raw, || false).unwrap();
        let city = root
            .children
            .iter()
            .find(|entry| entry.label == "city")
            .unwrap();
        let selection = Selection::from_result(&data, Some(0), &city.spans, false).unwrap();
        let values = ["東京", r"Z\u00fcrich"];
        for dest in [0, 1] {
            let plan = data
                .json_replacement(dest, selection.spans.map(|(a, b)| a as usize..b as usize))
                .unwrap();
            let mut text = raw[dest].to_owned();
            let target = plan.target.start as usize..plan.target.end as usize;
            text.replace_range(target, plan.prepare().unwrap().to_str().unwrap());
            assert_eq!(text, raw[dest].replace(values[dest], values[1 - dest]));
        }
        assert_ne!(
            selection.token,
            Selection::from_result(&data, Some(0), &city.spans, false)
                .unwrap()
                .token
        );
    }

    #[test]
    fn explicit_branch_copy_can_start_on_context_and_span_independent_edits() {
        let branch = [
            "{\n    \"city\": \"東京\",\n    \"id\": 8,\n    \"amount\": 2.50\n  }",
            "{\n    \"city\": \"Zürich\",\n    \"id\": 8,\n    \"amount\": 3.40,\n    \"open\": true\n  }",
        ];
        let invoice = |i: usize, value: usize| {
            format!(
                "{{\n  \"store\": {},\n  \"total\": {i}\n}}\n",
                branch[value]
            )
        };
        let raw = [invoice(0, 0), invoice(1, 1)];
        let data = fixture(raw[0].clone(), raw[1].clone(), false);
        let root = json_diff::compare([&raw[0], &raw[1]], || false).unwrap();
        let store = root.children.iter().find(|e| e.label == "store").unwrap();
        assert!(data.alignment.hunks.len() >= 3);
        assert!(Selection::from_result(&data, None, &store.spans, false).is_none());
        let selected = Selection::from_result(&data, None, &store.spans, true).unwrap();
        assert!(selected.branch);
        for (dest, mut result) in raw.into_iter().enumerate() {
            let spans = selected.spans.map(|(a, b)| a as usize..b as usize);
            let plan = data.json_replacement(dest, spans).unwrap();
            let target = plan.target.start as usize..plan.target.end as usize;
            result.replace_range(target, plan.prepare().unwrap().to_str().unwrap());
            assert_eq!(result, invoice(dest, 1 - dest));
        }
    }

    #[test]
    fn branch_hit_testing_excludes_the_key_newlines_and_adjacent_fields() {
        let src = "{\n  \"ids\": [\n    41,\n\n    42\n  ], \"price\": 1\n}";
        let data = fixture(src.into(), src.replace("41", "0"), false);
        let span = src.find('[').unwrap()..src.find(']').unwrap() + 1;
        let hit = |at: usize| data.json_line_span(0, &span, at as i32).map(|r| &src[r]);
        assert_eq!(hit(span.start), Some("["));
        assert_eq!(hit(src.find("41").unwrap()), Some("    41,"));
        assert_eq!(hit(src.find("\n\n").unwrap() + 1), None);
        assert_eq!(hit(span.end - 1), Some("  ]"));
        assert_eq!(hit(src.len() - 1), None);
    }

    #[test]
    fn a_branch_cannot_transfer_a_missing_value_or_bypass_keyed_matching() {
        let mut data = fixture("[\n1\n]".into(), "[2]".into(), false);
        let pair = [Some(0..5), Some(0..3)];
        assert!(Selection::from_result(&data, None, &pair, true).is_some());
        for spans in [
            [Some(0..5), None],
            [None, Some(0..3)],
            [Some(-1..3), Some(0..3)],
            [Some(0..5), Some(0..4)],
            [Some(0..5), Some(1..1)],
        ] {
            assert!(Selection::from_result(&data, None, &spans, true).is_none());
        }
        data.source.keyed = Some(keyed::Options {
            delimiter: None,
            path: String::new(),
            key: "id".into(),
            ignore: String::new(),
        });
        assert!(Selection::from_result(&data, Some(0), &pair, true).is_none());
    }

    #[test]
    fn inline_value_transfers_require_a_pair_within_one_text_change() {
        let mut data = fixture("1\n2\n3".into(), "4\n2\n5".into(), false);
        let pair = [Some(0..1), Some(0..1)];
        assert!(Selection::from_result(&data, Some(0), &pair, false).is_some());
        for spans in [
            [None, Some(0..1)],
            [Some(0..1), Some(4..5)],
            [Some(0..1), Some(0..5)],
            [Some(0..1), Some(0..12)],
        ] {
            assert!(Selection::from_result(&data, Some(0), &spans, false).is_none());
        }
        data.source.keyed = Some(keyed::Options {
            delimiter: None,
            path: String::new(),
            key: "id".into(),
            ignore: String::new(),
        });
        assert!(Selection::from_result(&data, Some(0), &pair, false).is_none());
    }
}
