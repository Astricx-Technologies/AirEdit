//! Scroll-linked text review. Identical rows between distant changes have no
//! copy target. Keep a navigation boundary there without moving either caret.
use super::*;

pub(super) fn intersects(change: &Range<usize>, rows: &Range<usize>) -> bool {
    // An insertion has a zero-length range in the receiving file. Its arrow
    // still occupies the anchor row, including at the end of the document.
    !rows.is_empty() && change.start < rows.end && change.end.max(change.start + 1) > rows.start
}

// Transfer arrows use the center of a text row, one point below the
// widget origin. Reserve the bottom nine points for horizontal scrolling.
// Derive the same bounds for painting, keyboard actions and the counter.
pub(super) fn transfer_rows(
    first: usize,
    height: i32,
    pitch: i32,
    padding: i32,
    inset: i32,
) -> Range<usize> {
    let pitch = pitch.max(1);
    let center = 1 + (pitch + padding) / 2 - inset;
    let start = first + usize::from(center < 0);
    let count = ((height - 9 - center).max(0) + pitch - 1) / pitch;
    start..(first + count as usize).max(start)
}

impl Alignment {
    // In the combined display a replacement has a run of removed rows
    // followed by a run of added rows. A missing peer stays at its anchor.
    fn source_rows(&self, row: usize) -> [(usize, bool); 2] {
        let Some(i) = self
            .hunks
            .partition_unified(|start| start <= row)
            .checked_sub(1)
        else {
            return [(row, true); 2];
        };
        let block = self.hunks.at(i);
        let delta = row - self.hunks.unified(i);
        let removed = block[0].len();
        let total = removed + block[1].len();
        if delta >= total {
            return block.map(|lines| (lines.end + (delta - total), true));
        }
        let within = if delta < removed {
            delta
        } else {
            delta - removed
        };
        block.map(|lines| (lines.start + within.min(lines.len()), within < lines.len()))
    }
}

impl Model {
    // A mode change should neither edit the documents nor move their carets.
    // Apply each vertical offset before the first paint, retaining the
    // last horizontal view until the next horizontal gesture.
    pub(super) fn restore_source_rows(&mut self) {
        let data = self.data.borrow();
        if data.source.keyed.is_some() || !self.inputs_current() {
            return;
        }
        let first = self.grid.first() as usize;
        let partial = (-self.grid.offset(first)) as i32;
        let mut tops = [1; 2];
        let mut insets = [0; 2];
        for (side, (line, matched)) in data.alignment.source_rows(first).into_iter().enumerate() {
            let editor = &mut self.editors[side];
            if let Some([horizontal, mut vertical]) = appearance::text_scrollbars(editor) {
                // After a swap in Unified the new source panes have never
                // painted. Give FLTK the source row and let the first layout
                // clamp it instead of treating an uninitialized bar as EOF.
                let last = if vertical.visible() && vertical.maximum() > 1. {
                    vertical.maximum() as i32
                } else {
                    i32::MAX
                };
                let row = (line as i32 + 1).min(last);
                let pitch = appearance::row_geometry(editor, self.spacing.get())
                    .0
                    .max(1);
                let inset = if matched && row < last {
                    partial.min(pitch - 1)
                } else {
                    0
                };
                vertical.set_value(f64::from(row));
                crate::motion::scroll_at(editor, row, horizontal.value() as i32, inset);
                tops[side] = row;
                insets[side] = crate::motion::offset(editor);
            }
        }
        self.scroll.set(tops);
        self.insets.set(insets);
        if self.cursor.get().is_none() {
            let row = self.grid.current_row(data.alignment.rows).unwrap_or(first);
            let next = data.alignment.hunks.partition_unified(|start| start < row);
            self.gap.set(Some(next));
        }
        self.transfer.redraw();
    }

    pub(super) fn horizontal_driver(&self, side: usize) -> usize {
        let limits = self.editors.each_ref().map(|editor| {
            appearance::text_scrollbars(editor)
                .filter(|[h, _]| h.visible())
                .map_or(0., |[h, _]| h.maximum())
        });
        if limits[1 - side] > limits[side] {
            1 - side
        } else {
            side
        }
    }

