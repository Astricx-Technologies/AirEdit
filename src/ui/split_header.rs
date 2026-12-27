//! Compact split identities share one row with the parent directory.
//! Closing a pane leaves both open documents in the main tab strip.
use super::*;

pub(super) const HEIGHT: i32 = 32;
pub(crate) const PANE_POSITION_WIDTH: i32 = 380;

// Keep file identity, status and active underline identical between Split
// and Compare. Reserve the far right for each pane's own close/save button.
pub(crate) struct PaneTitle<'a> {
    pub difference: usize,
    pub name: &'a str,
    pub icon: PaletteIcon,
    pub directory: &'a str,
    pub position: &'a str,
    pub edited: bool,
    pub active: bool,
    pub right: bool,
}

// Keep whole folder names. If there isn't room for even the nearest
// parent, the full path remains available on hover and through the menu.
fn folder_prefix(path: &str, room: i32, measure: impl Fn(&str) -> f64) -> &str {
    let mut visible = "";
    let mut remaining = f64::from(room);
    let separator = measure(" / ");
    for part in path.rsplit(" / ") {
        remaining -= measure(part) + separator;
        if remaining < 0. || part.is_empty() {
            break;
        }
        let gap = if visible.is_empty() { 0 } else { " / ".len() };
        visible = &path[path.len() - visible.len() - part.len() - gap..];
    }
    visible
}

impl PaneTitle<'_> {
    // The header paints under a sibling button. FLTK can repaint just the
    // damaged frame, so always invalidate the action with its background.
    pub(crate) fn redraw(bar: &mut Frame, action: &mut Button) {
        bar.redraw();
        action.redraw();
    }

    pub(crate) fn draw(self, bar: &Frame, p: appearance::Palette) {
        let Self {
            difference,
            name,
            icon,
            directory,
            position,
            edited,
            active,
            right,
        } = self;
        let (x, y, w, h) = (bar.x(), bar.y(), bar.w(), bar.h());
        d::push_clip(x, y, w, h);
        d::set_draw_color(p.chrome);
        d::draw_rectf(x, y, w, h);
        d::set_draw_color(p.line);
        d::draw_rectf(x, y + h - 1, w, 1);
        if right {
            d::draw_rectf(x, y, 1, h);
        }
        let center = (x + 18, y + h / 2);
        match icon {
            PaletteIcon::File(icon) => icon.draw(center, Size::Compact, p.theme, p.chrome),
            PaletteIcon::Control(icon) => icon.draw(center, Size::Compact, p.theme, p.ink, false),
        }
        let align = Align::Left | Align::Inside | Align::Clip;

        let mut available = (w - 66).max(1);
        if !position.is_empty() && (w >= PANE_POSITION_WIDTH || position == "Read-only") {
            d::set_font(Font::Helvetica, 12);
            // Leave room for digit changes so typing across a column or
            // line boundary doesn't make a folder pop in and out of view.
            let width = d::width(position).ceil() as i32 + 3;
            let reserved = if position.starts_with("Ln ") {
                width.max(d::width("Ln 8888, Col 888").ceil() as i32)
            } else {
                width
            };
            if available - reserved > 100 {
                d::set_draw_color(p.muted);
                d::draw_text2(
                    position,
                    x + w - 40 - width,
                    y,
                    width,
                    h,
                    Align::Right | Align::Inside | Align::Clip,
                );
                available -= reserved + 20;
            }
        }
        let marker = if edited && available > 30 { 14 } else { 0 };
        available -= marker;
        d::set_font(Font::HelveticaBold, 13);
        let title = titles::fit(name, difference, available, d::width);
        let used = (d::width(&title).ceil() as i32).min(available);
        // Duplicate tabs already carry their shortest distinct folder. Keep
        // that qualifier next to the filename even in a very narrow split.
        let mut offset = 0;
        if !directory.is_empty() && !name.contains(" · ") && used + 24 < available {
            d::set_font(Font::Helvetica, 12);
            let room = available - used - 4;
            let parent = folder_prefix(directory, room, d::width);
            if !parent.is_empty() {
                let path = format!("{parent} / ");
                offset = (d::width(&path).ceil() as i32).min(room) + 2;
                d::set_draw_color(p.muted);
                d::draw_text2(&path, x + 32, y, offset, h, align);
            }
            d::set_font(Font::HelveticaBold, 13);
        }
        d::set_draw_color(p.ink);
        d::draw_text2(&title, x + 32 + offset, y, available - offset, h, align);
        if marker > 0 {
            Control::Unsaved.draw(
                (x + 41 + offset + used, y + h / 2),
                Size::Indicator,
                p.theme,
                p.ink,
                false,
            );
        }
        if active {
            d::set_draw_color(p.accent);
            d::draw_rectf(x + 9, y + h - 2, offset + used + 26 + marker, 2);
        }
        d::pop_clip();
    }
}

