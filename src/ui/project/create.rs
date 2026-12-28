//! Inline creation keeps keyboard focus inside the existing window.
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod checks;
use super::*;
use crate::workspace::create::Kind;

pub(in crate::ui) struct NameBar {
    bar: Frame,
    icon: Rc<Cell<Control>>,
    pub(in crate::ui) field: Input,
    accept: Button,
    cancel: Button,
    error: Rc<Cell<Option<&'static str>>>,
    serial: Rc<Cell<u64>>,
    target: Option<(PathBuf, Kind)>,
    pub(super) reveal: Option<PathBuf>,
}

impl NameBar {
    pub(super) fn new(sender: Sender<Message>, colors: &Colors) -> Self {
        let mut bar = Frame::new(0, 0, 0, 0, None);
        let mut field = input();
        field.set_text_size(13);
        let mut accept = appearance::button("", Some(Control::Check), ButtonLook::Quiet, colors);
        let mut cancel = appearance::button("", Some(Control::Close), ButtonLook::Quiet, colors);
        name_icon_button(
            &mut accept,
            "Create",
            &format!("Create   {}", crate::actions::shortcuts::ENTER),
        );
        name_icon_button(&mut cancel, "Cancel", "Cancel   Esc");
        let serial = Rc::new(Cell::new(0));
        let key = serial.clone();
        accept.set_callback(move |_| sender.send(Message::CreateSubmit(key.get())));
        let key = serial.clone();
        cancel.set_callback(move |_| sender.send(Message::CreateCancel(key.get())));
        let error = Rc::new(Cell::new(None::<&'static str>));
        let invalid = error.clone();
        let icon = Rc::new(Cell::new(Control::NewFile));
        let glyph = icon.clone();
        let colors_bar = colors.clone();
        let input = field.clone();
        bar.draw(move |b| {
            let p = colors_bar.get();
            let (x, y, w, h) = (b.x(), b.y(), b.w(), b.h());
            d::set_draw_color(p.chrome);
            d::draw_rectf(x, y, w, h);
            d::set_draw_color(p.line);
            d::draw_line(x, y + h - 1, x + w - 1, y + h - 1);
            let error = invalid.get();
            let title = if input.readonly() {
                "Creating…".to_owned()
            } else {
                error.map(str::to_owned).unwrap_or_else(|| b.label())
            };
            let caption = error.map_or(p.ink, |_| p.removed);
            let icon = if error.is_some() {
                Control::Warning
            } else {
                glyph.get()
            };
            icon.draw(
                (x + 17, y + 14),
                Size::Compact,
                p.theme,
                if error.is_some() { caption } else { p.muted },
                false,
            );
            d::set_font(Font::Helvetica, 12);
            d::set_draw_color(caption);
            d::draw_text2(
                &compact_name(&title, f64::from(w - 36), d::width),
                x + 30,
                y + 2,
                w - 36,
                24,
                Align::Inside | Align::Left | Align::Clip,
            );
            d::set_draw_color(p.paper);
            appearance::fill_rounded(x + 7, y + 27, w - 65, 26, 6);
            d::set_draw_color(if error.is_some() {
                p.removed
            } else if input.has_focus() {
                p.accent
            } else {
                p.line
            });
            d::draw_rounded_rect(x + 7, y + 27, w - 65, 26, 6);
        });
        let mut backdrop = bar.clone();
        let palette = colors.clone();
        let key = serial.clone();
        field.super_handle_first(false);
        field.handle(move |input, event| {
            if matches!(event, Event::Focus | Event::Unfocus) {
                backdrop.redraw();
                input.redraw();
            }
            if event == Event::KeyDown && app::compose_state() == 0 {
                let msg = match app::event_key() {
                    Key::Escape => Some(Message::CreateCancel(key.get())),
                    Key::Enter | Key::KPEnter => Some(Message::CreateSubmit(key.get())),
                    _ => None,
                };
                if let Some(msg) = msg {
                    sender.send(msg);
                    return true;
                }
            }
            popup::field(input, event, &palette)
        });
        let mut backdrop = bar.clone();
        let invalid = error.clone();
        field.set_trigger(CallbackTrigger::Changed);
        field.set_callback(move |_| {
            if invalid.take().is_some() {
                backdrop.redraw();
            }
        });
        bar.hide();
        field.hide();
        accept.hide();
        cancel.hide();
        Self {
            bar,
            icon,
            field,
            accept,
            cancel,
            error,
            serial,
            target: None,
            reveal: None,
        }
    }

    fn busy(&mut self, on: bool) {
        self.field.set_readonly(on);
        for button in [&mut self.accept, &mut self.cancel] {
            if on {
                button.deactivate()
            } else {
                button.activate()
            }
        }
        self.bar.redraw();
    }

    pub(super) fn reset(&mut self) {
        self.serial.set(self.serial.get().wrapping_add(1));
        self.target = None;
        self.field.set_value("");
        self.error.set(None);
        self.busy(false);
    }

    pub(super) fn place(&mut self, x: i32, y: i32, w: i32, p: Palette, shown: bool) -> i32 {
        let show = shown && self.target.is_some();
        if show {
            self.bar.resize(x, y, w, 60);
            self.field.resize(x + 12, y + 30, w - 75, 20);
            self.accept.resize(x + w - 55, y + 28, 24, 24);
            self.cancel.resize(x + w - 30, y + 28, 24, 24);
            apply_input_theme(&mut self.field, p);
        }
        set_visible(&mut self.bar, show);
        set_visible(&mut self.field, show);
        set_visible(&mut self.accept, show);
        set_visible(&mut self.cancel, show);
        if show { 60 } else { 0 }
    }

    fn matches(&self, serial: u64) -> bool {
        self.target.is_some() && serial == self.serial.get()
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub(in crate::ui) fn focused_name(&self) -> Option<(&Input, String)> {
        if !self.field.has_focus() || !self.field.visible_r() {
            return None;
        }
        let mut title = self.field.tooltip().unwrap_or_default();
        if let Some(error) = self.error.get() {
            title.push_str(", ");
            title.push_str(error);
        }
        Some((&self.field, title))
    }
}

impl Ui {
    pub(crate) fn create_parent(&self) -> Option<PathBuf> {
        let tree = &self.project;
        if !tree.visible || !tree.table.has_focus() {
            return None;
        }
        let data = tree.entries.borrow();
        let item = data.current()?;
        if item.folder {
            Some(item.path.clone())
        } else {
            item.path.parent().map(Path::to_owned)
        }
    }

    pub(crate) fn start_name(&mut self, parent: PathBuf, kind: Kind) {
        let name = &mut self.project.name;
        if name.field.readonly() {
            self.notice("Wait for creation to finish.");
            return;
        }
        if name
            .target
            .as_ref()
            .is_none_or(|(path, ty)| *path != parent || *ty != kind)
        {
            name.reset();
            let leaf = parent
                .file_name()
                .unwrap_or(parent.as_os_str())
                .to_string_lossy();
            name.icon.set(match kind {
                Kind::File => Control::NewFile,
                Kind::Folder => Control::OpenFolder,
            });
            name.bar.set_label(&format!("{} in {leaf}", kind.label()));
            let full = format!("{} in {}", kind.label(), parent.display());
            name.field.set_tooltip(&full);
            name.bar.set_tooltip(&full);
            name.target = Some((parent, kind));
        }
        self.project.toggle(true, self.strip.painted.get());
        self.layout();
        let _ = self.project.name.field.take_focus();
        self.window.redraw();
    }

    pub(crate) fn naming(&self, id: u64) -> Option<(PathBuf, Kind, String)> {
        let name = &self.project.name;
        if !name.matches(id) || name.field.readonly() || !self.project.visible {
            return None;
        }
        let (folder, kind) = name.target.as_ref()?;
        Some((folder.clone(), *kind, name.field.value()))
    }

    pub(crate) fn submitting_name(&mut self) {
        let name = &mut self.project.name;
        if name.accept.has_focus() {
            let _ = name.field.take_focus();
        }
        name.busy(true);
    }

    pub(crate) fn name_error(&mut self, id: u64, error: &'static str) {
        let name = &mut self.project.name;
        if name.matches(id) {
            let focused = name.field.has_focus() || name.accept.has_focus();
            name.busy(false);
            name.error.set(Some(error));
            if focused {
                let _ = name.field.take_focus();
                let _ = name.field.set_position(name.field.value().len() as i32);
                let _ = name.field.set_mark(0);
            }
            name.bar.redraw();
            name.field.redraw();
        }
    }

    pub(crate) fn end_name(&mut self, id: u64, created: Option<&Path>) -> bool {
        let name = &mut self.project.name;
        if !name.matches(id) || (name.field.readonly() && created.is_none()) {
            return false;
        }
        let focused = self.project.visible
            && (name.field.has_focus() || name.accept.has_focus() || name.cancel.has_focus());
        name.reset();
        if focused && let Some(path) = created {
            name.reveal = Some(path.to_owned());
            self.project.filter.field.set_value("");
            self.project.edit_filter();
        }
        self.layout();
        if focused && let Some(mut tree) = self.project.target() {
            appearance::reveal_focus();
            let _ = tree.take_focus();
        }
        self.window.redraw();
        focused
    }
}
