//! Keyboard selection preserves which corner moves, including when crossing
//! the anchor. FLTK returns only the sorted bounds of a selection.
use super::*;
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Selection {
    anchor: (i32, i32),
    active: (i32, i32),
}

impl Selection {
    fn bounds(self) -> (i32, i32, i32, i32) {
        let ((a, b), (r, c)) = (self.anchor, self.active);
        (a.min(r), b.min(c), a.max(r), b.max(c))
    }

    fn step(
        self,
        key: Key,
        shift: bool,
        primary: bool,
        page: i32,
        size: (i32, i32),
    ) -> Option<Self> {
        let (rows, cols) = size;
        if rows < 1 || cols < 1 {
            return None;
        }
        let (row, col) = self.active;
        let last = (rows - 1, cols - 1);
        let (r, c) = match key {
            Key::Home if primary => (0, 0),
            Key::End if primary => last,
            Key::Home => (row, 0),
            Key::End => (row, last.1),
            Key::Up => (if primary { 0 } else { row - 1 }, col),
            Key::Down => (if primary { last.0 } else { row + 1 }, col),
            Key::Left => (row, if primary { 0 } else { col - 1 }),
            Key::Right => (row, if primary { last.1 } else { col + 1 }),
            Key::PageUp if !primary => (row - page, col),
            Key::PageDown if !primary => (row + page, col),
            Key::Tab if !primary => {
                let index = row * cols + col + if shift { -1 } else { 1 };
                if !(0..rows * cols).contains(&index) {
                    // Leave the outer edges available for focus traversal.
                    return None;
                }
                (index / cols, index % cols)
            }
            _ => return None,
        };
        let active = (r.clamp(0, last.0), c.clamp(0, last.1));
        let anchor = if shift && key != Key::Tab {
            self.anchor
        } else {
            active
        };
        Some(Self { anchor, active })
    }
}

#[derive(Default, Clone)]
pub(super) struct Cursor(Rc<Cell<Option<Selection>>>);

impl Cursor {
    pub(super) fn clear(&self) {
        self.0.set(None);
    }

    fn read(&self, table: &Table) -> Selection {
        let bounds = table.get_selection();
        self.0
            .get()
            .filter(|x| x.bounds() == bounds)
            .unwrap_or_else(|| {
                let (r, c, last, right) = bounds;
                Selection {
                    anchor: (last, right),
                    active: (r, c),
                }
            })
    }

    pub(super) fn active(&self, table: &Table) -> (i32, i32) {
        self.read(table).active
    }

    pub(super) fn navigate(&self, table: &mut Table, key: Key, shift: bool, primary: bool) -> bool {
        let size = (table.rows(), table.cols());
        if size.0 == 0 || size.1 == 0 {
            return false;
        }
        let page = (viewport(table).1 / table.row_height(0).max(1) - 1).max(1);
        let Some(next) = self.read(table).step(key, shift, primary, page, size) else {
            return false;
        };
        self.0.set(Some(next));
        let (r, c) = next.active;
        table.set_selection(next.anchor.0, next.anchor.1, r, c);
        reveal(table, r, c);
        appearance::reveal_focus();
        table.redraw();
        true
    }
}

fn viewport(table: &Table) -> (i32, i32) {
    let padding = |visible| if visible { table.scrollbar_size() } else { 0 };
    (
        (table.w() - table.row_header_width() - padding(table.scrollbar().visible()) - 4).max(1),
        (table.h() - table.col_header_height() - padding(table.hscrollbar().visible()) - 4).max(1),
    )
}

fn reveal(table: &Table, row: i32, col: i32) {
    let (width, height) = viewport(table);
    // Rows have a common height. Columns are individually resizable and
    // limited to 1,024. Never walk all preceding records to reveal a cell.
    let x: i32 = (0..col).map(|i| table.col_width(i)).sum();
    let y = row * table.row_height(0);
    for (mut bar, start, size, view) in [
        (table.scrollbar(), y, table.row_height(row), height),
        (table.hscrollbar(), x, table.col_width(col), width),
    ] {
        if !bar.visible() {
            continue;
        }
        let lower = (start + size - view).min(start);
        let target = bar
            .value()
            .clamp(f64::from(lower), f64::from(start))
            .clamp(0., bar.maximum().max(0.));
        if target != bar.value() {
            bar.set_value(target);
            bar.do_callback();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverse_a_selection_without_moving_its_anchor() {
        let start = Selection {
            anchor: (3, 3),
            active: (3, 3),
        };
        let mut cell = start;
        for key in [
            Key::Left,
            Key::Up,
            Key::Right,
            Key::Right,
            Key::Down,
            Key::Down,
        ] {
            cell = cell.step(key, true, false, 6, (32, 8)).unwrap();
        }
        assert_eq!(cell.bounds(), (3, 3, 4, 4));
        assert_eq!(cell.active, (4, 4));
        let last = cell.step(Key::End, true, true, 6, (100000, 1024)).unwrap();
        assert_eq!(last.bounds(), (3, 3, 99999, 1023));
        assert_eq!(
            last.step(Key::PageUp, false, false, 6, (100000, 1024))
                .unwrap()
                .bounds(),
            (99993, 1023, 99993, 1023)
        );
    }

    #[test]
    fn tab_wraps_and_leaves_outer_edges_available() {
        let start = Selection {
            anchor: (0, 1),
            active: (0, 1),
        };
        let tab = |cell: Selection, back| cell.step(Key::Tab, back, false, 1, (2, 2));
        let next = tab(start, false).unwrap();
        assert_eq!(next.bounds(), (1, 0, 1, 0));
        assert_eq!(tab(next, true), Some(start));
        assert_eq!(tab(tab(next, false).unwrap(), false), None);
        assert_eq!(tab(tab(start, true).unwrap(), true), None);
    }
}
