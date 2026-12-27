//! FLTK normally scans both removed and inserted text in every display.
//! Find already has the immutable source and the final bytes off-thread.
//! For a single large edit, seed the existing indexed binding instead.
//! The native buffer, its callbacks and its undo stack stay intact.
use super::{Buffer, CString, Range};
use crate::buffer::{INDEXED_BYTES, TextEditor};
use fltk::prelude::*;

#[derive(Clone, Copy, Debug)]
pub(crate) struct BulkLines {
    before: i32,
    after: i32,
}

#[derive(Clone, Copy)]
pub(super) struct CachedEdit {
    pub(super) index: usize,
    lines: BulkLines,
    original: i32,
    mapped: i32,
}

impl BulkLines {
    pub(crate) fn prepare(
        source: &str,
        runs: &[(Range<usize>, CString)],
        keep_going: impl Fn() -> bool,
    ) -> Option<Self> {
        let [(span, replacement)] = runs else {
            return None;
        };
        let new = replacement.as_bytes();
        let minimum = INDEXED_BYTES as usize;
        if span.len().max(new.len()) < minimum
            || source.len() < minimum
            || source.len() - span.len() + new.len() < minimum
        {
            return None;
        }
        let breaks = |bytes: &[u8]| {
            bytes.chunks(256 * 1024).try_fold(0, |total, chunk| {
                keep_going().then(|| total + memchr::memchr_iter(b'\n', chunk).count() as i32)
            })
        };
        let bytes = source.as_bytes();
        let unchanged = breaks(&bytes[..span.start])? + breaks(&bytes[span.end..])?;
        Some(Self {
            before: unchanged + breaks(&bytes[span.clone()])?,
            after: unchanged + breaks(new)?,
        })
    }
}

// The caller restores the caret immediately after the operation. Never yield
// or paint between detach and rebind, even on a failed Undo.
struct Rebind<'a> {
    buffer: &'a Buffer,
    view: TextEditor,
    top: i32,
    left: i32,
    caret: i32,
}

impl Drop for Rebind<'_> {
    fn drop(&mut self) {
        Buffer::attach(&self.view, Some(self.buffer));
        self.view.set_insert_position(self.buffer.align(self.caret));
        self.view.scroll(self.top, self.left);
        self.view.redraw();
    }
}

impl Buffer {
    fn rebind<'a>(&'a self, view: &TextEditor) -> Option<Rebind<'a>> {
        if !cfg!(indexed_binding) || !self.attached_to(view) || self.len() < INDEXED_BYTES {
            return None;
        }
        let guard = Rebind {
            buffer: self,
            view: view.clone(),
            top: view.scroll_row(),
            left: view.scroll_col(),
            caret: view.insert_position(),
        };
        Self::attach(view, None);
        Some(guard)
    }

    pub(crate) fn replace_in_view(
        &self,
        view: &TextEditor,
        runs: &[(Range<usize>, CString)],
        caret: usize,
        lines: Option<BulkLines>,
    ) {
        let (Some(lines), Some(groups), [(span, text)]) = (
            lines.filter(|_| self.attached_to(view)),
            self.state.groups.as_ref(),
            runs,
        ) else {
            return self.replace_runs(runs, Some(caret));
        };
        let old = groups.borrow().cursor;
        let original = view.insert_position();
        let revision = self.revision();
        let _guard = self.rebind(view);
        self.replace_runs(runs, Some(caret));
        let expected = (
            span.start as i32,
            span.len() as i32,
            text.as_bytes().len() as i32,
        );
        if self.revision() == revision.wrapping_add(1)
            && self.state.spans.borrow().back() == Some(&expected)
        {
            self.state.newlines.set(Some(lines.after));
            let mut journal = groups.borrow_mut();
            if journal.cursor == old + 1 {
                journal.bulk = Some(CachedEdit {
                    index: old + 1,
                    lines,
                    original,
                    mapped: self.align(caret as i32),
                });
            }
        }
    }

    pub(crate) fn undo_in_view(&self, redo: bool, view: &TextEditor) -> Option<i32> {
        let groups = self.state.groups.as_ref()?;
        let cached = {
            let journal = groups.borrow();
            journal
                .bulk
                .filter(|edit| edit.index == journal.cursor + usize::from(redo))
        };
        let Some(edit) = cached else {
            return self.undo(redo);
        };
        let _guard = self.rebind(view);
        let position = self.undo(redo)?;
        // Journal::advance verifies the exact native span and clears the
        // cached entry if the toolkit reports a different action.
        let journal = groups.borrow();
        if journal.bulk.is_some() && journal.cursor == edit.index - usize::from(!redo) {
            self.state.newlines.set(Some(if redo {
                edit.lines.after
            } else {
                edit.lines.before
            }));
            return Some(if redo { edit.mapped } else { edit.original });
        }
        Some(position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::groups::Journal;

    #[test]
    fn bulk_counts_cover_only_the_splice_and_cancel_between_blocks() {
        let body = "line\n".repeat(INDEXED_BYTES as usize / 5 + 1);
        let source = format!("α\n{body}β\n");
        let runs = [(
            "α\n".len()..source.len() - "β\n".len(),
            CString::new(format!("{body}\n\n")).unwrap(),
        )];
        let lines = BulkLines::prepare(&source, &runs, || true).unwrap();
        assert_eq!(lines.before, (body.len() / 5) as i32 + 2);
        assert_eq!(lines.after, lines.before + 2);
        let calls = std::cell::Cell::new(0);
        assert!(
            BulkLines::prepare(&source, &runs, || {
                calls.set(calls.get() + 1);
                calls.get() < 4
            })
            .is_none()
        );
        assert_eq!(calls.get(), 4);
    }

    fn journal() -> Journal {
        let mut journal = Journal::default();
        journal.record(2, 7, 5);
        journal.bulk = Some(CachedEdit {
            index: 1,
            lines: BulkLines {
                before: 1,
                after: 3,
            },
            original: 2,
            mapped: 3,
        });
        journal
    }

    #[test]
    fn new_branch_merge_or_unexpected_native_span_invalidates_the_cached_counts() {
        let mut merged = journal();
        merged.record(7, 0, 2);
        assert!(merged.bulk.is_none());
        let mut branch = journal();
        branch.record(10, 0, 1);
        assert!(branch.bulk.is_some());
        assert!(!branch.advance(false, (10, 1, 0)));
        assert!(!branch.advance(false, (2, 5, 7)));
        assert!(branch.bulk.is_some());
        branch.record(2, 7, 5);
        assert!(branch.bulk.is_none());
        let mut mismatch = journal();
        assert!(!mismatch.advance(false, (1, 5, 7)));
        assert!(mismatch.bulk.is_none());
    }
}
