//! A patch row can scroll under a held mouse button. A change to the
//! underlying patch also invalidates the target, even at the same position.
use super::*;
use fltk::enums::{Event as UiEvent, Key, Shortcut};

const WIDTH: i32 = 104;

// Leave room to scroll the end of the section heading past the pinned button.
pub(super) fn action_columns() -> usize {
    d::set_font(ui::EDITOR_FONT, 13);
    (f64::from(WIDTH + 20) / d::width("M").max(1.)).ceil() as usize
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Target {
    revision: u64,
    hunk: usize,
}

impl ViewData {
    pub(super) fn target(&self, row: usize) -> Option<Target> {
        let file = self.active_file()?;
        if file.status != 'M' {
            return None;
        }
        Some(Target {
            revision: self.revision,
            hunk: self.patch.positions.binary_search(&row).ok()?,
        })
    }

    pub(super) fn hunk_request(&self, revision: u64, hunk: usize) -> Option<git::Request> {
        let row = *self.patch.positions.get(hunk)?;
        if self.target(row)? != (Target { revision, hunk }) {
            return None;
        }
        Some(git::Request::StageHunk {
            file: self.active_file()?.clone(),
            patch: self.patch.clone(),
            hunk,
        })
    }
}

fn button_x(table: &Table) -> i32 {
    table.x() + table.w() - WIDTH - 14
}

pub(super) fn draw(
    table: &Table,
    data: &ViewData,
    history: bool,
    row: usize,
    rect: (i32, i32, i32, i32),
    p: appearance::Palette,
) {
    let (x, y, _, h) = rect;
    let width = table.w() - 9;
    let offset = (table.x() - x).max(0);
    let line = data.patch.lines.get(row);
    // Keep both line numbers and the action at the edges of the viewport
    // when a long line is scrolled.
    draw_diff_line(
        line,
        (table.x(), y, width, h),
        p,
        Some(72),
        None,
        offset,
        13,
    );
    if history || table.w() < 220 {
        return;
    }
    let Some(target) = data.target(row) else {
        return;
    };
    let left = button_x(table);
    let hover = data.hover == Some(target);
    let pressed = hover && data.pressed == Some(target);
    let surface = if pressed {
        p.accent
    } else if hover {
        p.focus
    } else {
        p.paper
    };
    d::set_draw_color(p.highlight);
    d::draw_rectf(left - 6, y, WIDTH + 11, h);
    d::set_draw_color(surface);
    appearance::fill_rounded(left, y + 1, WIDTH, h - 2, 5);
    d::set_draw_color(if hover { p.accent } else { p.line });
    d::draw_rounded_rect(left, y + 1, WIDTH, h - 2, 5);
    d::set_draw_color(appearance::legible(
        if pressed { p.paper } else { p.accent },
        surface,
    ));
    d::set_font(Font::HelveticaBold, 12);
    let label = if data.active_file().is_some_and(|f| f.staged) {
        "Unstage hunk"
    } else {
        "Stage hunk"
    };
    d::draw_text2(label, left, y, WIDTH, h, Align::Center);
}

fn hit(table: &Table, view: &ViewData) -> Option<Target> {
    if table.w() < 220 || !(button_x(table)..button_x(table) + WIDTH).contains(&app::event_x()) {
        return None;
    }
    let (TableContext::Cell, row, _, _) = table.cursor2rowcol()? else {
        return None;
    };
    view.target(row as usize)
}

pub(super) fn handle(
    table: &mut Table,
    event: UiEvent,
    model: &RefCell<ViewData>,
    sender: app::Sender<Message>,
    id: u64,
) -> bool {
    if !matches!(
        event,
        UiEvent::Move
            | UiEvent::Enter
            | UiEvent::Leave
            | UiEvent::Push
            | UiEvent::Drag
            | UiEvent::Released
            | UiEvent::Unfocus
            | UiEvent::Hide
            | UiEvent::MouseWheel
            | UiEvent::KeyDown
    ) {
        return false;
    }
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    if matches!(event, UiEvent::Released | UiEvent::Drag) {
        crate::editor::visual_qa::native::use_test_point();
    }
    let Ok(mut data) = model.try_borrow_mut() else {
        return false;
    };
    let mut activate = None;
    let hover = data.hover;
    let held = data.pressed;
    let handled = match event {
        UiEvent::Push if app::event_mouse_button() == app::MouseButton::Left => {
            data.hover = hit(table, &data);
            data.pressed = data.hover;
            data.pressed.is_some()
        }
        UiEvent::Move | UiEvent::Enter | UiEvent::Drag => {
            data.hover = hit(table, &data);
            held.is_some()
        }
        UiEvent::Released if held.is_some() => {
            data.hover = hit(table, &data);
            if held == data.hover {
                activate = held;
            }
            data.pressed = None;
            true
        }
        UiEvent::Leave | UiEvent::Hide | UiEvent::Unfocus | UiEvent::MouseWheel => {
            data.hover = None;
            data.pressed = None;
            false
        }
        UiEvent::KeyDown
            if matches!(app::event_key(), Key::Enter | Key::KPEnter)
                && app::event_state().contains(Shortcut::Shift)
                && !app::event_state()
                    .intersects(Shortcut::Ctrl | Shortcut::Alt | Shortcut::Meta) =>
        {
            activate = data.target(data.cursor[2]);
            activate.is_some()
        }
        _ => false,
    };
    let redraw = hover != data.hover || held != data.pressed;
    drop(data);
    if redraw {
        table.redraw();
    }
    if let Some(target) = activate {
        sender.send(Message::GitEvent(
            id,
            Event::HunkAt(target.revision, target.hunk),
        ));
    }
    handled
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
impl GitView {
    pub(crate) fn qa_hunk_point(&self, staged: bool, index: usize) -> Result<(i32, i32), String> {
        let data = self.data.borrow();
        if data.active_file().is_none_or(|f| f.staged != staged) {
            return Err("Wrong staging group selected".into());
        }
        let row = *data.patch.positions.get(index).ok_or("Missing hunk")? as i32;
        let y = self.patch.y() + row * 20 + 10 - self.patch.scrollbar().value() as i32;
        if !(self.patch.y()..self.patch.y() + self.patch.h() - 9).contains(&y) {
            return Err("Hunk below viewport".into());
        }
        Ok((button_x(&self.patch) + WIDTH / 2, y))
    }
    pub(crate) fn qa_group(&self, collapsed: bool) -> Result<(i32, i32), String> {
        let data = self.data.borrow();
        if data.patch.positions.len() != 2
            || self.patch.rows() != data.patch.lines.len() as i32
            || self.list.rows() != if collapsed { 1 } else { 2 }
            || data.collapsed[1] != collapsed
            || self.stage.active() == collapsed
            || data.target(0).is_some() == collapsed
        {
            return Err(format!(
                "Invalid collapsed state {collapsed}, rows {} stage {}",
                self.list.rows(),
                self.stage.active()
            ));
        }
        Ok((self.list.x() + 16, self.list.y() + 14))
    }
    pub(crate) fn qa_heading(&self, closed: bool) -> Result<(i32, i32), String> {
        let data = self.data.borrow();
        if data.files_hidden != closed
            || self.files.visible() == closed
            || self.patch.rows() < 2
            || self.patch.y() != self.files.y() + if closed { 36 } else { self.files.h() + 36 }
        {
            return Err("Changed files heading lost the patch or its layout".into());
        }
        if !self.copy_id.active() || !self.copy_id.visible_r() || data.files[0].stats.is_none() {
            return Err("Displayed commit lacks a copy target or file statistics".into());
        }
        Ok((self.changed_heading.x() + 16, self.changed_heading.y() + 13))
    }
    pub(crate) fn qa_file_action(&self, staged: bool) -> Result<(i32, i32), String> {
        let data = self.data.borrow();
        if data.files.len() != 1
            || data.active_file().is_none_or(|file| file.staged != staged)
            || self.stage_all.active() == staged
            || self.submit.active() != staged
            || !self.stage.active()
            || self.stage.label() != if staged { "Unstage File" } else { "Stage File" }
        {
            return Err("Git toolbar no longer matches the selected file".into());
        }
        Ok((
            self.stage.x() + self.stage.w() / 2,
            self.stage.y() + self.stage.h() / 2,
        ))
    }

    pub(crate) fn qa_staged_point(&self) -> Result<(i32, i32), String> {
        let data = self.data.borrow();
        if data.files.len() != 2 || !data.files[0].staged || data.file != Some(1) {
            return Err("Staging a hunk lost the unstaged selection".into());
        }
        Ok((self.list.x() + 64, self.list.y() + 42))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hunk_actions_must_still_point_to_the_same_patch_and_file() {
        let mut data = ViewData::default();
        data.files.push(git::File {
            path: "a.txt".into(),
            status: 'M',
            staged: false,
            stats: None,
        });
        data.rebuild();
        data.file = Some(0);
        data.cursor[0] = 1;
        Arc::make_mut(&mut data.patch).positions = vec![0, 6];
        assert!(data.target(1).is_none());
        assert!(data.hunk_request(0, 1).is_some());
        data.revision += 1;
        assert!(data.hunk_request(0, 1).is_none());
        assert!(data.hunk_request(1, 2).is_none());
        data.cursor[0] = 0;
        assert!(data.hunk_request(1, 0).is_none());
    }
}
