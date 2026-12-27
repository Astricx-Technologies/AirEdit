//! A swap constructs new widgets. Remember document coordinates at worker
//! completion, including any navigation made while the worker was running.
use super::*;

struct Pane {
    caret: i32,
    top: i32,
    inset: i32,
    left: i32,
}

struct Unified {
    side: usize,
    line: usize,
    offset: f64,
    linked: bool,
    left: f64,
}

pub(crate) struct Position {
    fraction: f32,
    active: usize,
    between_changes: bool,
    panes: [Pane; 2],
    spans: Option<[Range<usize>; 2]>,
    unified: Option<Unified>,
}

impl PreparedComparison {
    // A reversed diff can align repeated text differently. Never enable an
    // unrelated transfer just because the ordinal is still in bounds.
    pub(super) fn swapped_change(&self, spans: [Range<usize>; 2]) -> Option<usize> {
        if self.source.keyed.is_some() {
            let records = self.records.as_ref().ok()?;
            for (side, span) in spans.iter().enumerate() {
                if let Some(i) = self.by_line[side].field(records, side, span.start)
                    && records[i].spans == spans
                {
                    return Some(i);
                }
            }
            return None;
        }
        let hunks = &self.alignment.hunks;
        let i = hunks.partition_point(|h| h[0].start < spans[0].start);
        (hunks.get(i)? == spans).then_some(i)
    }
}

impl CompareView {
    pub(crate) fn swap_position(&self) -> Position {
        let data = self.model.data.borrow();
        let spans = self.model.cursor.get().and_then(|i| {
            let [a, b] = if data.source.keyed.is_some() {
                data.records.as_ref().ok()?.get(i)?.spans.clone()
            } else {
                data.alignment.hunks.get(i)?
            };
            Some([b, a])
        });
        let grid = &self.model.grid;
        let unified = self.unified().then(|| {
            let row = grid.current_row(data.alignment.rows).unwrap_or(0);
            let (a, b, _) = data.numbers(row).unwrap_or((None, None, Mark::Normal));
            Unified {
                side: usize::from(a.is_some()),
                line: a.or(b).unwrap_or(0),
                offset: grid.offset(row),
                linked: !grid.panes_need_sync(),
                left: self.model.horizontal.value(),
            }
        });
        let panes = [1, 0].map(|side| {
            let e = &self.model.editors[side];
            let mut top = e.get_absolute_top_line_number();
            let mut left = e.scroll_col();
            if let Some([h, v]) = appearance::text_scrollbars(e) {
                if v.visible() {
                    top = v.value() as i32;
                }
                if h.visible() {
                    left = h.value() as i32;
                }
            }
            Pane {
                caret: e.insert_position(),
                top: top.max(1),
                inset: crate::motion::offset(e),
                left: left.max(0),
            }
        });
        Position {
            fraction: 1. - self.sizing.preferred(),
            active: 1 - self.selected.get(),
            between_changes: self.model.gap.get().is_some(),
            panes,
            spans,
            unified,
        }
    }

    pub(crate) fn queue_swap(&mut self, position: Position) {
        self.sizing.restore(position.fraction);
        self.selected.set(position.active);
        if position.unified.is_some() {
            self.mode.set_value(1);
            self.mode.do_callback();
        }
        self.swap = Some(position);
    }

    // Wait for real pane sizes and scrollbar ranges, including when a swap
    // finished in a background tab. The shared buffers retain their selection.
    pub(in crate::workbench) fn restore_swap(&mut self) {
        let Some(position) = self.swap.take() else {
            return;
        };
        // A background tab can sit unplaced until the user activates it.
        // Edits made in that interval invalidate the saved byte positions.
        if !self.is_current() {
            self.model.select(None, false);
            return;
        }
        let model = &mut self.model;
        let data = model.data.borrow();
        let change = position.spans.and_then(|spans| data.swapped_change(spans));
        model.carets.set(position.panes.each_ref().map(|p| p.caret));
        model.scroll.set(position.panes.each_ref().map(|p| p.top));
        model.insets.set(position.panes.each_ref().map(|p| p.inset));
        for (editor, pane) in model.editors.iter_mut().zip(position.panes) {
            editor.set_insert_position(pane.caret);
            // The observer reads the bars before FLTK applies queued scroll
            // positions at paint. Seed both to avoid a spurious first-row move.
            if let Some([mut h, mut v]) = appearance::text_scrollbars(editor) {
                h.set_value(f64::from(pane.left));
                v.set_value(f64::from(pane.top));
            }
            crate::motion::scroll_at(editor, pane.top, pane.left, pane.inset);
        }
        if let Some(u) = position.unified {
            let row = data.alignment.unified_row(u.side, u.line);
            model.grid.restore(row, u.offset);
            model.grid.link_panes(u.linked);
            model
                .horizontal
                .set_value(u.left.min(model.horizontal.maximum().max(0.)));
        }
        drop(data);
        model.select(change, false);
        if position.between_changes {
            // The reversed diff can have different ordinals. Locate the
            // boundary by row in the new active file instead of copying it.
            model.resume_between_changes();
        }
    }
}
