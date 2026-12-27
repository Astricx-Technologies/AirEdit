use super::*;
use fltk::enums::CallbackTrigger;

pub(super) struct Toolbar {
    pub colors: Colors,
    pub input: Input,
    border: Frame,
    label: Frame,
    pub(super) mode: Choice,
    pub(super) buttons: [Button; 6],
}

fn command(channel: Channel, a: Action) {
    channel.send(EventKind::Command(a))
}
impl Toolbar {
    pub fn new(channel: Channel, colors: &Colors, path: &std::path::Path) -> Self {
        let mut mode = choice(&["Hex", "Text"], colors);
        mode.set_tooltip("Match hex byte pairs or exact UTF-8 text");
        mode.set_callback(move |_| channel.send(EventKind::Input));
        let mut border = Frame::new(0, 0, 0, 0, None);
        let mut input = ui::input();
        input.set_maximum_size(3072);
        ui::input_hint(&mut input, "Find in file", false, colors);
        ui::input_border(&mut border, &input, colors);
        input.set_trigger(CallbackTrigger::Changed);
        input.set_callback(move |_| channel.send(EventKind::Input));
        let theme = colors.clone();
        input.super_handle_first(false);
        input.handle(move |field, e| {
            ui::redraw_on_focus(field, e);
            if e == Event::KeyDown {
                let action = match app::event_key() {
                    Key::Enter | Key::KPEnter => {
                        if app::is_event_shift() {
                            Action::PreviousMatch
                        } else {
                            Action::NextMatch
                        }
                    }
                    Key::Escape => Action::HideFind,
                    _ => return false,
                };
                command(channel, action);
                return true;
            }
            ui::popup::field(field, e, &theme)
        });
        let mut label = themed_label("Read only", colors);
        label.set_tooltip(&path.to_string_lossy());
        let buttons = [
            ("Previous match", Control::Up),
            ("Next match", Control::Down),
            ("Go to Byte", Control::Reveal),
            ("Copy Hex", Control::Copy),
            ("Text Dump", Control::Export),
            ("Reload", Control::Reload),
        ];
        let buttons = buttons.map(|(name, icon)| {
            let mut b = button(name, Some(icon), ButtonLook::Quiet, colors);
            b.set_callback(move |_| match icon {
                Control::Up => command(channel, Action::PreviousMatch),
                Control::Down => command(channel, Action::NextMatch),
                Control::Reveal => command(channel, Action::GoToLine),
                Control::Copy => channel.send(EventKind::Copy),
                Control::Export => channel.send(EventKind::Dump),
                _ => command(channel, Action::ReloadFile),
            });
            b
        });
        let mut result = Self {
            colors: colors.clone(),
            label,
            input,
            border,
            mode,
            buttons,
        };
        result.shortcuts();
        result
    }

    pub fn shortcuts(&mut self) {
        let profile = crate::session::Profile::Native;
        self.input
            .set_tooltip(&Action::Find.tooltip("Find bytes or exact UTF-8 text", profile));
        for (i, action) in [
            (0, Action::PreviousMatch),
            (1, Action::NextMatch),
            (2, Action::GoToLine),
            (5, Action::ReloadFile),
        ] {
            let b = &mut self.buttons[i];
            b.set_tooltip(&action.tooltip(&b.label(), profile));
        }
        self.buttons[3].set_tooltip(if cfg!(target_os = "macos") {
            "Copy selected bytes as hex · ⌘C"
        } else {
            "Copy selected bytes as hex · Ctrl+C"
        });
        self.buttons[4].set_tooltip("Open visible rows as a text report");
    }

    pub fn text(&self) -> bool {
        self.mode.value() == 1
    }
    pub fn describe(&mut self, len: u64) {
        let mut size = len.to_string();
        let digits = size.len();
        for i in (1..digits).rev().filter(|i| (digits - i).is_multiple_of(3)) {
            size.insert(i, ',');
        }
        self.label.set_label(&format!(
            "{size} {}",
            if len == 1 { "byte" } else { "bytes" }
        ));
    }
    pub fn focus(&mut self) {
        let _ = self.input.take_focus();
        let _ = self.input.set_position(self.input.value().len() as i32);
        let _ = self.input.set_mark(0);
    }

