//! Reflow only the view. Layout must not queue a format operation, touch
//! the input buffer, replace a valid result or invalidate the export button.
use super::*;

const GAP: i32 = 8;
const TITLE: i32 = 26;

pub(super) struct Columns {
    bar: Frame,
    headers: [Frame; 2],
    grip: Frame,
    sizing: Rc<ui::pane_size::Sizing>,
}

impl Columns {
    pub(super) fn new(
        id: u64,
        sender: app::Sender<Message>,
        colors: &Colors,
        bar: Frame,
        headers: [Frame; 2],
    ) -> Self {
        let sizing = ui::pane_size::Sizing::new(sender, Some(id), GAP);
        Self {
            bar,
            headers,
            grip: sizing.grip(colors),
            sizing,
        }
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    stacked: bool,
}
impl Bounds {
    fn axis(self) -> (i32, i32) {
        if self.stacked {
            (self.y, self.h)
        } else {
            (self.x, self.w)
        }
    }
}

impl JsonPad {
    fn bounds(&self) -> Bounds {
        let bar = &self.columns.bar;
        let y = bar.y() + bar.h() + 6;
        let h = (self.preview.info.y() - y - 2).max(0);
        Bounds {
            x: bar.x() + 6,
            y,
            w: bar.w() - 12,
            h,
            stacked: bar.w() < 620 && h >= 200,
        }
    }
    pub(crate) fn adjust_panes(&self, action: Action) {
        self.columns
            .sizing
            .adjust(action, self.selected() == 1, self.bounds().axis().1);
    }

    pub(crate) fn resize_panes(&mut self) {
        let b = self.bounds();
        let (start, length) = b.axis();
        let center = self.columns.sizing.advance(start, length);
        let grip = &self.columns.grip;
        if center == (if b.stacked { grip.y() } else { grip.x() }) + GAP / 2 {
            return;
        }
        self.place_panes();
        if let Some(mut win) = self.columns.grip.window() {
            win.set_damage_area(fltk::enums::Damage::All, b.x, b.y, b.w, b.h);
        }
    }

    pub(in crate::workbench) fn place_panes(&mut self) {
        let b = self.bounds();
        let Bounds {
            x,
            y,
            w,
            h,
            stacked,
        } = b;
        let cols = &mut self.columns;
        cols.sizing.stack(stacked);
        let first = cols.sizing.middle(b.axis().1) - GAP / 2;
        let second = first + GAP;
        let areas = if stacked {
            cols.grip.resize(x, y + first, w, GAP);
            [(x, y, w, first), (x, y + second, w, h - second)]
        } else {
            cols.grip.resize(x + first, y, GAP, h);
            [(x, y, first, h), (x + second, y, w - second, h)]
        };
        for (i, (px, py, width, height)) in areas.into_iter().enumerate() {
            cols.headers[i].resize(px, py, width, TITLE);
            self.preview.panes[i]
                .clone()
                .resize(px, py + TITLE, width, (height - TITLE).max(0));
        }
    }
}