    fn column(editor: &TextEditor) -> i32 {
        appearance::text_scrollbars(editor)
            .filter(|[bar, _]| bar.visible())
            .map_or(0, |[bar, _]| bar.value() as i32)
    }

    // Compare pixel offsets, never ratios. A shorter line may reach its
    // limit first. Remember that clamped value so it cannot pull back the
    // longer file on the next tick. Never move either caret or take focus.
    pub(super) fn follow_column(&mut self, side: usize) {
        let mut columns = self.editors.each_ref().map(Self::column);
        let other = &mut self.editors[1 - side];
        if let Some([mut bar, _]) = appearance::text_scrollbars(other)
            && bar.visible()
        {
            let x = f64::from(columns[side]).clamp(bar.minimum(), bar.maximum());
            if x != bar.value() {
                let top = Self::top(other);
                let inset = crate::motion::offset(other);
                bar.set_value(x);
                crate::motion::scroll_at(other, top, x as i32, inset);
                columns[1 - side] = x as i32;
            }
        }
        self.columns.set(Some(columns));
    }

    // Native scrollbar drags bypass the editor wheel handler. When both
    // offsets changed, navigation has positioned the panes deliberately.
    pub(super) fn sync_columns(&mut self) {
        let columns = self.editors.each_ref().map(Self::column);
        if let Some(last) = self.columns.replace(Some(columns)) {
            match (columns[0] != last[0], columns[1] != last[1]) {
                (true, false) => self.follow_column(0),
                (false, true) => self.follow_column(1),
                _ => {}
            }
        }
    }

    pub(super) fn top(editor: &TextEditor) -> i32 {
        // The scrollbars carry the requested row before the next paint.
        if let Some([_, bar]) = appearance::text_scrollbars(editor)
            && bar.visible()
        {
            return (bar.value() as i32).max(1);
        }
        editor.get_absolute_top_line_number().max(1)
    }

    pub(super) fn viewport(&self, side: usize, first: usize, inset: i32) -> Range<usize> {
        let editor = &self.editors[side];
        let (pitch, padding) = appearance::row_geometry(editor, self.spacing.get());
        transfer_rows(first, editor.h(), pitch, padding, inset)
    }

    pub(super) fn visible_target(&self, index: usize) -> bool {
        let data = self.data.borrow();
        let Some(block) = data.alignment.hunks.get(index) else {
            return false;
        };
        (0..2).any(|side| {
            let editor = &self.editors[side];
            let first = (Self::top(editor) - 1) as usize;
            intersects(
                &block[side],
                &self.viewport(side, first, crate::motion::offset(editor)),
            )
        })
    }

    pub(super) fn between_changes(&mut self, next: usize) {
        if self.cursor.get().is_some() {
            self.select(None, false);
        }
        self.gap.set(Some(next));
    }

    pub(super) fn check_after_refresh(&mut self) {
        if self.grid.body.visible() {
            self.follow_unified(true);
            return;
        }
        if self.data.borrow().source.keyed.is_some() {
            return;
        }
        let Some(index) = self.cursor.get() else {
            return;
        };
        if self.visible_target(index) {
            return;
        }
        self.resume_between_changes();
    }

    pub(super) fn resume_between_changes(&mut self) {
        // Resolving a block changes all later ordinals. The next one may
        // now be pages away. Leave navigation at the current viewport.
        let side = self.side.get();
        let editor = &self.editors[side];
        let first = self
            .viewport(
                side,
                (Self::top(editor) - 1) as usize,
                crate::motion::offset(editor),
            )
            .start;
        let next = self
            .data
            .borrow()
            .alignment
            .hunks
            .partition_point(|h| h[side].end.max(h[side].start + 1) <= first);
        self.between_changes(next);
    }
}

