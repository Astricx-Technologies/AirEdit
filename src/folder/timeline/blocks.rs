//! Inverse edits for batches that change the line count. Boundaries are on
//! complete UTF-8 lines including their terminators, so insertions, removals
//! and a missing final newline all have an unambiguous representation.
use super::*;
use std::time::Duration;

const MAX_LINES: usize = 250_000;

fn lines(text: &str) -> io::Result<Vec<&str>> {
    let lines = text
        .split_inclusive('\n')
        .take(MAX_LINES + 1)
        .collect::<Vec<_>>();
    if lines.len() > MAX_LINES {
        return Err(files::invalid(
            "Too many lines for block review. Use Undo Last Folder Edit.",
        ));
    }
    Ok(lines)
}

fn offsets(lines: &[&str]) -> Vec<usize> {
    let mut at = vec![0];
    for s in lines {
        at.push(at.last().unwrap() + s.len());
    }
    at
}

pub(in crate::folder) fn inverse(
    current: &str,
    original: &str,
    bytes: &mut usize,
) -> io::Result<Vec<Sample>> {
    let left = offsets(&lines(current)?);
    let right = offsets(&lines(original)?);
    let changes = similar::TextDiff::configure()
        .timeout(Duration::from_millis(100))
        .diff_lines(current, original);
    let mut rows = vec![];
    for op in changes.ops() {
        if op.tag() == similar::DiffTag::Equal {
            continue;
        }
        let a = op.old_range();
        let b = op.new_range();
        let before = &current[left[a.start]..left[a.end]];
        let after = &original[right[b.start]..right[b.end]];
        *bytes += before.len() + after.len();
        if *bytes > 8 << 20 || rows.len() >= 20_000 {
            return Err(files::invalid(
                "Use Undo Last Folder Edit for this large batch.",
            ));
        }
        rows.push(Sample {
            line: a.start + 1,
            before: before.into(),
            after: after.into(),
            changes: 1,
            first_match: None,
            review_hint: None,
        });
    }
    Ok(rows)
}

fn count(text: &str) -> usize {
    text.split_inclusive('\n').count()
}

fn invalid() -> io::Error {
    files::invalid("The block or its surroundings changed. Review the current file.")
}

// The same check is used when the batch is created, so a journal cannot be
// accepted if the stored edits do not correspond to the file being recorded.
pub(super) fn record(text: &str, rows: &[Sample]) -> io::Result<(usize, Vec<String>, bool)> {
    let lines = lines(text)?;
    let offsets = offsets(&lines);
    let mut budget = 32 << 20;
    let mut hashes = Vec::with_capacity(rows.len());
    for row in rows {
        let start = row.line - 1;
        let end = start + count(&row.before);
        if end > lines.len() || text[offsets[start]..offsets[end]] != row.before {
            return Err(invalid());
        }
        hashes.push(anchors::boundary(&lines, start, end, &mut budget).ok_or_else(invalid)?);
    }
    let movable =
        anchors::block_positions(text, &lines, &offsets, rows, &hashes).is_some_and(|hits| {
            hits.iter()
                .zip(rows)
                .all(|(at, row)| !at.restored && at.start + 1 == row.line)
        });
    Ok((lines.len(), hashes, movable))
}

