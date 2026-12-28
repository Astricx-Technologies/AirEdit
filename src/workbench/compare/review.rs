//! A price and a quantity on one wide line can occupy the same screen
//! position in independently scrolled panes. Match their byte ranges before
//! a transfer. Do this only on the copy path, never during wheel events.
use super::*;

// Input coordinates are relative to the visible text area, excluding the
// gutter and vertical scrollbar. Prefer left context unless the rest of a
// short changed word needs that room. A very wide run can only fit in part.
fn adjustment(start: i32, end: i32, width: i32, peer: Option<i32>) -> Option<i32> {
    let width = width.max(1);
    let end = end.max(start + 3);
    let length = end - start;
    if (start >= 0 && end <= width) || (length > width && start <= 0 && end >= width) {
        return None;
    }
    let margin = peer
        .unwrap_or(width * 2 / 5)
        .clamp(0, (width - length - 6).max(0));
    Some(start - margin)
}

// Measure the same shaped coordinates as the underlines, including tab
// stops. A visible peer stays put and supplies the preferred screen column.
struct Columns {
    start: i32,
    end: i32,
    width: i32,
}

impl Columns {
    fn measure(pane: &TextEditor, span: &Range<usize>) -> Self {
        let left = pane.x() + pane.linenumber_width() + 3;
        let width = pane.x() + pane.w() - 9 - left;
        let start = pane.position_to_xy(span.start as i32).0 - left;
        let end = pane.position_to_xy(span.end as i32).0 - left;
        Self { start, end, width }
    }

    fn visible_start(&self) -> Option<i32> {
        (0..self.width).contains(&self.start).then_some(self.start)
    }

    fn pan(&self, pane: &TextEditor, other: &Self) -> Option<i32> {
        let [bar, _] = appearance::text_scrollbars(pane)?;
        if !bar.visible() {
            return None;
        }
        let old = pane.scroll_col();
        // A wheel gesture may have updated the scrollbar before repaint.
        let pending = bar.value() as i32;
        let adjust = |shift| {
            adjustment(
                self.start + shift,
                self.end + shift,
                self.width,
                other.visible_start(),
            )
        };
        let next = adjust(0)
            .map(|delta| old + delta)
            .or_else(|| adjust(old - pending).map(|delta| pending + delta))?
            .clamp(0, bar.maximum().max(0.) as i32);
        (next != old || pending != old).then_some(next)
    }
}

fn preference(targets: [Option<i32>; 2], source: usize) -> u8 {
    // Prefer the pair already visible on both sides, then the one visible
    // in the file being copied from. Never pair two different changes.
    u8::from(targets[source].is_some()) * 2 + u8::from(targets[1 - source].is_some())
}