impl hunks::Hunks {
    // Reuse the binary search that synchronized the opposite pane.
    pub(super) fn review_index(
        &self,
        side: usize,
        rows: Range<usize>,
        past_start: usize,
    ) -> (usize, bool) {
        if let Some(previous) = past_start.checked_sub(1)
            && intersects(&self.at(previous)[side], &rows)
        {
            return (previous, true);
        }
        let visible = self
            .get(past_start)
            .is_some_and(|h| intersects(&h[side], &rows));
        (past_start, visible)
    }
}

#[cfg(test)]
mod tests {
    use super::hunks::Hunks;
    use std::ops::Range;

    fn select(changes: &Hunks, side: usize, rows: Range<usize>) -> (usize, bool) {
        let index = changes.partition_point(|block| block[side].start <= rows.start);
        changes.review_index(side, rows, index)
    }

    fn changed_lines() -> super::Alignment {
        let mut changes = super::Alignment::default();
        changes.hunks.push([60..60, 60..120], 60);
        changes.hunks.push([150..151, 210..211], 210);
        changes.hunks.push([180..200, 240..240], 241);
        changes
    }

    #[test]
    fn combined_rows_preserve_both_sources_and_empty_anchors() {
        let changes = changed_lines();
        for (row, a, b) in [
            (0, (0, true), (0, true)),
            (89, (60, false), (89, true)),
            (148, (88, true), (148, true)),
            (210, (150, true), (210, true)),
            (211, (150, true), (210, true)),
            (250, (189, true), (240, false)),
            (261, (200, true), (240, true)),
        ] {
            assert_eq!(changes.source_rows(row), [a, b], "row {row}");
        }
    }

    #[test]
    fn combined_change_must_intersect_the_viewport() {
        let changes = changed_lines();
        for (rows, expected) in [
            (0..60, None),
            (61..61, None),
            (119..121, Some(0)),
            (120..210, None),
            (120..211, Some(1)),
            (211..241, Some(1)),
            (212..241, None),
            (260..300, Some(2)),
            (261..500, None),
        ] {
            assert_eq!(
                changes.unified_scroll_target(rows.clone()),
                expected,
                "{rows:?}"
            );
        }
    }

    #[test]
    fn clipped_arrow_centers_match_available_transfers() {
        for pitch in [14, 20, 32] {
            for padding in [0, 3, 6] {
                for inset in 0..pitch {
                    for height in 135..135 + pitch {
                        let rows = super::transfer_rows(7, height, pitch, padding, inset);
                        for i in 0..=height / pitch + 1 {
                            let center = 1 + i * pitch + (pitch + padding) / 2 - inset;
                            assert_eq!(
                                rows.contains(&(7 + i as usize)),
                                (0..height - 9).contains(&center),
                                "pitch {pitch}, padding {padding}, inset {inset}, center {center}, height {height}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn blank_view_has_navigation_boundaries_but_no_transfer_target() {
        let mut changes = Hunks::default();
        assert_eq!(select(&changes, 0, 0..20), (0, false));
        changes.push([40..41, 40..41], 40);
        changes.push([140..148, 140..148], 141);
        for side in 0..2 {
            assert_eq!(select(&changes, side, 0..40), (0, false));
            assert_eq!(select(&changes, side, 1..41), (0, true));
            assert_eq!(select(&changes, side, 41..140), (1, false));
            assert_eq!(select(&changes, side, 41..141), (1, true));
            assert_eq!(select(&changes, side, 147..180), (1, true));
            assert_eq!(select(&changes, side, 148..180), (2, false));
        }
    }

    #[test]
    fn inserted_text_keeps_one_transfer_row_on_the_shorter_side() {
        let mut changes = Hunks::default();
        changes.push([50..50, 50..320], 50);
        changes.push([98..104, 368..368], 368);
        assert_eq!(select(&changes, 0, 50..75), (0, true));
        assert_eq!(select(&changes, 0, 51..75), (1, false));
        assert_eq!(select(&changes, 1, 300..330), (0, true));
        assert_eq!(select(&changes, 1, 320..368), (1, false));
        assert_eq!(select(&changes, 1, 368..370), (1, true));
        assert_eq!(select(&changes, 1, 369..370), (2, false));
        assert_eq!(select(&changes, 0, 101..130), (1, true));
    }
}
