//! Bounded, line-oriented three-way review. No file writes take place here.
mod changes;
pub(crate) use changes::Changes;
mod incremental;
mod repetitions;
use crate::files::{DiskStamp, Format};
pub(crate) use incremental::update as update_blocks;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{ops::Range, path::PathBuf, sync::Arc};

// Keep all ordinary (non-paged) file sizes eligible for review. The
// separate budget for retained originals still applies across tabs.
pub const LIMIT: usize = crate::large::AUTO_PAGE_BYTES as usize;
pub const DRAFT_LIMIT: usize = LIMIT + (4 << 20);
const STREAM_ROWS: usize = 150_000;
const MAX_ROWS: usize = 2_000_000;
const MAX_EDITS: usize = 300_000;
const LARGE_DRAFT: &str = "Review is over 36 MiB. Use Compare with File or save a separate copy.";
const MAX_CONFLICTS: usize = 2_000;
const MARKERS: [&str; 4] = [
    "<<<<<<< Current",
    "||||||| Original",
    "======= Disk",
    ">>>>>>> Disk",
];
const NO_EOL: &str = " (no final newline)";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Review,
    Compare,
    Previous,
    Next,
    Current,
    Original,
    Disk,
    Both,
    Apply,
    Retry,
    Restart,
    SaveCopy,
}

/// The link survives a restart. Applying a draft still requires a matching open
/// source and fresh checks of both versions. It never authorizes a file write.
#[derive(Clone, Serialize, Deserialize)]
pub struct Link {
    pub path: PathBuf,
    pub source_stamp: Option<DiskStamp>,
    pub source_format: Format,
    pub disk_stamp: DiskStamp,
    pub disk_format: Format,
    pub local: [u8; 32],
    pub disk: [u8; 32],
}

pub fn digest(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

pub enum Output {
    Review {
        source: (u64, u64),
        link: Box<Link>,
        text: crate::files::Text,
        blocks: Vec<Block>,
    },
    Checked {
        source: (u64, u64),
        disk: String,
        changes: Changes,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub span: Range<i32>,
    pub current: Range<i32>,
    pub original: Range<i32>,
    pub disk: Range<i32>,
}

impl Block {
    pub fn resolution(
        &self,
        choice: Choice,
        read: impl Fn(Range<i32>) -> String,
    ) -> Option<String> {
        Some(match choice {
            Choice::Current => read(self.current.clone()),
            Choice::Original => read(self.original.clone()),
            Choice::Disk => read(self.disk.clone()),
            Choice::Both => {
                let mut first = read(self.current.clone());
                let second = read(self.disk.clone());
                if !first.is_empty() && !second.is_empty() && !first.ends_with('\n') {
                    first.push('\n');
                }
                first.push_str(&second);
                first
            }
            _ => return None,
        })
    }
}

pub fn blocks(text: &str) -> Result<Vec<Block>, &'static str> {
    const BROKEN: &str =
        "Incomplete conflict markers. Undo the edit or remove the entire marker block.";
    if text.len() > DRAFT_LIMIT {
        return Err(LARGE_DRAFT);
    }
    let mut markers = Vec::new();
    for (kind, tag) in MARKERS.iter().enumerate() {
        for offset in memchr::memmem::find_iter(text.as_bytes(), tag.as_bytes()) {
            if markers.len() >= MAX_CONFLICTS * 4 {
                return Err("Too many conflicts for interactive review.");
            }
            if offset > 0 && text.as_bytes()[offset - 1] != b'\n' {
                return Err(BROKEN);
            }
            let after = &text[offset + tag.len()..];
            let no_eol = kind < 3 && after.starts_with(NO_EOL);
            let end = offset + tag.len() + if no_eol { NO_EOL.len() } else { 0 };
            let newline = text.as_bytes().get(end) == Some(&b'\n');
            if !newline && !(kind == 3 && end == text.len()) {
                return Err(BROKEN);
            }
            markers.push((
                offset as i32,
                kind,
                (end + usize::from(newline)) as i32,
                no_eol,
            ));
        }
    }
    markers.sort_unstable();
    markers
        .chunks(4)
        .map(|group| {
            if group.len() != 4 || group.iter().enumerate().any(|(i, mark)| i != mark.1) {
                return Err(BROKEN);
            }
            let section = |i: usize| {
                let start = group[i].2;
                let end = group[i + 1].0 - i32::from(group[i].3);
                if end < start {
                    Err(BROKEN)
                } else {
                    Ok(start..end)
                }
            };
            Ok(Block {
                span: group[0].0..group[3].2,
                current: section(0)?,
                original: section(1)?,
                disk: section(2)?,
            })
        })
        .collect()
}

// Ranges refer to original UTF-8 bytes, never to positions in a modified
// document. Only edited rows consume an Edit. The input strings stay alive
// throughout review, so replacement text can be borrowed even for long rows.
struct Edit<'a> {
    side: usize,
    bytes: Range<usize>,
    replacement: &'a str,
}

