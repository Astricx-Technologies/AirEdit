//! Derive byte ranges from the immutable comparison. Large replacements
//! can be prepared on a worker without borrowing either live FLTK buffer.
use super::{CompareView, PreparedComparison, Source, TransferPart};
use std::{ffi::CString, ops::Range};

pub(crate) struct Replacement {
    pub target: Range<i32>,
    source: Source,
    span: Range<usize>,
}

impl Replacement {
    pub fn len(&self) -> usize {
        self.span.len()
    }

    pub fn prepare(self) -> Result<CString, &'static str> {
        self.source.copy_cstring(self.span)
    }
}

fn check_size(bytes: usize, lines: usize, keyed: bool) -> Result<(), &'static str> {
    if lines > super::source::MAX_ROWS {
        return Err("This change would exceed eight million lines.");
    }
    if keyed && bytes > 16 << 20 {
        return Err("This change would exceed 16 MiB for a keyed comparison.");
    }
    if bytes > crate::tools::DIFF_BYTES {
        return Err("This change would exceed 128 MiB per side.");
    }
    Ok(())
}

impl PreparedComparison {
    // Word marks lie within a single physical line. Recompute their byte
    // positions from the same checked snapshot used to paint the two panes.
    fn marked_replacement(
        &self,
        index: usize,
        side: usize,
        mark: crate::actions::Underline,
        cache: &super::inline::Cache,
    ) -> Result<Replacement, &'static str> {
        const MISSING: &str = "Choose an underlined difference again.";
        let block = self.alignment.hunks.get(index).ok_or(MISSING)?;
        let pair = self.pair(&block, mark.row, cache).ok_or(MISSING)?;
        let bytes = |i: usize| {
            let start = self.offsets(i).at(pair[i].line) as usize;
            let range = pair[i].marks().nth(mark.part)?;
            Some(start + range.start..start + range.end)
        };
        let other = 1 - side;
        let target = bytes(side).ok_or(MISSING)?;
        let span = bytes(other).ok_or(MISSING)?;
        let docs = [&self.source.before, &self.source.after];
        // The mark ends before any line delimiter. The target is an
        // existing physical row, so this edit cannot add a line.
        let size = docs[side].len() - target.len() + span.len();
        check_size(size, self.offsets(side).len() - 1, false)?;
        Ok(Replacement {
            target: target.start as i32..target.end as i32,
            source: docs[other].clone(),
            span,
        })
    }

    pub(super) fn json_replacement(
        &self,
        side: usize,
        spans: [Range<usize>; 2],
    ) -> Result<Replacement, &'static str> {
        let target = &spans[side];
        let span = spans[1 - side].clone();
        let sources = [&self.source.before, &self.source.after];
        // JSON values exclude surrounding whitespace and the final LF.
        // The line index gives the net growth without scanning either value.
        let breaks = |i: usize| {
            self.source_line(i, spans[i].end as i32 - 1).0
                - self.source_line(i, spans[i].start as i32).0
        };
        check_size(
            sources[side].len() - target.len() + span.len(),
            self.offsets(side).len() - 1 - breaks(side) + breaks(1 - side),
            false,
        )?;
        Ok(Replacement {
            target: target.start as i32..target.end as i32,
            source: sources[1 - side].clone(),
            span,
        })
    }

    fn history_line(&self, index: usize, row: usize) -> Result<Replacement, &'static str> {
        const ERR: &str =
            "Select a changed pair of lines, or use the arrow for the whole difference.";
        let pair = self.alignment.hunks.get(index).ok_or(ERR)?;
        if pair.iter().any(|r| row >= r.len()) {
            return Err(ERR);
        }
        let range = |side: usize| {
            let n = pair[side].start + row;
            let idx = self.offsets(side);
            let start = idx.at(n) as usize;
            let mut end = idx.at(n + 1) as usize;
            let source = [&self.source.before, &self.source.after][side];
            // Preserve the target's line break, including EOF without LF.
            if end > start && (end < source.len() || source.tail() == Some(b'\n')) {
                end -= 1;
            }
            start..end
        };
        let (span, target) = (range(0), range(1));
        check_size(
            self.source.after.len() - target.len() + span.len(),
            self.offsets(1).len() - 1,
            false,
        )?;
        Ok(Replacement {
            target: target.start as i32..target.end as i32,
            source: self.source.before.clone(),
            span,
        })
    }

    fn replacement(&self, index: usize, side: usize) -> Result<Replacement, &'static str> {
        const MISSING: &str = "Select a difference to copy.";
        let sources = [&self.source.before, &self.source.after];
        let other = 1 - side;
        let mut lines = self.offsets(side).len() - 1;
        let (target, source, span) = if self.source.keyed.is_some() {
            let item = self
                .records
                .as_ref()
                .ok()
                .and_then(|r| r.get(index))
                .ok_or(MISSING)?;
            let (target, insert) = item.transfer(side);
            if let Some(text) = insert {
                (target, Source::shared(text.clone()), 0..text.len())
            } else {
                (target, sources[other].clone(), item.spans[other].clone())
            }
        } else {
            let hunk = self.alignment.hunks.get(index).ok_or(MISSING)?;
            lines = lines - hunk[side].len() + hunk[other].len();
            let bytes = |i: usize| {
                let offsets = self.offsets(i);
                offsets.at(hunk[i].start) as usize..offsets.at(hunk[i].end) as usize
            };
            (bytes(side), sources[other].clone(), bytes(other))
        };
        let size = sources[side].len() - target.len() + span.len();
        let keyed = self.source.keyed.is_some();
        if keyed && lines + span.len() >= super::source::MAX_ROWS {
            // Keyed spans need not be complete rows. Only count separators
            // if even a span consisting entirely of LFs could reach the cap.
            let count = |s: &Source, r: Range<usize>| {
                let bytes = s.slice(r);
                memchr::memchr_iter(b'\n', bytes.as_bytes()).count()
            };
            let before = sources[side];
            let breaks =
                before.newlines() - count(before, target.clone()) + count(&source, span.clone());
            let last = if target.end < before.len() {
                before.tail()
            } else if !span.is_empty() {
                source
                    .flat()
                    .and_then(|s| s.as_bytes().get(span.end - 1))
                    .copied()
            } else {
                target
                    .start
                    .checked_sub(1)
                    .and_then(|i| before.flat()?.as_bytes().get(i))
                    .copied()
            };
            lines = breaks + usize::from(size != 0 && last != Some(b'\n'));
        }
        check_size(size, lines, keyed)?;
        Ok(Replacement {
            target: target.start as i32..target.end as i32,
            source,
            span,
        })
    }
}

