//! Prepare a reviewed result against immutable, revision-checked inputs.
//! Keep distant edits separate so that native Undo, marks and selections
//! don't treat a few changed records as a whole-file replacement.
use crate::buffer::{Buffer, MAX_RUNS, SKIP_GAP};
use std::{ffi::CString, ops::Range, sync::Arc};

pub(crate) struct Changes {
    runs: Vec<(Range<usize>, CString)>,
    pub matches_disk: bool,
}

impl Changes {
    pub fn prepare(local: String, merged: String, disk: &str) -> Result<Self, &'static str> {
        let matches_disk = merged == disk;
        let mut runs = Vec::new();
        if local != merged {
            let (local, merged) = (Arc::new(local), Arc::new(merged));
            let mut ranges: Vec<(Range<usize>, Range<usize>)> = Vec::new();
            crate::workbench::review_ranges([&local, &merged], |_, old, new| {
                // Keep fine-grained changes on ordinary reviews. On dense ones
                // bound native callbacks, still skipping large unchanged gaps.
                let dense = ranges.len() >= MAX_RUNS / 2;
                if let Some((left, right)) = ranges.last_mut()
                    && dense
                    && old.start - left.end < SKIP_GAP
                {
                    left.end = old.end;
                    right.end = new.end;
                } else {
                    ranges.push((old, new));
                }
            })?;
            // Independent of the line alignment strategy, prove the proposed
            // edits reconstruct the review exactly before touching a widget.
            let (mut a, mut b) = (0, 0);
            const STALE: &str = "Could not match the review exactly. Save a separate copy.";
            for (old, new) in ranges {
                if local[a..old.start] != merged[b..new.start] {
                    return Err(STALE);
                }
                (a, b) = (old.end, new.end);
                let replacement = CString::new(&merged[new]).map_err(|_| STALE)?;
                runs.push((old, replacement));
            }
            if local[a..] != merged[b..] {
                return Err(STALE);
            }
        }
        Ok(Self { runs, matches_disk })
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    // An insertion on a selection boundary belongs outside that selection.
    fn translate(&self, at: i32, end: bool) -> i32 {
        let mut delta = 0;
        for (old, text) in &self.runs {
            let (start, stop) = (old.start as i32, old.end as i32);
            let added = text.as_bytes().len() as i32;
            if at < start || (end && at == start) {
                break;
            }
            if at < stop {
                return start + delta + (at - start).min(added);
            }
            delta += added - (stop - start);
        }
        at + delta
    }

    fn keep_selection(&self, selection: Range<i32>) -> Option<Range<i32>> {
        if self.runs.iter().any(|(old, _)| {
            (old.start as i32) < selection.end && (old.end as i32) > selection.start
        }) {
            return None;
        }
        Some(self.translate(selection.start, false)..self.translate(selection.end, true))
    }

    pub fn apply(&self, buffer: &Buffer, cursor: i32) -> i32 {
        if self.is_empty() {
            return cursor;
        }
        let old = buffer.selection();
        let end = old.as_ref().is_some_and(|s| s.end == cursor);
        let keep = old.and_then(|s| self.keep_selection(s));
        let next = self.translate(cursor, end);
        buffer.unselect();
        buffer.apply_review(&self.runs, next as usize);
        if let Some(range) = keep {
            buffer.select(range);
        }
        buffer.align(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_edits_keep_the_selection_between_them() {
        let original = "a\n東京\nz\n";
        let change = Changes::prepare(original.into(), "β\n東京\nzz\n".into(), "").unwrap();
        assert_eq!(change.keep_selection(2..8), Some(3..9));
        assert_eq!(change.keep_selection(1..8), None);
        assert_eq!(change.translate(2, false), 3);
        assert!(!change.matches_disk);
    }

    #[test]
    fn new_lines_at_either_edge_stay_outside_a_selection() {
        let result = "1\nfirst\n2\nlast";
        let change = Changes::prepare("first\nlast".into(), result.into(), result).unwrap();
        assert_eq!(change.keep_selection(0..6), Some(2..8));
        assert_eq!(change.keep_selection(0..7), None);
        assert!(change.matches_disk);
    }

    #[test]
    fn sparse_and_dense_edits_round_trip_even_without_a_final_newline() {
        let gap = "unmodified\n".repeat(30_000);
        let original = format!("{}{}tail\n", "a\nβ\n".repeat(10_000), gap);
        let result = format!("{}{}tail", "b\nβ\n".repeat(10_000), gap);
        let change = Changes::prepare(original.clone(), result.clone(), "").unwrap();
        assert!(change.runs.len() <= MAX_RUNS);
        let mut actual = original;
        for (span, text) in change.runs.iter().rev() {
            assert!(span.len() < gap.len());
            actual.replace_range(span.clone(), text.to_str().unwrap());
        }
        assert_eq!(actual, result);
    }
}
