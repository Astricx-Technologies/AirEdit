//! For a repeated line, the diff can pick either copy as the one that was
//! deleted. Include the interchangeable rows in that edit, so a simultaneous
//! update to any of them becomes a review decision. The same ambiguity exists
//! for inserted copies. Never extend through another change on the same side.
use super::Edit;
use std::ops::Range;

pub(super) fn include_copies<'a>(base: &str, source: &'a str, edits: &mut [Edit<'a>]) {
    let (mut old, mut new) = (0, 0);
    for i in 0..edits.len() {
        let next = edits.get(i + 1).map_or(base.len(), |e| e.bytes.start);
        let edit = &mut edits[i];
        let left = edit.bytes.start - old;
        let right = next - edit.bytes.end;
        let start = new + left;
        new = start + edit.replacement.len();
        old = edit.bytes.end;
        let (text, change) = if edit.bytes.is_empty() {
            (source, start..new)
        } else if edit.replacement.is_empty() {
            (base, edit.bytes.clone())
        } else {
            continue;
        };
        let (before, after) = neighbours(text.as_bytes(), change, left, right);
        if before + after > 0 {
            edit.bytes.start -= before;
            edit.bytes.end += after;
            edit.replacement = &source[start - before..new + after];
            old += after;
            new += after;
        }
    }
}

fn neighbours(bytes: &[u8], change: Range<usize>, left: usize, right: usize) -> (usize, usize) {
    let Range { start, end } = change;
    // Compare the unchanged text against itself shifted by the edit length.
    // Skip equal runs in blocks, then keep only complete, exact lines. A
    // partial UTF-8 or word match can never extend the editable byte range.
    const STEP: usize = 1024;
    let mut a = start;
    let mut b = end;
    let floor = start - left;
    while a >= floor + STEP && bytes[a - STEP..a] == bytes[b - STEP..b] {
        a -= STEP;
        b -= STEP;
    }
    while a > floor && bytes[a - 1] == bytes[b - 1] {
        a -= 1;
        b -= 1;
    }
    if a > 0 && bytes[a - 1] != b'\n' {
        a = memchr::memchr(b'\n', &bytes[a..start]).map_or(start, |offset| a + offset + 1);
    }
    let mut x = start;
    let mut y = end;
    let ceiling = end + right;
    while y + STEP <= ceiling && bytes[x..x + STEP] == bytes[y..y + STEP] {
        x += STEP;
        y += STEP;
    }
    while y < ceiling && bytes[x] == bytes[y] {
        x += 1;
        y += 1;
    }
    let after = memchr::memrchr(b'\n', &bytes[end..y]).map_or(0, |i| i + 1);
    (start - a, after)
}