impl CompareView {
    pub(crate) fn replacement(
        &self,
        side: usize,
        mark: Option<TransferPart>,
    ) -> Result<Replacement, &'static str> {
        if side > 1 || self.pending || !self.is_current() {
            return Err("Updating the differences…");
        }
        if self.unified() {
            return Err("Switch to Side by side to transfer differences.");
        }
        let data = self.model.data.borrow();
        if let Some(TransferPart::JsonValue(token)) = mark {
            return data.json_replacement(side, self.model.json_ranges(token)?);
        }
        let index = self.model.cursor.get().ok_or("No change selected.")?;
        if let Some(TransferPart::HistoryLine(row)) = mark {
            if self.timeline.is_none() || side != 1 || data.source.keyed.is_some() {
                return Err("Choose a line in Local History.");
            }
            return data.history_line(index, row);
        }
        if let Some(TransferPart::Text(part)) = mark {
            return data.marked_replacement(index, side, part, &self.model.words);
        }
        data.replacement(index, side)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_one_history_row_inside_a_larger_hunk() {
        let data =
            super::super::dense_tests::fixture("Jaipur\n187\n".into(), "Delhi\n224".into(), false);
        let plan = data.history_line(0, 1).unwrap();
        let mut live = "Delhi\n224".to_owned();
        live.replace_range(
            plan.target.start as usize..plan.target.end as usize,
            plan.prepare().unwrap().to_str().unwrap(),
        );
        assert_eq!(live, "Delhi\n187");
        assert!(data.history_line(0, 2).is_err());
    }
    #[test]
    fn replacements_in_repeated_records_do_not_steal_neighboring_rows() {
        let mut a = "ordinary\n".repeat(132_000);
        let mut b = a.clone();
        for row in [1, 65_535, 110_000] {
            let at = row * "ordinary\n".len();
            b.replace_range(at..at + 8, "modified");
        }
        a.push_str("left edit");
        b.push_str("right edit");
        for (old, new) in [(&a, &b), (&b, &a)] {
            let result = super::super::dense_tests::fixture(old.clone(), new.clone(), false);
            let expected = [1, 65_535, 110_000, 132_000].map(|i| [i..i + 1, i..i + 1]);
            assert_eq!(result.alignment.hunks.iter().collect::<Vec<_>>(), expected);
            for (index, row) in [1, 65_535, 110_000, 132_000].into_iter().enumerate() {
                for side in 0..2 {
                    let target = [old, new][side];
                    let source = [new, old][side];
                    let plan = result.replacement(index, side).unwrap();
                    let start = row * "ordinary\n".len();
                    let end = |s: &str| {
                        if row == 132_000 {
                            s.len()
                        } else {
                            start + "ordinary\n".len()
                        }
                    };
                    assert_eq!(plan.target, start as i32..end(target) as i32);
                    let replacement = plan.prepare().unwrap();
                    assert_eq!(
                        replacement.to_bytes(),
                        &source.as_bytes()[start..end(source)]
                    );
                }
            }
        }
    }

