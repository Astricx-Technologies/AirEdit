mod movement;
pub(crate) use movement::{Caret, Direction, coalesce, ordered};

use crate::buffer::{MAX_RUNS, SKIP_GAP};
use std::{ffi::CString, ops::Range};

pub const LIMIT: usize = 1_000;

// Mouse events are queued. A byte offset belongs only to the pane and
// attached buffer that produced it (including any folded projection).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Origin {
    pub right: bool,
    pub attachment: usize,
}

impl Origin {
    pub fn new(widget: &fltk::text::TextEditor, right: bool) -> Self {
        Self {
            right,
            attachment: crate::buffer::Buffer::attachment(widget),
        }
    }
}

pub enum Edit {
    Move(Direction, bool),
    Insert(String, i32),
    Backspace,
    Delete,
    Copy,
    Cut,
}

fn overlap(last: &Range<i32>, range: &Range<i32>) -> bool {
    range.start < last.end
        || range.start == last.start
        || (range.is_empty() && range.start == last.end)
}

pub fn normalize(mut ranges: Vec<Range<i32>>) -> Vec<Range<i32>> {
    ranges.sort_unstable_by_key(|range| (range.start, range.end));
    let mut result: Vec<Range<i32>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = result.last_mut()
            && overlap(last, &range)
        {
            last.end = last.end.max(range.end);
        } else {
            result.push(range);
        }
    }
    result
}

pub struct Plan {
    pub runs: Vec<(Range<usize>, CString)>,
    pub positions: Vec<Range<i32>>,
}

pub fn distant(end: i32, next: i32) -> bool {
    next - end >= SKIP_GAP as i32
}

/// Read only the text between nearby cursors on the same visible run.
pub fn plan(
    ranges: &[Range<i32>],
    replacement: &str,
    split: impl Fn(i32, i32) -> bool,
    mut read: impl FnMut(Range<i32>) -> String,
) -> Result<Plan, &'static str> {
    prepare(ranges, split, |group| {
        let span = group[0].start..group.last().unwrap().end;
        let source = read(span.clone());
        let mut edit = batch(&source, span.start, group, replacement);
        if edit.text == source {
            edit.text.clear();
            edit.range.end = edit.range.start;
        }
        Ok(Some(edit))
    })
}

/// Resolve offsets and validate the whole command before changing a byte.
/// Split distant ranges or ranges separated by a fold. A row edit
/// must still keep all cursors on the same logical line together.
pub fn prepare(
    ranges: &[Range<i32>],
    split: impl Fn(i32, i32) -> bool,
    mut apply: impl FnMut(&[Range<i32>]) -> Result<Option<crate::indent::Edit>, &'static str>,
) -> Result<Plan, &'static str> {
    let mut runs = Vec::new();
    let mut positions = Vec::with_capacity(ranges.len());
    let mut delta = 0;
    let mut first = 0;
    for (i, range) in ranges.iter().enumerate() {
        if let Some(next) = ranges.get(i + 1)
            && (runs.len() + 1 == MAX_RUNS || !split(range.end, next.start))
        {
            continue;
        }
        let group = &ranges[first..=i];
        first = i + 1;
        let edit = apply(group)?;
        let next = edit.as_ref().map_or(group, |e| &e.selections);
        positions.extend(next.iter().map(|r| r.start + delta..r.end + delta));
        if let Some(edit) = edit
            && (!edit.text.is_empty() || !edit.range.is_empty())
        {
            let span = edit.range;
            delta += edit.text.len() as i32 - span.len() as i32;
            let text = CString::new(edit.text).map_err(|_| "Cannot insert a NUL character.")?;
            runs.push((span.start as usize..span.end as usize, text));
        }
    }
    Ok(Plan { runs, positions })
}

fn batch(
    source: &str,
    origin: i32,
    ranges: &[Range<i32>],
    replacement: &str,
) -> crate::indent::Edit {
    let mut text = String::with_capacity(source.len());
    let mut positions = Vec::with_capacity(ranges.len());
    let mut offset = 0;
    for range in ranges {
        let start = (range.start - origin) as usize;
        let end = (range.end - origin) as usize;
        text.push_str(&source[offset..start]);
        text.push_str(replacement);
        let cursor = origin + text.len() as i32;
        positions.push(cursor..cursor);
        offset = end;
    }
    text.push_str(&source[offset..]);
    crate::indent::Edit {
        range: origin..origin + source.len() as i32,
        text,
        selections: positions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_distant_insertions_do_not_read_the_intervening_file() {
        let ranges: Vec<_> = (0..128)
            .map(|n| {
                let pos = n * SKIP_GAP as i32;
                pos..pos
            })
            .collect();
        let batch = plan(&ranges, "雪", distant, |range| {
            assert!(range.is_empty());
            String::new()
        })
        .unwrap();
        assert_eq!(batch.runs.len(), ranges.len());
        assert_eq!(
            batch.positions.last().unwrap().start,
            ranges.last().unwrap().start + 128 * 3
        );
    }

    #[test]
    fn batch_preserves_adjacent_matches_and_utf8_offsets() {
        let ranges = normalize(vec![3..6, 0..3, 6..6, 0..3]);
        assert_eq!(ranges, [0..3, 3..6]);
        let result = batch("雪雪 and snow", 0, &ranges, "春!");
        assert_eq!(result.text, "春!春! and snow");
        assert_eq!(result.selections, [4..4, 8..8]);
    }

    #[test]
    fn distant_edits_read_only_local_text_and_account_for_unchanged_groups() {
        let far = SKIP_GAP as i32 + 32;
        let mut bytes = 0;
        let edits = plan(
            &[0..3, 4..4, far..far + 1, 2 * far..2 * far + 3],
            "!",
            distant,
            |span| {
                bytes += span.len();
                match span.start {
                    0 => "雪.".into(),
                    n if n == far => "!".into(),
                    _ => "東".into(),
                }
            },
        )
        .unwrap();
        assert_eq!(bytes, 8);
        assert_eq!(edits.runs.len(), 2);
        assert_eq!(edits.runs[0].1.as_bytes(), b"!.!");
        assert_eq!(edits.runs[1].1.as_bytes(), b"!");
        assert_eq!(edits.positions, [1..1, 3..3, far..far, 2 * far..2 * far]);
    }

    #[test]
    fn sparse_typing_does_not_read_intervening_text() {
        let far = 64 << 20;
        let edits = plan(&[0..0, far..far], "雪", distant, |span| {
            assert!(span.is_empty());
            String::new()
        })
        .unwrap();
        assert_eq!(edits.runs.len(), 2);
        assert_eq!(edits.positions, [3..3, far + 6..far + 6]);
    }

    #[test]
    fn overlapping_deletions_are_applied_once() {
        let ranges = normalize(vec![10..12, 11..14, 12..12, 14..14]);
        assert_eq!(ranges.as_slice(), std::slice::from_ref(&(10..14)));
        assert!(batch("text", 10, &ranges, "").text.is_empty());
    }
}