pub(super) fn remaining(
    text: &str,
    rows: Vec<Sample>,
    hashes: &[String],
    saved_lines: usize,
    movable: bool,
    exact: bool,
) -> io::Result<(Vec<Sample>, bool)> {
    if saved_lines > MAX_LINES || hashes.len() != rows.len() {
        return Err(invalid());
    }
    let lines = lines(text)?;
    let offsets = offsets(&lines);
    if movable && !exact {
        // Relocation uses the current file for matching. First validate the
        // original spans as strictly as a fixed-position review would.
        let mut previous_end = 0;
        for row in &rows {
            let start = row.line.checked_sub(1).ok_or_else(invalid)?;
            let end = start.checked_add(count(&row.before)).ok_or_else(invalid)?;
            if start < previous_end
                || end > saved_lines
                || (end < saved_lines
                    && [&row.before, &row.after]
                        .iter()
                        .any(|s| !s.is_empty() && !s.ends_with('\n')))
            {
                return Err(invalid());
            }
            previous_end = end;
        }
        let locations =
            anchors::block_positions(text, &lines, &offsets, &rows, hashes).ok_or_else(invalid)?;
        let mut rows = rows;
        let mut moved = false;
        for (row, at) in rows.iter_mut().zip(&locations) {
            let changed_position = row.position_for_review(at.start + 1);
            moved |= changed_position && !at.restored;
        }
        labels::describe(text, &mut rows);
        let pending = rows
            .into_iter()
            .zip(locations)
            .filter_map(|(row, at)| (!at.restored).then_some(row))
            .collect();
        return Ok((pending, moved));
    }
    let mut budget = 64 << 20;
    let mut pending = Vec::new();
    let mut moved = false;
    let (mut saved, mut actual) = (0usize, 0usize);
    for (mut row, hash) in rows.into_iter().zip(hashes) {
        // Rebase the next group only by the exact length of earlier groups
        // that can be verified as already restored. Never guess a location.
        let from = row.line - 1;
        let gap = from.checked_sub(saved).ok_or_else(invalid)?;
        let start = actual + gap;
        saved = from + count(&row.before);
        if saved > saved_lines || start > lines.len() {
            return Err(invalid());
        }
        let mut matches = |value: &str| {
            let end = start + count(value);
            if end > lines.len() || &text[offsets[start]..offsets[end]] != value {
                return Ok(None);
            }
            let boundary =
                anchors::boundary(&lines, start, end, &mut budget).ok_or_else(invalid)?;
            Ok::<_, io::Error>((boundary == *hash).then_some(end))
        };
        // Identical inserted lines can also match their empty inverse at
        // the same boundary. Only a byte-exact original resolves that tie.
        let restored = if exact { None } else { matches(&row.after)? };
        actual = match (matches(&row.before)?, restored) {
            (Some(end), None) => {
                moved |= row.position_for_review(start + 1);
                pending.push(row);
                end
            }
            (None, Some(end)) => end,
            _ => return Err(invalid()),
        };
    }
    if saved_lines - saved != lines.len() - actual {
        return Err(invalid());
    }
    labels::describe(text, &mut pending);
    Ok((pending, moved))
}