fn side_text(base: &str, group: &[Edit<'_>], side: usize, span: Range<usize>) -> String {
    let mut result = String::new();
    let mut pos = span.start;
    for change in group.iter().filter(|edit| edit.side == side) {
        result.push_str(&base[pos..change.bytes.start]);
        result.push_str(change.replacement);
        pos = change.bytes.end;
    }
    result.push_str(&base[pos..span.end]);
    result
}

fn rows(text: &str) -> usize {
    memchr::memchr_iter(b'\n', text.as_bytes()).count()
        + usize::from(!text.is_empty() && !text.ends_with('\n'))
}

fn edits<'a>(texts: [&'a Arc<String>; 3], stream: bool) -> Result<Vec<Edit<'a>>, &'static str> {
    let base = texts[0].as_str();
    let mut changes = Vec::new();
    let mut overflow = false;
    let mut emit = |side: usize, old: Range<usize>, new: Range<usize>| {
        if overflow {
            return;
        }
        let before = &base[old.clone()];
        let after = &texts[side + 1][new];
        let mut push = |bytes, replacement| {
            if changes.len() == MAX_EDITS {
                overflow = true;
                return false;
            }
            changes.push(Edit {
                side,
                bytes,
                replacement,
            });
            true
        };
        // Two adjacent substitutions may share only one conflicting row.
        // Never split an insertion or deletion into fictitious line pairs.
        if before.contains('\n') && rows(before) > 1 && rows(before) == rows(after) {
            let mut at = old.start;
            for (line, other) in before
                .split_inclusive('\n')
                .zip(after.split_inclusive('\n'))
            {
                let end = at + line.len();
                if line != other && !push(at..end, other) {
                    break;
                }
                at = end;
            }
        } else if before != after {
            push(old, after);
        }
    };
    if stream {
        crate::workbench::review_ranges(texts, emit)?;
    } else {
        for (side, source) in texts[1..].iter().enumerate() {
            let diff = similar::TextDiff::configure()
                .timeout(std::time::Duration::from_millis(250))
                .diff_lines(base, source.as_str());
            let (mut a, mut b) = (0, 0);
            for op in diff.ops() {
                let end_a = a + diff.old_slices()[op.old_range()]
                    .iter()
                    .map(|s| s.len())
                    .sum::<usize>();
                let end_b = b + diff.new_slices()[op.new_range()]
                    .iter()
                    .map(|s| s.len())
                    .sum::<usize>();
                if op.tag() != similar::DiffTag::Equal {
                    emit(side, a..end_a, b..end_b);
                }
                a = end_a;
                b = end_b;
            }
        }
    }
    if overflow {
        return Err("Too many individual edits. Use Compare with File.");
    }
    let split = changes.partition_point(|e| e.side == 0);
    repetitions::include_copies(base, texts[1], &mut changes[..split]);
    repetitions::include_copies(base, texts[2], &mut changes[split..]);
    changes.sort_unstable_by_key(|edit| (edit.bytes.start, edit.bytes.end, edit.side));
    Ok(changes)
}

