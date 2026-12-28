//! Recompute the top row after a comparison changes as well as after resize.
//! Reserve the largest ordinal up front, so scrolling doesn't move buttons.
use super::*;

// The ordinal and selected field can change on every scroll step. A
// transparent label invalidates its parent window when its text changes.
// Own the whole label background so a shorter value also erases old ink.
pub(super) fn live_label(colors: &Colors, chrome: bool) -> Frame {
    let mut label = ui::label("");
    label.set_frame(fltk::enums::FrameType::FlatBox);
    label.super_draw(false);
    let theme = colors.clone();
    label.draw(move |row| {
        let p = theme.get();
        let (x, y, w, h) = (row.x(), row.y(), row.w(), row.h());
        d::set_draw_color(if chrome { p.chrome } else { p.paper });
        d::draw_rectf(x, y, w, h);
        d::set_draw_color(p.ink);
        d::set_font(Font::Helvetica, 13);
        let align = if chrome { Align::Left } else { Align::Center };
        d::draw_text2(
            &row.label(),
            x,
            y,
            w,
            h,
            Align::Inside | align | Align::Clip,
        );
    });
    label
}

#[derive(Clone)]
pub(super) struct Toolbar {
    pub history: Rc<Cell<bool>>,
    pub bar: Frame,
    pub total: Frame,
    pub dividers: [Frame; 2],
    pub position: Frame,
    pub mode: Choice,
    pub whitespace: Button,
    pub swap: Button,
    pub rescan: Button,
    pub close: Button,
    pub previous: Button,
    pub next: Button,
}

pub(super) fn badges(alignment: &Alignment) -> [(String, i32); 2] {
    sizes([
        format!("≠ {}", alignment.paired),
        format!("± {}", alignment.unpaired()),
    ])
}
pub(super) fn full_badges(alignment: &Alignment) -> [(String, i32); 2] {
    sizes([
        format!("≠ {} changed", alignment.paired),
        format!("± {} one-sided", alignment.unpaired()),
    ])
}
fn sizes(labels: [String; 2]) -> [(String, i32); 2] {
    d::set_font(Font::HelveticaBold, 12);
    labels.map(|label| {
        let width = (d::width(&label).ceil() as i32 + 16).max(31);
        (label, width)
    })
}

pub(super) fn divider(colors: &Colors) -> Frame {
    let mut line = Frame::new(0, 0, 0, 0, None);
    let colors = colors.clone();
    line.draw(move |frame| {
        d::set_draw_color(colors.get().line);
        d::draw_rectf(frame.x(), frame.y(), 1, frame.h());
    });
    line
}

// Preserve a stable Previous / counter / Next group. Shrink the captions
// before sacrificing the line totals. Only the mode picker is elastic.
struct Row {
    margin: i32,
    counts: i32,
    previous: i32,
    next: i32,
    mode: i32,
    check: i32,
    swap: i32,
    close: i32,
}

impl Row {
    const GAP: i32 = 14;
    const ICON: i32 = 28;

    fn fit(w: i32, counts: i32, counter: i32, keyed: bool, labels: [i32; 5]) -> Self {
        let [previous, next, swap, check, close] = labels;
        let mut row = Self {
            margin: if w < 550 { 4 } else { 9 },
            counts,
            previous,
            next,
            mode: 160,
            check: if keyed { 0 } else { check },
            swap,
            close,
        };
        if row.required(counter) > w {
            row.close = Self::ICON;
        }
        if row.required(counter) > w {
            row.swap = Self::ICON;
        }
        if row.required(counter) > w {
            row.previous = Self::ICON;
            row.next = Self::ICON;
        }
        if !keyed && row.required(counter) > w {
            // A bare checkbox gives no clue about its effect. Keep its name
            // before the optional +/- totals, without clipping the mode picker.
            let slack = row.mode - 138;
            let excess = row.required(counter) - w;
            if excess <= slack {
                row.mode -= excess;
            } else if counter > 0 && counts > 0 && excess <= slack + counts + Self::GAP {
                row.counts = 0;
            } else {
                row.check = Self::ICON;
            }
        }
        if row.required(counter) > w && counter > 0 {
            row.counts = 0;
        }
        row.mode = (row.mode + (w - row.required(counter)).min(0)).max(72);
        row
    }

