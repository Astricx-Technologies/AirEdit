use super::*;
use crate::multicursor::{self, Caret, Direction, Edit};
use std::ops::Range;

#[derive(Default)]
pub(super) struct State {
    carets: Vec<Caret>,
    needle: Option<String>,
}

impl State {
    pub fn secondary(&self) -> &[Caret] {
        self.carets
            .split_last()
            .map_or(&[], |(_, secondary)| secondary)
    }

    pub fn count(&self) -> usize {
        self.carets.len()
    }
}

impl Editor {
    pub(super) fn accepts_cursor_input(&self, origin: multicursor::Origin) -> bool {
        let doc = self.document();
        !doc.read_only
            && doc.large.is_none()
            && !self.pages.contains_key(&doc.id)
            && origin == multicursor::Origin::new(&self.ui.editor, self.ui.active_on_right())
    }

    pub(super) fn clear_multicursor(&mut self) {
        if self.multi_state.carets.is_empty() {
            return;
        }
        self.multi_state = State::default();
        app::compose_reset();
        self.ui.set_multicursors(Vec::new());
        self.update_status();
        self.paint_editor();
    }

    pub(super) fn set_multicursor(&mut self, ranges: Vec<Range<i32>>, needle: Option<String>) {
        self.present_carets(ranges.into_iter().map(Caret::from).collect(), needle);
    }

    pub(super) fn present_carets(&mut self, mut carets: Vec<Caret>, needle: Option<String>) {
        if carets.len() > multicursor::LIMIT {
            carets.truncate(multicursor::LIMIT);
            self.ui.notice("Showing the first 1,000 cursors.");
        }
        let Some(primary) = carets.last().copied() else {
            return;
        };
        // With one selection the widget owns the live caret again. Don't let
        // a later Add Cursor or Tab act on a stale single range.
        self.multi_state = if carets.len() > 1 {
            State { carets, needle }
        } else {
            State::default()
        };
        self.sync_folds();
        self.reveal_cursor_folds(primary.range());
        let unstyled = self.document().buffer.len() as usize > syntax::MAX_STYLED_BYTES;
        let marks = self
            .multi_state
            .secondary()
            .iter()
            .map(|caret| {
                let head = self.view_position(caret.head);
                let underline_to = if unstyled {
                    self.view_position(caret.reversed().head)
                } else {
                    head
                };
                crate::ui::CursorMark { head, underline_to }
            })
            .collect();
        self.ui.set_multicursors(marks);
        if primary.range().is_empty() {
            self.unselect();
        } else {
            self.select(primary.range());
        }
        self.move_cursor(primary.head);
        let _ = self.ui.editor.take_focus();
        self.update_status();
        self.paint_editor();
    }

    fn current_carets(&self) -> Vec<Caret> {
        if !self.multi_state.carets.is_empty() {
            return self.multi_state.carets.clone();
        }
        let position = self.cursor_position();
        let range = self.selection().unwrap_or(position..position);
        let reverse = position == range.start;
        let caret = Caret::from(range);
        vec![if reverse { caret.reversed() } else { caret }]
    }

    pub(super) fn cursor_ranges(&self) -> Vec<Range<i32>> {
        if self.multi_state.carets.is_empty() {
            let position = self.cursor_position();
            vec![self.selection().unwrap_or(position..position)]
        } else {
            self.multi_state.carets.iter().map(|c| c.range()).collect()
        }
    }

    pub(super) fn after_cursor_edit(&mut self, mut positions: Vec<Range<i32>>, primary: usize) {
        if primary < positions.len() {
            positions[primary..].rotate_left(1);
        }
        let carets = positions.into_iter().map(Caret::from).collect();
        self.present_carets(multicursor::coalesce(carets), None);
    }

    pub(super) fn add_cursor_at(&mut self, position: i32) {
        let buffer = &self.document().buffer;
        let position = buffer.delete_range(position, false).start;
        let mut carets = self.current_carets();
        if let Some(index) = carets.iter().position(|c| {
            let range = c.range();
            range.start <= position && position <= range.end
        }) {
            if carets.len() > 1 {
                carets.remove(index);
            }
        } else if carets.len() < multicursor::LIMIT {
            carets.push(Caret::from(position..position));
        }
        self.present_carets(carets, None);
    }

    pub(super) fn add_vertical_cursor(&mut self, above: bool) {
        let mut carets = self.current_carets();
        if carets.len() >= multicursor::LIMIT {
            return;
        }
        let direction = if above {
            Direction::Up
        } else {
            Direction::Down
        };
        let target = carets
            .last()
            .unwrap()
            .step(&self.document().buffer, direction, false);
        if !carets.iter().any(|c| {
            let range = c.range();
            range.start <= target.head && target.head <= range.end
        }) {
            carets.push(target);
            self.present_carets(carets, None);
        }
    }

