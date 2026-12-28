//! One themed, transient menu for context actions and selection controls.
use super::*;

pub(crate) struct Item {
    title: String,
    icon: Option<Control>,
    shortcut: &'static str,
    separator: bool,
    navigation: Option<Key>,
}

impl Item {
    pub fn command(label: &str, icon: Control) -> Self {
        Self {
            title: label.into(),
            icon: Some(icon),
            shortcut: "",
            separator: false,
            navigation: None,
        }
    }

    pub(super) fn submenu(mut self) -> Self {
        self.navigation = Some(Key::Right);
        self
    }

    pub(super) fn back(label: &str) -> Self {
        let mut item = Self::command(label, Control::Back);
        item.navigation = Some(Key::Left);
        item
    }

    pub fn section(mut self) -> Self {
        self.separator = true;
        self
    }
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_shortcut(&self) -> &'static str {
        self.shortcut
    }

    pub fn with_shortcut(mut self, shortcut: &'static str) -> Self {
        self.shortcut = shortcut;
        self
    }

    pub fn option(title: String) -> Self {
        Self {
            title,
            icon: None,
            shortcut: "",
            separator: false,
            navigation: None,
        }
    }
}

fn travel(items: &[Item], key: Key, position: Option<usize>) -> Option<usize> {
    match key {
        Key::Left => items.iter().position(|e| e.navigation == Some(Key::Left)),
        Key::Right => position.filter(|&i| {
            items
                .get(i)
                .is_some_and(|e| e.navigation == Some(Key::Right))
        }),
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Anchor {
    Pointer(i32, i32),
    Control(i32, i32, i32, i32),
}

const ROW: i32 = 28;
const PAD: i32 = 5;

impl Anchor {
    // FLTK widget positions are client-relative. A popup is a separate
    // top-level window, including on displays left of the primary monitor.
    pub(crate) fn for_widget(control: &impl WidgetExt) -> Option<Self> {
        let owner = control.window()?;
        Some(Self::Control(
            owner.x_root() + control.x(),
            owner.y_root() + control.y(),
            control.w(),
            control.h(),
        ))
    }

    fn origin(self) -> (i32, i32) {
        match self {
            Self::Control(x, y, ..) | Self::Pointer(x, y) => (x, y),
        }
    }

    fn below(self) -> i32 {
        match self {
            Self::Control(_, y, _, height) => y + height + 4,
            Self::Pointer(_, y) => y + 1,
        }
    }

    fn rows(self, bounds: (i32, i32, i32, i32), commands: bool) -> usize {
        let (_, sy, _, sh) = bounds;
        let (space, limit) = match self {
            Self::Control(_, y, ..) => {
                // Keep the row that caused the popup readable on short displays.
                let above = y - 4 - (sy + 6);
                let below = sy + sh - 6 - self.below();
                (
                    above.max(below).min(sh - 20),
                    if commands { 20 } else { 10 },
                )
            }
            Self::Pointer(..) => (sh - 20, 16),
        };
        ((space - 2 * PAD) / ROW).clamp(1, limit) as usize
    }

    pub(crate) fn position(self, bounds: (i32, i32, i32, i32), w: i32, h: i32) -> (i32, i32) {
        let (sx, sy, sw, sh) = bounds;
        let (x, y) = self.origin();
        let left = x.clamp(sx + 6, sx + (sw - w - 6).max(6));
        let top = if self.below() + h <= sy + sh - 6 {
            self.below()
        } else {
            y - h - 4
        };
        (left, top.clamp(sy + 6, sy + (sh - h - 6).max(6)))
    }
}

pub(crate) fn at_pointer() -> Anchor {
    Anchor::Pointer(app::event_x_root(), app::event_y_root())
}

fn navigate(
    key: Key,
    position: Option<usize>,
    top: usize,
    count: usize,
    view: usize,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let last = count - 1;
    Some(match key {
        Key::Up => position.map_or((top + view).min(count) - 1, |i| {
            i.checked_sub(1).unwrap_or(last)
        }),
        Key::Down => position.map_or(top, |i| (i + 1) % count),
        Key::Home => 0,
        Key::End => last,
        Key::PageDown => (position.unwrap_or(top) + view).min(last),
        Key::PageUp => position.unwrap_or(top).saturating_sub(view),
        _ => return None,
    })
}

#[derive(Default)]
struct TypeAhead {
    text: String,
    last: Option<std::time::Instant>,
}
impl TypeAhead {
    fn find(
        &mut self,
        items: &[Item],
        position: Option<usize>,
        text: &str,
        now: std::time::Instant,
    ) -> Option<usize> {
        if text.is_empty()
            || text.len() > 64
            || text.chars().any(char::is_control)
            || items.is_empty()
        {
            return None;
        }
        let letter = text.to_lowercase();
        let fresh = self
            .last
            .replace(now)
            .is_none_or(|last| now.duration_since(last).as_millis() > 740);
        if fresh || self.text.len() + letter.len() > 128 {
            self.text.clear()
        }
        let from = position.unwrap_or_default();
        let lookup = |query: &str, skip: usize| {
            (0..items.len())
                .map(|n| (from + n + skip) % items.len())
                .find(|&i| items[i].title.to_lowercase().starts_with(query))
        };
        let extend = !self.text.is_empty();
        self.text.push_str(&letter);
        if extend && let Some(i) = lookup(&self.text, 0) {
            return Some(i);
        }
        self.text = letter;
        lookup(&self.text, usize::from(position.is_some()))
    }
}

fn thumb_top(first: usize, view: usize, count: usize, h: i32) -> (i32, i32) {
    let track = h - 2 * PAD;
    let thumb = (track * view as i32 / count as i32).max(18);
    (
        PAD + first as i32 * (track - thumb) / (count - view) as i32,
        thumb,
    )
}

pub(crate) fn show(
    anchor: Anchor,
    items: Vec<Item>,
    current: Option<usize>,
    colors: &Colors,
    mut on_select: impl FnMut(usize) + 'static,
) {
    show_focused(anchor, items, current, current, colors, move |pick| {
        if let Some(index) = pick {
            on_select(index);
        }
    });
}

// A keyboard menu has an initial highlight even when none of its commands
// represents a persistent choice. Keep that separate from the checkmark.
pub(crate) fn show_focused(
    anchor: Anchor,
    items: Vec<Item>,
    current: Option<usize>,
    initial: Option<usize>,
    colors: &Colors,
    mut on_select: impl FnMut(Option<usize>) + 'static,
) {
    if items.is_empty() || app::grab().is_some() {
        return;
    }
    let (x, anchor_y) = anchor.origin();
    let min_width = match anchor {
        Anchor::Control(_, _, width, _) => width,
        Anchor::Pointer(..) => 196,
    };
    let bounds = app::screen_work_area(app::screen_num(x, anchor_y));
    let sw = bounds.2;
    d::set_font(Font::Helvetica, 13);
    let widest = items
        .iter()
        .map(|item| {
            let shortcut = if item.navigation == Some(Key::Right) {
                16
            } else {
                shortcut_width(item.shortcut)
            };
            d::set_font(Font::Helvetica, 13);
            d::width(&item.title).ceil() as i32 + shortcut + i32::from(shortcut > 0) * 9
        })
        .max()
        .unwrap_or(0);
    let w = (widest + 66)
        .max(min_width)
        .clamp(132, (sw - 16).clamp(132, 510));
    let count = items.len();
    // Menus can show whole groups when there is room. Keep large value
    // pickers compact next to their fields.
    let commands = items.iter().any(|item| item.navigation.is_some());
    let view = count.min(anchor.rows(bounds, commands));
    let h = view as i32 * ROW + PAD * 2;
    let (x, y) = anchor.position(bounds, w, h);
    let mut previous_focus = app::focus();
    let mut popup = fltk::window::MenuWindow::new(x, y, w, h, None);
    popup.set_border(false);
    popup.set_override();
    popup.set_color(colors.get().paper);
    let items = Rc::new(items);
    let current = current.filter(|&i| i < count);
    let initial = initial.filter(|&i| i < count);
    let focus = Rc::new(Cell::new(initial));
    let top = Rc::new(Cell::new(
        initial
            .unwrap_or(0)
            .saturating_sub(view / 2)
            .min(count - view),
    ));
    let mut surface = Frame::new(0, 0, w, h, None);
    let rows = items.clone();
    let hovered = focus.clone();
    let first = top.clone();
    let palette = colors.clone();
    let entrance = Rc::new(Cell::new(if crate::motion::reduced() { 0 } else { 4 }));
    let offset = entrance.clone();
    let direction = if y < anchor_y { 1 } else { -1 };
    surface.draw(move |frame| {
        let p = palette.get();
        let (left, top, w) = (frame.x(), frame.y(), frame.w());
        d::set_draw_color(p.paper);
        d::draw_rectf(left, top, w, h);
        d::set_draw_color(p.line);
        d::draw_rounded_rect(left, top, w - 1, h - 1, 8);
        for (i, entry) in rows.iter().enumerate().skip(first.get()).take(view) {
            let y = top + PAD + (i - first.get()) as i32 * ROW + direction * offset.get();
            let active = Some(i) == hovered.get();
            let selected = current == Some(i);
            if active {
                d::set_draw_color(p.focus);
                appearance::fill_rounded(
                    left + PAD,
                    y + 1,
                    w - 2 * PAD - i32::from(count > view) * 6,
                    ROW - 2,
                    6,
                );
            }
            if entry.separator && i > first.get() {
                d::set_draw_color(p.line);
                d::draw_line(left + 10, y, left + w - 12, y);
            }
            let color = if active || selected {
                appearance::legible(p.accent, if active { p.focus } else { p.paper })
            } else {
                p.ink
            };
            if let Some(icon) = entry.icon.or(selected.then_some(Control::Check)) {
                icon.draw(
                    (left + 20, y + ROW / 2),
                    Size::Compact,
                    p.theme,
                    if active || selected { color } else { p.muted },
                    false,
                );
            }
            let right = left + w - 13 - i32::from(count > view) * 6;
            let shortcut = if entry.navigation == Some(Key::Right) {
                Control::Right.draw(
                    (right - 7, y + ROW / 2),
                    Size::Small,
                    p.theme,
                    if active { color } else { p.muted },
                    false,
                );
                16
            } else {
                draw_shortcut(entry.shortcut, right, y + ROW / 2, p)
            };
            d::set_font(Font::Helvetica, 13);
            d::set_draw_color(color);
            let available =
                (w - 48 - shortcut - i32::from(count > view) * 6 - i32::from(shortcut > 0) * 9)
                    .max(1);
            d::draw_text2(
                &title_prefix(&entry.title, available),
                left + 35,
                y,
                available,
                ROW,
                Align::Inside | Align::Left | Align::Clip,
            );
        }
        if count > view {
            let (y, thumb) = thumb_top(first.get(), view, count, h);
            d::set_draw_color(Color::color_average(p.muted, p.paper, 0.56));
            appearance::fill_rounded(left + w - 8, top + y, 4, thumb, 2);
        }
    });
    popup.end();
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    if crate::editor::visual_qa::native::background() {
        // Keep unattended QA within the existing inert client. Never show
        // another NSWindow or grab input, even for a single frame.
        popup.remove(&surface);
        app::delete_widget(popup);
        entrance.set(0);
        if let Some(label) = crate::editor::visual_qa::native::take_menu_item() {
            app::delete_widget(surface);
            if label.is_empty() {
                eprintln!("Dismissed the inactive menu");
                on_select(None);
            } else if let Some(index) = items.iter().position(|item| item.title == label) {
                eprintln!("Selected {label} from the inactive menu");
                on_select(Some(index));
            } else {
                eprintln!(
                    "No {label} item among {:?}",
                    items.iter().map(|i| &i.title).collect::<Vec<_>>()
                );
            }
        } else {
            crate::editor::visual_qa::native::stage_menu(surface, anchor);
        }
        return;
    }
    let canceled = Rc::new(Cell::new(false));
    let closed = canceled.clone();
    let answer = Rc::new(Cell::new(None::<usize>));
    let result = answer.clone();
    popup.set_callback(move |popup| {
        if closed.replace(true) {
            return;
        }
        app::set_grab(None::<Window>);
        popup.hide();
        app::delete_widget(popup.clone());
        if let Some(mut widget) = previous_focus.take()
            && !widget.was_deleted()
            && widget.visible_r()
        {
            let _ = widget.take_focus();
        }
        on_select(result.take());
    });
    popup.super_handle_first(false);
    let mut track = None;
    let mut prefix = TypeAhead::default();
    let mut pointing = false;
    let interacting = entrance.clone();
    let mut wheel = crate::motion::Steps::default();
    popup.handle(move |menu, event| {
        if canceled.get() {
            return true;
        }
        let (x, y) = (
            app::event_x_root() - menu.x(),
            app::event_y_root() - menu.y(),
        );
        let hit = (PAD..h - PAD).contains(&y) && (PAD..w - PAD).contains(&x);
        let mut chosen = None;
        if matches!(
            event,
            Event::Push | Event::Drag | Event::KeyDown | Event::Shortcut | Event::MouseWheel
        ) {
            interacting.set(0);
        }
        match event {
            Event::Push if x < 0 || x >= w || y < 0 || y >= h => {
                menu.do_callback();
                return true;
            }
            Event::Push | Event::Drag if count > view && (x >= w - 11 || track.is_some()) => {
                let (start, thumb) = thumb_top(top.get(), view, count, h);
                let grip = *track.get_or_insert_with(|| {
                    if (start..start + thumb).contains(&y) {
                        y - start
                    } else {
                        thumb / 2
                    }
                });
                let fraction = (f64::from(y - PAD - grip)
                    / f64::from((h - 2 * PAD - thumb).max(1)))
                .clamp(0., 1.);
                top.set((fraction * (count - view) as f64).round() as usize);
                focus.set(None);
            }
            Event::Released => {
                track = None;
                return true;
            }
            Event::Leave if pointing && track.is_none() => {
                pointing = false;
                focus.set(None);
            }
            Event::Move | Event::Push | Event::Drag => {
                pointing = true;
                prefix = TypeAhead::default();
                let row = hit.then(|| top.get() + ((y - PAD) / ROW) as usize);
                focus.set(row);
                if event == Event::Push && app::event_mouse_button() == app::MouseButton::Left {
                    chosen = row;
                }
            }
            Event::MouseWheel => {
                let rows = crate::motion::precise_scroll_points()
                    .map_or_else(app::event_dy_value, |(_, dy)| wheel.advance(dy, ROW));
                if rows == 0 {
                    return true;
                }
                top.set(
                    (top.get() as i32)
                        .saturating_add(rows)
                        .clamp(0, (count - view) as i32) as usize,
                );
                focus.set(None);
            }
            Event::KeyDown | Event::Shortcut => {
                pointing = false;
                let key = app::event_key();
                let position = focus.get();
                if matches!(key, Key::Escape | Key::Tab) {
                    menu.do_callback();
                    return true;
                }
                if matches!(key, Key::Enter | Key::KPEnter) {
                    chosen = position;
                } else if let Some(row) = travel(&items, key, position) {
                    chosen = Some(row);
                } else if let Some(row) = navigate(key, position, top.get(), count, view) {
                    prefix = TypeAhead::default();
                    focus.set(Some(row));
                } else if !app::event_state().intersects(
                    fltk::enums::Shortcut::Command
                        | fltk::enums::Shortcut::Ctrl
                        | fltk::enums::Shortcut::Alt,
                ) && let Some(row) = prefix.find(
                    &items,
                    position,
                    &app::event_text(),
                    std::time::Instant::now(),
                ) {
                    focus.set(Some(row));
                }
                if let Some(index) = focus.get() {
                    top.set(top.get().clamp((index + 1).saturating_sub(view), index));
                }
            }
            Event::Hide => {
                if !canceled.get() {
                    menu.do_callback();
                }
                return true;
            }
            _ => return false,
        }
        if let Some(index) = chosen {
            answer.set(Some(index));
            menu.do_callback();
        } else {
            menu.redraw();
        }
        true
    });
    popup.show();
    app::set_grab(Some(popup));
    if entrance.get() != 0 {
        let start = std::time::Instant::now();
        app::add_timeout3(crate::motion::FRAME, move |timer| {
            if surface.was_deleted() || !surface.visible_r() || entrance.get() == 0 {
                return;
            }
            let progress = if crate::motion::reduced() {
                1.
            } else {
                (start.elapsed().as_secs_f32() / 0.11).min(1.)
            };
            let y = (4. * (1. - crate::motion::spring(progress))).round() as i32;
            if entrance.replace(y) != y {
                surface.redraw()
            }
            if y != 0 {
                app::repeat_timeout3(crate::motion::FRAME, timer)
            }
        });
    }
}

pub fn is_context(event: Event) -> bool {
    event == Event::Push
        && (app::event_mouse_button() == app::MouseButton::Right
            || (cfg!(target_os = "macos")
                && app::is_event_ctrl()
                && app::event_mouse_button() == app::MouseButton::Left))
}

pub(crate) fn editing_actions() -> impl Iterator<Item = ((&'static str, &'static str), Control)> {
    actions::shortcuts::CLIPBOARD.into_iter().zip([
        Control::Copy,
        Control::SelectAll,
        Control::Cut,
        Control::Clipboard,
    ])
}

pub(super) fn editing_items(read_only: bool) -> Vec<Item> {
    editing_actions()
        .take(if read_only { 2 } else { 4 })
        .map(|((name, hint), icon)| Item::command(name, icon).with_shortcut(hint))
        .collect()
}

pub fn field<I: InputExt + Clone + 'static>(input: &mut I, event: Event, colors: &Colors) -> bool {
    if !is_context(event) {
        return false;
    }
    let _ = input.take_focus();
    let mut widget = input.clone();
    let items = editing_items(input.readonly());
    show(at_pointer(), items, None, colors, move |index| {
        if widget.was_deleted() {
            return;
        }
        match index {
            0 => {
                let _ = widget.copy();
            }
            1 => {
                let _ = widget.set_position(widget.value().len() as i32);
                let _ = widget.set_mark(0);
            }
            2 => {
                let _ = widget.copy();
                let _ = widget.cut();
            }
            3 => app::paste(&widget),
            _ => {}
        }
    });
    true
}

pub(crate) fn is_code_menu(event: Event) -> bool {
    use fltk::enums::{Key, Shortcut};
    is_context(event)
        || event == Event::KeyDown
            && !app::event_state().intersects(Shortcut::Ctrl | Shortcut::Alt | Shortcut::Meta)
            && (app::event_key() == Key::Menu
                || app::event_key() == Key::F10 && app::event_state().contains(Shortcut::Shift))
}

pub(crate) fn code_context(editor: &TextEditor, event: Event) -> Option<(Anchor, bool)> {
    if is_context(event) {
        return Some((at_pointer(), false));
    }
    if !is_code_menu(event) {
        return None;
    }
    let window = editor.window()?;
    let (x, y) = editor.position_to_xy(editor.insert_position());
    let left = editor.x() + editor.linenumber_width() + 4;
    let x = x.clamp(left, (editor.x() + editor.w() - 12).max(left));
    let y = (y + editor.text_size() + 6).clamp(editor.y(), editor.y() + editor.h().max(0));
    Some((
        Anchor::Pointer(window.x_root() + x, window.y_root() + y),
        true,
    ))
}

pub fn code(editor: &mut TextEditor, event: Event, colors: &Colors, readonly: bool) -> bool {
    let Some(context) = code_context(editor, event) else {
        return false;
    };
    code_menu(
        editor,
        context,
        colors,
        readonly,
        Vec::new(),
        |_| {},
        |_, _| false,
    );
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditCommand {
    Copy,
    SelectAll,
    Cut,
    Paste,
}

/// Prepend view-specific operations without replacing the standard edit
/// commands or duplicating the focus and lifetime safeguards.
pub(crate) fn code_menu(
    editor: &mut TextEditor,
    (anchor, keyboard): (Anchor, bool),
    colors: &Colors,
    readonly: bool,
    mut items: Vec<Item>,
    mut extra: impl FnMut(usize) + 'static,
    before_edit: impl Fn(&mut TextEditor, EditCommand) -> bool + 'static,
) {
    let count = items.len();
    let mut standard = editing_items(readonly);
    if count != 0 {
        standard[0].separator = true;
    }
    items.extend(standard);
    let mut control = editor.clone();
    let attached = crate::buffer::Buffer::attachment(editor);
    // Return must not transfer a change in Compare without navigating to it.
    show_focused(
        anchor,
        items,
        None,
        keyboard.then_some(count),
        colors,
        move |index| {
            // A preview can become display-only with this menu already open.
            if control.was_deleted() || control.take_focus().is_err() {
                return;
            }
            let Some(index) = index else { return };
            if index < count {
                extra(index);
                return;
            }
            if !control.has_buffer() || crate::buffer::Buffer::attachment(&control) != attached {
                return;
            }
            use EditCommand::*;
            let Some(command) = [Copy, SelectAll, Cut, Paste].get(index - count).copied() else {
                return;
            };
            if before_edit(&mut control, command) {
                return;
            }
            match command {
                Copy => control.copy(),
                SelectAll => control.kf_select_all(),
                Cut => control.cut(),
                Paste => control.paste(),
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipboard_commands_share_icons_and_hints_in_editable_and_read_only_menus() {
        let shortcuts = actions::shortcuts::CLIPBOARD;
        let expected = [
            Control::Copy,
            Control::SelectAll,
            Control::Cut,
            Control::Clipboard,
        ];
        for (read_only, count) in [(true, 2), (false, 4)] {
            let items = editing_items(read_only);
            assert_eq!(items.len(), count);
            for (index, item) in items.iter().enumerate() {
                assert_eq!(item.icon, Some(expected[index]));
                assert_eq!(item.title, shortcuts[index].0);
                assert_eq!(item.shortcut, shortcuts[index].1);
            }
        }
    }

    #[test]
    fn menu_flips_without_covering_the_selected_row_on_small_and_offset_displays() {
        for (sx, sy, sw, sh) in [
            (0, 0, 1180, 740),
            (-1440, 140, 1440, 820),
            (1280, -240, 680, 350),
        ] {
            let bounds = (sx, sy, sw, sh);
            for offset in [6, sh / 2, sh - 30] {
                let row = sy + offset;
                let anchor = Anchor::Control(sx + sw - 12, row, 196, 20);
                let rows = anchor.rows(bounds, false);
                let height = rows as i32 * ROW + PAD * 2;
                let (left, top) = anchor.position(bounds, 310, height);
                assert!((1..=10).contains(&rows));
                assert!(left >= sx + 6 && left + 310 <= sx + sw - 6);
                assert!(top >= sy + 6 && top + height <= sy + sh - 6);
                assert!(top >= row + 24 || top + height <= row - 4);
            }
        }
    }

    #[test]
    fn desktop_menus_fit_complete_groups_without_hiding_the_control() {
        let anchor = Anchor::Control(40, 8, 68, 28);
        assert_eq!(anchor.rows((0, 0, 1280, 900), true), 20);
        assert_eq!(anchor.rows((0, 0, 1280, 900), false), 10);
        let rows = anchor.rows((0, 0, 750, 360), true);
        assert!(rows < 12 && rows as i32 * ROW + 2 * PAD + anchor.below() <= 354);
    }

    #[test]
    fn submenu_keys_only_open_navigation_rows() {
        let items = [
            Item::back("Edit"),
            Item::option("Save".into()),
            Item::option("More".into()).submenu(),
        ];
        assert_eq!(travel(&items, Key::Left, None), Some(0));
        assert_eq!(travel(&items, Key::Left, Some(2)), Some(0));
        assert_eq!(travel(&items, Key::Right, Some(2)), Some(2));
        assert_eq!(travel(&items, Key::Right, Some(1)), None);
        assert_eq!(travel(&items[1..], Key::Left, Some(0)), None);
    }

    #[test]
    fn arrow_keys_enter_at_visible_edge_before_wrapping() {
        assert_eq!(navigate(Key::Down, None, 0, 21, 10), Some(0));
        assert_eq!(navigate(Key::Up, None, 4, 21, 10), Some(13));
        assert_eq!(navigate(Key::Down, Some(20), 11, 21, 10), Some(0));
        assert_eq!(navigate(Key::Up, Some(0), 0, 21, 10), Some(20));
        assert_eq!(navigate(Key::End, None, 0, 0, 0), None);
        let (top, h) = thumb_top(11, 10, 21, 290);
        assert_eq!(top + h, 290 - PAD);
    }

    #[test]
    fn typing_refines_a_prefix_and_repeated_letters_cycle() {
        let now = std::time::Instant::now();
        let choices =
            ["Markdown", "Java", "JavaScript", "JSON", "Éditeur"].map(|s| Item::option(s.into()));
        let mut ahead = TypeAhead::default();
        assert_eq!(ahead.find(&choices, None, "J", now), Some(1));
        assert_eq!(ahead.find(&choices, Some(1), "s", now), Some(3));
        assert_eq!(ahead.find(&choices, Some(3), "O", now), Some(3));
        let later = now + std::time::Duration::from_secs(1);
        assert_eq!(ahead.find(&choices, Some(3), "j", later), Some(1));
        assert_eq!(ahead.find(&choices, Some(1), "j", later), Some(2));
        assert_eq!(ahead.find(&choices, Some(2), "é", later), Some(4));
    }
}
