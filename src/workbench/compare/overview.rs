//! Resolution-independent rails, binned once by the diff worker. One viewport
//! redraw has the same upper bound for two changes and two million changes.
use super::*;
use std::time::Instant;
const BINS: usize = 1024;
pub(super) struct Map([Vec<(u16, u8)>; 2]);

impl Map {
    pub(super) fn build(
        alignment: &Alignment,
        lines: [usize; 2],
        records: &[keyed::Change],
    ) -> Self {
        let mut bins = [[0_u8; BINS]; 2];
        for (index, pair) in alignment.hunks.iter().enumerate() {
            let paired = pair[0].len().min(pair[1].len());
            for side in 0..2 {
                let span = &pair[side];
                let mut mark = |line: usize, kind: u8| {
                    let bin = (line * BINS / lines[side].max(1)).min(BINS - 1);
                    bins[side][bin] |= kind;
                };
                if let Some(field) = records.get(index) {
                    mark(span.start, if field.one_sided() { 2 } else { 1 });
                } else {
                    if paired > 0 {
                        mark(span.start, 1);
                    }
                    if span.is_empty() || span.len() > paired {
                        mark(span.start + paired, 2);
                    }
                }
            }
        }
        Self(bins.map(|row| {
            row.into_iter()
                .enumerate()
                .filter(|&(_, b)| b > 0)
                .map(|(i, b)| (i as u16, b))
                .collect()
        }))
    }
    pub(super) fn draw(&self, editor: &TextEditor, side: usize, height: i32, colors: [Color; 2]) {
        if height < 6 {
            return;
        }
        let x = editor.x() + editor.w() - 13;
        for &(bin, mask) in &self.0[side] {
            let y = editor.y() + i32::from(bin) * (height - 5) / BINS as i32;
            for (i, color) in colors.iter().enumerate() {
                if mask & (1 << i) != 0 {
                    d::set_draw_color(*color);
                    d::draw_rectf(
                        x + if mask == 3 { i as i32 * 2 } else { 0 },
                        y,
                        if mask == 3 { 2 } else { 4 },
                        5,
                    );
                }
            }
        }
    }
}

pub(super) type Confirmation = (usize, i32, Instant, u64);
const DURATION: f32 = 0.48;
impl CompareView {
    pub(crate) fn confirm_copy(&self, side: usize, offset: i32) {
        if crate::motion::reduced() {
            return;
        }
        let receipt = self.model.confirmation.clone();
        let start = Instant::now();
        let token = (side, offset, start, self.panes[side].buffer.revision());
        receipt.set(Some(token));
        let mut pane = self.model.editors[side].clone();
        app::add_timeout3(0., move |timer| {
            if pane.was_deleted() || receipt.get() != Some(token) {
                return;
            }
            if start.elapsed().as_secs_f32() >= DURATION
                || !pane.visible_r()
                || crate::motion::reduced()
            {
                receipt.set(None);
            } else {
                app::repeat_timeout3(crate::motion::FRAME, timer);
            }
            pane.redraw();
        });
    }
}

pub(super) fn receipt(
    editor: &TextEditor,
    at: i32,
    began: Instant,
    height: i32,
    p: appearance::Palette,
) {
    let t = (began.elapsed().as_secs_f32() / DURATION).min(1.);
    let (_, y) = editor.position_to_xy(at);
    if y < editor.y() || y + height > editor.y() + editor.h() || t >= 1. {
        return;
    }
    let w = editor.w() - 14;
    let sweep = crate::motion::spring(t * 1.6);
    d::set_draw_color(Color::color_average(p.accent, p.paper, 1. - t * t));
    let width = (w as f32 * sweep).round() as i32;
    d::draw_rectf(editor.x(), y + height - 2, width, 2);
    Control::Check.draw(
        (editor.x() + 10, y + height / 2),
        crate::icons::Size::Compact,
        p.theme,
        p.accent,
        false,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rails_keep_both_kinds_at_same_height_and_show_eof_insertions() {
        let mut a = Alignment::default();
        a.hunks.push([0..2, 0..1], 0);
        a.hunks.push([5000..5000, 4999..5000], 5000);
        let map = Map::build(&a, [5000, 5000], &[]);
        assert_eq!(map.0[0], [(0, 3), (1023, 2)]);
        assert_eq!(map.0[1], [(0, 1), (1023, 2)]);
    }
}