    pub fn place(&mut self, x: i32, y: i32, w: i32) -> i32 {
        let stacked = w < 394;
        let (jump, copy, dump) = if w >= 708 {
            (116, 108, 118)
        } else if w >= 534 {
            (116, 108, 30)
        } else {
            (30, 30, 30)
        };
        let reserve = if stacked { 0 } else { jump + copy + dump + 38 };
        let field_width = (w - 166 - reserve).clamp(76, 300);
        self.mode.resize(x + 10, y + 7, 76, 26);
        self.border.resize(x + 92, y + 7, field_width, 26);
        self.input.resize(x + 100, y + 10, field_width - 16, 20);
        ui::apply_input_theme(&mut self.input, self.colors.get());
        let mut pos = x + 94 + field_width;
        for b in &mut self.buttons[..2] {
            b.resize(pos, y + 7, 29, 26);
            pos += 29;
        }
        let actions = x + w - 40 - jump - copy - dump;
        let gap = actions - pos - 12;
        ui::set_visible(&mut self.label, gap > 145);
        self.label.resize(pos + 10, y + 7, gap.max(1), 26);
        pos = actions;
        for (b, width) in self.buttons[2..].iter_mut().zip([jump, copy, dump, 30]) {
            b.resize(pos, y + 7 + if stacked { 32 } else { 0 }, width, 26);
            pos += width;
        }
        if stacked { 72 } else { 40 }
    }
}

pub(super) fn canvas(channel: Channel, colors: &Colors, sheet: Rc<RefCell<Sheet>>) -> Frame {
    let mut canvas = Frame::new(0, 0, 0, 0, None);
    canvas.set_visible_focus();
    let visual = sheet.clone();
    let colors = colors.clone();
    canvas.draw(move |f| visual.borrow().draw(f, colors.get()));
    canvas.handle(move |f, e| {
        match e {
            Event::Focus | Event::Unfocus => f.redraw(),
            Event::MouseWheel if !app::is_event_ctrl() && !app::is_event_command() => {
                let dy = crate::motion::precise_scroll_points().map_or_else(
                    || app::event_dy_value() as f64 * sheet.borrow().layout.pitch as f64 * 3.,
                    |(_, dy)| dy,
                );
                if dy != 0. {
                    channel.send(EventKind::Scroll(dy))
                }
            }
            Event::Push | Event::Drag if app::event_button() == 1 || e == Event::Drag => {
                let _ = f.take_focus();
                let s = sheet.borrow();
                if let Some(delta) = s.layout.hit(
                    app::event_x() - f.x(),
                    app::event_y() - f.y(),
                    f.h(),
                    s.drawn.1 as i32,
                ) && let Some(pos) = s.drawn.0.checked_add(delta).filter(|&p| p < s.len())
                {
                    channel.send(EventKind::Select(
                        pos,
                        e == Event::Drag || app::is_event_shift(),
                    ));
                }
            }
            Event::KeyDown => {
                let key = app::event_key();
                let primary = if cfg!(target_os = "macos") {
                    app::is_event_command()
                } else {
                    app::is_event_ctrl()
                };
                if key == Key::Escape {
                    command(channel, Action::HideFind)
                } else if let Some(action) = crate::actions::shortcuts::workbench_shortcut(false) {
                    command(channel, action)
                } else if !app::is_event_alt()
                    && matches!(
                        key,
                        Key::Left
                            | Key::Right
                            | Key::Up
                            | Key::Down
                            | Key::PageUp
                            | Key::PageDown
                            | Key::Home
                            | Key::End
                    )
                {
                    channel.send(EventKind::Arrow(key, app::is_event_shift(), primary));
                } else if primary
                    && key == Key::from_char('c')
                    && !app::is_event_shift()
                    && !app::is_event_alt()
                {
                    channel.send(EventKind::Copy);
                } else {
                    return false;
                }
            }
            _ => return false,
        }
        true
    });
    canvas
}
