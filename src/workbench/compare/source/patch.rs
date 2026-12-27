//! Rebase complete immutable blocks through the editor's byte journal.
//! Holes are filled from the live buffer in the usual bounded UI turns.
use super::{Block, CONTIGUOUS, STRIDE, Source, WINDOW};
use crate::buffer::Buffer;
use std::{collections::VecDeque, sync::Arc};

#[derive(Default)]
pub(crate) struct Reuse(VecDeque<Block>);

impl Reuse {
    pub(crate) fn plan(previous: &Source, revision: u64, buffer: &Buffer) -> Self {
        let mut edits = Vec::new();
        if !buffer.visit_edits(revision, |at, deleted, inserted| {
            edits.push((at as usize, deleted as usize, inserted as usize));
        }) {
            return Self::default();
        }
        Self::rebase(previous, buffer.len() as usize, &edits)
    }

    fn rebase(previous: &Source, total: usize, edits: &[(usize, usize, usize)]) -> Self {
        let blocks = &previous.0.blocks;
        // Small snapshots must stay contiguous for structured operations.
        // Repack if repeated edits on seams would accumulate tiny blocks.
        if total <= CONTIGUOUS || blocks.len() < 2 || blocks.len() > 2 * total.div_ceil(STRIDE) {
            return Self::default();
        }
        let mut plan = Self(
            blocks
                .iter()
                .map(|block| Block {
                    start: block.start,
                    text: Arc::clone(&block.text),
                })
                .collect(),
        );
        let mut length = previous.len();
        for &(at, deleted, inserted) in edits {
            if !plan.edit(&mut length, at, deleted, inserted) {
                return Self::default();
            }
        }
        if length != total {
            return Self::default();
        }
        plan
    }

    fn edit(&mut self, length: &mut usize, at: usize, deleted: usize, inserted: usize) -> bool {
        if at > *length || deleted > *length - at {
            return false;
        }
        *length = *length - deleted + inserted;
        self.0.retain_mut(|block| {
            if block.start + block.text.len() <= at {
                return true;
            }
            if block.start >= at + deleted {
                block.start = block.start - deleted + inserted;
                return true;
            }
            // Even equal-length substitutions invalidate the entire block.
            false
        });
        true
    }

    /// Append all adjacent unchanged blocks, including their line indices.
    /// Never read past the next retained block, even when the gap is tiny.
    pub(crate) fn advance(&mut self, source: &mut Source, total: usize) -> i32 {
        let content = Arc::get_mut(&mut source.0).expect("only complete inputs are shared");
        while let Some(next) = self.0.front() {
            if next.start != content.bytes {
                return (next.start - content.bytes).min(WINDOW as usize) as i32;
            }
            content.bytes += next.text.len();
            content.blocks.push(self.0.pop_front().unwrap());
        }
        (total - content.bytes).min(WINDOW as usize) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rebuild(old: &Source, value: &str, edits: &[(usize, usize, usize)]) -> (Source, usize) {
        let mut plan = Reuse::rebase(old, value.len(), edits);
        let mut next = Source::default();
        let mut copied = 0;
        loop {
            let count = plan.advance(&mut next, value.len()) as usize;
            if count == 0 {
                break;
            }
            let start = next.len();
            let mut end = start + count;
            while !value.is_char_boundary(end) {
                end -= 1;
            }
            next.append(
                &value[start..end],
                value.len(),
                Some(old),
                &Source::default(),
            )
            .unwrap();
            assert!(next.len() > start);
            copied += next.len() - start;
        }
        assert_eq!(next.len(), value.len());
        (next, copied)
    }

    fn records() -> String {
        let mut value = String::new();
        for i in 0..40 {
            value.push_str(&format!("{i:08}"));
            value.push_str(&"a".repeat(STRIDE - 9));
            value.push('\n');
        }
        value
    }

    #[test]
    fn journal_reuses_shifted_blocks_without_changing_old_text_or_index() {
        let original = records();
        let old = Source::default().disk_peer(&original).unwrap();
        old.prepare().unwrap();
        let mut value = original.clone();
        let mut edits = Vec::new();
        let mut change = |at: usize, deleted: usize, replacement: &str| {
            value.replace_range(at..at + deleted, replacement);
            edits.push((at, deleted, replacement.len()));
        };
        // Byte positions refer to the revision produced by the preceding edit.
        change(STRIDE * 30, 0, "東京\n");
        change(STRIDE * 15 - 3, STRIDE + 10, "नया\n");
        change(STRIDE * 9 + 10, 3, "雪");
        change(STRIDE * 4 - 1, 2, "é");
        change(0, 0, "prefix\n");
        let end = value.len() - 1;
        value.truncate(end);
        edits.push((end, 1, 0));
        let (next, bytes) = rebuild(&old, &value, &edits);
        assert!(bytes < 8 * STRIDE);
        next.prepare().unwrap();
        assert_eq!(next.slice(0..value.len()), value);
        assert_eq!(old.slice(0..original.len()), original);
        assert_eq!(old.newlines(), 40);
        let mut at = 0;
        for (i, row) in value.split_inclusive('\n').enumerate() {
            at += row.len();
            assert_eq!(next.offsets().at(i + 1) as usize, at);
        }
        assert_eq!(next.newlines(), value.matches('\n').count());
    }

    #[test]
    fn replacing_a_prefix_releases_its_storage_independently() {
        let mut value = records();
        let old = Source::default().disk_peer(&value).unwrap();
        let first = Arc::downgrade(&old.0.blocks[0].text);
        let last = Arc::downgrade(&old.0.blocks.last().unwrap().text);
        let half = value.len() / 2;
        value.replace_range(..half, &"b".repeat(half));
        let (next, copied) = rebuild(&old, &value, &[(0, half, half)]);
        assert_eq!(copied, half);
        drop(old);
        assert!(last.upgrade().is_some());
        assert!(first.upgrade().is_none());
        assert_eq!(next.slice(0..value.len()), value);
    }

    #[test]
    fn invalid_journal_or_fragmented_source_requires_fresh_snapshot() {
        let mut value = records();
        let mut old = Source::default().disk_peer(&value).unwrap();
        let len = value.len();
        for edit in [(len, 1, 1), (len + 1, 0, 1), (7, 8, 9)] {
            assert!(Reuse::rebase(&old, len, &[edit]).0.is_empty());
        }
        assert!(
            Reuse::rebase(&old, CONTIGUOUS, &[(0, len - CONTIGUOUS, 0)])
                .0
                .is_empty()
        );
        let mut repacked = false;
        for _ in 0..50 {
            let at = value.len();
            value.push('x');
            let (next, bytes) = rebuild(&old, &value, &[(at, 0, 1)]);
            old = next;
            if bytes == value.len() {
                repacked = true;
                break;
            }
            assert_eq!(bytes, 1);
        }
        assert!(repacked);
        assert!(old.0.blocks.len() <= value.len().div_ceil(STRIDE));
        assert_eq!(old.slice(0..value.len()), value);
    }
}