pub(in crate::folder) fn edits(
    text: &str,
    rows: &[Sample],
) -> io::Result<Vec<(std::ops::Range<usize>, String)>> {
    let at = offsets(&lines(text)?);
    let mut edits = Vec::with_capacity(rows.len());
    let mut last = 0;
    for row in rows {
        let start = *at.get(row.line - 1).ok_or_else(invalid)?;
        let end = start + row.before.len();
        if start < last || text.get(start..end) != Some(&row.before) {
            return Err(invalid());
        }
        edits.push((start..end, row.after.clone()));
        last = end;
    }
    Ok(edits)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(
        text: &str,
        query: &str,
        replacement: &str,
    ) -> (tempfile::TempDir, Request, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let path = root.join("code.txt");
        fs::write(&path, text).unwrap();
        let history = root.join("history");
        let request = Request {
            root,
            query: query.into(),
            replacement: replacement.into(),
            include: "*.txt".into(),
            options: Options::default(),
        };
        let preview = preview(&request, &Default::default(), &Default::default()).unwrap();
        let result = apply(&request, &preview.files, &[0], None);
        assert!(result.failure.is_none(), "{:?}", result.failure);
        let live = reverse_preview(&result.undo).unwrap();
        assert!(live.files[0].by_line());
        timeline::record(&history, &result.undo).unwrap();
        drop(result);
        let journal = list(&history).unwrap().pop().unwrap().1;
        (tmp, request, path, journal)
    }

    #[test]
    fn restores_blocks_independently_after_reopening_and_preserves_crlf() {
        let original = "Header\r\nold 雪\r\nA\r\nmemo\r\nB\r\nold 雪\r\nEnd";
        let (_tmp, request, path, journal) = fixture(original, "old 雪", "नया\n雪");
        let written = fs::read_to_string(&path).unwrap();
        fs::write(&path, written.replace("memo", "independent note")).unwrap();
        let mut batch = review(&journal).unwrap();
        assert_eq!(batch.line_selection(), vec![vec![true, true]]);
        assert_eq!(batch.files[0].samples[0].before, "नया\n雪\n");
        batch.files[0].retain_rows(&[true, false]);
        let result = apply(&request, &batch.files, &[0], None);
        assert!(result.failure.is_none(), "{:?}", result.failure);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "Header\r\nold 雪\r\nA\r\nindependent note\r\nB\r\nनया\r\n雪\r\nEnd"
        );
        let batch = review(&journal).unwrap();
        assert_eq!(batch.files[0].samples.len(), 1);
        assert_eq!(batch.files[0].samples[0].line, 6);
        assert!(batch.relocated.contains(&0));
        assert!(apply(&request, &batch.files, &[0], None).failure.is_none());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original.replace("memo", "independent note")
        );
        assert!(review(&journal).unwrap().files.is_empty());
    }

    #[test]
    fn moved_identical_groups_restore_only_the_chosen_occurrence() {
        for replacement in ["paid", "paid\nconfirmed"] {
            let original =
                "帳簿\r\nbegin\r\npending\r\nend\r\nnotes\r\nbegin\r\npending\r\nend\r\n";
            let (_tmp, req, path, journal) = fixture(original, "pending", replacement);
            let inserted = format!(
                "新\r\n{}",
                fs::read_to_string(&path)
                    .unwrap()
                    .replace("notes", "a\r\nb")
            );
            fs::write(&path, &inserted).unwrap();
            let mut preview = review(&journal).unwrap();
            assert!(preview.relocated.contains(&0));
            let file = &mut preview.files[0];
            assert_eq!(file.samples[0].line, 4);
            assert_eq!(
                file.samples[1].line,
                if replacement == "paid" { 9 } else { 10 }
            );
            file.retain_rows(&[false, true]);
            assert!(apply(&req, &preview.files, &[0], None).failure.is_none());
            let expected = format!("新\r\n{}", original.replace("notes", "a\r\nb"));
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                expected.replacen("pending", &replacement.replace('\n', "\r\n"), 1)
            );
            let remaining = review(&journal).unwrap();
            assert_eq!(remaining.files[0].samples.len(), 1);
            assert_eq!(remaining.files[0].samples[0].line, 4);
            assert!(apply(&req, &remaining.files, &[0], None).failure.is_none());
            assert_eq!(fs::read_to_string(&path).unwrap(), expected);
            assert!(review(&journal).unwrap().files.is_empty());
        }
    }

    #[test]
    fn changed_number_or_order_of_identical_matches_blocks_restoration() {
        for replacement in ["paid", "paid\nconfirmed"] {
            let original = "A\npending\nB\nC\npending!\nD\nA\npending\nB\n";
            let (_tmp, _, path, journal) = fixture(original, "pending", replacement);
            let body = fs::read_to_string(&path).unwrap();
            let group = format!("A\n{replacement}\nB\n");
            let distinct = format!("C\n{replacement}!\nD\n");
            for altered in [
                format!("{body}{group}"),
                format!("{body}A\npending\nB\n"),
                body.replacen(&group, "", 1),
                format!("{group}{group}{distinct}"),
                body.replace("A\n", "X\n"),
            ] {
                fs::write(&path, &altered).unwrap();
                assert!(review(&journal).is_err(), "{altered}");
                assert_eq!(fs::read_to_string(&path).unwrap(), altered);
            }
        }
    }

    #[test]
    fn unrelated_line_moves_do_not_prevent_block_restoration() {
        for (original, query, replacement) in [
            ("Header\nA\nold\nB\nMemo\nFooter", "old", "first\nsecond"),
            ("Header\nA\nold\nB\nMemo\nFooter", "old\n", ""),
            ("Header\nA\nB\nMemo\nFooter", "A\n", "A\ninserted\n"),
            ("Header\nA\nold", "old", "first\nsecond"),
        ] {
            let (_tmp, req, path, journal) = fixture(original, query, replacement);
            let edit = |s: &str| format!("前\n{}", s.replace("Memo\n", ""));
            let live = edit(&fs::read_to_string(&path).unwrap());
            fs::write(&path, &live).unwrap();
            let pending = review(&journal).unwrap();
            assert!(pending.relocated.contains(&0));
            assert_eq!(pending.files[0].samples[0].line, 4);
            assert!(apply(&req, &pending.files, &[0], None).failure.is_none());
            assert_eq!(fs::read_to_string(&path).unwrap(), edit(original));
            assert!(review(&journal).unwrap().files.is_empty());
        }
    }

    #[test]
    fn legacy_blocks_stay_at_recorded_positions_and_remain_restorable() {
        let original = "Start\nopen\nold\nclose\nEnd";
        let (_tmp, req, path, journal) = fixture(original, "old", "new\nconfirmed");
        let live = fs::read_to_string(&path).unwrap();
        let mut changes = load(&journal).unwrap();
        assert!(changes[0].movable_blocks);
        changes[0].movable_blocks = false;
        let legacy = serde_json::to_string(&changes).unwrap();
        assert!(!legacy.contains("movable_blocks"));
        fs::write(&journal, legacy).unwrap();
        fs::write(&path, format!("memo\n{live}")).unwrap();
        assert!(review(&journal).is_err());
        fs::write(&path, live).unwrap();
        let preview = review(&journal).unwrap();
        assert!(apply(&req, &preview.files, &[0], None).failure.is_none());
        assert_eq!(fs::read_to_string(path).unwrap(), original);
    }

    #[test]
    fn moved_blocks_reject_invalid_recorded_spans() {
        let (_tmp, _, path, journal) = fixture("Start\nA\nold\nB\nEnd", "old", "new\nconfirmed");
        let live = format!("memo\n{}", fs::read_to_string(&path).unwrap());
        fs::write(&path, &live).unwrap();
        let mut changes = load(&journal).unwrap();
        assert!(changes[0].movable_blocks);
        changes[0].block_lines = Some(3);
        fs::write(&journal, serde_json::to_vec(&changes).unwrap()).unwrap();
        assert!(review(&journal).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), live);
    }

    #[test]
    fn review_context_is_temporary_and_cancellable() {
        let (_tmp, _, path, journal) = fixture(
            "First customer\nA\nold\nB\nOther customer\nA\nold\nB\n",
            "old",
            "new\nconfirmed",
        );
        let live = format!("memo\n{}", fs::read_to_string(&path).unwrap());
        fs::write(&path, &live).unwrap();
        assert_eq!(
            review_while(&journal, || false).err().unwrap().kind(),
            io::ErrorKind::Interrupted
        );
        let preview = review(&journal).unwrap();
        let rows = &preview.files[0].samples;
        assert!(
            rows[1]
                .review_hint
                .as_ref()
                .unwrap()
                .contains("Other customer")
        );
        assert!(!fs::read_to_string(journal).unwrap().contains("customer"));
        assert!(!serde_json::to_string(rows).unwrap().contains("customer"));
        assert_eq!(fs::read_to_string(&path).unwrap(), live);
    }

    #[test]
    fn a_thousand_shifted_identical_rows_restore_independently() {
        let original = "start\npending\nend\n".repeat(1000);
        let (_tmp, req, path, journal) = fixture(&original, "pending", "paid");
        let live = format!("memo\n{}", fs::read_to_string(&path).unwrap());
        fs::write(&path, &live).unwrap();
        let mut preview = review(&journal).unwrap();
        assert!(preview.relocated.contains(&0));
        let file = &mut preview.files[0];
        assert_eq!(file.samples.len(), 1000);
        assert_eq!(file.samples[0].line, 3);
        assert_eq!(file.samples[999].line, 3000);
        let mut selected = vec![false; 1000];
        selected[999] = true;
        file.retain_rows(&selected);
        assert!(apply(&req, &preview.files, &[0], None).failure.is_none());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("memo\n{}", original.replacen("pending", "paid", 999))
        );
        assert_eq!(review(&journal).unwrap().files[0].samples.len(), 999);
    }

    #[test]
    fn repeated_insertions_are_safe_with_exact_bytes() {
        let original = "a\nb\nc\n";
        let (_tmp, request, path, journal) = fixture(original, "a\n", "a\nb\n");
        let batch = review(&journal).unwrap();
        assert_eq!(batch.files[0].samples.len(), 1);
        assert!(apply(&request, &batch.files, &[0], None).failure.is_none());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn refuses_changed_block_neighbors_or_stale_preview() {
        let (_tmp, request, path, journal) = fixture("A\nold\nB\nmemo", "old", "first\nsecond");
        let batch = review(&journal).unwrap();
        for updated in [
            "A\nfirst\nthird\nB\nmemo",
            "A\nfirst\nsecond\nC\nmemo",
            "A\nfirst\nsecond\nB\nmemo\nA\nfirst\nsecond\nB\nextra",
        ] {
            fs::write(&path, updated).unwrap();
            assert!(review(&journal).is_err());
            assert!(apply(&request, &batch.files, &[0], None).failure.is_some());
            assert_eq!(fs::read_to_string(&path).unwrap(), updated);
        }
    }

    #[test]
    fn inserted_deleted_and_unterminated_lines_round_trip() {
        for (original, from, to) in [
            ("A\nB\nC\nD\n", "B\nC\n", ""),
            ("A\nB\nC", "B", "B\nmiddle"),
            ("text", "text", "text\n"),
            ("A\nB\n", "B\n", ""),
            ("old\n", "old\n", ""),
            ("A\nB\nfinal", "B\nfinal", "final"),
        ] {
            let (_tmp, request, path, journal) = fixture(original, from, to);
            let batch = review(&journal).unwrap();
            assert!(apply(&request, &batch.files, &[0], None).failure.is_none());
            assert_eq!(fs::read_to_string(&path).unwrap(), original);
            assert!(review(&journal).unwrap().files.is_empty());
        }
    }
}
