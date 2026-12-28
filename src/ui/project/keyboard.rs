use super::*;

#[derive(Debug, PartialEq)]
pub(super) enum Navigation {
    Move,
    Activate,
    Menu,
}

pub(super) fn starts_filter(key: Key, text: &str) -> bool {
    // Space activates a row. Function and navigation keys can carry stale text.
    (0x21..0xff00).contains(&key.bits()) && !text.is_empty() && !text.contains(char::is_control)
}

impl Entries {
    pub(super) fn index_of(&self, path: &Path) -> Option<usize> {
        // The workspace argument may end in a separator, while parent()
        // returns the same root without it. Match that row by path identity.
        if self.items.first().is_some_and(|root| root.path == path) {
            return Some(0);
        }
        let pos = self
            .slots
            .binary_search_by(|&i| self.items[i].path.as_path().cmp(path))
            .ok()?;
        Some(self.slots[pos])
    }

    pub(super) fn row_for(&self, path: &Path) -> Option<usize> {
        self.visible.binary_search(&self.index_of(path)?).ok()
    }

    pub(super) fn current(&self) -> Option<&Item> {
        self.items.get(*self.visible.get(self.cursor)?)
    }

    pub(super) fn navigate(&mut self, key: Key, shift: bool, page: usize) -> Option<Navigation> {
        let item = self.current()?;
        let collapsed = item.folder && self.closed.contains(&item.path);
        let row = self.cursor;
        self.cursor = match key {
            Key::Home => 0,
            Key::End => self.visible.len() - 1,
            Key::Up => row.saturating_sub(1),
            Key::Down => row + 1,
            Key::PageUp => row.saturating_sub(page),
            Key::PageDown => row + page,
            Key::Left if item.folder && !collapsed && self.has_children(self.visible[row]) => {
                return Some(Navigation::Activate);
            }
            Key::Left => item
                .path
                .parent()
                .and_then(|p| self.row_for(p))
                .unwrap_or(row),
            Key::Right if collapsed => return Some(Navigation::Activate),
            Key::Right
                if item.folder
                    && self
                        .visible
                        .get(row + 1)
                        .is_some_and(|&i| self.items[i].depth > item.depth) =>
            {
                row + 1
            }
            Key::Right => row,
            Key::Menu => return Some(Navigation::Menu),
            Key::F10 if shift => return Some(Navigation::Menu),
            Key::Enter | Key::KPEnter => return Some(Navigation::Activate),
            k if k == Key::from_char(' ') => return Some(Navigation::Activate),
            _ => return None,
        }
        .min(self.visible.len() - 1);
        Some(Navigation::Move)
    }

    // Scroll just far enough to show the cursor, including a partly clipped
    // row after a trackpad scroll. Opening a menu preserves manual panning.
    pub(super) fn scroll_to_cursor(&self, table: &mut Table, moving: bool) {
        let Some(item) = self.current() else {
            return;
        };
        let mut v = table.scrollbar();
        let mut h = table.hscrollbar();
        let height = table.h() - if h.visible() { 13 } else { 0 };
        let top = self.cursor as i32 * 25;
        let last = if moving {
            // Keep long suffixes in view when moving between similar names,
            // but never leave a shorter label off the left edge.
            let width =
                item.width - item.inset() + labels::PADDING + self.widths.indent(item, table.w());
            let viewport = table.w() - if v.visible() { labels::RAIL } else { 0 };
            (width - viewport).max(0)
        } else {
            i32::MAX
        };
        for (bar, low, high) in [(&mut v, top + 25 - height, top), (&mut h, 0, last)] {
            let pos = bar
                .value()
                .clamp(f64::from(low.min(high)), f64::from(high))
                .clamp(0., bar.maximum().max(0.));
            if pos != bar.value() {
                bar.set_value(pos);
                bar.do_callback();
            }
        }
        table.redraw();
    }
}

impl Project {
    pub(in crate::ui) fn tree_input(&self) -> Table {
        self.table.clone()
    }

    pub(crate) fn target(&self) -> Option<fltk::widget::Widget> {
        if !self.visible {
            return None;
        }
        if self.name.field.has_focus() {
            return Some(self.name.field.as_base_widget());
        }
        if self.filter.field.has_focus() || self.entries.borrow().visible.is_empty() {
            return Some(self.filter.field.as_base_widget());
        }
        Some(self.table.as_base_widget())
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn focused_file(&self) -> Option<(usize, String)> {
        if !self.visible || !self.table.visible_r() || !self.table.has_focus() {
            return None;
        }
        let data = self.entries.borrow();
        let item = data.current()?;
        let kind = if data.compare_left.as_ref() == Some(&item.path) {
            "file, selected for comparison"
        } else if !item.folder {
            "file"
        } else if !data.has_children(data.visible[data.cursor]) {
            "empty folder"
        } else if data.closed.contains(&item.path) {
            "folder, collapsed"
        } else {
            "folder, expanded"
        };
        let label = format!(
            "Files, {}, {kind}, level {}, {} of {}",
            item.label,
            item.depth + 1,
            data.cursor + 1,
            data.visible.len()
        );
        Some((self.table.as_widget_ptr() as usize, label))
    }
}

#[test]
fn tree_keeps_activation_and_navigation_keys_out_of_the_filter() {
    for key in [
        Key::Enter,
        Key::Up,
        Key::Menu,
        Key::F10,
        Key::Left,
        Key::from_char(' '),
    ] {
        assert!(!starts_filter(key, "q"));
    }
    let key = Key::from_char('s');
    assert!(!starts_filter(key, ""));
    assert!(!starts_filter(key, "\u{1b}"));
    assert!(starts_filter(key, "S"));
    assert!(starts_filter(key, "श"));
}