    fn required(&self, counter: i32) -> i32 {
        self.margin
            + if self.counts > 0 {
                self.counts + Self::GAP
            } else {
                0
            }
            + self.previous
            + counter
            + self.next
            + Self::GAP
            + self.mode
            + if self.check > 0 { self.check + 6 } else { 0 }
            + self.margin
            + Self::ICON
            + self.swap
            + self.close
            + self.margin
            + 6
    }
}

impl Toolbar {
    pub(super) fn place(&mut self, data: &PreparedComparison) {
        let (x, y, w) = (self.bar.x(), self.bar.y(), self.bar.w());
        if w == 0 {
            return;
        }
        let diff = &data.alignment;
        let total_width = if diff.hunks.is_empty() {
            95
        } else if data.source.keyed.is_some() {
            // Keyed changes already have a record counter between the arrows.
            0
        } else {
            let [(_, left), (_, right)] = if w >= 930 {
                full_badges(diff)
            } else {
                badges(diff)
            };
            left + right + 6
        };
        d::set_font(Font::Helvetica, 13);
        let count = diff.hunks.len();
        let digits = count.to_string().len() as f64;
        let widest = ('0'..='9')
            .map(|c| d::width(&c.to_string()))
            .fold(0_f64, f64::max);
        let ordinal = 2.0 * digits * widest + d::width(" of ");
        let unselected = d::width(&change_position(None, count));
        let width = if count == 0 {
            0
        } else {
            ordinal.max(unselected).ceil() as i32 + 6
        };
        if self.history.get() {
            // A fixed snapshot has a single, read-only source. Keep navigation and
            // the exit visible even when the explorer takes most of the window.
            self.mode.hide();
            self.whitespace.hide();
            self.swap.hide();
            self.rescan.hide();
            for divider in &mut self.dividers {
                divider.hide();
            }
            let right = x + w - 88;
            self.close.resize(right, y + 7, 78, 26);
            let left = right - 74 - width;
            self.total.resize(x + 14, y + 5, (left - x - 24).max(1), 30);
            self.total.show();
            self.previous.resize(left, y + 7, 30, 26);
            self.next.resize(left + 30 + width, y + 7, 30, 26);
            if width > 0 {
                self.position.resize(left + 30, y + 5, width, 30);
                self.position.show();
            } else {
                self.position.hide();
            }
            return;
        }
        let labels = [
            &self.previous,
            &self.next,
            &self.swap,
            &self.whitespace,
            &self.close,
        ]
        .map(|b| {
            d::set_font(Font::Helvetica, if b == &self.whitespace { 14 } else { 13 });
            d::width(&b.label()).ceil() as i32 + 40
        });
        let mut row = Row::fit(w, total_width, width, self.mode.value() >= 2, labels);
        d::set_font(Font::Helvetica, 13);
        let full = d::width(&self.rescan.label()).ceil() as i32 + 40;
        if row.required(width) + full - Row::ICON > w && w >= 900 {
            // The up/down buttons share a position label. A named Rescan
            // makes a better use of this space than repeating "change".
            row.previous = Row::ICON;
            row.next = Row::ICON;
        }
        let mut left = x + row.margin;
        if row.counts > 0 {
            self.total.resize(left, y + 5, row.counts, 30);
            self.total.show();
            left += row.counts;
            self.dividers[0].resize(left + Row::GAP / 2, y + 10, 1, 20);
            self.dividers[0].show();
            left += Row::GAP;
        } else {
            self.total.hide();
            self.dividers[0].hide();
        }
        self.previous.resize(left, y + 7, row.previous, 26);
        left += row.previous;
        if width > 0 {
            self.position.resize(left, y + 5, width, 30);
            self.position.show();
        } else {
            self.position.hide();
        }
        left += width;
        self.next.resize(left, y + 7, row.next, 26);
        left += row.next;
        self.dividers[1].resize(left + Row::GAP / 2, y + 10, 1, 20);
        left += Row::GAP;
        self.mode.resize(left, y + 6, row.mode, 28);
        self.mode.show();
        if row.check > 0 {
            self.whitespace
                .resize(left + row.mode + 6, y + 6, row.check, 28);
            self.whitespace.show();
        } else {
            self.whitespace.hide();
        }
        self.close
            .resize(x + w - row.margin - row.close, y + 7, row.close, 26);
        let swap_x = x + w - row.margin - 6 - row.close - row.swap;
        self.swap.resize(swap_x, y + 7, row.swap, 26);
        let rescan = if w - row.required(width) >= full - Row::ICON {
            full
        } else {
            Row::ICON
        };
        self.rescan.resize(swap_x - rescan, y + 7, rescan, 26);
    }
}