    pub(super) fn add_occurrences(&mut self, all: bool) {
        let doc = self.document();
        let position = self.cursor_position();
        let term = if let Some(needle) = &self.multi_state.needle {
            needle.clone()
        } else {
            let range = self
                .selection()
                .unwrap_or_else(|| doc.buffer.word_at(position));
            if range.is_empty() || range.len() > 64 * 1024 {
                return;
            }
            doc.buffer.range(range)
        };
        let mut ranges = self.cursor_ranges();
        if all {
            ranges =
                doc.buffer
                    .occurrences(0..doc.buffer.len(), &term, multicursor::LIMIT + 1, |_| true);
        } else if ranges.len() < multicursor::LIMIT {
            if ranges.len() == 1 && ranges[0].is_empty() {
                let range = doc.buffer.word_at(position);
                if !range.is_empty() {
                    self.set_multicursor(vec![range], Some(term));
                    return;
                }
            }
            let last = ranges.last().map_or(0, |range| range.end);
            let hit = [last..doc.buffer.len(), 0..last]
                .into_iter()
                .find_map(|span| {
                    doc.buffer
                        .occurrences(span, &term, 1, |candidate| {
                            !ranges.iter().any(|range| {
                                candidate.start < range.end && candidate.end > range.start
                            })
                        })
                        .pop()
                });
            if let Some(hit) = hit {
                ranges.push(hit);
            }
        }
        self.set_multicursor(ranges, Some(term));
    }

    pub(super) fn separate_cursor_runs(&self, end: i32, next: i32) -> bool {
        // A replacement spanning a collapsed body invalidates it, even if
        // the batch copies every hidden byte unchanged. Keep the native
        // runs on either side separate within the same undo command.
        multicursor::distant(end, next)
            || self.view_position(next) - self.view_position(end) < next - end
    }

    pub(super) fn edit_cursors(&mut self, edit: Edit) {
        let doc = self.document();
        if self.multi_state.carets.is_empty()
            || doc.large.is_some()
            || doc.read_only
            || self.pages.contains_key(&doc.id)
        {
            return;
        }
        if let Edit::Move(direction, extend) = edit {
            let carets = self
                .multi_state
                .carets
                .iter()
                .map(|c| c.step(&doc.buffer, direction, extend))
                .collect();
            self.present_carets(multicursor::coalesce(carets), None);
            return;
        }
        let mut ranges = self.cursor_ranges();
        if matches!(edit, Edit::Copy | Edit::Cut) {
            let mut selected: Vec<_> = ranges.iter().filter(|r| !r.is_empty()).cloned().collect();
            selected.sort_unstable_by_key(|range| range.start);
            let text = selected
                .into_iter()
                .map(|range| doc.buffer.range(range))
                .collect::<Vec<_>>()
                .join("\n");
            if !text.is_empty() {
                app::copy(&text);
                if !doc.private {
                    self.ui.clips.capture(text.len(), || text);
                }
            }
            if matches!(edit, Edit::Copy) {
                return;
            }
        }
        let text = match edit {
            Edit::Insert(text, composed_delete) => {
                if text.contains('\0') {
                    return;
                }
                if composed_delete > 0 {
                    for range in &mut ranges {
                        if range.start == range.end {
                            range.start = doc
                                .buffer
                                .align(range.start.saturating_sub(composed_delete));
                        }
                    }
                }
                text.replace("\r\n", "\n").replace('\r', "\n")
            }
            Edit::Backspace => {
                for range in &mut ranges {
                    if range.start == range.end {
                        *range = doc.buffer.delete_range(range.start, true);
                    }
                }
                String::new()
            }
            Edit::Delete => {
                for range in &mut ranges {
                    if range.start == range.end {
                        *range = doc.buffer.delete_range(range.end, false);
                    }
                }
                String::new()
            }
            Edit::Copy | Edit::Cut => String::new(),
            Edit::Move(..) => unreachable!(),
        };
        let (ranges, primary) = multicursor::ordered(ranges);
        if self.reveal_cursor_deletions(&ranges) {
            let state = std::mem::take(&mut self.multi_state);
            self.present_carets(state.carets, state.needle);
            self.ui.review_fold(self.document().buffer.revision());
            return;
        }
        let doc = self.document();
        let removed: usize = ranges.iter().map(Range::len).sum();
        let size = doc.buffer.len() as usize - removed + ranges.len() * text.len();
        if size as u64 > crate::files::MAX_EDIT_BYTES {
            self.ui.notice("The edit would exceed 128 MiB.");
            return;
        }
        let plan = match multicursor::plan(
            &ranges,
            &text,
            |end, next| self.separate_cursor_runs(end, next),
            |span| doc.buffer.range(span),
        ) {
            Ok(plan) => plan,
            Err(error) => {
                self.ui.notice(error);
                return;
            }
        };
        if !plan.runs.is_empty() {
            self.unselect();
            doc.buffer.replace_runs(&plan.runs, None);
        }
        self.after_cursor_edit(plan.positions, primary);
    }
}