impl CompareView {
    /// Return true when the request was used to reveal a hidden value. No
    /// change is queued. A subsequent copy must pass every normal check again.
    pub(crate) fn review_transfer(
        &self,
        dest: usize,
        mark: Option<TransferPart>,
    ) -> Result<bool, &'static str> {
        if self.unified() {
            return Err("Switch to Side by side to transfer differences.");
        }
        let model = &self.model;
        let data = model.data.borrow();
        let area = [0, 1].map(|i| {
            let pane = &model.editors[i];
            model.viewport(
                i,
                (Model::top(pane) - 1) as usize,
                crate::motion::offset(pane),
            )
        });
        if let Some(TransferPart::HistoryLine(row)) = mark {
            let span = model
                .cursor
                .get()
                .and_then(|i| data.alignment.hunks.get(i))
                .ok_or("Select a changed line.")?;
            if !(0..2).all(|i| area[i].contains(&(span[i].start + row))) {
                return Err("Bring both lines into view first.");
            }
        }
        let shifts = |spans: [Range<usize>; 2]| {
            let fields = [0, 1].map(|i| Columns::measure(&model.editors[i], &spans[i]));
            [0, 1].map(|i| fields[i].pan(&model.editors[i], &fields[1 - i]))
        };
        if let Some(TransferPart::JsonValue(token)) = mark {
            let mut spans = model.json_ranges(token)?;
            for (i, span) in spans.iter_mut().enumerate() {
                let pos = span.start as i32;
                if !area[i].contains(&data.source_line(i, pos).0) {
                    return Err("The JSON value moved out of view. Select it again.");
                }
                *span = data.json_line_span(i, span, pos).ok_or(ui::MOVED_MARK)?;
            }
            return Ok(self.pan_to_fields(shifts(spans)));
        }
        let index = self
            .selected_change()
            .filter(|&i| model.visible_target(i))
            .ok_or(ui::TRANSFER_HINT)?;
        let block = data.alignment.hunks.at(index);
        let targets = if data.source.keyed.is_some() {
            // Keyed records keep independent vertical positions. Restrict
            // this to paired single-line fields, not inserted records.
            let Some(item) = data
                .records
                .as_ref()
                .ok()
                .and_then(|items| items.get(index))
            else {
                return Ok(false);
            };
            let value = &item.spans;
            if (0..2).any(|i| {
                let row = &block[i];
                row.len() != 1
                    || !area[i].contains(&row.start)
                    || value[i].is_empty()
                    || value[i]
                        .end
                        .saturating_sub(data.offsets(i).at(row.start) as usize)
                        > 64 * 1024
            }) {
                return Ok(false);
            }
            shifts(value.clone())
        } else {
            let mark = match mark {
                Some(TransferPart::Text(underline)) => Some(underline),
                _ => None,
            };
            let row = mark.map_or_else(
                || {
                    area[0]
                        .start
                        .saturating_sub(block[0].start)
                        .max(area[1].start.saturating_sub(block[1].start))
                },
                |m| m.row,
            );
            // A menu selection can reach the editor after scrolling inside
            // a single long block. The generation and block index are still
            // current, but an earlier underlined row may be offscreen.
            if !(0..2).all(|i| area[i].contains(&(block[i].start + row))) {
                if mark.is_some() {
                    return Err(ui::MOVED_MARK);
                }
                return Ok(false);
            }
            let Some(pair) = data.pair(&block, row, &model.words) else {
                return Ok(false);
            };
            let base = [0, 1].map(|i| data.offsets(i).at(pair[i].line) as usize);
            let mut best = None;
            for (part, (a, b)) in pair[0].marks().zip(pair[1].marks()).enumerate() {
                if mark.is_some_and(|m| m.part != part) {
                    continue;
                }
                let pans = shifts([
                    base[0] + a.start..base[0] + a.end,
                    base[1] + b.start..base[1] + b.end,
                ]);
                if pans == [None, None] {
                    return Ok(false);
                }
                if best.is_none_or(|other| preference(pans, 1 - dest) < preference(other, 1 - dest))
                {
                    best = Some(pans);
                }
            }
            let Some(moves) = best else {
                return Ok(false);
            };
            moves
        };
        Ok(self.pan_to_fields(targets))
    }

    fn pan_to_fields(&self, targets: [Option<i32>; 2]) -> bool {
        let model = &self.model;
        for (side, target) in targets.into_iter().enumerate() {
            if let Some(next) = target {
                let mut pane = model.editors[side].clone();
                let row = Model::top(&pane);
                let inset = crate::motion::offset(&pane);
                if let Some([mut bar, _]) = appearance::text_scrollbars(&pane) {
                    bar.set_value(f64::from(next));
                }
                crate::motion::scroll_at(&mut pane, row, next, inset);
            }
        }
        targets != [None, None]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_only_hidden_marks_and_leave_room_for_a_complete_value() {
        assert_eq!(adjustment(14, 100, 100, None), None);
        assert_eq!(adjustment(97, 97, 100, None), None);
        assert_eq!(adjustment(-20, 130, 100, None), None);
        for (x, y) in [(-140, -120), (-2, 8), (97, 109), (200, 280), (120, 120)] {
            let delta = adjustment(x, y, 100, None).unwrap();
            assert!(x - delta >= 0 && y.max(x + 3) - delta <= 100);
        }
    }

    #[test]
    fn match_the_peer_column_when_the_word_fits() {
        assert_eq!(adjustment(400, 440, 480, Some(62)), None);
        assert_eq!(adjustment(700, 740, 480, Some(62)), Some(638));
        assert_eq!(adjustment(700, 740, 85, Some(62)), Some(661));
    }

    #[test]
    fn a_matching_pair_beats_separate_visible_numbers() {
        for side in 0..2 {
            let mut src = [Some(50); 2];
            src[side] = None;
            assert!(preference([None, None], side) < preference(src, side));
            assert!(preference(src, side) < preference(src, 1 - side));
            assert!(preference(src, 1 - side) < preference([Some(20); 2], side));
        }
    }
}
