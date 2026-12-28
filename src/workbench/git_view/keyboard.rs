//! Cursor movement is local. Only explicit activation requests a Git read.
use super::*;
use fltk::{
    enums::{Event as UiEvent, Key, Shortcut},
    widget::Widget,
};

fn next(
    key: Key,
    selected: usize,
    count: usize,
    page: usize,
    grouped: Option<&[Option<usize>]>,
) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let i = selected.min(last);
    let mut row = match key {
        Key::Up => i.saturating_sub(1),
        Key::Down => (i + 1).min(last),
        Key::PageUp => i.saturating_sub(page),
        Key::PageDown => (i + page).min(last),
        Key::Home => 0,
        Key::End => last,
        _ => return None,
    };
    // Skip expanded headings. A collapsed heading is its group's only
    // target, so it remains reachable with the arrow keys.
    if let Some(rows) = grouped
        && rows.get(row)?.is_none()
        && matches!(rows.get(row + 1), Some(Some(_)))
    {
        row = if row == 0 || row > i {
            row + 1
        } else {
            row - 1
        };
        rows.get(row)?;
    }
    Some(row)
}

pub(super) fn outline(table: &Table, row: i32, cursor: usize, y: i32, h: i32, color: Color) {
    if row as usize == cursor && appearance::focused(table) {
        d::set_draw_color(color);
        d::draw_rounded_rect(table.x() + 3, y + 1, (table.w() - 16).max(1), h - 3, 4);
    }
}

pub(super) fn reveal(table: &mut Table, row: usize) {
    if row >= table.rows() as usize {
        return;
    }
    let height = table.row_height(row as i32).max(1);
    let y = row as i32 * height;
    let viewport = (table.h() - 9).max(height);
    let mut bar = table.scrollbar();
    let target = bar
        .value()
        .clamp(f64::from(y + height - viewport), f64::from(y))
        .clamp(0., bar.maximum().max(0.));
    if bar.value() != target {
        bar.set_value(target);
        bar.do_callback();
    }
    table.redraw();
}

fn toggle(
    table: &mut Table,
    model: &RefCell<ViewData>,
    row: usize,
    sender: app::Sender<Message>,
    id: u64,
) -> bool {
    let mut data = model.borrow_mut();
    data.toggle(row);
    let (count, cursor) = (data.change_rows.len(), data.cursor[0]);
    drop(data);
    table.set_rows(count as i32);
    table.set_row_height_all(CHANGE_ROW);
    reveal(table, cursor);
    sender.send(Message::GitEvent(id, Event::CursorMoved(0)));
    true
}