    #[test]
    fn exact_comparison_limits_are_inclusive() {
        assert!(check_size(128 << 20, 8_000_000, false).is_ok());
        assert!(check_size((128 << 20) + 1, 5, false).is_err());
        assert!(check_size(12 << 20, 8_000_001, false).is_err());
        assert!(check_size(16 << 20, 8_000_000, true).is_ok());
        assert!(check_size((16 << 20) + 1, 2, true).is_err());
        assert!(check_size(12 << 20, 8_000_001, true).is_err());
    }

    #[test]
    fn keyed_copy_preserves_json_delimiters_and_csv_column_order() {
        use super::super::{Comparison, keyed};
        for (left, right, delimiter) in [
            (
                r#"[{"id":1}]"#,
                r#"[{"id":1},{"id":2,"city":"東京"}]"#,
                None,
            ),
            (
                "id,city\n1,Basel\n",
                "city,id\nBasel,1\nParis,2\n",
                Some(b','),
            ),
        ] {
            let rules = keyed::Options {
                delimiter,
                key: "id".into(),
                ignore: String::new(),
                path: String::new(),
            };
            let data = Comparison {
                revisions: [1, 1],
                ids: [1, 2],
                page: None,
                keyed: Some(rules.clone()),
                original: "a".into(),
                modified: "b".into(),
                ignore: false,
                before: Source::from(left.to_string()),
                after: Source::from(right.to_string()),
            }
            .prepare_checked()
            .unwrap();
            for side in 0..2 {
                let plan = data.replacement(0, side).unwrap();
                let range = plan.target.clone();
                let mut changed = [left, right][side].to_owned();
                let value = plan.prepare().unwrap();
                changed.replace_range(
                    range.start as usize..range.end as usize,
                    value.to_str().unwrap(),
                );
                assert!(
                    keyed::compare([&changed, [left, right][1 - side]], &rules)
                        .unwrap()
                        .is_empty(),
                    "{changed}"
                );
            }
        }
    }

    fn copy_part(
        text: [&str; 2],
        side: usize,
        row: usize,
        part: usize,
    ) -> Result<String, &'static str> {
        let data = super::super::dense_tests::fixture(text[0].into(), text[1].into(), false);
        let plan = data.marked_replacement(
            0,
            side,
            crate::actions::Underline { row, part },
            &super::super::inline::Cache::default(),
        )?;
        let mut result = text[side].to_owned();
        let target = plan.target.start as usize..plan.target.end as usize;
        let value = plan.prepare()?;
        result.replace_range(target, value.to_str().unwrap());
        Ok(result)
    }

    #[test]
    fn transfer_one_field_without_overwriting_nearby_edits() {
        let text = [
            "Header\n102.95      12\n103.95      13\n104.95      14",
            "Header\n158.95      55\n159.95      56\n160.95      57",
        ];
        assert_eq!(
            copy_part(text, 1, 1, 0).unwrap(),
            text[1].replace("159", "103")
        );
        assert_eq!(
            copy_part(text, 0, 1, 1).unwrap(),
            text[0].replace(" 13", " 56")
        );
        assert_eq!(
            copy_part(text, 1, 2, 1).unwrap(),
            text[1].replace(" 57", " 14")
        );
        for (row, part) in [(0, 2), (3, 0), (usize::MAX, 0), (0, usize::MAX)] {
            assert!(copy_part(text, 1, row, part).is_err());
        }
        assert!(copy_part(["before\napple\n", "before\none\ntwo\n"], 0, 0, 0).is_err());
    }

    #[test]
    fn transfers_preserve_graphemes_and_line_boundaries() {
        let text = [
            "item 👩‍💻, city e\u{301} / end\n",
            "item 👩‍🔬, city e\u{302} / end\n",
        ];
        assert_eq!(
            copy_part(text, 0, 0, 0).unwrap(),
            text[0].replace("👩‍💻", "👩‍🔬")
        );
        assert_eq!(
            copy_part(text, 1, 0, 1).unwrap(),
            text[1].replace('\u{302}', "\u{301}")
        );
        for pair in [
            ["मेरी किताब\n", "मेरी नई किताब\n"],
            ["prefix\n", "prefix 東京\n"],
            ["a-b\n", "ab\n"],
        ] {
            for side in 0..2 {
                assert_eq!(copy_part(pair, side, 0, 0).unwrap(), pair[1 - side]);
            }
        }
    }
}
