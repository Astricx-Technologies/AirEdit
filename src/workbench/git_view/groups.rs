//! Group indices are independent of the number of visible files. The
//! selected patch can stay open while its section is collapsed.
use super::*;

impl ViewData {
    pub(super) fn group_label(&self, row: usize) -> (String, bool) {
        let is_staged = row == 0 && self.staged > 0;
        let (label, count) = if is_staged {
            ("Staged", self.staged)
        } else {
            ("Unstaged", self.files.len() - self.staged)
        };
        (
            format!("{label} ({count})"),
            self.collapsed[usize::from(!is_staged)],
        )
    }

    pub(super) fn rebuild(&mut self) {
        self.staged = self.files.partition_point(|f| f.staged);
        self.change_rows.clear();
        for (group, range) in [0..self.staged, self.staged..self.files.len()]
            .into_iter()
            .enumerate()
        {
            if !range.is_empty() {
                self.change_rows.push(None);
                if !self.collapsed[group] {
                    self.change_rows.extend(range.map(Some));
                }
            }
        }
    }

    pub(super) fn header(&self, row: usize) -> Option<usize> {
        if row >= self.change_rows.len() {
            return None;
        }
        if row == 0 || self.staged == 0 {
            return Some(0);
        }
        let split = if self.collapsed[0] {
            1
        } else {
            self.staged + 1
        };
        Some(if row < split { 0 } else { split })
    }

    pub(super) fn toggle(&mut self, row: usize) {
        let Some(header) = self.header(row) else {
            return;
        };
        let group = usize::from(header != 0 || self.staged == 0);
        self.collapsed[group] = !self.collapsed[group];
        self.rebuild();
        self.cursor[0] = if self.collapsed[group] {
            header
        } else {
            self.change_rows
                .iter()
                .position(|&f| f.is_some() && f == self.file)
                .filter(|&cell| self.header(cell) == Some(header))
                .unwrap_or(header + 1)
        };
        self.hover = None;
        self.pressed = None;
    }
}

pub(super) fn draw(
    label: &str,
    closed: bool,
    rect: (i32, i32, i32, i32),
    p: appearance::Palette,
    hover: bool,
) {
    let (x, y, w, h) = rect;
    d::set_draw_color(if hover { p.focus } else { p.chrome });
    d::draw_rectf(x, y, w, h);
    let icon = if closed {
        Control::Right
    } else {
        Control::Down
    };
    icon.draw(
        (x + 16, y + h / 2),
        crate::icons::Size::Small,
        p.theme,
        p.ink,
        false,
    );
    text(
        label,
        (x + 31, y, w - 38, h),
        Font::HelveticaBold,
        13,
        p.ink,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collapsing_sections_does_not_retarget_a_file() {
        let mut data = ViewData {
            files: [true, true, false, false]
                .into_iter()
                .enumerate()
                .map(|(i, staged)| git::File {
                    path: format!("path{i}").into(),
                    status: 'M',
                    staged,
                    stats: None,
                })
                .collect(),
            file: Some(3),
            ..ViewData::default()
        };
        data.rebuild();
        data.toggle(3);
        assert_eq!(data.change_rows, [None, Some(0), Some(1), None]);
        assert!(data.active_file().is_none());
        data.toggle(1);
        assert_eq!(data.change_rows, [None, None]);
        assert_eq!(data.group_label(1), ("Unstaged (2)".into(), true));
        data.toggle(1);
        assert_eq!(data.active_file(), data.files.get(3));
        data.toggle(0);
        assert_eq!(data.file, Some(3));
        assert!(data.active_file().is_none());
    }
}