pub(super) fn connect(
    table: &mut Table,
    pane: usize,
    history: bool,
    data: Rc<RefCell<ViewData>>,
    sender: app::Sender<Message>,
    id: u64,
) {
    table.super_handle_first(false);
    let mut wheel = crate::motion::PixelWheel::default();
    table.handle(move |table, event| {
        if pane == 2 && !history && hunks::handle(table, event, &data, sender, id) {
            return true;
        }
        if wheel.table(table, event) {
            return true;
        }
        let count = table.rows() as usize;
        if event == UiEvent::Unfocus {
            table.redraw();
            return true;
        }
        if count == 0 {
            return false;
        }
        // Arrow navigation moves the outline before a new detail view is
        // requested. Copy the outlined commit, even while another is open.
        if pane == 0
            && history
            && event == UiEvent::KeyDown
            && app::event_key() == Key::from_char('c')
            && (app::event_state()
                & (Shortcut::Ctrl | Shortcut::Meta | Shortcut::Shift | Shortcut::Alt))
                == Shortcut::Command
        {
            let model = data.borrow();
            model.copy_commit_id(model.cursor[0], sender);
            return true;
        }
        let group = pane == 0 && !history;
        // Resizing or showing a table can synchronously re-enter this
        // handler while present_selection holds the model for writing.
        // Only input events need the cursor. Release it before moving focus.
        let row = match event {
            UiEvent::Focus => {
                // A disabled file or hunk button can hand focus back
                // inside present_patch, which also reveals the final cursor.
                if let Ok(view) = data.try_borrow() {
                    reveal(table, view.cursor[pane].min(count - 1));
                }
                return true;
            }
            UiEvent::Push if app::event_mouse_button() == app::MouseButton::Left => {
                let Some((TableContext::Cell, row, _, _)) = table.cursor2rowcol() else {
                    return false;
                };
                let row = row as usize;
                if row >= count {
                    return true;
                }
                data.borrow_mut().cursor[pane] = row;
                let _ = table.take_focus();
                table.redraw();
                row
            }
            UiEvent::KeyDown
                if !app::event_state()
                    .intersects(Shortcut::Ctrl | Shortcut::Meta | Shortcut::Alt) =>
            {
                let key = app::event_key();
                if pane == 0
                    && matches!(key, Key::Left | Key::Right)
                    && history != app::event_state().contains(Shortcut::Shift)
                {
                    sender.send(Message::GitEvent(id, Event::Page(key == Key::Right)));
                    return true;
                }
                let page = ((table.h() - 9) / table.row_height(0).max(1)).max(1) as usize;
                let model = &data;
                let mut data = model.borrow_mut();
                let cursor = data.cursor[pane].min(count - 1);
                if let Some(row) =
                    next(key, cursor, count, page, group.then_some(&data.change_rows))
                {
                    data.cursor[pane] = row;
                    drop(data);
                    appearance::reveal_focus();
                    reveal(table, row);
                    sender.send(Message::GitEvent(id, Event::CursorMoved(pane)));
                    return true;
                }
                if group && matches!(key, Key::Left | Key::Right) {
                    let closed = data.change_rows[cursor].is_none();
                    if closed != (key == Key::Right) {
                        return true;
                    }
                    let header = data.header(cursor).unwrap_or(cursor);
                    drop(data);
                    appearance::reveal_focus();
                    return toggle(table, model, header, sender, id);
                }
                if !matches!(key, Key::Enter | Key::KPEnter) && key != Key::from_char(' ') {
                    return false;
                }
                cursor
            }
            _ => return false,
        };
        if group && data.borrow().change_rows[row].is_none() {
            return toggle(table, &data, row, sender, id);
        }
        sender.send(Message::GitEvent(id, Event::CursorMoved(pane)));
        match pane {
            0 => sender.send(Message::GitEvent(id, Event::Pick(row))),
            1 => sender.send(Message::GitEvent(id, Event::File(row))),
            _ => (),
        }
        true
    });
}

impl GitView {
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_staging_guard(&self) -> bool {
        self.data.borrow().active_file().is_none()
            && !self.stage.active()
            && self.data.borrow().target(0).is_none()
            && self.status.label() == OPEN_HINT.as_str()
    }

    pub(crate) fn focus_list(&mut self) {
        if self.list.rows() > 0 {
            let _ = self.list.take_focus();
        } else if self.history || !self.query.value().is_empty() {
            let _ = self.query.take_focus();
        } else {
            let _ = self.commit.take_focus();
        }
    }

