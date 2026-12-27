//! FLTK 1.5.23 owns the undo text. Its native undo unit covers a contiguous
//! edit, so a sparse command needs a small amount of grouping metadata.
//! Observe the same modify callback for keys, mouse edits and programmatic
//! changes. Before replaying a second action, verify the actual native span.
#[cfg(indexed_binding)]
mod boundary;
mod bulk;
use super::{Buffer, CString, Range};
pub(crate) use bulk::BulkLines;

/// Skip large unchanged gaps without flooding mounted panes with callbacks.
pub(crate) const SKIP_GAP: usize = 256 * 1024;
// At most one extra run per untouched gap, even for empty-width matches
// at both ends of the largest editable file. Never absorb the rest of a
// sparse document into one large undo record just because it has many hits.
pub(crate) const MAX_RUNS: usize = crate::files::MAX_EDIT_BYTES as usize / SKIP_GAP + 1;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Edit {
    at: i32,
    removed: i32,
    added: i32,
    joined: bool,
}

impl Edit {
    // Fl_Text_Buffer::remove_ joins consecutive backspaces. insert_ joins
    // typing at the previous endpoint or converts a delete into a replace.
    fn merges(self, at: i32, removed: i32) -> bool {
        if removed == 0 {
            at == self.at + self.added
        } else {
            self.added == 0 && at + removed == self.at
        }
    }
}

#[derive(Default)]
pub(super) struct Journal {
    edits: Vec<Edit>,
    cursor: usize,
    joining: bool,
    replay: bool,
    #[cfg(indexed_binding)]
    boundaries: std::collections::BTreeMap<usize, boundary::Boundary>,
    // Only the latest large replacement needs fast replay.
    bulk: Option<bulk::CachedEdit>,
}

impl Journal {
    fn discard_redo(&mut self) {
        if self.cursor < self.edits.len() {
            self.edits.truncate(self.cursor);
            #[cfg(indexed_binding)]
            if !self.boundaries.is_empty() {
                self.boundaries.split_off(&self.cursor);
            }
        }
    }

    #[cfg(indexed_binding)]
    fn exchange_boundary(&mut self, buffer: &Buffer) {
        if let Some(spare) = self.boundaries.get_mut(&self.cursor) {
            // The same ABI and both buffers were checked when parking.
            let exchanged = spare.exchange(buffer);
            debug_assert!(exchanged);
        }
    }

    pub(super) fn record(&mut self, at: i32, removed: i32, added: i32) {
        if self.replay {
            return;
        }
        self.discard_redo();
        #[cfg(indexed_binding)]
        let boundary = self.boundaries.contains_key(&self.cursor);
        #[cfg(not(indexed_binding))]
        let boundary = false;
        let merges = !boundary
            && self
                .edits
                .last()
                .is_some_and(|last| last.merges(at, removed));
        if self
            .bulk
            .is_some_and(|edit| edit.index > self.cursor || (merges && edit.index == self.cursor))
        {
            self.bulk = None;
        }
        if merges {
            let last = self.edits.last_mut().unwrap();
            last.at = last.at.min(at);
            last.added += added;
            last.removed += removed;
        } else {
            self.edits.push(Edit {
                at,
                removed,
                added,
                joined: self.joining,
            });
            self.cursor += 1;
        }
    }

    fn advance(&mut self, redo: bool, actual: (i32, i32, i32)) -> bool {
        self.replay = false;
        let index = if redo {
            self.cursor
        } else {
            self.cursor.saturating_sub(1)
        };
        let Some(step) = self.edits.get(index) else {
            return false;
        };
        let expected = if redo {
            (step.at, step.removed, step.added)
        } else {
            (step.at, step.added, step.removed)
        };
        if expected != actual {
            // Never continue through an unrecognized toolkit action.
            *self = Self::default();
            return false;
        }
        if redo {
            self.cursor += 1;
            self.edits.get(self.cursor).is_some_and(|e| e.joined)
        } else {
            self.cursor = index;
            step.joined
        }
    }
}