/// Reserve room for the selected record, including the field we are about
/// to copy. When space is tight, move that detail below the key inputs.
pub(super) struct KeyRow {
    pub height: i32,
    pub field: i32,
    pub rules: i32,
    pub detail_below: bool,
}

impl KeyRow {
    pub const CAPTIONS: [i32; 3] = [41, 32, 48];
    pub fn fit(width: i32, json: bool) -> Self {
        let shown = &Self::CAPTIONS[usize::from(!json)..];
        let count = shown.len() as i32;
        let margins = 12 + shown.iter().sum::<i32>() + 14 * count + 8 + 12;
        let rules = if width - margins >= 76 + 76 * count {
            76
        } else {
            28
        };
        let space = width - margins - rules;
        // Both transfer directions include the destination and the old and new values.
        let detail_width = 472;
        let detail_below = space < count * 92 + detail_width;
        let fields = if detail_below {
            space
        } else {
            space - detail_width
        };
        Self {
            height: if detail_below { 68 } else { 44 },
            field: (fields / count).clamp(1, 164),
            rules,
            detail_below,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{KeyRow, Row};

    #[test]
    fn whitespace_caption_survives_a_sidebar_at_minimum_window_width() {
        let labels = [151, 121, 111, 157, 152];
        let narrow = Row::fit(596, 68, 70, false, labels);
        assert_eq!(narrow.check, labels[3]);
        assert_eq!(narrow.counts, 0);
        let medium = Row::fit(649, 68, 70, false, labels);
        assert_eq!(medium.check, labels[3]);
        assert_eq!(medium.counts, 68);
        assert!(medium.mode >= 138 && medium.required(70) <= 649);
        assert_eq!(Row::fit(450, 68, 70, false, labels).check, Row::ICON);
    }

    #[test]
    fn compare_actions_fit_without_clipping_large_counts() {
        let labels = [151, 121, 111, 157, 152];
        for w in 450..=1800 {
            for (counts, counter, keyed) in [
                (95, 0, false),
                (95, 0, true),
                (68, 70, false),
                (158, 138, false),
                (0, 138, true),
                (0, 68, true),
            ] {
                let row = Row::fit(w, counts, counter, keyed, labels);
                assert!(row.required(counter) <= w);
                assert_eq!(row.previous == Row::ICON, row.next == Row::ICON);
                assert_eq!(row.check == 0, keyed);
                assert!(row.mode >= 100);
                // The counter and the number of changed lines can vary
                // independently. Keep the full label up to the exact cutoff.
                let full = Row::fit(1800, counts, counter, keyed, labels);
                assert_eq!(full.close, labels[4]);
                assert_eq!(
                    row.close,
                    if w >= full.required(counter) {
                        labels[4]
                    } else {
                        Row::ICON
                    }
                );
                if w >= 1180 && counter <= 70 {
                    assert_eq!(row.close, labels[4]);
                }
                if w >= 1050 || counter == 0 {
                    assert_eq!(row.counts, counts);
                }
            }
        }
    }

    #[test]
    fn keyed_controls_fit_with_room_for_the_selected_record() {
        for width in 450..=1800 {
            for json in [true, false] {
                let row = KeyRow::fit(width, json);
                let mut end = 12;
                for &caption in &KeyRow::CAPTIONS[usize::from(!json)..] {
                    end += caption + row.field + 14;
                }
                assert!(row.field >= 72);
                let remaining = width - (end + row.rules + 8);
                assert!(remaining >= if row.detail_below { 12 } else { 484 });
            }
        }
        assert!(KeyRow::fit(596, true).detail_below);
        assert!(KeyRow::fit(790, true).detail_below);
        assert!(!KeyRow::fit(1180, true).detail_below);
    }
}