    pub(crate) fn targets(&self) -> impl Iterator<Item = Widget> {
        let fields = [self.commit.as_base_widget(), self.query.as_base_widget()];
        let tables = [&self.list, &self.files, &self.patch]
            .into_iter()
            .filter(|table| table.rows() > 0)
            .map(|table| table.as_base_widget());
        fields.into_iter().chain(tables)
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn focused_field(&self) -> Option<(&dyn InputExt, &'static str)> {
        if self.query.visible_r() && self.query.has_focus() {
            return Some((
                &self.query,
                if self.history {
                    "Search history"
                } else {
                    "Filter changed files"
                },
            ));
        }
        if self.commit.visible_r() && self.commit.has_focus() {
            return Some((&self.commit, "Commit message"));
        }
        None
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn focused_row(&self) -> Option<(usize, String)> {
        let (pane, table) = [&self.list, &self.files, &self.patch]
            .into_iter()
            .enumerate()
            .find(|(_, t)| t.visible_r() && t.has_focus() && t.rows() > 0)?;
        let data = self.data.borrow();
        let row = data.cursor[pane];
        let label = match pane {
            0 if self.history => {
                let commit = data.overview.commits.get(row)?;
                let ancestry = match commit.parents.len() {
                    0 => ", initial commit".into(),
                    1 => String::new(),
                    count => format!(", merge with {count} parents"),
                };
                format!(
                    "Git history, {}, commit {}, {}, {}, {}{ancestry}",
                    data.overview.revision,
                    data.overview.page.as_ref().map_or(0, |p| p.start) + row + 1,
                    commit.subject,
                    commit.author,
                    commit.day
                )
            }
            0 if data.change_rows.get(row)?.is_none() => {
                let (label, collapsed) = data.group_label(row);
                format!(
                    "{label}, {}",
                    if collapsed { "collapsed" } else { "expanded" }
                )
            }
            2 => {
                let line = data.patch.lines.get(row)?;
                let action = if !self.history && data.target(row).is_some() {
                    if data.active_file()?.staged {
                        format!(
                            ", {} to unstage hunk",
                            crate::actions::shortcuts::SHIFT_ENTER
                        )
                    } else {
                        format!(", {} to stage hunk", crate::actions::shortcuts::SHIFT_ENTER)
                    }
                } else {
                    String::new()
                };
                format!(
                    "Diff, {}{action}",
                    line.text.chars().take(180).collect::<String>()
                )
            }
            _ => {
                let index = if self.history {
                    row
                } else {
                    (*data.change_rows.get(row)?)?
                };
                let file = data.files.get(index)?;
                let state = if self.history {
                    "Changed files"
                } else if file.staged {
                    "Staged"
                } else {
                    "Unstaged"
                };
                let counts = match file.stats {
                    Some(git::Stats::Binary) => ", binary file".into(),
                    Some(git::Stats::Text { added, removed }) => {
                        format!(", {added} added, {removed} removed")
                    }
                    None => String::new(),
                };
                format!("{state}, {}, {}{counts}", file.path.display(), file.status)
            }
        };
        Some((
            table.as_widget_ptr() as usize,
            format!("{label}, {} of {}", row + 1, table.rows()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn staging_requires_the_displayed_file_even_for_two_versions_of_one_path() {
        let mut data = ViewData {
            file: Some(0),
            files: [true, false]
                .map(|staged| git::File {
                    path: "file.rs".into(),
                    status: 'M',
                    staged,
                    stats: None,
                })
                .into(),
            ..ViewData::default()
        };
        data.rebuild();
        assert_eq!(data.active_file(), None);
        data.cursor[0] = 1;
        assert_eq!(data.active_file(), data.files.first());
        data.cursor[0] = 3;
        assert_eq!(data.active_file(), None);
        data.file = Some(1);
        assert_eq!(data.active_file(), data.files.get(1));
    }

    #[test]
    fn expanded_headers_are_skipped_and_collapsed_groups_are_reachable() {
        let folded = [None, None, Some(1)];
        assert_eq!(next(Key::Up, 2, 3, 2, Some(&folded)), Some(0));
        assert_eq!(next(Key::Down, 0, 3, 2, Some(&folded)), Some(2));
        let rows = [None, Some(1), None, Some(0), Some(2)];
        let target = |i, key| next(key, i, rows.len(), 2, Some(&rows));
        assert_eq!(target(1, Key::Up), Some(1));
        assert_eq!(target(1, Key::Down), Some(3));
        assert_eq!(target(3, Key::Up), Some(1));
        assert_eq!(target(4, Key::PageUp), Some(1));
        assert_eq!(target(4, Key::Home), Some(1));
        assert_eq!(target(3, Key::End), Some(4));
        assert_eq!(next(Key::Home, 0, 0, 2, None), None);
    }
}
