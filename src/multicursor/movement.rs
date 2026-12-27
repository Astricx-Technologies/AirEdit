//! Keep the moving edge and the desired logical column of each selection.
//! Ranges used for edits are always ordered, even after a backwards drag.
use crate::buffer::Buffer;
use fltk::enums::Key;
use std::ops::Range;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Direction {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

impl Direction {
    pub fn from_key(key: Key) -> Option<Self> {
        Some(match key {
            Key::Left => Self::Left,
            Key::Right => Self::Right,
            Key::Up => Self::Up,
            Key::Down => Self::Down,
            Key::Home => Self::Home,
            Key::End => Self::End,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Caret {
    anchor: i32,
    pub head: i32,
    column: Option<usize>,
}

impl From<Range<i32>> for Caret {
    fn from(range: Range<i32>) -> Self {
        Self {
            anchor: range.start,
            head: range.end,
            column: None,
        }
    }
}

impl Caret {
    pub fn range(self) -> Range<i32> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn reversed(mut self) -> Self {
        std::mem::swap(&mut self.head, &mut self.anchor);
        self
    }

    pub fn step(mut self, buffer: &Buffer, direction: Direction, extend: bool) -> Self {
        use Direction::*;
        let range = self.range();
        let previous_column = self.column.take();
        let target = match direction {
            Left | Right => {
                let back = matches!(direction, Left);
                // Collapse a selection at the requested edge without skipping
                // the following character, even after a partial search hit.
                if !extend && !range.is_empty() {
                    if back {
                        buffer.delete_range(range.start, false).start
                    } else {
                        buffer.delete_range(range.end, true).end
                    }
                } else {
                    let cluster = buffer.delete_range(self.head, back);
                    if range.is_empty() && extend && !cluster.is_empty() {
                        self.anchor = if back { cluster.end } else { cluster.start };
                    }
                    if back { cluster.start } else { cluster.end }
                }
            }
            Home => buffer.line_start(self.head),
            End => buffer.line_range(self.head).end,
            Up | Down => {
                let line = buffer.line_range(self.head);
                let col = previous_column
                    .unwrap_or_else(|| buffer.grapheme_column(line.start..self.head));
                self.column = Some(col);
                let adjacent = if matches!(direction, Up) {
                    (line.start > 0).then(|| buffer.line_range(line.start - 1))
                } else {
                    (line.end < buffer.len()).then(|| buffer.line_range(line.end + 1))
                };
                adjacent.map_or(self.head, |line| buffer.grapheme_span(line, col..col).start)
            }
        };
        self.head = target;
        if !extend {
            self.anchor = target;
        }
        self
    }
}

// Edits run in byte order. Keep the index of the user's last-added cursor
// so that adding cursors upwards doesn't scroll to the bottom after typing.
pub(crate) fn ordered(ranges: Vec<Range<i32>>) -> (Vec<Range<i32>>, usize) {
    let head = ranges.last().map_or(0, |r| r.start);
    let ranges = super::normalize(ranges);
    let primary = ranges
        .partition_point(|r| r.start <= head)
        .saturating_sub(1);
    (ranges, primary)
}

// Coalesce only overlaps or duplicate insertion points. Two touching
// selected words must still receive two replacements. The last added
// member supplies each group's direction and preferred column.
pub(crate) fn coalesce(carets: Vec<Caret>) -> Vec<Caret> {
    let mut sorted: Vec<_> = carets.into_iter().enumerate().collect();
    sorted.sort_unstable_by_key(|(_, c)| (c.range().start, c.range().end));
    let mut groups: Vec<(usize, Caret)> = Vec::with_capacity(sorted.len());
    for (index, caret) in sorted {
        let range = caret.range();
        if let Some((owner, previous)) = groups.last_mut() {
            let old = previous.range();
            if super::overlap(&old, &range) {
                let end = old.end.max(range.end);
                if index > *owner {
                    *owner = index;
                    *previous = caret;
                }
                let reversed = previous.head < previous.anchor;
                (previous.anchor, previous.head) = if reversed {
                    (end, old.start)
                } else {
                    (old.start, end)
                };
                continue;
            }
        }
        groups.push((index, caret));
    }
    groups.sort_unstable_by_key(|(index, _)| *index);
    groups.into_iter().map(|(_, c)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_selections_keep_the_newest_direction_and_order() {
        let mut primary = Caret::from(2..5).reversed();
        primary.column = Some(12);
        let cursors = coalesce(vec![
            Caret::from(4..8),
            Caret::from(10..10),
            Caret::from(0..3),
            primary,
        ]);
        assert_eq!(
            cursors,
            [
                Caret::from(10..10),
                Caret {
                    anchor: 8,
                    head: 0,
                    column: Some(12)
                }
            ]
        );
    }

    #[test]
    fn touching_words_keep_two_replacements_and_duplicate_heads_get_one() {
        let cursors = coalesce(vec![
            Caret::from(4..7),
            Caret::from(1..4),
            Caret::from(4..4),
            Caret::from(9..9),
            Caret::from(9..9),
        ]);
        assert_eq!(
            cursors,
            [Caret::from(4..7), Caret::from(1..4), Caret::from(9..9)]
        );
    }

    #[test]
    fn sorting_edits_preserves_the_primary_at_the_top_or_inside_a_merged_selection() {
        assert_eq!(
            ordered(vec![10..10, 7..7, 3..3]),
            (vec![3..3, 7..7, 10..10], 0)
        );
        assert_eq!(
            ordered(vec![2..4, 9..14, 18..19, 12..16]),
            (vec![2..4, 9..16, 18..19], 1)
        );
        assert_eq!(ordered(vec![0..3, 3..6]), (vec![0..3, 3..6], 1));
    }

    #[test]
    fn page_and_edit_keys_stay_out_of_caret_movement() {
        for key in [Key::PageDown, Key::PageUp, Key::Delete, Key::Escape] {
            assert!(Direction::from_key(key).is_none());
        }
    }
}