fn section(out: &mut String, marker: &str, value: &str) {
    out.push_str(marker);
    let pad = !value.is_empty() && !value.ends_with('\n');
    if pad {
        out.push_str(NO_EOL);
    }
    out.push('\n');
    out.push_str(value);
    if pad {
        out.push('\n');
    }
}

pub fn merge_saved(
    base: &Arc<String>,
    local: &Arc<String>,
    disk: &Arc<String>,
) -> Result<(String, bool), &'static str> {
    let texts = [base, local, disk];
    let mut stream = false;
    for input in texts {
        if input.len() > LIMIT {
            return Err("Use Compare with File for documents over 32 MiB.");
        }
        let count = rows(input);
        if count > MAX_ROWS {
            return Err("Use Compare with File for documents over 2,000,000 lines.");
        }
        stream |= count > STREAM_ROWS || input.len() > crate::document::saved::SMALL;
        if MARKERS
            .iter()
            .any(|marker| memchr::memmem::find(input.as_bytes(), marker.as_bytes()).is_some())
        {
            return Err("Existing conflict markers found. Use Compare with File to review safely.");
        }
    }
    if local == disk || base == disk {
        return Ok((local.as_str().to_owned(), false));
    }
    if base == local {
        return Ok((disk.as_str().to_owned(), false));
    }
    let edits = edits(texts, stream)?;
    let mut result = String::with_capacity(local.len().max(disk.len()));
    let (mut at, mut index, mut conflicts) = (0, 0, 0);
    while index < edits.len() {
        let start = edits[index].bytes.start;
        let mut end = edits[index].bytes.end;
        let first = index;
        index += 1;
        // Build the transitive union of overlapping replacements. Insertions
        // at the same base offset need an explicit ordering decision.
        while index < edits.len()
            && (edits[index].bytes.start < end
                || edits[index].bytes.start == start
                || (end == base.len()
                    && edits[index].bytes.start == end
                    && !edits[index - 1].replacement.is_empty()
                    && !edits[index - 1].replacement.ends_with('\n')))
        {
            end = end.max(edits[index].bytes.end);
            index += 1;
        }
        result.push_str(&base[at..start]);
        let group = &edits[first..index];
        if group.len() == 1 {
            result.push_str(group[0].replacement);
        } else {
            let left = side_text(base, group, 0, start..end);
            let right = side_text(base, group, 1, start..end);
            let original = &base[start..end];
            if left == right || right == original {
                result.push_str(&left);
            } else if left == original {
                result.push_str(&right);
            } else {
                conflicts += 1;
                if conflicts > MAX_CONFLICTS {
                    return Err("More than 2,000 conflicts. Use Compare with File.");
                }
                section(&mut result, MARKERS[0], &left);
                section(&mut result, MARKERS[1], original);
                section(&mut result, MARKERS[2], &right);
                result.push_str(MARKERS[3]);
                result.push('\n');
            }
        }
        if result.len() > DRAFT_LIMIT {
            return Err(LARGE_DRAFT);
        }
        at = end;
    }
    if result.len() + base.len() - at > DRAFT_LIMIT {
        return Err(LARGE_DRAFT);
    }
    result.push_str(&base[at..]);
    Ok((result, conflicts != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merge(base: &str, local: &str, disk: &str) -> Result<(String, bool), &'static str> {
        merge_saved(
            &Arc::new(base.to_owned()),
            &Arc::new(local.to_owned()),
            &Arc::new(disk.to_owned()),
        )
    }

    fn resolve(text: &str, choice: Choice) -> String {
        let mut out = text.to_owned();
        for block in blocks(text).unwrap().into_iter().rev() {
            let replacement = block
                .resolution(choice, |r| text[r.start as usize..r.end as usize].into())
                .unwrap();
            out.replace_range(
                block.span.start as usize..block.span.end as usize,
                &replacement,
            );
        }
        out
    }

    #[test]
    fn disjoint_changes_and_identical_insertions() {
        assert_eq!(
            merge("a\nb\nc", "á\nb\nc", "a\nb\n文").unwrap(),
            ("á\nb\n文".into(), false)
        );
        assert_eq!(
            merge("one\n", "extra\none\n", "extra\none\n").unwrap(),
            ("extra\none\n".into(), false)
        );
        assert_eq!(
            merge("a\nb\nc\n", "x\na\nb\nc\n", "x\na\nb\nd\n").unwrap(),
            ("x\na\nb\nd\n".into(), false)
        );
    }

    #[test]
    fn keep_unrelated_changes_outside_each_conflict() {
        let (text, conflict) = merge("a\nb\nc\nd\ne", "A\nB\nc\nd\nE", "X\nb\nc\nD\nY").unwrap();
        assert!(conflict);
        assert_eq!(blocks(&text).unwrap().len(), 2);
        assert_eq!(resolve(&text, Choice::Current), "A\nB\nc\nD\nE");
        assert_eq!(resolve(&text, Choice::Disk), "X\nB\nc\nD\nY");
        assert_eq!(resolve(&text, Choice::Original), "a\nB\nc\nD\ne");
        assert_eq!(resolve(&text, Choice::Both), "A\nX\nB\nc\nD\nE\nY");
    }

    #[test]
    fn changing_either_copy_of_a_repeated_line_needs_a_decision() {
        let base = "before\nparcel\nparcel\nafter\n";
        for local in [
            "before\nparcel\nafter\n",
            "before\nparcel\nparcel\nparcel\nafter\n",
        ] {
            for disk in [
                "before\nrevised\nparcel\nafter\n",
                "before\nparcel\nrevised\nafter\n",
            ] {
                for (a, b) in [(local, disk), (disk, local)] {
                    let (draft, conflict) = merge(base, a, b).unwrap();
                    assert!(
                        conflict,
                        "Picked a copy silently: {a:?} / {b:?} -> {draft:?}"
                    );
                    assert_eq!(resolve(&draft, Choice::Current), a);
                    assert_eq!(resolve(&draft, Choice::Disk), b);
                    assert_eq!(resolve(&draft, Choice::Original), base);
                }
            }
        }
    }

    #[test]
    fn conflict_boundaries_are_lossless() {
        for (base, local, disk) in [
            ("abc", "mine", "theirs"),
            ("a\n", "b\na\n", "c\na\n"),
            ("", "文", "é\n"),
            ("1\n2\n", "1\n", "1\n日"),
            ("नमस्ते\n", "👍🏽", ""),
            ("a\nb\nc\nd\n", "a\nY\nd\n", "a\nb\nX\n"),
        ] {
            let (text, conflict) = merge(base, local, disk).unwrap();
            assert!(conflict, "{text}");
            assert_eq!(resolve(&text, Choice::Current), local);
            assert_eq!(resolve(&text, Choice::Original), base);
            assert_eq!(resolve(&text, Choice::Disk), disk);
        }
    }
    #[test]
    fn both_alignments_reproduce_every_byte_after_expanding_repeat_runs() {
        let mut variants = Vec::new();
        for sequence in 0..32 {
            let mut text = String::new();
            for bit in 0..5 {
                text.push_str(if sequence & (1 << bit) == 0 {
                    "雪\n"
                } else {
                    "क्ष\n"
                });
            }
            variants.push(Arc::new(text.clone()));
            text.pop();
            variants.push(Arc::new(text));
        }
        variants.extend(["", "a\n", "क्ष\n雪\n", "雪", "\n\n\n"].map(|s| Arc::new(s.to_owned())));
        for (i, base) in variants.iter().enumerate() {
            for (j, local) in variants.iter().enumerate() {
                let disk = &variants[(17 * i + j * 7) % variants.len()];
                for stream in [false, true] {
                    let changes = edits([base, local, disk], stream).unwrap();
                    for (side, expected) in [local, disk].iter().enumerate() {
                        assert_eq!(
                            side_text(base, &changes, side, 0..base.len()),
                            expected.as_str(),
                            "side {side}, stream {stream}, inputs {base:?}/{local:?}/{disk:?}"
                        );
                    }
                }
                let (result, conflicts) = merge_saved(base, local, disk).unwrap();
                assert_eq!(conflicts, !blocks(&result).unwrap().is_empty());
            }
        }
    }

    #[test]
    fn repeated_runs_keep_independent_changes_on_both_sides() {
        let run = "雪\nअ\n".repeat(180);
        let base = format!("first\n{run}last");
        let local = format!("first\n{run}雪\nअ\nlast");
        let disk = format!("first\n{run}new ending");
        assert_eq!(
            merge(&base, &local, &disk).unwrap(),
            (format!("first\n{run}雪\nअ\nnew ending"), false)
        );
        let disk = format!("first\nchanged\n{}last", &run["雪\n".len()..]);
        let (draft, conflict) = merge(&base, &local, &disk).unwrap();
        assert!(conflict);
        assert_eq!(resolve(&draft, Choice::Original), base);
        assert_eq!(resolve(&draft, Choice::Current), local);
        assert_eq!(resolve(&draft, Choice::Disk), disk);
    }

    #[test]
    fn streaming_keeps_independent_insertions_and_deletions_across_a_large_gap() {
        let rows = "parcel-0000\n".repeat(STREAM_ROWS + 1);
        let original = format!("head\n{rows}base\nlast");
        let local = format!("new\nhead\n{rows}local\nlast");
        let disk = format!("head\n{rows}disk\nlast");
        let (draft, conflicts) = merge(&original, &local, &disk).unwrap();
        assert!(conflicts);
        assert_eq!(blocks(&draft).unwrap().len(), 1);
        assert_eq!(resolve(&draft, Choice::Disk), format!("new\n{disk}"));
        assert_eq!(resolve(&draft, Choice::Current), local);
        let (draft, conflicts) = merge(&original, &format!("{rows}base\nlast"), &disk).unwrap();
        assert!(!conflicts);
        assert_eq!(draft, format!("{rows}disk\nlast"));
    }

    #[test]
    fn review_budgets_are_inclusive_and_count_unterminated_lines() {
        let maximum = Arc::new("t".repeat(LIMIT));
        let none = Arc::new(String::new());
        assert_eq!(merge_saved(&none, &maximum, &none).unwrap().0.len(), LIMIT);
        let mut log = "\n".repeat(MAX_ROWS);
        assert_eq!(merge("", &log, "").unwrap().0.len(), MAX_ROWS);
        log.push('x');
        assert!(merge("", &log, "").is_err());
        assert!(
            merge(
                "record",
                &"x".repeat(DRAFT_LIMIT / 2),
                &"y".repeat(DRAFT_LIMIT / 2)
            )
            .is_err()
        );
    }

    #[test]
    fn eof_change_never_joins_two_distinct_lines() {
        let (text, conflict) = merge("a\n", "a", "a\nb\n").unwrap();
        assert!(conflict);
        assert_eq!(resolve(&text, Choice::Disk), "a\nb\n");
        assert_eq!(resolve(&text, Choice::Current), "a");
    }
    #[test]
    fn refuse_partial_markers_and_over_budget_reviews() {
        let (text, _) = merge("0", "1", "2").unwrap();
        assert!(blocks(&text.replace("||||||| Original", "")).is_err());
        assert!(blocks(&text.replace("======= Disk", "======= Disk?")).is_err());
        assert!(merge("orig", &text, "other").is_err());
        assert!(merge("a", "b", &"x".repeat(LIMIT + 1)).is_err());
    }
}