impl Buffer {
    /// Keep an explicit review command separate from adjacent typing.
    /// For sparse changes replace_runs already chooses the safer end.
    pub(crate) fn apply_review(&self, runs: &[(Range<usize>, CString)], caret: usize) {
        if let [(span, replacement)] = runs
            && let Some(groups) = &self.state.groups
            && groups.borrow().prior_merges(span)
        {
            #[cfg(indexed_binding)]
            if let Some(spare) = boundary::Boundary::park(self) {
                {
                    let mut journal = groups.borrow_mut();
                    journal.discard_redo();
                    let cursor = journal.cursor;
                    journal.boundaries.insert(cursor, spare);
                }
                self.replace_cstr(span.start as i32..span.end as i32, replacement);
                return;
            }
            // Fallback for system toolkits without matching headers.
            let (start, end) = (span.start as i32, span.end as i32);
            let next = self.next_character(end);
            if next > end {
                let mut bytes = replacement.as_bytes().to_vec();
                bytes.extend_from_slice(self.range(end..next).as_bytes());
                if let Ok(text) = CString::new(bytes) {
                    self.replace_cstr(start..next, &text);
                    return;
                }
            } else if start > 0 && span.is_empty() {
                let prev = self.align(start - 1);
                let mut bytes = self.range(prev..start).into_bytes();
                bytes.extend_from_slice(replacement.as_bytes());
                if let Ok(text) = CString::new(bytes) {
                    self.replace_cstr(prev..end, &text);
                    return;
                }
            }
        }
        self.replace_runs(runs, Some(caret));
    }

    /// Prepared non-overlapping spans use pre-edit byte coordinates. Apply
    /// all changes in the same UI turn so no event sees a partial result.
    pub(crate) fn replace_runs(&self, runs: &[(Range<usize>, CString)], caret: Option<usize>) {
        let Some((first, _)) = runs.first() else {
            return;
        };
        let Some(groups) = &self.state.groups else {
            for (span, text) in runs.iter().rev() {
                self.replace_cstr(span.start as i32..span.end as i32, text);
            }
            return;
        };
        // Choose the end that cannot merge with the preceding keystroke.
        // A gap between independent runs guarantees the opposite end works.
        // For Find prefer leaving the native undo endpoint away from the
        // caret so subsequent typing is independent of the bulk command.
        let last = &runs.last().unwrap().0;
        let at_last = caret.is_some_and(|pos| {
            let end = runs.iter().fold(last.end, |n, (span, text)| {
                n - span.len() + text.as_bytes().len()
            });
            end == pos
        });
        let reverse =
            groups.borrow().prior_merges(first) || (at_last && !groups.borrow().prior_merges(last));
        let mut delta = 0i32;
        for i in 0..runs.len() {
            groups.borrow_mut().joining = i != 0;
            let (span, text) = &runs[if reverse { runs.len() - 1 - i } else { i }];
            self.replace_cstr(span.start as i32 + delta..span.end as i32 + delta, text);
            if !reverse {
                delta += text.as_bytes().len() as i32 - span.len() as i32;
            }
        }
        groups.borrow_mut().joining = false;
    }

    pub fn undo(&self, redo: bool) -> Option<i32> {
        let groups = self.state.groups.as_ref()?;
        // Native typing may coalesce after Undo without clearing FLTK's
        // redo list. Never replay a discarded branch in that case.
        if redo && groups.borrow().cursor == groups.borrow().edits.len() {
            return None;
        }
        let mut cursor = None;
        loop {
            groups.borrow_mut().replay = true;
            // A fresh action is needed before redoing this command. Undo
            // pops that empty action, then we put the prior keystroke back.
            #[cfg(indexed_binding)]
            if redo {
                groups.borrow_mut().exchange_boundary(self);
            }
            let Some(position) = self.native_undo(redo) else {
                #[cfg(indexed_binding)]
                if redo {
                    groups.borrow_mut().exchange_boundary(self);
                }
                groups.borrow_mut().replay = false;
                return cursor;
            };
            // Report the first changed region even when replay ran backwards.
            cursor = Some(cursor.map_or(position, |prior: i32| prior.min(position)));
            let actual = self
                .state
                .spans
                .borrow()
                .back()
                .copied()
                .unwrap_or_default();
            let more = groups.borrow_mut().advance(redo, actual);
            #[cfg(indexed_binding)]
            if !redo {
                groups.borrow_mut().exchange_boundary(self);
            }
            if !more {
                return cursor;
            }
        }
    }
}

impl Journal {
    fn prior_merges(&self, span: &Range<usize>) -> bool {
        self.edits[..self.cursor]
            .last()
            .is_some_and(|e| e.merges(span.start as i32, span.len() as i32))
    }
}
