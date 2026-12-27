//! Resize only the two columns. Keep editor buffers, diff generations,
//! keyboard focus, toolbar and syntax tables in place during the drag.
use super::*;

impl CompareView {
    pub(crate) fn adjust_panes(&self, action: Action) {
        self.sizing
            .adjust(action, self.selected.get() == 1, self.combined.w());
    }

    pub(crate) fn resize_panes(&mut self) {
        let (x, y, w) = (self.combined.x(), self.combined.y(), self.combined.w());
        let middle = self.sizing.advance(x, w);
        if self.unified() || !self.grip.visible() || self.grip.x() + transfer::WIDTH / 2 == middle {
            return;
        }
        let bottom = self.transfer.y() + self.transfer.h();
        self.place_columns(bottom);
        if let Some(mut window) = self.grip.window() {
            window.set_damage_area(fltk::enums::Damage::All, x, y, w, bottom - y);
        }
    }

    pub(super) fn place_columns(&mut self, bottom: i32) {
        // The combined header tracks the entire content rectangle in all
        // modes, including when the matching key fields occupy two rows.
        let (x, y, w, h) = (
            self.combined.x(),
            self.combined.y(),
            self.combined.w(),
            self.combined.h(),
        );
        let gap = transfer::WIDTH;
        let left = self.sizing.middle(w) - gap / 2;
        let height = (bottom - y - h).max(1);
        for (side, (start, width)) in [(x, left), (x + left + gap, w - left - gap)]
            .into_iter()
            .enumerate()
        {
            self.headers[side].resize(start, y, width, h);
            self.saves[side].resize(start + width - 34, y + 2, 29, 27);
            let editor = &mut self.model.editors[side];
            editor.resize(start, y + h, width, height);
            fit_gutter(editor, self.model.data.borrow().offsets(side).len());
        }
        self.grip.resize(x + left, y, gap, h);
        self.transfer.resize(x + left, y + h, gap, height);
    }
}