pub(super) struct Header {
    difference: Rc<Cell<usize>>,
    icon: Rc<Cell<PaletteIcon>>,
    strip: Frame,
    document: Rc<Cell<Option<u64>>>,
    close: Button,
    pub(super) active: Rc<Cell<bool>>,
    folder: Rc<RefCell<String>>,
    dirty: Rc<Cell<bool>>,
    position: Rc<RefCell<String>>,
}

impl Header {
    pub(super) fn new(right: bool, sender: Sender<Message>, colors: &Colors) -> Self {
        let mut strip = label("");
        let icon = Rc::new(Cell::new(PaletteIcon::File(FileIcon::default())));
        let file_icon = icon.clone();
        let difference = Rc::new(Cell::new(0));
        let hint = difference.clone();
        let active = Rc::new(Cell::new(!right));
        let folder = Rc::new(RefCell::new(String::new()));
        let dirty = Rc::new(Cell::new(false));
        let position = Rc::new(RefCell::new(String::new()));
        let edited = dirty.clone();
        let location = position.clone();
        let selected = active.clone();
        let directory = folder.clone();
        let theme = colors.clone();
        strip.super_draw(false);
        strip.draw(move |bar| {
            PaneTitle {
                difference: hint.get(),
                name: &bar.label(),
                icon: file_icon.get(),
                directory: &directory.borrow(),
                position: &location.borrow(),
                edited: edited.get(),
                active: selected.get(),
                right,
            }
            .draw(bar, theme.get());
        });
        let document = Rc::new(Cell::new(None));
        let current = document.clone();
        strip.handle(move |_, event| {
            if popup::is_context(event)
                && let Some(id) = current.get()
            {
                sender.send(Message::TabMenu(id));
                return true;
            }
            if event == Event::Push && app::event_mouse_button() == app::MouseButton::Left {
                sender.send(Message::FocusPane(right));
                sender.send(Message::FocusContent);
                return true;
            }
            false
        });
        let mut close = appearance::button("", Some(Control::Close), ButtonLook::Quiet, colors);
        let title = if right {
            "Close right pane"
        } else {
            "Close left pane"
        };
        name_icon_button(&mut close, title, "Close pane and keep file open");
        close.set_callback(move |_| sender.send(Message::ClosePane(right)));
        Self {
            difference,
            strip,
            icon,
            document,
            close,
            active,
            folder,
            dirty,
            position,
        }
    }

    pub(super) fn set_position(&mut self, position: &str) {
        if self.position.borrow().as_str() != position {
            position.clone_into(&mut self.position.borrow_mut());
            if self.strip.w() >= PANE_POSITION_WIDTH {
                PaneTitle::redraw(&mut self.strip, &mut self.close);
            }
        }
    }

    pub(super) fn set_file(&mut self, file: PaneInfo) {
        let PaneInfo {
            difference,
            id,
            icon,
            name,
            location,
            directory,
            dirty,
            position,
        } = file;
        self.difference.set(difference);
        self.icon.set(icon);
        self.document.set(Some(id));
        self.dirty.set(dirty);
        self.position.replace(position);
        self.strip.set_label(&name);
        self.strip.set_tooltip(&location);
        self.folder.replace(directory);
        PaneTitle::redraw(&mut self.strip, &mut self.close);
    }

    pub(super) fn set_active(&mut self, active: bool) {
        if self.active.replace(active) != active {
            PaneTitle::redraw(&mut self.strip, &mut self.close);
        }
    }

    pub(super) fn place(&mut self, x: i32, y: i32, w: i32) {
        self.strip.resize(x, y, w, HEIGHT);
        self.close.resize(x + w - 29, y + 4, 24, 24);
        self.strip.show();
        self.close.show();
    }

    pub(super) fn hide(&mut self) {
        self.strip.hide();
        self.close.hide();
    }
}

#[test]
fn pane_path_prefers_the_nearest_whole_folder() {
    let path = "project / 設定 / qa";
    let width = |s: &str| s.chars().count() as f64;
    assert_eq!(folder_prefix(path, 4, width), "");
    assert_eq!(folder_prefix(path, 5, width), "qa");
    assert_eq!(folder_prefix(path, 10, width), "設定 / qa");
    assert_eq!(folder_prefix(path, 20, width), path);
    assert_eq!(folder_prefix("", 200, width), "");
}
