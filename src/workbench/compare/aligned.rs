//! Price lists and logs often change on thousands of consecutive lines.
//! Prove the diagonal is optimal before asking Myers to look for moves.
use std::{borrow::Cow, collections::HashSet, ops::Range};

pub(super) fn replacements(
    left: &[Cow<'_, str>],
    right: &[Cow<'_, str>],
    prefix: usize,
    emit: &mut impl FnMut(Range<usize>, Range<usize>),
) -> bool {
    // Both inputs have already had equal edges and optional whitespace
    // removed. Skip building any set on short or sparsely changed inputs.
    if left.len() != right.len() || left.len() < 2048 {
        return false;
    }
    let rows = left.iter().zip(right);
    let changed = rows
        .clone()
        .filter_map(|(a, b)| (a != b).then_some(a.as_ref()));
    if changed.clone().nth(1023).is_none() {
        return false;
    }
    // Every unequal left row must be removed if none occurs anywhere on
    // the right. Pairing every equal row in place then attains the longest
    // possible common subsequence. A move or ambiguous repeat falls back
    // before emitting even one block. The set only borrows existing bytes.
    let removed: HashSet<&str> = changed.collect();
    if right.iter().any(|line| removed.contains(line.as_ref())) {
        return false;
    }
    let mut start = 0;
    for (at, (a, b)) in rows.enumerate() {
        if a == b {
            if start < at {
                let range = prefix + start..prefix + at;
                emit(range.clone(), range);
            }
            start = at + 1;
        }
    }
    if start < left.len() {
        let range = prefix + start..prefix + left.len();
        emit(range.clone(), range);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_resolved_record_splits_a_dense_replacement_at_the_correct_position() {
        let mut a = vec![Cow::Borrowed("old\n"); 10_000];
        let mut b = vec![Cow::Borrowed("new\n"); a.len()];
        a[9967] = Cow::Borrowed("instance 9967\n");
        b[9967] = a[9967].clone();
        let mut blocks = Vec::new();
        assert!(replacements(&a, &b, 3, &mut |x, y| blocks.push([x, y])));
        assert_eq!(blocks, [[3..9970, 3..9970], [9971..10003, 9971..10003]]);
    }

    #[test]
    fn a_single_moved_or_repeated_line_rejects_the_whole_shortcut() {
        let mut a = vec![Cow::Borrowed("before\n"); 4096];
        let mut b = vec![Cow::Borrowed("after\n"); a.len()];
        let mut emit = |_, _| panic!("part of a comparison escaped before proof");
        a[3] = Cow::Borrowed("東京\n");
        b[4001] = a[3].clone();
        assert!(!replacements(&a, &b, 2, &mut emit));
        a[4001] = b[4001].clone();
        assert!(!replacements(&a, &b, 2, &mut emit));
        assert!(!replacements(&a[1..], &b, 2, &mut emit));
        b.clone_from(&a);
        b[33] = Cow::Borrowed("edited once\n");
        assert!(!replacements(&a, &b, 2, &mut emit));
    }
}
