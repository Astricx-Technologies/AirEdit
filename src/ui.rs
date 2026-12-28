mod breadcrumbs;
#[cfg(target_os = "macos")]
pub(crate) mod composition;
mod desktop_menu;
mod editor_widget;
mod footer;
mod picker;
pub(crate) use picker::{MASKED, TOOLBAR};
mod hints;
mod inspector;

/// Position in the displayed buffer. Unstyled documents need a second
/// endpoint so visible selections can be drawn without a full style buffer.
#[derive(Clone, Copy)]
pub(crate) struct CursorMark {
    pub head: i32,
    pub underline_to: i32,
}

mod minimap;
pub(crate) use minimap::Outline;
pub(crate) mod pane_size;
pub(crate) mod popup;
mod project;
mod split_header;
pub(crate) use split_header::{PANE_POSITION_WIDTH, PaneTitle};
mod tab_drag;
mod tab_motion;
mod tab_scroll;
pub(crate) mod titles;
mod transitions;
pub(crate) use project::{FilterEvent, ProjectTree, measure_letters};
mod prompt;
mod review;
pub(crate) use prompt::OpenFallback;
pub use prompt::SaveDecision;
pub(crate) use review::Banner;

use crate::{
    actions::{self, Action, Message},
    appearance::{self, ButtonLook, Colors, Palette},
    icons::{Control, FileIcon, PaletteIcon, Size},
    session::{Profile, Theme},
};
use fltk::{
    app::{self, Sender},
    button::Button,
    draw as d,
    enums::{Align, CallbackTrigger, Color, Event, Font, FrameType, Key},
    frame::Frame,
    group::Group,
    input::{Input, MultilineInput},
    prelude::*,
    table::{Table, TableContext},
    text::{TextEditor, WrapMode},
    window::Window,
};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

fn palette_hints() -> &'static str {
    static HINTS: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "↑ ↓  Navigate         {}  Select         {}  Close",
            actions::shortcuts::ENTER,
            actions::shortcuts::ESC
        )
    });
    &HINTS
}
const TABS: i32 = 36;
const COMPACT_TABS: i32 = 32;
const PATH_BAR: i32 = 30;
// Leave space for the file size and page buttons to the right of Find.
const PAGE_TOOLS: i32 = 606;
// Leave room for the value when a query matches just its prefix.
pub(crate) const MATCH_CONTEXT: i32 = 96;
const PAGE_FIND_ROOM: i32 = PAGE_TOOLS + 510;
const SPLIT_RAIL: i32 = 7;
pub(crate) const FOOTER: i32 = 28;
const TAB_MIN: i32 = 116;
const TAB_MAX: i32 = 248;
const TAB_CLOSE_OFFSET: i32 = 33;
const TAB_DIRTY_SPACE: i32 = 20;
const TAB_ELASTIC: i32 = 5;

// One measurement for painting, overflow, and hit testing.
fn tab_caption_start(pinned: bool) -> i32 {
    if pinned { 51 } else { 34 }
}
// Sixteen full tabs and one clipped edge while scrolling.
const TAB_SLOTS: usize = 17;
const TAB_SWITCHER: i32 = 29;
pub const PALETTE_ROWS: usize = 8;
pub const EDITOR_FONT: Font = Font::Courier;
pub const EDITOR_SIZE: i32 = 15;

pub struct PageInfo {
    pub label: String,
    pub bytes: String,
    pub previous: bool,
    pub next: bool,
    pub page_only: bool,
}

pub(crate) const TRANSFER_HINT: &str = "Use Previous or Next to select a change before copying.";
pub(crate) const MOVED_MARK: &str = "That row moved out of view. Choose the underlined text again.";
#[cfg(target_os = "macos")]
pub(crate) const JSON_VALUE: &str =
    "Right-click or ⇧F10 for one JSON value · Arrows copy the block";
#[cfg(not(target_os = "macos"))]
pub(crate) const JSON_VALUE: &str =
    "Right-click or Shift+F10 for one JSON value · Arrows copy the block";
#[cfg(target_os = "macos")]
pub(crate) const JSON_BRANCH: &str = "Right-click or ⇧F10 to copy the selected JSON branch";
#[cfg(not(target_os = "macos"))]
pub(crate) const JSON_BRANCH: &str = "Right-click or Shift+F10 to copy the selected JSON branch";
pub(crate) const JSON_BLOCK: &str = "Arrows copy the entire text change";
const REVIEW_VALUES: &str = "Values revealed. Please review and copy again.";

#[derive(Clone, Copy)]
enum TransferHint {
    Select,
    Review(u64, Option<usize>),
    JsonValue,
    JsonBranch,
    JsonBlock,
    Moved,
}

const FOLD_HINT: &str = "Fold expanded. Review the text before repeating your edit.";

#[derive(PartialEq)]
struct FoldHint {
    pane: crate::multicursor::Origin,
    revision: u64,
    caret: i32,
    selection: Option<std::ops::Range<i32>>,
}

const NO_RECOVERY_NOTICE: &str = "No recovery · Save edits before closing this window.";
pub(crate) const PRIVATE_NOTICE: &str = "Private · No recovery or history. Save exports a copy.";

pub struct PaneInfo {
    pub difference: usize,
    pub id: u64,
    pub icon: PaletteIcon,
    pub name: String,
    pub location: String,
    pub directory: String,
    pub dirty: bool,
    pub position: String,
}

pub struct TabInfo {
    pub difference: usize,
    pub id: u64,
    pub label: String,
    pub tooltip: String,
    pub dirty: bool,
    pub icon: PaletteIcon,
    pub pinned: bool,
}

struct TabSlot {
    tooltip: String,
    difference: Rc<Cell<usize>>,
    id: Rc<Cell<Option<u64>>>,
    body: Button,
    close: Button,
    close_hover: Rc<Cell<bool>>,
    hover: Rc<Cell<crate::motion::Hover>>,
    active: Rc<Cell<bool>>,
    dirty: Rc<Cell<bool>>,
    icon: Rc<Cell<PaletteIcon>>,
    pinned: Rc<Cell<bool>>,
}

impl TabSlot {
    fn update_marker(&mut self, dirty: bool) {
        self.dirty.set(dirty);
        let suffix = if dirty { " — unsaved changes" } else { "" };
        self.body.set_tooltip(&format!("{}{suffix}", self.tooltip));
        self.body.redraw();
    }

    fn refresh_close_hint(&mut self, profile: Profile) {
        let suffix = if self.dirty.get() {
            " — unsaved changes"
        } else {
            ""
        };
        let close = format!("Close {}{suffix}", self.body.label());
        let tooltip = if self.active.get() {
            Action::Close.tooltip(&close, profile)
        } else {
            close.clone()
        };
        name_icon_button(&mut self.close, &close, &tooltip);
    }
}

pub enum Sample {
    Masked(i32),
    Tool(bool),
    Match(Range<usize>),
    Font(Font),
    Theme(Box<Palette>),
}

pub struct Row {
    pub sample: Option<Sample>,
    pub title: String,
    pub detail: String,
    pub shortcut: &'static str,
    pub icon: Option<PaletteIcon>,
}

// Persisted bit positions. Append new actions without reordering existing slots.
pub(crate) const PINNABLE: &[(&str, Action)] = &[
    ("Save All", Action::SaveAll),
    ("Redo", Action::Redo),
    ("Find in Files", Action::FolderFind),
    ("Replace", Action::Replace),
    ("Compare with File", Action::CompareFile),
    ("JSON Tools", Action::JsonTools),
    ("Edit as Table", Action::Table),
    ("Word Wrap", Action::ToggleWrap),
    ("Inspect Configuration", Action::MaskConfig),
    ("Print", Action::Print),
];

fn visible_pins(mask: u16, capacity: i32) -> u16 {
    let mut visible = 0u16;
    for i in 0..PINNABLE.len() {
        if visible.count_ones() as i32 >= capacity {
            break;
        }
        visible |= mask & (1 << i);
    }
    visible
}

#[test]
fn toolbar_resizes_without_reordering_or_losing_pins() {
    assert!(PINNABLE.len() <= 16);
    assert_eq!(visible_pins(0b10101, -1), 0);
    assert_eq!(visible_pins(0b10101, 2), 0b101);
    assert_eq!(visible_pins(0b10101, 8), 0b10101);
}

pub struct Ui {
    pub window: Window,
    pub editor: TextEditor,
    other_editor: TextEditor,
    typing: editor_widget::Typing,
    match_end: Rc<Cell<Option<i32>>>,
    split_divider: Frame,
    split_sizing: Rc<pane_size::Sizing>,
    transitions: transitions::Transitions,
    minimap: minimap::Minimap,
    line_spacing: Rc<Cell<i32>>,
    split: bool,
    right_pane: bool,
    linked: bool,
    pane_headers: [split_header::Header; 2],
    indents: Rc<[Cell<crate::indent::Indent>; 2]>,
    display_marks: Rc<Cell<(bool, bool)>>,
    folds: Rc<RefCell<crate::editor::FoldDisplay>>,
    other_folds: Rc<RefCell<crate::editor::FoldDisplay>>,
    pub find: Input,
    pub replace: Input,
    pub palette_input: Input,
    pub colors: Colors,
    pub profile: Rc<Cell<Profile>>,
    pub(crate) editing_options: Rc<Cell<(bool, bool)>>,
    input_targets: editor_widget::InputTargets,
    pub(crate) clips: Rc<crate::clipboard::History>,
    multi: Rc<RefCell<Vec<CursorMark>>>,
    read_only: Rc<Cell<bool>>,
    other_read_only: Rc<Cell<bool>>,
    other_multi: Rc<RefCell<Vec<CursorMark>>>,
    word_wrap: [bool; 2],
    large_mode: bool,
    page_only: bool,
    tabs_background: Frame,
    footer: Frame,
    status: Frame,
    tool_status_width: Option<i32>,
    private_tab: bool,
    recovered: bool,
    no_recovery: bool,
    transfer_hint: Option<TransferHint>,
    fold_hint: Option<FoldHint>,
    notice: Frame,
    update_notice: Button,
    chrome_buttons: Vec<Button>,
    pub quick_actions: bool,
    pub toolbar_pins: u16,
    pub toolbar_order: Vec<usize>,
    menus: desktop_menu::Menus,
    project: project::Project,
    dock_height: i32,
    workbench_active: bool,
    hints: Rc<hints::Hints>,
    zoom_area: Rc<Cell<(i32, i32, i32, i32)>>,
    compact: bool,
    tab_view: Group,
    tab_height: i32,
    indent_status: Button,
    wrap_status: Button,
    footer_hint: Rc<Cell<Option<footer::Hint>>>,
    branch_name: String,
    indent_rules: Option<crate::indent::Indent>,
    slots: Vec<TabSlot>,
    strip: tab_motion::Strip,
    new_tab: Button,
    switch_tab: Button,
    encoding: Button,
    eol: Button,
    language: Button,
    language_icon: Rc<Cell<FileIcon>>,
    theme: Button,
    branch: Button,
    document_bar: Frame,
    document_path: breadcrumbs::Bar,
    edit_table: Button,
    delimited_document: bool,
    locations: [Button; 2],
    large_label: Frame,
    large_buttons: Vec<Button>,
    review_bar: review::Bar,
    inspector: inspector::Panel,
    find_group: Group,
    find_background: Frame,
    find_sides: [Button; 2],
    find_readonly: Frame,
    find_border: Frame,
    replace_border: Frame,
    find_label: Frame,
    replace_label: Frame,
    find_count: Frame,
    find_reserve: i32,
    find_docked: bool,
    find_previous: Button,
    find_next: Button,
    find_case: Button,
    find_regex: Button,
    find_close: Button,
    replace_one: Button,
    replace_all: Button,
    source_cover: Frame,
    palette_group: Group,
    palette_back: Button,
    settings_region: (i32, i32, i32, i32),
    palette_background: Frame,
    palette_title: Frame,
    palette_search: Frame,
    palette_input_border: Frame,
    palette_footer: Frame,
    palette_entering: bool,
    palette_status: Frame,
    palette_progress: Frame,
    palette_rows: Table,
    palette_hover: Rc<Cell<Option<i32>>>,
    row_data: Rc<std::cell::RefCell<Vec<Row>>>,
    row_selected: Rc<Cell<usize>>,
    find_shown: Rc<Cell<bool>>,
    find_generation: Rc<Cell<u64>>,
    pub(crate) capturing: Rc<Cell<bool>>,
    pub(crate) writing: Rc<Cell<bool>>,
    pub(crate) settings_open: Rc<Cell<bool>>,
    settings_surface: Rc<RefCell<Option<Group>>>,
    pub(crate) lens_space: bool,
    pub(crate) lens_bounds: Option<(i32, i32, i32, i32)>,
    pub(crate) lens_surface: Rc<RefCell<Option<(u64, Group)>>>,
    palette_shown: Rc<Cell<bool>>,
    palette_focus: Option<fltk::widget::Widget>,
    replace_shown: bool,
    tabs: Vec<TabInfo>,
    pub tab_offset: usize,
    active_tab: usize,
    tab_scroll: tab_scroll::Scroll,
    size: (i32, i32),
}

impl Ui {
    pub fn new(sender: Sender<Message>, initial_theme: Theme, initial_profile: Profile) -> Self {
        let colors = Rc::new(Cell::new(Palette::new(initial_theme)));
        let profile = Rc::new(Cell::new(initial_profile));
        let find_shown = Rc::new(Cell::new(false));
        let palette_shown = Rc::new(Cell::new(false));
        let row_selected = Rc::new(Cell::new(0));
        let row_data = Rc::new(std::cell::RefCell::new(Vec::<Row>::new()));
        let multi = Rc::new(RefCell::new(Vec::new()));
        let read_only = Rc::new(Cell::new(false));
        let line_spacing = Rc::new(Cell::new(0));
        let editing_options = Rc::new(Cell::new((true, false)));
        let display_marks = Rc::new(Cell::new((false, false)));
        let folds = Rc::new(RefCell::new(crate::editor::FoldDisplay::default()));

        let mut window = Window::new(100, 95, 1180, 740, "AirEdit");
        window.set_xclass("AirEdit");
        #[cfg(all(windows, indexed_binding))]
        let native_icons = crate::icons::window_icons(&window, 0) != 0;
        #[cfg(all(not(target_os = "macos"), not(all(windows, indexed_binding))))]
        let native_icons = false;
        #[cfg(not(target_os = "macos"))]
        if !native_icons {
            let icon = fltk::image::PngImage::from_data(include_bytes!(
                "../assets/app-icon/airedit-64.png"
            ))
            .expect("bundled AirEdit app icon");
            window.set_icon(Some(icon));
        }
        window.size_range(500, 425, 0, 0);
        // The native size range permits resizing. AirEdit lays out its own
        // panes, so FLTK must not also proportionally resize every child.
        window.make_resizable(false);
        window.set_callback(move |_| sender.send(Message::Do(Action::Quit)));
        let transitions = transitions::Transitions::new(sender, colors.get());
        let tab_colors = transitions.chrome.clone();
        let tab_strip_motion = tab_motion::Strip::new(sender);
        let marker = tab_strip_motion.marker.clone();
        let mut tabs_background = Frame::new(0, 0, 0, 0, None);
        let mut tab_view = Group::new(0, 0, 0, 0, None);
        tab_view.set_clip_children(true);
        tab_view.make_resizable(false);
        tab_view.end();
        let clip = tab_view.clone();
        tabs_background.draw(move |bar| {
            let p = tab_colors.get();
            d::set_draw_color(tab_strip(p));
            d::draw_rectf(bar.x(), bar.y(), bar.w(), bar.h());
            if let Some(span) = marker.get() {
                d::set_draw_color(p.accent);
                let left = (span.left + 1).max(clip.x());
                let right = (span.left + span.width - 3).min(clip.x() + clip.w());
                if right > left {
                    d::draw_rectf(left, bar.y() + bar.h() - 3, right - left, 2);
                }
            }
            d::set_draw_color(p.line);
            d::draw_line(
                bar.x(),
                bar.y() + bar.h() - 1,
                bar.x() + bar.w(),
                bar.y() + bar.h() - 1,
            );
        });
        let menus = desktop_menu::Menus::new(&colors, sender, profile.clone());
        let chrome_buttons = [
            (Control::Search, Action::Find),
            (Control::Split, Action::ToggleProject),
            (Control::Commands, Action::Commands),
            (Control::Gear, Action::Settings),
            (Control::OpenFolder, Action::Open),
            (Control::Save, Action::Save),
            (Control::Undo, Action::Undo),
        ]
        .into_iter()
        .chain(PINNABLE.iter().map(|&(_, a)| (action_icon(a), a)))
        .enumerate()
        .map(|(index, (icon, action))| {
            let mut button = action_button(
                if action == Action::Commands {
                    "Commands"
                } else {
                    ""
                },
                Some(icon),
                ButtonLook::Quiet,
                action,
                sender,
                &colors,
            );
            let mut origin = None;
            button.handle(move |b, e| {
                match e {
                    Event::Enter | Event::Leave | Event::Focus | Event::Unfocus => {
                        appearance::redraw_region(b, 0)
                    }
                    Event::Push if app::event_mouse_button() == app::MouseButton::Left => {
                        origin = Some(app::event_x())
                    }
                    Event::Released
                        if origin
                            .take()
                            .is_some_and(|x| (app::event_x() - x).abs() > 6)
                            && !app::event_inside_widget(b) =>
                    {
                        sender.send(Message::DragTool(index, app::event_x(), app::event_y()));
                    }
                    _ => {}
                }
                false
            });
            button
        })
        .collect();
        tab_view.begin();
        let mut slots = Vec::with_capacity(TAB_SLOTS);
        let mut tab_hover_states = Vec::with_capacity(TAB_SLOTS);
        for slot in 0..TAB_SLOTS {
            let mut body = Button::new(0, 0, 0, 0, "");
            let mut close = Button::new(0, 0, 0, 0, "");
            appearance::custom_button(&mut body);
            appearance::custom_button(&mut close);
            // The tab body paints the close glyph. The close button's label
            // is accessibility metadata only. An FL_NO_BOX label change on
            // every dirty transition forces the entire window to redraw.
            close.set_frame(FrameType::FlatBox);
            close.set_align(Align::Inside | Align::Clip);
            let active = Rc::new(Cell::new(false));
            let dirty = Rc::new(Cell::new(false));
            let hover = Rc::new(Cell::new(crate::motion::Hover::new()));
            let close_hover = Rc::new(Cell::new(false));
            let icon = Rc::new(Cell::new(PaletteIcon::File(FileIcon::default())));
            let pinned = Rc::new(Cell::new(false));
            // Slot indices change on scroll, close and drag. Capture the document
            // at press time and discard a click if its target has been recycled.
            let id = Rc::new(Cell::new(None));
            let press = Rc::new(Cell::new(None));
            for (button, action) in [
                (&mut body, Message::Tab as fn(u64) -> Message),
                (&mut close, Message::TabClose),
            ] {
                let current = id.clone();
                let pressed = press.clone();
                button.set_callback(move |_| {
                    let source = pressed.take();
                    if let Some(key) = current.get()
                        && source.is_none_or(|old| old == key)
                    {
                        sender.send(action(key));
                    }
                });
            }
            let body_id = id.clone();
            let pointer = tab_strip_motion.pointer.clone();
            let clip = tab_view.clone();
            let drawn_active = active.clone();
            let drawn_colors = transitions.chrome.clone();
            let drawn_icon = icon.clone();
            let drawn_pin = pinned.clone();
            tab_hover_states.push((
                body.clone(),
                hover.clone(),
                close.clone(),
                close_hover.clone(),
            ));
            let drawn_hover = hover.clone();
            let drawn_dirty = dirty.clone();
            let close_target = close.clone();
            let drawn_close_hover = close_hover.clone();
            let difference = Rc::new(Cell::new(0));
            let drawn_difference = difference.clone();
            let mut caption = (String::new(), 0, String::new(), 0);
            body.draw(move |widget| {
                let p = drawn_colors.get();
                let (x, y, w, h) = (widget.x(), widget.y(), widget.w(), widget.h());
                let close_hovered = drawn_close_hover.get();
                let close_focused = appearance::focused(&close_target);
                let focused = appearance::focused(widget);
                let emphasis = drawn_hover.get().value();
                let active = drawn_active.get();
                let strip = tab_strip(p);
                let selected = if p.theme == Theme::Slate {
                    Color::color_average(p.chrome, p.ink, 0.94)
                } else {
                    p.paper
                };
                let tab_background = if widget.value() || pointer.pressed(body_id.get()) {
                    Color::color_average(p.accent, strip, 0.17)
                } else if active {
                    selected
                } else {
                    Color::color_average(p.ink, strip, 0.055 * emphasis)
                };
                d::set_draw_color(strip);
                d::draw_rectf(x, y, w, h);
                if active {
                    d::set_draw_color(tab_background);
                    // Stop the antialiased corners above the indicator. Paint
                    // its adjoining edge on the exact same pixel columns.
                    appearance::fill_rounded(x + 1, y, w - 2, h - 2, 6);
                    d::draw_rectf(x + 1, y + h - 8, w - 2, 8);
                } else {
                    if slot > 0 {
                        d::set_draw_color(p.line);
                        d::draw_rectf(x, y + 6, 1, h - 12);
                    }
                    if focused || widget.value() || pointer.pressed(body_id.get()) || emphasis > 0.
                    {
                        d::set_draw_color(tab_background);
                        appearance::fill_rounded(x + 1, y + 1, w - 3, h - 2, 6);
                    }
                }
                if focused {
                    d::set_draw_color(p.accent);
                    d::draw_rounded_rect(x + 1, y + 1, w - 3, h - 2, 6);
                }
                let dirty = drawn_dirty.get();
                let trailing_x = close_target.x();
                let trailing_y = close_target.y();
                let trailing_w = close_target.w();
                let trailing_h = close_target.h();
                d::push_clip(x + 7, y, trailing_x - x - 9, h);
                let icon = drawn_icon.get();
                let tint = if active && matches!(icon, PaletteIcon::Control(Control::Compare)) {
                    p.accent
                } else {
                    p.ink
                };
                // Use a fixed surface for the file icon contrast check. Caching
                // a different SVG for every hover frame causes a hitch on pan.
                let surface = if p.theme == Theme::Slate {
                    selected
                } else {
                    strip
                };
                icon.draw((x + 18, y + h / 2), p.theme, tint, surface);
                let text_color = if active {
                    p.ink
                } else {
                    Color::color_average(p.ink, p.muted, 0.82)
                };
                if drawn_pin.get() {
                    Control::Pin.draw((x + 39, y + h / 2), Size::Compact, p.theme, p.accent, false);
                }
                let label_left = tab_caption_start(drawn_pin.get());
                let show_dot = dirty && trailing_x - x >= label_left + 14;
                let label_width =
                    (trailing_x - x - label_left - if show_dot { TAB_DIRTY_SPACE } else { 3 })
                        .max(1);
                d::set_font(Font::Helvetica, 13);
                d::set_draw_color(text_color);
                let name = widget.label();
                let hint = drawn_difference.get();
                if caption.0 != name || caption.1 != label_width || caption.3 != hint {
                    let compact = titles::fit(&name, hint, label_width, d::width);
                    caption = (name, label_width, compact, hint);
                }
                d::draw_text2(
                    &caption.2,
                    x + label_left,
                    y,
                    label_width,
                    h,
                    Align::Inside | Align::Left | Align::Clip,
                );
                d::pop_clip();
                if close_hovered || close_focused || close_target.value() {
                    d::set_draw_color(if close_target.value() {
                        Color::color_average(p.accent, strip, 0.25)
                    } else {
                        p.focus
                    });
                    appearance::fill_rounded(trailing_x, trailing_y, trailing_w, trailing_h, 5);
                }
                if close_focused {
                    d::set_draw_color(p.accent);
                    d::draw_rounded_rect(trailing_x, trailing_y, trailing_w, trailing_h, 5);
                }
                let center = (trailing_x + trailing_w / 2, trailing_y + trailing_h / 2);
                if show_dot {
                    Control::Unsaved.draw(
                        (trailing_x - 10, center.1),
                        Size::Indicator,
                        p.theme,
                        p.ink,
                        false,
                    );
                }
                Control::Close.draw(
                    center,
                    Size::Small,
                    p.theme,
                    if close_hovered || close_focused {
                        p.ink
                    } else {
                        p.muted
                    },
                    false,
                );
                if let Some(edge) = pointer.marker(body_id.get(), drawn_pin.get(), widget, &clip) {
                    d::set_draw_color(p.accent);
                    d::draw_rectf(edge, y + 2, 2, h - 4);
                }
            });
            body.super_handle_first(false);
            body.handle(move |widget, event| {
                if matches!(event, Event::Focus | Event::Unfocus) {
                    appearance::redraw_region(widget, 0);
                }
                false
            });
            // The close target receives events, while the tab paints the entire surface.
            close.draw(|_| {});
            let tab = body.clone();
            let close_id = id.clone();
            close.super_handle_first(false);
            let close_state = close_hover.clone();
            let hover_state = hover.clone();
            close.handle(move |_, event| {
                if event == Event::Push {
                    press.set(close_id.get());
                }
                if matches!(
                    event,
                    Event::Focus | Event::Unfocus | Event::Push | Event::Released
                ) {
                    appearance::redraw_region(&tab, 0);
                }
                false
            });
            slots.push(TabSlot {
                tooltip: String::new(),
                difference,
                id,
                body,
                close,
                close_hover: close_state,
                hover: hover_state,
                active,
                dirty,
                icon,
                pinned,
            });
        }
        tab_view.end();
        let tab_pointer = tab_strip_motion.pointer.clone();
        tab_pointer.attach(&mut tab_view, &slots, sender);
        let switch_tab = action_button(
            "",
            Some(Control::Tabs),
            ButtonLook::Quiet,
            Action::Tabs,
            sender,
            &colors,
        );
        let new_tab = action_button(
            "",
            Some(Control::Plus),
            ButtonLook::Quiet,
            Action::New,
            sender,
            &colors,
        );
        let mut find_group = Group::new(0, 0, 0, 0, None);
        let mut find_background = Frame::new(0, 0, 0, 0, None);
        let find_colors = colors.clone();
        find_background.draw(move |panel| {
            let p = find_colors.get();
            let (x, y, w, h) = (panel.x(), panel.y(), panel.w(), panel.h());
            d::set_draw_color(p.chrome);
            appearance::fill_rounded(x, y, w, h, 7);
            d::set_draw_color(p.line);
            d::draw_rounded_rect(x, y, w, h, 7);
        });
        let find_sides = std::array::from_fn(|side| {
            let mut b = appearance::button("", None, ButtonLook::Quiet, &colors);
            b.set_callback(move |_| sender.send(Message::FindSide(side)));
            b.hide();
            b
        });
        let mut find_readonly = label("Read-only");
        find_readonly.hide();
        let mut find_label = label("Find");
        find_label.super_draw(false);
        let search_colors = colors.clone();
        find_label.draw(move |label| {
            let p = search_colors.get();
            Control::Search.draw(
                (label.x() + label.w() / 2, label.y() + label.h() / 2),
                Size::Standard,
                p.theme,
                p.muted,
                false,
            );
        });
        let mut replace_label = label("Replace");
        replace_label.super_draw(false);
        let replace_colors = colors.clone();
        replace_label.draw(move |label| {
            let p = replace_colors.get();
            Control::Replace.draw(
                (label.x() + label.w() / 2, label.y() + label.h() / 2),
                Size::Standard,
                p.theme,
                p.muted,
                false,
            );
        });
        let mut find_border = Frame::new(0, 0, 0, 0, None);
        let mut find = input();
        input_border(&mut find_border, &find, &colors);
        find.set_tooltip("Find in this document");
        find.set_trigger(CallbackTrigger::Changed);
        let find_generation = Rc::new(Cell::new(0));
        let generation = find_generation.clone();
        find.set_callback(move |_| sender.send(Message::FindChanged(generation.get())));
        let context_colors = colors.clone();
        find.handle(move |widget, event| {
            if popup::field(widget, event, &context_colors) {
                return true;
            }
            redraw_on_focus(widget, event);
            if event == Event::KeyDown && matches!(app::event_key(), Key::Enter | Key::KPEnter) {
                sender.send(Message::Do(if app::is_event_shift() {
                    Action::PreviousMatch
                } else {
                    Action::NextMatch
                }));
                true
            } else {
                false
            }
        });
        let mut replace_border = Frame::new(0, 0, 0, 0, None);
        let mut replace = input();
        input_border(&mut replace_border, &replace, &colors);
        replace.set_tooltip("Replacement text");
        replace.set_trigger(CallbackTrigger::Changed);
        let generation = find_generation.clone();
        replace.set_callback(move |_| sender.send(Message::ReplacementChanged(generation.get())));
        let context_colors = colors.clone();
        replace.handle(move |widget, event| {
            if popup::field(widget, event, &context_colors) {
                return true;
            }
            redraw_on_focus(widget, event);
            if event == Event::KeyDown && matches!(app::event_key(), Key::Enter | Key::KPEnter) {
                sender.send(Message::Do(Action::ReplaceOne));
                true
            } else {
                false
            }
        });
        let find_count = label("");
        let find_previous = action_button(
            "",
            Some(Control::Up),
            ButtonLook::Quiet,
            Action::PreviousMatch,
            sender,
            &colors,
        );
        let find_next = action_button(
            "",
            Some(Control::Down),
            ButtonLook::Quiet,
            Action::NextMatch,
            sender,
            &colors,
        );
        let find_case = action_button(
            "",
            Some(Control::Case),
            ButtonLook::Quiet,
            Action::MatchCase,
            sender,
            &colors,
        );
        let find_regex = action_button(
            "",
            Some(Control::Regex),
            ButtonLook::Quiet,
            Action::Regex,
            sender,
            &colors,
        );
        let find_close = action_button(
            "",
            Some(Control::Close),
            ButtonLook::Quiet,
            Action::HideFind,
            sender,
            &colors,
        );
        let replace_one = action_button(
            "Replace",
            None,
            ButtonLook::Outline,
            Action::ReplaceOne,
            sender,
            &colors,
        );
        let replace_all = action_button(
            "Replace All",
            None,
            ButtonLook::Primary,
            Action::ReplaceAll,
            sender,
            &colors,
        );
        find_group.end();
        find_group.hide();

        let document_bar = panel(&colors, false, false);
        let locations = [
            (Control::Back, Action::Back),
            (Control::Forward, Action::Forward),
        ]
        .map(|(icon, action)| {
            let mut button =
                action_button("", Some(icon), ButtonLook::Quiet, action, sender, &colors);
            button.deactivate();
            button
        });
        let document_path = breadcrumbs::Bar::new(sender, &colors);
        let mut edit_table = action_button(
            "Edit in Table",
            Some(Control::Table),
            ButtonLook::Quiet,
            Action::Table,
            sender,
            &colors,
        );
        edit_table
            .set_tooltip(&Action::Table.tooltip("Edit CSV or TSV as a table", initial_profile));
        edit_table.hide();
        let large_label = label("");
        let large_buttons = [
            ("", Action::LargePrevious),
            ("", Action::LargeNext),
            ("Go to Byte", Action::LargeJump),
            ("End", Action::LargeEnd),
            ("Reload", Action::LargeReload),
            ("Edit Entire File", Action::EditLargeFile),
            ("Edit Page", Action::EditLargePage),
        ]
        .into_iter()
        .map(|(label, action)| {
            let look = if matches!(action, Action::EditLargeFile | Action::EditLargePage) {
                ButtonLook::Outline
            } else {
                ButtonLook::Quiet
            };
            action_button(
                label,
                Some(action_icon(action)),
                look,
                action,
                sender,
                &colors,
            )
        })
        .collect();

        let review_bar = review::Bar::new(&colors, sender);
        let inspector = inspector::Panel::new(&colors, sender);
        let pane_headers =
            [false, true].map(|right| split_header::Header::new(right, sender, &colors));
        let other_folds = Rc::new(RefCell::new(crate::editor::FoldDisplay::default()));
        let other_read_only = Rc::new(Cell::new(false));
        let other_multi = Rc::new(RefCell::new(Vec::new()));
        let typing = editor_widget::Typing::default();
        let match_end = Rc::new(Cell::new(None));
        let indents = Rc::new([Cell::default(), Cell::default()]);
        let input_targets = editor_widget::InputTargets::default();
        let clips = Rc::new(crate::clipboard::History::default());
        let editor_options = editor_widget::RenderOptions {
            clips: clips.clone(),
            active_pane: pane_headers[0].active.clone(),
            input_targets: input_targets.clone(),
            indents: indents.clone(),
            typing: typing.clone(),
            match_end: match_end.clone(),
            profile: profile.clone(),
            colors: colors.clone(),
            read_only: read_only.clone(),
            multi: multi.clone(),
            editing_options: editing_options.clone(),
            display_marks: display_marks.clone(),
            line_spacing: line_spacing.clone(),
            folds: folds.clone(),
        };
        let editor = editor_widget::editor_widget(sender, editor_options.clone(), false);
        let mut other_editor = editor_widget::editor_widget(
            sender,
            editor_widget::RenderOptions {
                active_pane: pane_headers[1].active.clone(),
                folds: other_folds.clone(),
                read_only: other_read_only.clone(),
                multi: other_multi.clone(),
                ..editor_options
            },
            true,
        );
        other_editor.hide();
        let split_sizing = pane_size::Sizing::new(sender, None, SPLIT_RAIL);
        let mut split_divider = split_sizing.grip(&colors);
        split_divider.hide();

        let project = project::Project::new(sender, &colors, profile.clone());
        let minimap = minimap::Minimap::new(sender, &colors);
        window.remove(&find_group);
        window.add(&find_group);
        let footer = panel(&transitions.chrome, true, true);
        // The position changes with every keystroke. A transparent label
        // asks FLTK to repaint its parent along with the dirty editor, which
        // also forces the other split pane to recalculate every visible row.
        let mut status = label("Ln 1, Col 1");
        status.set_frame(FrameType::FlatBox);
        status.set_align(Align::Right | Align::Inside | Align::Clip);
        let mut notice = label("");
        notice.set_label_type(fltk::enums::LabelType::None);
        let notice_palette = transitions.chrome.clone();
        let footer_hint = Rc::new(Cell::new(None::<footer::Hint>));
        let hint = footer_hint.clone();
        notice.draw(move |frame| {
            d::set_draw_color(notice_palette.get().chrome);
            d::draw_rectf(frame.x(), frame.y(), frame.w(), frame.h());
            let mut label = frame.label();
            if label != NO_RECOVERY_NOTICE
                && let Some(help) = hint.get()
            {
                label = help.label().to_owned();
            }
            if label.is_empty() || frame.w() < 16 {
                return;
            }
            d::set_font(frame.label_font(), frame.label_size());
            d::set_draw_color(frame.label_color());
            let width = frame.w() - 2;
            let text = if label == NO_RECOVERY_NOTICE && d::width(&label) > f64::from(width) {
                "No recovery"
            } else {
                &label
            };
            d::draw_text2(
                &title_prefix(text, width),
                frame.x(),
                frame.y(),
                frame.w(),
                frame.h(),
                frame.align(),
            );
        });
        let mut update_notice = appearance::button(
            "Update available",
            Some(Control::Reload),
            ButtonLook::Quiet,
            &colors,
        );
        update_notice.set_tooltip("Review available AirEdit update");
        update_notice.set_callback(move |_| sender.send(Message::ReviewUpdate));
        update_notice.hide();
        let mut indent_status = action_button(
            "Auto: 4",
            None,
            ButtonLook::Quiet,
            Action::SelectIndentation,
            sender,
            &colors,
        );
        footer::control(&mut indent_status, &colors, &footer_hint, &notice, false);
        let mut wrap_status = action_button(
            "Word wrap off",
            Some(Control::Wrap),
            ButtonLook::Quiet,
            Action::ToggleWrap,
            sender,
            &colors,
        );
        footer::control(&mut wrap_status, &colors, &footer_hint, &notice, true);
        wrap_status.hide();
        let encoding = action_button(
            "UTF-8",
            None,
            ButtonLook::Quiet,
            Action::SelectEncoding,
            sender,
            &colors,
        );
        let eol = action_button(
            "LF",
            None,
            ButtonLook::Quiet,
            Action::SelectLineEnding,
            sender,
            &colors,
        );
        let mut language = action_button(
            "Plain Text",
            None,
            ButtonLook::Menu,
            Action::SelectLanguage,
            sender,
            &colors,
        );
        let language_icon = Rc::new(Cell::new(FileIcon::default()));
        let glyph = language_icon.clone();
        let palette = colors.clone();
        language.draw(move |widget| {
            let p = palette.get();
            let (x, y, w, h) = (widget.x(), widget.y(), widget.w(), widget.h());
            let tint = if appearance::hovered(widget) {
                p.focus
            } else {
                p.chrome
            };
            let label = widget.label();
            if appearance::hovered(widget) || appearance::focused(widget) {
                d::set_draw_color(tint);
                appearance::fill_rounded(x, y, w, h, 5);
            }
            if appearance::focused(widget) {
                d::set_draw_color(p.accent);
                d::draw_rounded_rect(x, y, w, h, 5);
            }
            glyph
                .get()
                .draw((x + 14, y + h / 2), Size::Compact, p.theme, tint);
            d::set_font(Font::Helvetica, 13);
            d::set_draw_color(if widget.active() { p.ink } else { p.muted });
            d::draw_text2(
                &compact_name(&label, f64::from(w - 44), d::width),
                x + 26,
                y,
                w - 44,
                h,
                Align::Left | Align::Inside | Align::Clip,
            );
            Control::Down.draw(
                (x + w - 11, y + h / 2),
                Size::Compact,
                p.theme,
                p.muted,
                false,
            );
        });
        let theme = action_button(
            "",
            Some(Control::Appearance),
            ButtonLook::Quiet,
            Action::SelectTheme,
            sender,
            &colors,
        );

        let mut branch = action_button(
            "Git",
            Some(Control::Branch),
            ButtonLook::Menu,
            Action::GitHistory,
            sender,
            &colors,
        );
        branch.hide();
        let settings_open = Rc::new(Cell::new(false));
        // Hide raw source behind the masked inspector even during partial editor redraws.
        let mut source_cover = Frame::default();
        let shield_colors = colors.clone();
        source_cover.draw(move |w| {
            d::set_draw_color(shield_colors.get().chrome);
            d::draw_rectf(w.x(), w.y(), w.w(), w.h());
        });
        source_cover.handle(move |_, event| {
            if event == Event::Push {
                sender.send(Message::PaletteClose);
                true
            } else {
                matches!(event, Event::MouseWheel | Event::Drag | Event::Released)
            }
        });
        source_cover.hide();
        let mut palette_group = Group::new(0, 0, 0, 0, None);
        let mut palette_background = Frame::new(0, 0, 0, 0, None);
        let drawn_colors = colors.clone();
        let nested = settings_open.clone();
        palette_background.draw(move |widget| {
            let p = drawn_colors.get();
            let (x, y, w, h) = (widget.x(), widget.y(), widget.w(), widget.h());
            d::set_draw_color(p.paper);
            if nested.get() {
                d::draw_rectf(x, y, w, h);
            } else {
                d::set_draw_color(Color::color_average(p.line, p.muted, 0.75));
                appearance::fill_rounded(x, y, w, h, 10);
                d::set_draw_color(p.paper);
                appearance::fill_rounded(x + 1, y + 1, w - 2, h - 2, 9);
            }
            d::set_draw_color(p.line);
            d::draw_line(x + 14, y + h - 35, x + w - 14, y + h - 35);
        });
        let mut palette_back =
            appearance::button("", Some(Control::Back), ButtonLook::Quiet, &colors);
        name_icon_button(
            &mut palette_back,
            "Back to Appearance",
            "Back to Appearance (Esc)",
        );
        palette_back.set_callback(move |_| sender.send(Message::PaletteClose));
        palette_back.hide();
        let mut palette_title = label("");
        palette_title.set_label_font(Font::HelveticaBold);
        let colors_title = colors.clone();
        palette_title.set_label_type(fltk::enums::LabelType::None);
        palette_title.draw(move |frame| {
            let p = colors_title.get();
            if let Some(style) = picker::Panel::from_title(&frame.label()) {
                style.caption(frame, p);
            } else {
                d::set_font(Font::HelveticaBold, 13);
                d::set_draw_color(p.ink);
                d::draw_text2(
                    &frame.label(),
                    frame.x(),
                    frame.y(),
                    frame.w(),
                    frame.h(),
                    frame.align(),
                );
            }
        });
        let mut palette_input_border = Frame::new(0, 0, 0, 0, None);
        let mut palette_input = input();
        input_border(&mut palette_input_border, &palette_input, &colors);
        let mut palette_search = Frame::new(0, 0, 0, 0, None);
        let search_colors = colors.clone();
        palette_search.draw(move |widget| {
            let p = search_colors.get();
            Control::Search.draw(
                (widget.x() + widget.w() / 2, widget.y() + widget.h() / 2),
                Size::Standard,
                p.theme,
                p.muted,
                false,
            );
        });
        palette_input.set_trigger(CallbackTrigger::Changed);
        palette_input.set_callback(move |_| sender.send(Message::PaletteChanged));
        palette_input.set_tooltip("Search files or commands");
        palette_input.super_handle_first(false);
        let context_colors = colors.clone();
        let picker_title = palette_title.clone();
        palette_input.handle(move |widget, event| {
            if popup::field(widget, event, &context_colors) {
                return true;
            }
            if event == Event::KeyDown
                && matches!(app::event_key(), Key::Left | Key::Right)
                && widget.has_focus()
                && widget.value().is_empty()
                && app::compose_state() == 0
                && !app::event_state().intersects(
                    fltk::enums::Shortcut::Shift
                        | fltk::enums::Shortcut::Alt
                        | fltk::enums::Shortcut::Ctrl
                        | fltk::enums::Shortcut::Meta,
                )
                && picker_title.label().starts_with("JSON changes")
            {
                sender.send(Message::JsonBranch(app::event_key() == Key::Right));
                return true;
            }
            redraw_on_focus(widget, event);
            if event == Event::KeyDown
                && let Some(message) = palette_navigation()
            {
                sender.send(message);
                true
            } else {
                false
            }
        });
        let mut palette_rows = Table::new(0, 0, 0, 0, None);
        palette_rows.end();
        palette_rows.set_cols(1);
        palette_rows.set_scrollbar_size(9);
        let data = row_data.clone();
        let selected = row_selected.clone();
        let hovered_row = Rc::new(Cell::new(None::<i32>));
        let hovered = hovered_row.clone();
        let palette_hover = hovered_row.clone();
        let row_colors = colors.clone();
        appearance::table_cells(
            &mut palette_rows,
            move |_, context, index, _, x, y, w, h| {
                if context != TableContext::Cell {
                    return;
                }
                let p = row_colors.get();
                let data = data.borrow();
                let Some(data) = data.get(index as usize) else {
                    return;
                };
                let selected = selected.get() == index as usize;
                let hovered = hovered.get() == Some(index);
                d::set_draw_color(p.paper);
                d::draw_rectf(x, y, w, h);
                if selected || hovered {
                    d::set_draw_color(if selected { p.focus } else { p.chrome });
                    appearance::fill_rounded(x + 2, y + 1, w - 4, h - 2, 5);
                }
                let inset = if let Some(glyph) = data.icon {
                    glyph.draw(
                        (x + 17, y + h / 2),
                        match &data.sample {
                            Some(Sample::Theme(preview)) => preview.theme,
                            _ => p.theme,
                        },
                        if selected { p.accent } else { p.muted },
                        if selected {
                            p.focus
                        } else if hovered {
                            p.chrome
                        } else {
                            p.paper
                        },
                    );
                    34
                } else {
                    12
                };
                if picker::inspector_row(data, (x, y, w, h), p, selected) {
                    return;
                }
                let shortcut = draw_shortcut(data.shortcut, x + w - 14, y + h / 2, p);
                // Reserve independent columns even when a row has both a source
                // label and a key equivalent (e.g. Search Everywhere commands).
                let end = w - 14 - if shortcut > 0 { shortcut + 10 } else { 0 };
                d::set_font(Font::Helvetica, 12);
                let detail_width = if data.detail.is_empty() {
                    0
                } else {
                    (d::width(&data.detail).ceil() as i32 + 2)
                        .min((end - inset) * 2 / 5)
                        .max(0)
                };
                let title_width = end
                    - if detail_width > 0 {
                        detail_width + 10
                    } else {
                        0
                    };
                let title_width = if let Some(Sample::Theme(preview)) = &data.sample {
                    let start = x + w / 2;
                    d::set_draw_color(p.line);
                    appearance::fill_rounded(start, y + 4, 132, 24, 5);
                    d::set_draw_color(preview.paper);
                    appearance::fill_rounded(start + 1, y + 5, 130, 22, 4);
                    d::set_font(EDITOR_FONT, 13);
                    d::push_clip(start + 6, y, 122, h);
                    for (i, color) in [preview.accent, preview.selection, preview.find]
                        .into_iter()
                        .enumerate()
                    {
                        d::set_draw_color(color);
                        appearance::fill_rounded(start + 91 + i as i32 * 12, y + 11, 9, 9, 3);
                    }
                    // Leave a gap before the swatches even with a wide editor font.
                    d::push_clip(start + 6, y, 82, h);
                    let mut left = start + 8;
                    for (part, ink) in [
                        ("let ", preview.syntax[1]),
                        ("n=", preview.ink),
                        ("42;", preview.syntax[5]),
                    ] {
                        d::set_draw_color(ink);
                        d::draw_text(part, left, y + (h + d::height()) / 2 - d::descent());
                        left += d::width(part).round() as i32;
                    }
                    d::pop_clip();
                    d::pop_clip();
                    w / 2 - 8
                } else if let Some(Sample::Font(face)) = data.sample {
                    // Never change an editor font slot while browsing. Draw only
                    // visible examples, using the toolkit's installed faces.
                    let sample_x = w / 2;
                    d::set_font(face, 15);
                    d::set_draw_color(p.ink);
                    d::draw_text2(
                        "Aa  0O  1Il  =>  {}",
                        x + sample_x,
                        y,
                        (title_width - sample_x).max(0),
                        h,
                        Align::Inside | Align::Left | Align::Clip,
                    );
                    sample_x - 8
                } else {
                    title_width
                };
                d::set_font(Font::Helvetica, 14);
                let width = (title_width - inset).max(0);
                let title = if let Some(Sample::Match(span)) = &data.sample {
                    search_title(&data.title, span, (x + inset, y, width, h), p)
                } else {
                    title_prefix(&data.title, width)
                };
                d::set_draw_color(p.ink);
                d::draw_text2(
                    &title,
                    x + inset,
                    y,
                    title_width - inset,
                    h,
                    Align::Inside | Align::Left | Align::Clip,
                );
                d::set_draw_color(p.muted);
                d::set_font(Font::Helvetica, 12);
                if detail_width == 0 {
                    return;
                }
                d::draw_text2(
                    &path_tail(&data.detail, detail_width),
                    x + end - detail_width,
                    y,
                    detail_width,
                    h,
                    Align::Inside | Align::Right | Align::Clip,
                );
            },
        );
        palette_rows.super_handle_first(false);
        let mut palette_wheel = crate::motion::Steps::default();
        palette_rows.handle(move |rows, event| {
            if matches!(
                event,
                Event::Move | Event::Push | Event::Leave | Event::MouseWheel
            ) {
                let row = if matches!(event, Event::Move | Event::Push) {
                    rows.cursor2rowcol().and_then(|(context, index, _, _)| {
                        (context == TableContext::Cell && index >= 0).then_some(index)
                    })
                } else {
                    None
                };
                if hovered_row.replace(row) != row {
                    rows.redraw();
                }
                if event == Event::MouseWheel
                    && let Some((_, dy)) = crate::motion::precise_scroll_points()
                {
                    palette_wheel.scroll_pixels(&mut rows.scrollbar(), dy);
                    return true;
                }
                if event == Event::Push
                    && let Some(row) = row
                    && app::event_mouse_button() == app::MouseButton::Left
                {
                    sender.send(Message::PalettePick(row as usize));
                    return true;
                }
            }
            false
        });
        let palette_status = label("");
        let mut palette_progress = label("Reading files…");
        palette_progress.set_label_size(12);
        palette_progress.set_align(Align::Inside | Align::Right | Align::Clip);
        palette_progress.hide();
        let mut palette_footer = label(palette_hints());
        let footer_colors = colors.clone();
        let footer_title = palette_title.clone();
        palette_footer.draw(move |frame| {
            draw_palette_footer(frame, &footer_title.label(), footer_colors.get());
        });
        palette_group.end();
        palette_group.hide();
        window.end();
        let settings_surface = Rc::new(RefCell::new(None::<Group>));
        let floating_settings = settings_surface.clone();
        let lens_surface = Rc::new(RefCell::new(None::<(u64, Group)>));
        let painted_lens = lens_surface.clone();
        let escape_lens = lens_surface.clone();
        let mut floating_find = find_group.clone();
        let mut floating_cover = source_cover.clone();
        let mut floating_palette = palette_group.clone();
        fltk::misc::Tooltip::disable();
        let hints = Rc::new(hints::Hints::default());
        let draw_hints = hints.clone();
        let hint_palette = colors.clone();
        let event_hints = hints.clone();
        let painted = tab_strip_motion.painted.clone();
        window.draw(move |window| {
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            crate::editor::visual_qa::native::note_paint();
            // A full paint already draws all layers in order. A child-only
            // update can put editor text over an undamaged overlay. Restore
            // the visible overlays in their stacking order in that case.
            if window.damage_type() == fltk::enums::Damage::Child {
                if let Some((_, lens)) = painted_lens.borrow_mut().as_mut() {
                    window.draw_child(lens);
                }
                if let Some(settings) = floating_settings.borrow_mut().as_mut() {
                    window.draw_child(settings);
                } else if floating_find.visible() {
                    window.draw_child(&mut floating_find);
                }
                if floating_cover.visible() {
                    window.draw_child(&mut floating_cover);
                }
                if floating_palette.visible() {
                    window.draw_child(&mut floating_palette);
                }
            }
            draw_hints.draw(hint_palette.get());
            if !painted.replace(true) {
                crate::startup_mark("first frame");
            }
        });

        let shortcut_profile = profile.clone();
        let shortcut_find = find_shown.clone();
        let filter_field = project.filter_input();
        let files_tree = project.tree_input();
        let create_field = project.name.field.clone();
        let shortcut_palette = palette_shown.clone();
        let shortcut_group = palette_group.clone();
        let mut picker_back = palette_back.clone();
        let mut picker_field = palette_input.clone();
        window.super_handle_first(false);
        let modal = settings_open.clone();
        let writing = Rc::new(Cell::new(false));
        let capturing = Rc::new(Cell::new(false));
        let escape_capture = capturing.clone();
        let escape_writing = writing.clone();
        let strip = tab_view.clone();
        let zoom_area = Rc::new(Cell::new((0, 0, 0, 0)));
        let document_area = zoom_area.clone();
        let mut zoom_wheel = crate::motion::Steps::default();
        let mut tab_wheel = tab_scroll::Gesture::default();
        let mut focus_before_hide = None;
        let mut tab_hit: Option<(usize, bool)> = None;
        window.handle(move |window, event| {
            event_hints.handle(window, event);
            // Release ends one Ctrl+Tab gesture even if no commands arrive
            // between the key-up and the next shortcut.
            if (event == Event::KeyUp && matches!(app::event_key().bits(), 0xffe3 | 0xffe4))
                || matches!(event, Event::Hide | Event::Unfocus)
            {
                sender.send(Message::EndTabCycle);
            }
            // FLTK clears focus after delivering Hide. Preserve the exact
            // field or pane unless the user has since focused another widget.
            if event == Event::Hide {
                focus_before_hide = app::focus()
                    .filter(|widget| visible_in_window(widget, window))
                    .map(|widget| widget.as_base_widget());
            } else if event == Event::Show
                && let Some(mut widget) = focus_before_hide.take()
                && app::focus().is_none()
                && !widget.was_deleted()
                && widget.active_r()
                && visible_in_window(&widget, window)
            {
                let _ = widget.take_focus();
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if matches!(event, Event::Push | Event::Released | Event::Drag) {
                crate::editor::visual_qa::native::use_test_point();
            }
            if matches!(event, Event::Hide | Event::Unfocus | Event::Push) {
                tab_pointer.cancel(&strip);
            } else if matches!(event, Event::KeyDown | Event::Shortcut)
                && app::event_key() == Key::Escape
                && tab_pointer.cancel(&strip)
            {
                return true;
            }
            if modal.get() && shortcut_palette.get() {
                // Settings pickers share the searchable list. Keep text entry,
                // scrolling and cancellation in the active layer.
                if event == Event::Push && !app::event_inside_widget(&shortcut_group) {
                    sender.send(Message::PaletteClose);
                    return false;
                }
                if event == Event::MouseWheel && !app::event_inside_widget(&shortcut_group) {
                    return true;
                }
                if matches!(event, Event::KeyDown | Event::Shortcut) {
                    let key = app::event_key();
                    if key == Key::Tab {
                        appearance::record_input(event);
                        if picker_back.has_focus() {
                            let _ = picker_field.take_focus();
                        } else {
                            let _ = picker_back.take_focus();
                        }
                        return true;
                    }
                    if picker_back.has_focus() && matches!(key, Key::Enter | Key::KPEnter) {
                        sender.send(Message::PaletteClose);
                        return true;
                    }
                    if let Some(message) = palette_navigation() {
                        sender.send(message);
                        return true;
                    }
                }
                return false;
            }
            if modal.get() {
                if matches!(event, Event::KeyDown | Event::Shortcut) {
                    let command = actions::shortcut(shortcut_profile.get(), false);
                    if command == Some(Action::Find) {
                        sender.send(Message::SearchSettings);
                        return true;
                    }
                    if app::event_key() == Key::Escape
                        || matches!(command, Some(Action::Settings | Action::Close))
                    {
                        sender.send(Message::DismissSettings);
                        return true;
                    }
                    if let Some(action) = command {
                        if matches!(
                            action,
                            Action::Commands
                                | Action::FontIncrease
                                | Action::FontDecrease
                                | Action::FontReset
                                | Action::Quit
                        ) {
                            sender.send(Message::Do(action))
                        }
                        return true;
                    }
                    return !matches!(
                        app::event_key(),
                        Key::Tab
                            | Key::Enter
                            | Key::KPEnter
                            | Key::Up
                            | Key::Down
                            | Key::Left
                            | Key::Right
                            | Key::PageUp
                            | Key::PageDown
                            | Key::Home
                            | Key::End
                    ) && app::event_text() != " ";
                }
                return false;
            }
            if event == Event::MouseWheel && !shortcut_palette.get() {
                let (left, top, right, bottom) = document_area.get();
                let primary = if cfg!(target_os = "macos") {
                    app::is_event_command()
                } else {
                    app::is_event_ctrl()
                };
                if primary
                    && !app::is_event_shift()
                    && !app::is_event_alt()
                    && (left..right).contains(&app::event_x())
                    && (top..bottom).contains(&app::event_y())
                {
                    let delta = zoom_wheel.font_step(
                        app::event_dy_value(),
                        crate::motion::precise_scroll_points(),
                    );
                    if delta != 0 {
                        sender.send(Message::Do(if delta > 0 {
                            Action::FontIncrease
                        } else {
                            Action::FontDecrease
                        }));
                    }
                    return true;
                }
                zoom_wheel = Default::default();
            }
            if event == Event::MouseWheel
                && strip.visible()
                && !shortcut_palette.get()
                && app::event_inside_widget(&strip)
            {
                if let Some((dx, dy)) = crate::motion::precise_scroll_points() {
                    let points = tab_wheel.advance(dx, dy);
                    if points != 0 {
                        sender.send(Message::PanTabs(points));
                    }
                    return true;
                }
                let dx = app::event_dx_value();
                let dy = app::event_dy_value();
                let delta = if dx.abs() > dy.abs() { dx } else { dy };
                if delta != 0 {
                    sender.send(Message::ScrollTabs(delta.signum()));
                    return true;
                }
            }
            appearance::record_input(event);
            // A close target overlaps its parent tab. Resolve both in window
            // coordinates once, before FLTK sends separate child enter/leave
            // events. Never sample the last event coordinates during a paint.
            if matches!(
                event,
                Event::Move
                    | Event::Enter
                    | Event::Drag
                    | Event::Leave
                    | Event::Unfocus
                    | Event::Hide
                    | Event::Push
            ) {
                let over_strip = matches!(event, Event::Enter | Event::Move | Event::Drag)
                    && strip.visible()
                    && !shortcut_palette.get()
                    && app::event_inside_widget(&strip);
                let hit = if over_strip {
                    tab_hover_states
                        .iter()
                        .enumerate()
                        .find_map(|(i, (tab, _, close, _))| {
                            (tab.visible() && app::event_inside_widget(tab))
                                .then(|| (i, close.visible() && app::event_inside_widget(close)))
                        })
                } else {
                    None
                };
                if hit != tab_hit {
                    if let Some((old, _)) = tab_hit {
                        let (tab, state, _, close_hover) = &tab_hover_states[old];
                        if hit.is_none_or(|(i, _)| i != old) {
                            crate::motion::Hover::retarget(state, tab, false);
                            close_hover.set(false);
                        }
                    }
                    if let Some((i, over_close)) = hit {
                        let (tab, state, _, close_hover) = &tab_hover_states[i];
                        crate::motion::Hover::retarget(state, tab, true);
                        if close_hover.replace(over_close) != over_close {
                            appearance::redraw_region(tab, 0);
                        }
                    }
                    tab_hit = hit;
                }
            }
            if event == Event::Focus {
                sender.send(Message::ThemeRefresh);
                sender.send(Message::FilesChanged);
            }
            if shortcut_palette.get() {
                if event == Event::Push && !app::event_inside_widget(&shortcut_group) {
                    sender.send(Message::PaletteClose);
                    return true;
                }
                if matches!(event, Event::KeyDown | Event::Shortcut)
                    && let Some(message) = palette_navigation()
                {
                    sender.send(message);
                    return true;
                }
            }
            if event == Event::KeyDown
                && app::event_key() == Key::Escape
                && (filter_field.has_focus() || create_field.has_focus() || files_tree.has_focus())
            {
                // Let the sidebar clear its own query before a separate Find
                // panel, writing mode or quick capture handles Escape.
                return false;
            }
            if event == Event::KeyDown
                && app::event_key() == Key::Escape
                && let Some((token, _)) = escape_lens.borrow().as_ref()
            {
                sender.send(Message::Lens(
                    *token,
                    crate::workbench::lens::Event::Dismiss,
                ));
                return true;
            }
            if escape_capture.get()
                && !shortcut_find.get()
                && event == Event::KeyDown
                && app::event_key() == Key::Escape
            {
                sender.send(Message::EndCapture);
                return true;
            }
            if escape_writing.get()
                && !shortcut_find.get()
                && event == Event::KeyDown
                && app::event_key() == Key::Escape
            {
                sender.send(Message::Do(Action::Writing));
                return true;
            }
            if matches!(event, Event::KeyDown | Event::Shortcut)
                && let Some(action) = actions::shortcut(shortcut_profile.get(), shortcut_find.get())
            {
                sender.send(Message::Do(action));
                return true;
            }
            // Focused widgets and overlays get the initial KeyDown. FLTK
            // otherwise turns an unclaimed Escape shortcut into window close.
            event == Event::Shortcut && app::event_key() == Key::Escape
        });
        Self {
            window,
            editor,
            other_editor,
            typing,
            match_end,
            split_divider,
            split_sizing,
            transitions,
            minimap,
            line_spacing,
            split: false,
            right_pane: false,
            linked: true,
            pane_headers,
            indents,
            input_targets,
            clips,
            display_marks,
            folds,
            other_folds,
            find,
            replace,
            palette_input,
            colors,
            profile,
            editing_options,
            multi,
            read_only,
            other_read_only,
            other_multi,
            word_wrap: [false; 2],
            large_mode: false,
            page_only: false,
            tabs_background,
            footer,
            status,
            tool_status_width: None,
            private_tab: false,
            recovered: false,
            no_recovery: false,
            transfer_hint: None,
            fold_hint: None,
            notice,
            update_notice,
            chrome_buttons,
            quick_actions: false,
            toolbar_pins: 0,
            toolbar_order: default_order(),
            menus,
            project,
            dock_height: 0,
            workbench_active: false,
            zoom_area,
            hints,
            compact: false,
            tab_view,
            tab_height: TABS,
            indent_status,
            wrap_status,
            footer_hint,
            branch_name: String::new(),
            indent_rules: Some(Default::default()),
            slots,
            strip: tab_strip_motion,
            new_tab,
            switch_tab,
            encoding,
            eol,
            language,
            language_icon,
            theme,
            branch,
            document_bar,
            document_path,
            edit_table,
            delimited_document: false,
            locations,
            large_label,
            large_buttons,
            review_bar,
            inspector,
            find_group,
            find_background,
            find_sides,
            find_readonly,
            find_border,
            replace_border,
            find_label,
            replace_label,
            find_count,
            find_reserve: 0,
            find_docked: false,
            find_previous,
            find_next,
            find_case,
            find_regex,
            find_close,
            replace_one,
            replace_all,
            source_cover,
            palette_group,
            palette_back,
            settings_region: (0, 0, 0, 0),
            palette_background,
            palette_title,
            palette_search,
            palette_input_border,
            palette_footer,
            palette_entering: false,
            palette_status,
            palette_progress,
            palette_rows,
            palette_hover,
            row_data,
            row_selected,
            find_shown,
            find_generation,
            capturing,
            writing,
            settings_open,
            settings_surface,
            lens_space: false,
            lens_bounds: None,
            lens_surface,
            palette_shown,
            palette_focus: None,
            replace_shown: false,
            tabs: Vec::new(),
            tab_offset: 0,
            active_tab: 0,
            tab_scroll: tab_scroll::Scroll::default(),
            size: (0, 0),
        }
    }

    pub fn apply_theme(&mut self, p: Palette, label: &str) {
        self.transition_theme(p);
        let previous = self.colors.replace(p);
        appearance::install_border_box();
        for editor in [&mut self.editor, &mut self.other_editor] {
            editor.set_color(p.paper);
            editor.set_text_color(p.ink);
            editor.set_selection_color(p.selection);
            editor.set_cursor_color(p.accent);
            editor.set_linenumber_bgcolor(p.paper);
            editor.set_linenumber_fgcolor(p.muted);
            appearance::editor_scrollbars(editor, p.paper, p);
        }
        for input in [&mut self.find, &mut self.replace, &mut self.palette_input] {
            apply_input_theme(input, p);
        }
        for label in [
            &mut self.notice,
            &mut self.find_readonly,
            &mut self.find_label,
            &mut self.replace_label,
            &mut self.find_count,
            &mut self.palette_status,
            &mut self.palette_progress,
            &mut self.palette_footer,
            &mut self.document_path.field,
            &mut self.large_label,
        ] {
            label.set_label_color(p.muted);
        }
        self.status.set_label_color(p.ink);
        self.palette_title.set_label_color(p.ink);
        name_icon_button(&mut self.theme, "Theme", &format!("Theme: {label}"));
        self.status.set_color(self.transitions.chrome.get().chrome);
        self.window.set_color(p.paper);
        // show() installs the initial native appearance. Changing an accent
        // or importing new colors on the same base only affects our widgets.
        if previous.theme != p.theme {
            crate::theme::apply_window(&self.window, p.theme);
        }
        self.window.redraw();
    }

    pub fn set_editor_size(&mut self, size: i32) {
        for editor in [&mut self.editor, &mut self.other_editor] {
            editor.set_text_font(EDITOR_FONT);
            editor.set_linenumber_font(EDITOR_FONT);
            editor.set_text_size(size);
            editor.set_linenumber_size((size - 3).clamp(10, 22));
        }
    }

    pub fn set_editing_options(&self, auto_indent: bool, pair_brackets: bool) {
        self.editing_options.set((auto_indent, pair_brackets));
    }

    pub fn display_marks(&self) -> (bool, bool) {
        self.display_marks.get()
    }

    pub fn set_display_marks(&mut self, whitespace: bool, guides: bool) {
        self.display_marks.set((whitespace, guides));
        self.redraw_editor();
    }

    pub fn split(&self) -> bool {
        self.split
    }

    pub fn set_linked(&mut self, linked: bool) {
        self.linked = linked;
    }
    pub fn active_on_right(&self) -> bool {
        self.right_pane
    }

    pub fn set_pane_names(&mut self, active: PaneInfo, other: PaneInfo) {
        let (left, right) = if self.right_pane {
            (other, active)
        } else {
            (active, other)
        };
        for (header, file) in self.pane_headers.iter_mut().zip([left, right]) {
            header.set_file(file);
        }
    }

    pub fn set_split(&mut self, split: bool) {
        if !split && self.right_pane {
            // close_split has saved the document cursor and detached both
            // buffers. bind_active restores it after the widget swap.
            self.focus_pane(false);
        }
        if !split {
            self.split_sizing.cancel();
        }
        self.split = split;
        self.layout();
        self.window.redraw();
    }

    pub fn focus_pane(&mut self, right: bool) -> bool {
        if self.split && self.right_pane != right {
            self.match_end.take();
            self.right_pane = right;
            for (index, header) in self.pane_headers.iter_mut().enumerate() {
                header.set_active(index == right as usize);
            }
            std::mem::swap(&mut self.editor, &mut self.other_editor);
            std::mem::swap(&mut self.folds, &mut self.other_folds);
            std::mem::swap(&mut self.read_only, &mut self.other_read_only);
            std::mem::swap(&mut self.multi, &mut self.other_multi);
            self.word_wrap.swap(0, 1);
            true
        } else {
            false
        }
    }

    pub fn bind_input(&self, doc: &crate::document::Document) {
        let target = crate::editor::InputTarget::for_document(doc);
        if self.linked {
            self.input_targets[(!self.right_pane) as usize].replace(Some(target.clone()));
        }
        self.input_targets[self.right_pane as usize].replace(Some(target));
    }

    pub fn bind_buffer(&self, buffer: Option<&crate::buffer::Buffer>) {
        self.typing.take();
        self.match_end.take();
        self.indents[self.right_pane as usize].set(
            buffer
                .map(crate::buffer::Buffer::indent)
                .unwrap_or_default(),
        );
        crate::buffer::Buffer::attach(&self.editor, buffer);
        if self.linked {
            self.bind_other_pane(buffer);
        }
    }

    pub fn bind_other_pane(&self, buffer: Option<&crate::buffer::Buffer>) {
        self.indents[(!self.right_pane) as usize].set(
            buffer
                .map(crate::buffer::Buffer::indent)
                .unwrap_or_default(),
        );
        crate::buffer::Buffer::attach(&self.other_editor, buffer.filter(|_| self.split));
    }

    // Refresh a split's unfocused pane without changing the active input
    // target or making the other editor first responder.
    pub(crate) fn reload_other(&mut self, doc: &crate::document::Document) {
        debug_assert!(self.split && !self.linked);
        let paged = doc.large.is_some();
        self.other_multi.borrow_mut().clear();
        self.other_read_only.set(paged || doc.read_only);
        self.other_editor
            .set_linenumber_width(if paged { 16 } else { 72 });
        self.input_targets[(!self.right_pane) as usize]
            .replace(Some(crate::editor::InputTarget::for_document(doc)));
        self.bind_other_pane(Some(&doc.buffer));
        self.other_editor.set_insert_position(doc.cursor);
        if let Some((top, x)) = doc.viewport {
            self.other_editor.scroll(top, x);
        }
        self.other_editor.redraw();
    }

    pub fn bind_styles(
        &self,
        styles: &crate::buffer::Buffer,
        entries: &[fltk::text::StyleTableEntryExt],
    ) {
        styles.attach_styles(&self.editor, entries);
        if self.split && self.linked {
            styles.attach_styles(&self.other_editor, entries);
        }
    }

    pub(crate) fn set_other_folds(&self, display: crate::editor::FoldDisplay) {
        self.other_folds.replace(display);
    }

    pub fn set_folds(&mut self, display: crate::editor::FoldDisplay) {
        if self.linked {
            self.other_folds.replace(display.clone());
        }
        self.folds.replace(display);
        self.redraw_editor();
    }

    pub fn set_line_number_width(&mut self, width: i32) {
        self.editor.set_linenumber_width(width);
        if self.linked {
            self.other_editor.set_linenumber_width(width);
        }
    }

    pub fn set_pane_read_only(&self, read_only: bool) {
        self.read_only.set(read_only);
        if self.linked {
            self.other_read_only.set(read_only);
        }
    }

    pub fn update_shortcuts(&mut self) {
        let profile = self.profile.get();
        self.project.update_shortcuts(profile);
        self.inspector.update_shortcuts(profile);
        for slot in &mut self.slots {
            if slot.active.get() && slot.id.get().is_some() {
                slot.refresh_close_hint(profile);
            }
        }
        for (button, (label, action)) in self.chrome_buttons.iter_mut().zip(
            [
                ("Find", Action::Find),
                ("Project sidebar", Action::ToggleProject),
                ("Commands", Action::Commands),
                ("Settings", Action::Settings),
                ("Open file", Action::Open),
                ("Save", Action::Save),
                ("Undo", Action::Undo),
            ]
            .into_iter()
            .chain(PINNABLE.iter().copied()),
        ) {
            name_icon_button(button, label, &action.tooltip(label, profile));
        }
        for (button, label, action) in [
            (&mut self.new_tab, "New tab", Action::New),
            (&mut self.switch_tab, "Switch Tab", Action::Tabs),
            (&mut self.find_close, "Close Find", Action::HideFind),
            (
                &mut self.find_previous,
                "Previous match",
                Action::PreviousMatch,
            ),
            (&mut self.find_next, "Next match", Action::NextMatch),
        ] {
            name_icon_button(button, label, &action.tooltip(label, profile));
        }
        self.update_find_hints();
        self.document_path.update_hint(profile);
        self.edit_table
            .set_tooltip(&Action::Table.tooltip("Edit CSV or TSV as a table", profile));
        for (button, (label, action)) in self.locations.iter_mut().zip([
            ("Navigate Back", Action::Back),
            ("Navigate Forward", Action::Forward),
        ]) {
            name_icon_button(button, label, &action.tooltip(label, profile));
        }
        use crate::actions::shortcuts::{ENTER, SHIFT_ENTER};
        self.find.set_tooltip(&format!(
            "{ENTER} for next match, {SHIFT_ENTER} for previous"
        ));
        self.replace
            .set_tooltip(&format!("Replace current match ({ENTER})"));
        self.replace_one.set_tooltip(&format!(
            "Replace current match ({ENTER} in replacement field)"
        ));
        self.large_buttons[2].set_tooltip(&Action::GoToLine.tooltip("Go to Byte", profile));
        for (index, action, label) in [
            (0, Action::LargePrevious, "Previous page"),
            (1, Action::LargeNext, "Next page"),
            (3, Action::LargeEnd, "Go to the end of the file"),
            (4, Action::LargeReload, "Reload from disk"),
            (
                5,
                Action::EditLargeFile,
                "Load the complete file for editing and comparison, up to 128 MiB",
            ),
            (
                6,
                Action::EditLargePage,
                "Edit this page in a separate tab. Applying it needs space for a full copy on disk.",
            ),
        ] {
            let hint = action.tooltip(label, profile);
            if index < 2 {
                name_icon_button(&mut self.large_buttons[index], label, &hint);
            } else {
                self.large_buttons[index].set_tooltip(&hint);
            }
        }
    }

    pub fn tab_info(&self, index: usize, id: u64) -> Option<&TabInfo> {
        self.tabs.get(index).filter(|t| t.id == id)
    }

    // The strip always reserves space for the unsaved dot. Editing the
    // contents leaves tab widths and the set of watched paths unchanged.
    pub(crate) fn sync_tab_dirty(&mut self, index: usize, id: u64, dirty: bool) -> bool {
        let Some(tab) = self.tabs.get_mut(index).filter(|t| t.id == id) else {
            return false;
        };
        if tab.dirty != dirty {
            tab.dirty = dirty;
            if let Some(slot) = self.slots.iter_mut().find(|s| s.id.get() == Some(id)) {
                slot.update_marker(dirty);
                slot.refresh_close_hint(self.profile.get());
            }
        }
        true
    }

    pub fn set_tabs(&mut self, tabs: Vec<TabInfo>, active: usize) {
        self.tab_scroll.measure(&self.tabs, &tabs);
        if self.active_tab != active
            || self.tabs.len() != tabs.len()
            || self.tabs.get(active).map(|t| t.id) != tabs.get(active).map(|t| t.id)
        {
            let adjacent = self.active_tab.abs_diff(active) == 1
                && self.tabs.len() == tabs.len()
                && self.tabs.get(active).map(|t| t.id) == tabs.get(active).map(|t| t.id)
                && self.strip.painted.get()
                && self.window.shown();
            self.tab_scroll.select(
                active,
                adjacent && !crate::motion::reduced(),
                std::time::Instant::now(),
            );
        }
        self.strip
            .pointer
            .last_tab
            .set(tabs.last().map(|tab| tab.id));
        self.tabs = tabs;
        self.active_tab = active;
        let width = self.window.w();
        self.layout_tabs(width, self.project.inset(width));
    }

    fn layout_tabs(&mut self, width: i32, inset: i32) {
        let show = !self.writing.get();
        set_visible(&mut self.tabs_background, show);
        set_visible(&mut self.tab_view, show);
        let size = if self.compact { 27 } else { 32 };
        let narrow = width < 710 || width - inset < 570;
        let y = ((if self.compact { COMPACT_TABS } else { TABS }) - size) / 2;
        let left = self
            .menus
            .place(inset + 4, width - 6, size, y, show, narrow);
        set_visible(&mut self.new_tab, show && !narrow);
        let extra = self.quick_actions && width - inset >= 846;
        let caption = !cfg!(target_os = "macos") && !self.compact && width - inset >= 1070;
        let step = size + 2;
        let caption_width = if caption { 86 } else { 0 };
        let pins = visible_pins(
            self.toolbar_pins,
            (width - inset - 846 - caption_width) / step,
        );
        for (index, button) in self.chrome_buttons.iter_mut().enumerate() {
            let pinned = index >= 7 && pins & (1 << (index - 7)) != 0;
            set_visible(
                button,
                show && (index == 0
                    || (!narrow && (index < 4 || (extra && (index < 7 || pinned))))),
            );
        }
        if !show {
            self.tab_height = 0;
            self.strip.pointer.cancel(&self.tab_view);
            self.strip.clear();
            self.tab_scroll.follow_active();
            self.switch_tab.hide();
            for slot in &mut self.slots {
                slot.body.hide();
                slot.close.hide();
            }
            return;
        }
        self.tab_height = if self.compact { COMPACT_TABS } else { TABS };

        let tools = width
            - 6
            - step
                * if narrow {
                    2
                } else if extra {
                    8 + pins.count_ones() as i32
                } else {
                    5
                }
            - caption_width;
        let available = (tools - left - 12).max(1);
        let view = self.tab_scroll.layout(available, self.active_tab);
        self.tab_offset = view.first;
        set_visible(&mut self.switch_tab, view.overflow);
        if view.overflow {
            self.switch_tab
                .resize(tools - TAB_SWITCHER, (self.tab_height - 27) / 2, 27, 27);
        }
        self.tabs_background
            .resize(inset, 0, width - inset, self.tab_height);
        self.tab_view
            .resize(left + 4, 0, view.width, self.tab_height);
        let mut goal =
            tab_motion::Layout::new(width, left, self.tab_scroll.position(), self.tab_height);
        let mut next_x = left + 4 - view.partial;
        for (column, slot) in self.slots.iter_mut().enumerate() {
            let index = self.tab_offset + column;
            let tab = self.tabs.get(index).filter(|_| column < view.count);
            let Some(tab) = tab else {
                slot.id.set(None);
                slot.close_hover.set(false);
                continue;
            };
            let x = next_x;
            let width = view.widths[column];
            next_x += width;
            goal.add(column, tab.id, x, width, index == self.active_tab);
            let changed = slot.id.get() != Some(tab.id)
                || slot.difference.get() != tab.difference
                || slot.tooltip != tab.tooltip
                || slot.body.label() != tab.label
                || slot.dirty.get() != tab.dirty
                || slot.pinned.get() != tab.pinned
                || slot.icon.get() != tab.icon;
            let active = index == self.active_tab;
            let active_changed = slot.active.replace(active) != active;
            if active_changed {
                slot.body.redraw();
            }
            if changed {
                if slot.id.replace(Some(tab.id)) != Some(tab.id) {
                    slot.close_hover.set(false);
                    crate::motion::Hover::retarget(&slot.hover, &slot.body, false);
                }
                slot.difference.set(tab.difference);
                slot.body.set_label(&tab.label);
                slot.tooltip.clone_from(&tab.tooltip);
                slot.update_marker(tab.dirty);
                slot.icon.set(tab.icon);
                slot.pinned.set(tab.pinned);
            }
            if changed || active_changed {
                slot.refresh_close_hint(self.profile.get());
            }
        }
        self.position_tabs(goal);
        self.new_tab.resize(tools, y, size, size);
        let mut button_x = tools + if narrow { 0 } else { step };
        for &index in &self.toolbar_order {
            let button = &mut self.chrome_buttons[index];
            if !button.visible() {
                continue;
            }
            let width = size + if index == 2 { caption_width } else { 0 };
            button.resize(button_x, y, width, size);
            button_x += width + 2;
        }
    }

    pub fn resized(&self) -> bool {
        let (w, h) = (self.window.w(), self.window.h());
        w > 0 && h > 0 && self.size != (w, h)
    }

    pub fn set_line_spacing(&self, spacing: i32) {
        self.line_spacing.set(spacing);
    }

    pub fn set_minimap(&mut self, enabled: bool) {
        self.minimap.enabled = enabled;
        if !enabled {
            self.minimap.update(None);
            self.layout();
            self.window.redraw();
        }
    }

    pub fn minimap_outline(&mut self, next: Option<(u64, u64, Outline)>) {
        let available = next.is_some();
        let changed = self.minimap.ready() != available;
        if !changed && !available {
            return;
        }
        self.minimap.update(next);
        if changed {
            self.layout();
            self.window.redraw();
        }
    }
    pub fn minimap_cursor(&mut self, line: i32) {
        if self.minimap.ready() {
            self.minimap.cursor(line);
        }
    }

    pub fn set_density(&mut self, compact: bool) {
        self.compact = compact;
        self.layout();
    }

    pub fn set_branch(&mut self, branch: Option<&str>) {
        let name = branch.unwrap_or_default();
        if self.branch_name == name {
            return;
        }
        self.branch_name = name.to_owned();
        self.branch
            .set_tooltip(&format!("Open Git History · {name}"));
        set_visible(&mut self.branch, !name.is_empty());
        self.layout_footer(self.window.w(), self.footer.y());
        appearance::redraw_region(&self.footer, 0);
    }

    pub fn mount_settings(&mut self, group: &Group) {
        // Keep Find below Settings and the active picker above Settings for
        // both hit testing and drawing, including after a pane has been added.
        self.window
            .insert(group, self.window.find(&self.palette_group));
        self.settings_surface.replace(Some(group.clone()));
    }

    pub(crate) fn unmount_settings(&self) {
        self.settings_surface.take();
        self.settings_open.set(false);
    }

    pub fn set_settings_region(&mut self, region: (i32, i32, i32, i32)) {
        if self.settings_region != region {
            self.settings_region = region;
            if self.settings_open.get() && self.palette_shown.get() {
                self.layout_palette();
            }
        }
    }

    pub fn mount_page(&mut self, group: &Group) {
        self.window
            .insert(group, self.window.find(&self.find_group));
    }

    pub fn set_workbench_active(&mut self, active: bool) {
        if self.workbench_active != active {
            self.workbench_active = active;
            self.layout();
        }
    }

    fn workbench_top(&self) -> i32 {
        self.tab_height
            + if self.find_open() && self.workbench_active {
                if self.replace_shown { 77 } else { 46 }
            } else {
                0
            }
    }

    pub fn workbench_bounds(&self) -> (i32, i32, i32, i32) {
        let inset = self.project.inset(self.window.w());
        let top = self.workbench_top();
        (
            inset,
            top,
            self.window.w() - inset,
            self.window.h() - top - FOOTER - self.dock_height(),
        )
    }

    pub(crate) fn project_target(&self) -> Option<fltk::widget::Widget> {
        self.project.target()
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn focused_file(&self) -> Option<(usize, String)> {
        self.project.focused_file()
    }

    pub(crate) fn editor_at(&self, right: bool) -> &TextEditor {
        if right == self.right_pane {
            &self.editor
        } else {
            &self.other_editor
        }
    }

    pub(crate) fn filter_project(&mut self, event: FilterEvent) {
        self.project.filter_event(event);
    }

    pub(crate) fn focus_file_filter(&mut self) {
        self.project.focus_filter();
    }

    pub fn project_open(&self) -> bool {
        self.project.visible
    }

    pub fn set_project_open(&mut self, open: bool) {
        if self.project.toggle(open, self.strip.painted.get()) {
            self.layout();
            self.window.redraw();
        }
    }

    pub fn project_frame(&mut self) {
        let project = self.project.advance(self.window.w());
        let moved = self.inspector.advance(&self.project);
        if project || moved {
            self.layout();
            self.window.redraw();
        }
    }

    pub(crate) fn qa_input(
        &self,
        right: bool,
        input: crate::editor::SmartInput,
    ) -> Result<(), String> {
        let target = self.input_targets[right as usize]
            .borrow()
            .clone()
            .ok_or("Missing input target")?;
        if !target.apply(&mut self.editor_at(right).clone(), &input)? {
            return Err("Split input target detached".into());
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub fn qa_footer_checks(&mut self) -> Result<(), String> {
        let branch = "feature/JI-351-shipments-and-tracking";
        self.set_branch(Some(branch));
        if self.branch.label() != branch || self.branch.x() + self.branch.w() > self.notice.x() {
            return Err(format!(
                "Branch clipped: {} at {}",
                self.branch.label(),
                self.branch.w()
            ));
        }
        let wide = self.branch.w();
        self.set_branch(Some("main"));
        if self.branch.w() >= wide {
            return Err("Branch did not shrink".into());
        }
        self.set_branch(Some(branch));
        if !self.indent_status.visible()
            || self.indent_status.tooltip().is_some_and(|s| !s.is_empty())
        {
            return Err("Auto is missing or has a native tooltip".into());
        }
        for _ in 0..12 {
            self.indent_status.handle_event(Event::Enter);
            self.indent_status.handle_event(Event::Leave);
        }
        let slot = self.slots.first().ok_or("No tab")?;
        let (x, y) = (slot.close.x() + 7, slot.close.y() + 7);
        for _ in 0..12 {
            crate::editor::visual_qa::native::hover_over(&self.window, x, y);
            if !slot.close_hover.get() {
                return Err("Close hover missing".into());
            }
            crate::editor::visual_qa::native::hover_over(&self.window, x - 45, y);
            if slot.close_hover.get() {
                return Err("Stale close hover".into());
            }
        }
        crate::editor::visual_qa::native::hover_over(&self.window, x, y + 120);
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_table_button(&self) -> Result<(i32, i32), String> {
        let b = &self.edit_table;
        if !b.visible()
            || b.x() < self.document_path.field.x() + self.document_path.field.w()
            || b.x() + b.w() > self.window.w()
        {
            return Err("Table action is missing or overlaps the path.".into());
        }
        Ok((b.x() + b.w() / 2, b.y() + b.h() / 2))
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub fn qa_wrap(&self, on: bool) -> Result<(i32, i32), String> {
        let b = &self.wrap_status;
        if !b.visible()
            || b.value() != on
            || b.w() < 20
            || b.x() + b.w() > self.encoding.x()
            || self.status.x() + self.status.w() > b.x()
        {
            return Err(format!(
                "Wrap visible={}, value={}, expected={on}, w={}",
                b.visible(),
                b.value(),
                b.w()
            ));
        }
        Ok((b.x() + b.w() / 2, b.y() + b.h() / 2))
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub fn qa_indent_button(&self) -> (i32, i32) {
        let b = &self.indent_status;
        (b.x() + b.w() / 2, b.y() + b.h() / 2)
    }

    pub fn qa_project_controls(&mut self) -> bool {
        self.project.qa_toggle_controls()
    }

    pub fn qa_scroll_project(&mut self) -> bool {
        self.project.qa_scroll_long_path()
    }

    pub fn qa_editor_is_visible(&self) -> bool {
        self.editor.visible() || self.other_editor.visible()
    }

    pub fn qa_language_icon(&self, row: usize, expected: FileIcon) -> bool {
        self.row_data
            .borrow()
            .get(row)
            .is_some_and(|row| row.icon == Some(PaletteIcon::File(expected)))
    }

    #[cfg(feature = "desktop-qa")]
    pub(crate) fn qa_picker_icons(&self, expected: &[Control]) -> Result<(), String> {
        let rows = self.row_data.borrow();
        for (i, &icon) in expected.iter().enumerate() {
            if rows.get(i).and_then(|row| row.icon) != Some(PaletteIcon::Control(icon)) {
                return Err(format!("Expected {icon:?} on picker row {}", i + 1));
            }
        }
        eprintln!("PASS picker icons {expected:?}");
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_path_point(&self, name: &str) -> Result<(i32, i32), String> {
        let bar = &self.document_path;
        if !bar.field.visible_r() || !bar.field.tooltip().is_some_and(|t| t.contains("⇧⌘J")) {
            return Err(format!(
                "Missing path or key hint {:?}",
                bar.field.tooltip()
            ));
        }
        bar.point(name)
            .ok_or_else(|| format!("Missing breadcrumb {name}"))
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_location_controls(&self) -> &[Button; 2] {
        &self.locations
    }

    pub fn qa_tab_button(&self, tab: usize) -> Option<Button> {
        let index = tab.checked_sub(self.tab_offset)?;
        self.slots
            .get(index)
            .filter(|slot| slot.close.visible())
            .map(|slot| slot.close.clone())
    }

    pub fn qa_show_tooltip(&mut self) {
        let close = &self.slots[0].close;
        self.hints.show(
            &mut self.window,
            close.as_base_widget(),
            close.x(),
            close.y() + close.h(),
        );
    }

    pub fn qa_hint_visible(&self) -> bool {
        self.hints.visible()
    }

    pub(crate) fn clear_project(&mut self) {
        self.project.clear_folder();
        self.set_project_open(false);
        self.set_branch(None);
    }

    pub fn begin_project_index(&mut self, root: &std::path::Path) {
        let shown = self.project.name.field.visible();
        self.project.begin_index(root);
        if shown {
            self.layout();
            self.window.redraw();
        }
    }

    pub fn index_project(&mut self, tree: ProjectTree) {
        if let Some(path) = self.project.load(tree) {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            self.notice(&format!("Created {file} · Hidden or excluded from Files"));
        }
    }

    pub fn select_project_path(&mut self, path: Option<&std::path::Path>) {
        self.project.select(path);
    }

    // The Replace preview needs its header, footer and one whole pair
    // of lines. In short windows let the two search scopes share space
    // instead of pushing the tool's last lines underneath the folder view.
    pub fn folder_fits(&self) -> bool {
        let minimum = if self.workbench_active {
            self.workbench_top() + FOOTER + 200
        } else {
            self.editor_minimum()
        };
        !self.find_open() || self.window.h() >= minimum + crate::folder_ui::MIN_PANEL_HEIGHT
    }

    // Preserve two lines of text and the horizontal scrollbar when Find
    // and Find in Files share the minimum window.
    fn editor_minimum(&self) -> i32 {
        if !self.find_docked {
            return if self.window.w() < 800 { 164 } else { 190 };
        }
        let header = if self.split {
            split_header::HEIGHT
        } else {
            PATH_BAR + if self.review_mode().is_some() { 38 } else { 0 }
        };
        self.tab_height + header + self.find_height() + 14 + 48 + FOOTER
    }

    pub fn dock_height(&self) -> i32 {
        if self.dock_height == 0 || !self.folder_fits() {
            return 0;
        }
        let limit = if self.workbench_active {
            (self.window.h() - self.workbench_top() - FOOTER - 216)
                .max(crate::folder_ui::MIN_PANEL_HEIGHT)
        } else {
            (self.window.h() - self.editor_minimum()).max(0)
        };
        self.dock_height.min(limit)
    }

    pub fn set_dock_height(&mut self, height: i32) {
        self.dock_height = height;
        self.layout();
    }

    pub fn layout(&mut self) {
        self.hints.clear(&mut self.window);
        let (width, height) = (self.window.w(), self.window.h());
        let window_width = width;
        self.size = (width, height);
        let footer_top = height - FOOTER;
        let inset = if self.writing.get() {
            0
        } else {
            self.project.inset(width)
        };
        self.layout_tabs(width, inset);
        let show_editor = !self.workbench_active;
        let show_split = show_editor && self.split;
        let show_large = show_editor && !self.split && self.large_mode;
        let document_find = show_editor && self.find_open() && !show_large;
        // Changing pane widths or line breaks can move a match before
        // the toolkit has recomputed the display coordinates.
        if document_find && (show_split || self.word_wrap[0]) {
            self.find_docked = true;
        }
        let bottom = footer_top - self.dock_height();
        self.project
            .place(self.tab_height, inset, bottom, width, self.colors.get());
        let width = self.place_inspector(inset, bottom);
        self.zoom_area.set((inset, self.tab_height, width, bottom));
        set_visible(&mut self.editor, show_editor);
        set_visible(&mut self.other_editor, show_split);
        set_visible(&mut self.split_divider, show_split);
        let show_path =
            !self.writing.get() && show_editor && !self.split && self.document_path.has_path();
        set_visible(&mut self.document_bar, show_path || show_large);
        let page_find = show_large && self.find_open();
        let inline = page_find && width - inset >= PAGE_FIND_ROOM;
        set_visible(
            &mut self.document_path.field,
            (show_path || show_large) && !inline,
        );
        let show_navigation = show_path && !show_large;
        let can_table = show_navigation && self.delimited_document;
        set_visible(&mut self.edit_table, can_table);
        for button in &mut self.locations {
            set_visible(button, show_navigation);
        }
        set_visible(&mut self.large_label, show_large);
        for (index, button) in self.large_buttons.iter_mut().enumerate() {
            let available = match index {
                5 => !self.page_only,
                6 => self.page_only,
                _ => true,
            };
            set_visible(button, show_large && available);
        }
        let doc_height = if show_split {
            split_header::HEIGHT
        } else if show_large {
            40
        } else if show_path {
            if self.compact { 24 } else { PATH_BAR }
        } else {
            0
        };
        let tabs_end = self.tab_height;
        if show_path || show_large {
            self.document_bar
                .resize(inset, tabs_end, width - inset, doc_height);
            let offset = if show_navigation {
                for (i, button) in self.locations.iter_mut().enumerate() {
                    button.resize(inset + 8 + 28 * i as i32, tabs_end + 1, 26, doc_height - 3);
                }
                73
            } else {
                14
            };
            let reserve = if show_large {
                612
            } else if can_table {
                self.edit_table
                    .resize(width - 132, tabs_end + 1, 124, doc_height - 3);
                140
            } else {
                10
            };
            self.document_path.field.resize(
                inset + offset,
                tabs_end,
                (width - inset - offset - reserve).max(1),
                doc_height - 1,
            );
        }
        if show_large {
            let start = (width - PAGE_TOOLS).max(inset + 5);
            let edit_width = if self.page_only { 98 } else { 126 };
            let mut x = width - 12;
            for (index, w) in [28, 28, 101, 61, 79, edit_width, edit_width]
                .into_iter()
                .enumerate()
                .rev()
            {
                if self.large_buttons[index].visible() {
                    x -= w;
                    self.large_buttons[index].resize(x, tabs_end + (doc_height - 26) / 2, w, 26);
                    x -= if index == 2 || index >= 5 { 7 } else { 2 };
                }
            }
            self.large_label
                .resize(start, tabs_end + 1, (x - start).max(1), doc_height - 1);
        }
        let base = tabs_end + doc_height;
        let base = base
            + self.review_bar.place(
                inset,
                base,
                width - inset,
                show_editor && !show_split && !show_large && !self.writing.get(),
                self.colors.get(),
            );
        // Page jumps often put the selected field on row one. Keep those
        // rows clear, even when the selected field is at the far right.
        let find_y = if inline {
            tabs_end + 2
        } else if page_find {
            base + 4
        } else if !show_editor && self.find_open() {
            tabs_end + 5
        } else {
            base + 7
        };
        self.layout_find(width, inset, find_y);
        let top = if page_find && !inline {
            find_y + 40
        } else if document_find && self.find_docked {
            find_y + self.find_group.h() + 7
        } else {
            base
        };
        let pane_width =
            if self.lens_space && show_editor && !show_split && !show_large && width - inset >= 640
            {
                ((width - inset) * 43 / 100).clamp(344, 620)
            } else {
                0
            };
        self.lens_bounds =
            (pane_width > 0).then_some((width - pane_width, top, pane_width, bottom - top));
        self.place_panes(inset, width - pane_width, tabs_end, top, bottom - top);
        if page_find || document_find {
            self.reveal_find_selection();
        }
        self.layout_footer(window_width, footer_top);
        self.layout_palette();
    }

    // Keep the controls in place. If a match would be hidden by the
    // floating panel, reserve its row until Escape so Next/Previous never
    // leave a moving target or repeatedly shift the document.
    pub(crate) fn clear_match_area(&mut self, right: i32) {
        if self.find_open()
            && !self.workbench_active
            && !self.find_docked
            && (!self.large_mode || self.split)
            && right >= self.find_group.x()
            && self.editor.x() < self.find_group.x() + self.find_group.w()
        {
            self.find_docked = true;
            self.layout();
            self.window.redraw();
        }
    }

    // show_insert_position protects only the leading byte. Keep the rest
    // of a single-line match and some following context visible as well.
    pub(crate) fn reveal_find_selection(&mut self) {
        let pane = &mut self.editor;
        let Some((start, end)) = pane.buffer().and_then(|b| b.selection_position()) else {
            return;
        };
        if pane.insert_position() != start || start == end {
            return;
        }
        let (x, y) = pane.position_to_xy(start);
        let (end_x, end_y) = pane.position_to_xy(end);
        // During resize FLTK initially returns the old row's y coordinate.
        // A nonvisible row reports (0, 0) until the viewport has been drawn.
        if y == 0 {
            return;
        }
        if !self.find_docked && y < self.find_group.y() + self.find_group.h() {
            let right = if y == end_y {
                end_x
            } else {
                pane.x() + pane.w()
            };
            self.clear_match_area(right);
            if self.find_docked {
                return;
            }
        }
        if y != end_y || self.word_wrap[0] {
            return;
        }
        let pane = &mut self.editor;
        let left = pane.x() + pane.linenumber_width() + 3;
        let right = pane.x() + pane.w() - 16;
        let delta = if x < left {
            x - left - 12
        } else if end_x > right {
            (end_x - right + MATCH_CONTEXT).min(x - left)
        } else {
            return;
        };
        if let Some([horizontal, _]) = appearance::text_scrollbars(pane) {
            let row = pane.get_absolute_top_line_number().max(1);
            let target = (horizontal.value() as i32 + delta).max(0);
            crate::motion::scroll_to(pane, row, target);
        }
    }

    fn find_height(&self) -> i32 {
        if self.replace_shown { 67 } else { 36 }
    }

    fn layout_find(&mut self, width: i32, inset: i32, y: i32) {
        let show_editor = !self.workbench_active;
        let find_height = self.find_height();
        let page_find = self.large_mode && !self.split && show_editor && self.find_open();
        let options = self.replace_shown || !show_editor || page_find || self.find_docked;
        let scoped = !show_editor && self.find_open();
        let normal = if page_find {
            let available = width - inset;
            let reserve = if available >= PAGE_FIND_ROOM {
                PAGE_TOOLS
            } else {
                0
            };
            (available - reserve - 14).clamp(480, 790)
        } else if scoped {
            (width - inset - 160).max(325)
        } else if options {
            404
        } else {
            342
        };
        // Leave all action targets fixed against the right edge. Grow the
        // floating panel toward the left before narrowing its text field.
        let extra = (self.find_reserve - 58).max(0);
        let grow = if scoped || page_find {
            0
        } else if self.find_docked {
            (width - inset - normal - 30).max(0)
        } else {
            extra.min((width - inset - normal - 20).max(0))
        };
        let panel_width = normal + grow;
        let x = if page_find {
            (inset + 7).min(width - panel_width - 7)
        } else if scoped {
            inset + 154
        } else {
            (width - panel_width - 15).max(inset + 5)
        };
        let field_width = if page_find || scoped {
            panel_width - 235
        } else if options {
            169
        } else {
            153
        };
        let replace_width = field_width + grow;
        let field_width = (replace_width - extra).max(79);
        let left = if scoped { inset + 6 } else { x };
        let full = if scoped {
            width - left - 6
        } else {
            panel_width
        };
        self.find_group.resize(left, y, full, find_height);
        self.find_background.resize(left, y, full, find_height);
        for (side, b) in self.find_sides.iter_mut().enumerate() {
            set_visible(b, scoped);
            if scoped {
                b.resize(left + 5 + side as i32 * 68, y + 5, 66, 26);
            }
        }
        self.find_readonly
            .resize(x + 32, y + 36, (left + full - x - 40).max(0), 25);
        if !scoped || !self.replace_shown {
            self.find_readonly.hide();
        }
        self.find_label.resize(x + 5, y + 5, 24, 26);
        self.find_border.resize(x + 32, y + 5, field_width, 26);
        self.find.resize(x + 39, y + 7, field_width - 14, 22);
        self.find_count.resize(
            x + field_width + 37,
            y + 5,
            panel_width - field_width - 37 - if options { 140 } else { 91 },
            26,
        );
        self.find_count.set_label_size(12);
        for (index, button) in [
            &mut self.find_previous,
            &mut self.find_next,
            &mut self.find_close,
        ]
        .into_iter()
        .enumerate()
        {
            let bx = x + panel_width - 91 + 28 * index as i32;
            button.resize(bx, y + 5, 27, 26);
        }
        if options {
            self.find_case.resize(x + panel_width - 140, y + 5, 23, 26);
            self.find_regex.resize(x + panel_width - 117, y + 5, 23, 26);
            self.find_case.show();
            self.find_regex.show();
        } else {
            self.find_case.hide();
            self.find_regex.hide();
        }
        self.replace_label.resize(x + 5, y + 36, 24, 25);
        let extra = panel_width - 404;
        self.replace_border
            .resize(x + 32, y + 36, replace_width, 25);
        self.replace.resize(x + 39, y + 38, replace_width - 14, 21);
        self.replace_one.resize(x + 209 + extra, y + 36, 81, 25);
        self.replace_all.resize(x + 296 + extra, y + 36, 101, 25);
    }

    fn layout_footer(&mut self, width: i32, bottom: i32) {
        self.footer.resize(0, bottom, width, FOOTER);
        self.theme.resize(10, bottom + 2, 29, 25);
        d::set_font(Font::Helvetica, 13);
        let language_width = (d::width(&self.language.label()).ceil() as i32 + 51)
            .clamp(84, if width >= 840 { 148 } else { 116 });
        let extra = language_width - 100;
        // Match the 13 pt quiet button. Keep the usual UTF-8 layout and give
        // longer encodings room without moving the controls to their right.
        let encoding_width = (d::width(&self.encoding.label()).ceil() as i32 + 14).max(72);
        let metadata_extra = extra + encoding_width - 72;
        let paged = self.large_mode && self.language.label() == "Large File";
        // Reclaim the hidden indentation control next to the language menu.
        let freed = if paged || self.tool_status_width.is_some() {
            80
        } else {
            0
        };
        let slim = width < 710;
        let metadata_width = if slim {
            language_width + 3
        } else {
            313 + metadata_extra - freed
        };
        let wrap_width = if self.wrap_status.visible() { 32 } else { 0 };
        // Let wide tool summaries borrow space from the notice and branch
        // before compacting any of the controls on the right.
        let position_width = if paged {
            226
        } else {
            self.tool_status_width
                .unwrap_or(if self.status.label().starts_with("Sel ") {
                    if width >= 830 { 270 } else { 171 }
                } else {
                    146
                })
        };
        let reserved = metadata_width + wrap_width + 6 + position_width;
        let compact = width - reserved < 419;
        let update_width = if compact { 89 } else { 151 };
        let mut notice_left = 47;
        if self.branch.visible() {
            let reserved = if self.language.label().is_empty() {
                220
            } else {
                reserved
            } + if self.update_notice.visible() {
                update_width + 6
            } else {
                0
            };
            let name = &self.branch_name;
            let branch_width = footer::branch_width(d::width(name).ceil() as i32, width, reserved);
            let caption = path_tail(name, branch_width - 46);
            if self.branch.label() != caption {
                self.branch.set_label(&caption);
            }
            self.branch.resize(44, bottom + 1, branch_width, FOOTER - 2);
            notice_left = 50 + branch_width;
        }
        if self.update_notice.visible() {
            let label = if compact {
                "Update"
            } else {
                "Update available"
            };
            if self.update_notice.label() != label {
                self.update_notice.set_label(label);
            }
            let size = update_width;
            self.update_notice
                .resize(notice_left, bottom + 1, size, FOOTER - 2);
            notice_left += size + 6;
        }
        // Paged files have no indentation menu. Give that space to the
        // caret's disk offset and keep the encoding next to the file type.
        let offset_room = if paged {
            (width - notice_left - 529 - metadata_extra).clamp(0, 92)
        } else {
            0
        };
        let status_left = (width - reserved - offset_room).max(notice_left + 6);
        self.notice.resize(
            notice_left,
            bottom + 1,
            (status_left - notice_left - 24).max(1),
            FOOTER - 2,
        );
        // Tool pages without a document have no file-format menus. Remove
        // their empty hit areas from pointer and keyboard navigation.
        let metadata = !self.language.label().is_empty();
        set_visible(&mut self.encoding, metadata && !slim);
        set_visible(&mut self.eol, metadata && !slim);
        set_visible(
            &mut self.indent_status,
            metadata && !slim && self.indent_rules.is_some(),
        );
        set_visible(&mut self.language, metadata);
        if !metadata {
            let right = width - 14;
            let status_width = (right - notice_left - 6).clamp(1, 444);
            self.status
                .resize(right - status_width, bottom + 1, status_width, FOOTER - 2);
            return;
        }
        let encoding_left = width - metadata_width;
        self.wrap_status
            .resize(encoding_left - 32, bottom + 2, 29, 25);
        self.status.resize(
            status_left,
            bottom + 1,
            (encoding_left - wrap_width - status_left - 6).max(1),
            FOOTER - 2,
        );
        self.encoding
            .resize(encoding_left, bottom + 2, encoding_width, 25);
        self.eol
            .resize(width - 236 - extra + freed, bottom + 2, 43, 25);
        self.indent_status
            .resize(width - 191 - extra, bottom + 2, 86, 25);
        self.language
            .resize(width - 103 - extra, bottom + 2, 100 + extra, 25);
    }

    // Modes follow the focused and parked widgets in that order.
    pub fn wrap_modes(&self) -> [bool; 2] {
        self.word_wrap
    }

    pub fn set_word_wrap(&mut self, modes: [bool; 2]) {
        // FLTK recounts the entire attached document on every wrap_mode call.
        for (i, editor) in [&mut self.editor, &mut self.other_editor]
            .into_iter()
            .enumerate()
        {
            let wrap = modes[i];
            if self.word_wrap[i] == wrap {
                continue;
            }
            self.word_wrap[i] = wrap;
            editor.wrap_mode(
                if wrap {
                    WrapMode::AtBounds
                } else {
                    WrapMode::None
                },
                0,
            );
        }
        if self.word_wrap[0] && self.find_open() && !self.find_docked && !self.workbench_active {
            self.layout();
        }
    }

    pub fn tab_index_at(&self, x: i32, y: i32) -> Option<usize> {
        if !(0..self.tab_height).contains(&y)
            || !(self.tab_view.x()..self.tab_view.x() + self.tab_view.w()).contains(&x)
        {
            return None;
        }
        self.slots
            .iter()
            .position(|slot| {
                let b = &slot.body;
                b.visible() && (b.x()..b.x() + b.w() + 2).contains(&x)
            })
            .map(|i| self.tab_offset + i)
    }

    pub fn set_location_actions(&mut self, enabled: [bool; 2]) {
        for (button, enable) in self.locations.iter_mut().zip(enabled) {
            if enable != button.active() {
                if enable {
                    button.activate();
                } else {
                    button.deactivate();
                }
            }
        }
    }

    pub(crate) fn page_arrows(&mut self, previous: bool, next: bool) {
        for (button, enabled) in self.large_buttons.iter_mut().zip([previous, next]) {
            if button.active() != enabled {
                if enabled {
                    button.activate();
                } else {
                    button.deactivate();
                }
            }
        }
    }

    pub fn set_document(
        &mut self,
        path: Option<std::path::PathBuf>,
        root: Option<&std::path::Path>,
        large: Option<PageInfo>,
    ) {
        self.large_mode = large.is_some();
        self.delimited_document = path
            .as_deref()
            .is_some_and(crate::workbench::grid::is_delimited);
        self.document_path.set(path, root, self.profile.get());
        if let Some(page) = large {
            self.page_only = page.page_only;
            self.large_label.set_label(&page.label);
            self.large_label.set_tooltip(if page.page_only {
                "Read-only UTF-8 page. Find searches the whole file. Edit Page opens a draft."
            } else {
                "Read-only UTF-8 page. Find searches the whole file. Edit Entire File enables editing and comparison."
            });
            self.status.set_tooltip(&page.bytes);
            self.eol.set_tooltip("Line endings on the current page");
            self.encoding.deactivate();
            self.eol.deactivate();
            self.page_arrows(page.previous, page.next);
            self.language.deactivate();
        } else {
            self.status.set_tooltip("");
            self.eol.set_tooltip("Line endings");
            self.encoding.activate();
            self.eol.activate();
            self.language.activate();
        }
        self.layout();
        self.window.redraw();
    }

    pub(crate) fn qa_secondary_heads(&self) -> Vec<i32> {
        self.multi.borrow().iter().map(|mark| mark.head).collect()
    }

    pub fn set_multicursors(&mut self, marks: Vec<CursorMark>) {
        if !self.multi.borrow().is_empty() || !marks.is_empty() {
            self.redraw_editor();
        }
        if self.linked {
            self.other_multi.borrow_mut().clone_from(&marks);
        }
        *self.multi.borrow_mut() = marks;
    }

    pub fn set_pane_indent(&self, rules: crate::indent::Indent) {
        self.indents[self.right_pane as usize].set(rules);
        if self.linked {
            self.indents[(!self.right_pane) as usize].set(rules);
        }
    }

    pub fn set_wrap_status(&mut self, mode: Option<bool>) {
        let visible = mode.is_some();
        if let Some(on) = mode
            && self.wrap_status.value() != on
        {
            self.wrap_status.set_value(on);
            if matches!(self.footer_hint.get(), Some(footer::Hint::Wrap(_))) {
                self.footer_hint.set(Some(footer::Hint::Wrap(on)));
                self.notice.redraw();
            }
            self.wrap_status
                .set_label(if on { "Word wrap on" } else { "Word wrap off" });
            self.wrap_status.redraw();
        }
        if self.wrap_status.visible() != visible {
            set_visible(&mut self.wrap_status, visible);
            self.layout_footer(self.window.w(), self.footer.y());
            appearance::redraw_region(&self.footer, 0);
        }
    }

    pub fn set_indent_status(&mut self, indent: Option<crate::indent::Indent>) {
        if self.indent_rules == indent {
            return;
        }
        self.indent_rules = indent;
        if let Some(rules) = indent {
            self.indent_status.set_label(&rules.label());
            set_visible(&mut self.indent_status, self.window.w() >= 710);
        } else {
            self.indent_status.hide();
        }
    }

    pub fn set_status(&mut self, position: &str, encoding: &str, eol: &str, language: &str) {
        if self.split && !self.workbench_active {
            self.pane_headers[self.right_pane as usize].set_position(position);
        }
        let previous_width = self.tool_status_width;
        let selection_transition =
            position.starts_with("Sel ") != self.status.label().starts_with("Sel ");
        let changed = self.status.label() != position;
        if changed {
            self.status.set_label(position);
        }
        // Measure tool summaries after indexing or editing. Only tools without
        // indentation controls may use that space. Keep typing unmeasured.
        let tool = self.workbench_active && self.indent_rules.is_none() && !language.is_empty();
        if changed || tool != previous_width.is_some() {
            self.tool_status_width = tool.then(|| {
                d::set_font(self.status.label_font(), self.status.label_size());
                d::width(position).ceil() as i32 + 8
            });
        }
        let encoding_changed = self.encoding.label() != encoding;
        if encoding_changed {
            self.encoding.set_label(encoding);
        }
        if self.eol.label() != eol {
            self.eol.set_label(eol);
        }
        let language_changed = self.language.label() != language;
        if language_changed {
            self.language.set_label(language);
        }
        if selection_transition
            || encoding_changed
            || language_changed
            || self.tool_status_width != previous_width
        {
            self.layout_footer(self.window.w(), self.footer.y());
            appearance::redraw_region(&self.footer, 0);
        }
    }

    pub fn set_language_icon(&mut self, icon: FileIcon) {
        if self.language_icon.get() == icon {
            return;
        }
        self.language_icon.set(icon);
        self.language.redraw();
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn check_encoding_label(&self, expected: &str) -> Result<(), String> {
        let button = &self.encoding;
        d::set_font(Font::Helvetica, 13);
        let needed = d::width(expected).ceil() as i32 + 10;
        if !button.visible()
            || button.label() != expected
            || button.w() < needed
            || self.status.x() + self.status.w() > button.x()
            || button.x() + button.w() > self.eol.x()
        {
            return Err(format!(
                "Encoding {expected} needs {needed} points, found {} in {} points",
                button.label(),
                button.w()
            ));
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_metadata_controls(&self, expected: bool) -> bool {
        [&self.encoding, &self.eol, &self.language]
            .iter()
            .all(|b| b.visible() == expected)
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_position_label(&self) -> String {
        self.status.label()
    }

    pub(crate) fn qa_notice(&self) -> String {
        self.notice.label()
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_page_status(&self, expected: &str) -> Result<(), String> {
        let label = &self.status;
        d::set_font(label.label_font(), label.label_size());
        if label.label() != expected
            || d::width(expected) > f64::from(label.w())
            || self.notice.x() + self.notice.w() > label.x()
            || label.x() + label.w() > self.encoding.x()
            || self.encoding.x() + self.encoding.w() > self.eol.x()
            || self.eol.x() + self.eol.w() > self.language.x()
            || self.indent_status.visible()
        {
            return Err(format!(
                "Unexpected or clipped page position {:?}, expected {expected:?} in {} pt",
                label.label(),
                label.w()
            ));
        }
        Ok(())
    }

    pub(crate) fn qa_page_arrows(&self) -> (bool, bool) {
        (
            self.large_buttons[0].active(),
            self.large_buttons[1].active(),
        )
    }

    pub(crate) fn qa_page_controls(&self, status: &str, only: bool) -> bool {
        d::set_font(Font::Helvetica, 13);
        let mut edge = self.large_label.x() + self.large_label.w();
        let fits = self
            .large_buttons
            .iter()
            .enumerate()
            .filter(|(_, b)| b.visible())
            .all(|(i, b)| {
                let visible = b.x() >= edge
                    && b.x() + b.w() <= self.window.w()
                    && (i < 2 || d::width(&b.label()) <= f64::from(b.w() - 30));
                edge = b.x() + b.w();
                visible
            });
        fits && self.status.label() == status
            && self.eol.label() == "CRLF"
            && self.large_buttons[5].visible() != only
            && self.large_buttons[6].visible() == only
            && self.large_buttons[0].active()
            && self.large_buttons[1].active()
    }

    pub(crate) fn qa_edit_page(&mut self) {
        self.large_buttons[6].do_callback();
    }

    pub(crate) fn qa_update_visible(&self) -> bool {
        self.update_notice.visible()
    }

    pub fn update_available(&mut self, available: bool) {
        if self.update_notice.visible() == available {
            return;
        }
        if available {
            self.update_notice.show();
        } else {
            self.update_notice.hide();
        }
        self.layout();
        self.footer.redraw();
    }

    pub fn clear_capture_notice(&mut self) {
        use crate::capture::{OPENING_HINT, RETURN_HINT};
        if matches!(self.notice.label().as_str(), OPENING_HINT | RETURN_HINT) {
            self.notice("");
        }
    }

    pub fn clear_checking_notice(&mut self) {
        if self.notice.label() == crate::updates::CHECKING {
            self.notice("");
        }
    }

    // Independent windows and failed session opens have no recovery store.
    // Keep the warning when tab changes or transient notices clear the footer.
    pub fn warn_no_recovery(&mut self) {
        self.no_recovery = true;
        self.notice("");
    }

    pub(crate) fn recovered_draft(&mut self, recovered: bool) {
        if self.recovered != recovered {
            self.recovered = recovered;
            self.notice("");
        }
    }

    pub fn set_private(&mut self, private: bool) {
        self.invalidate_field_events();
        self.private_tab = private;
        self.notice("");
    }

    pub(crate) fn review_transfer(&mut self, generation: u64, index: Option<usize>) {
        self.notice(REVIEW_VALUES);
        self.transfer_hint = Some(TransferHint::Review(generation, index));
    }

    pub(crate) fn end_transfer_review(&mut self) {
        if self.transfer_hint.is_some() {
            self.notice("");
        }
    }

    // Only static guidance is exposed to the accessibility bridge. Never
    // include an unrelated footer message, file path or clipboard content.
    #[cfg(target_os = "macos")]
    pub(crate) fn transfer_guidance(&self) -> Option<&'static str> {
        Some(match self.transfer_hint? {
            TransferHint::Select => TRANSFER_HINT,
            TransferHint::Review(..) => REVIEW_VALUES,
            TransferHint::Moved => MOVED_MARK,
            TransferHint::JsonValue => JSON_VALUE,
            TransferHint::JsonBranch => JSON_BRANCH,
            TransferHint::JsonBlock => JSON_BLOCK,
        })
    }

    // Avoid reading a widget label or inspecting pane geometry on each
    // scroll event. A newer warning must survive the next selection.
    pub(crate) fn update_transfer_hint(&mut self, view: &crate::workbench::CompareView) {
        let Some(hint) = self.transfer_hint else {
            return;
        };
        let clear = view.pending
            || view.unified()
            || match hint {
                TransferHint::Select => view.transfer_in_view(),
                TransferHint::Review(generation, index) => {
                    view.generation() != generation || view.selected_change() != index
                }
                TransferHint::Moved => view.selected_change().is_none(),
                TransferHint::JsonValue | TransferHint::JsonBranch => !view.has_json_pair(),
                TransferHint::JsonBlock => !view
                    .editor(view.selected.get())
                    .buffer()
                    .is_some_and(|b| b.selected()),
            };
        if clear {
            self.notice("");
        }
    }

    fn fold_target(&self, revision: u64) -> FoldHint {
        FoldHint {
            pane: crate::multicursor::Origin::new(&self.editor, self.active_on_right()),
            revision,
            caret: self.editor.insert_position(),
            selection: crate::buffer::Buffer::attached_selection(&self.editor),
        }
    }

    pub(crate) fn review_fold(&mut self, revision: u64) {
        self.notice(FOLD_HINT);
        self.fold_hint = Some(self.fold_target(revision));
    }

    pub(crate) fn update_fold_hint(&mut self, revision: u64) {
        if self
            .fold_hint
            .as_ref()
            .is_some_and(|target| *target != self.fold_target(revision))
        {
            self.notice("");
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn fold_guidance(&self) -> Option<&'static str> {
        self.fold_hint.as_ref().map(|_| FOLD_HINT)
    }

    pub fn notice(&mut self, text: &str) {
        self.fold_hint = None;
        self.transfer_hint = match text {
            TRANSFER_HINT => Some(TransferHint::Select),
            MOVED_MARK => Some(TransferHint::Moved),
            JSON_VALUE => Some(TransferHint::JsonValue),
            JSON_BRANCH => Some(TransferHint::JsonBranch),
            JSON_BLOCK => Some(TransferHint::JsonBlock),
            _ => None,
        };
        let text = match text {
            "" if self.private_tab => PRIVATE_NOTICE,
            "" if self.no_recovery => NO_RECOVERY_NOTICE,
            "" if self.recovered => "Draft recovered · Unsaved",
            _ => text,
        };
        self.notice.set_label(text);
        self.notice.set_tooltip(text);
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn focused_field(&self) -> Option<(&Input, String)> {
        let focused =
            |input: &Input| crate::editor::focus::in_focus_order(input) && input.has_focus();
        if let Some(field) = self
            .project
            .name
            .focused_name()
            .or_else(|| self.project.focused_filter())
        {
            return Some(field);
        }
        if focused(&self.palette_input) {
            let rows = self.row_data.borrow();
            let index = self.row_selected.get();
            let title = self.palette_title.label();
            let label = if let Some(row) = rows.get(index) {
                let mut text = format!(
                    "{title}, {} of {}, {} {}",
                    index + 1,
                    rows.len(),
                    row.title,
                    row.detail
                );
                if !row.shortcut.is_empty() {
                    text.push_str(", ");
                    text.push_str(row.shortcut);
                }
                if self.palette_progress.visible() {
                    text.push_str(", ");
                    text.push_str(&self.palette_progress.label());
                }
                let footer = self.palette_footer.label();
                if footer != palette_hints() {
                    text.push_str(", ");
                    text.push_str(&footer);
                }
                text
            } else {
                format!("{title}, {}", self.palette_status.label())
            };
            return Some((&self.palette_input, label));
        }
        let scope = self
            .find_sides
            .iter()
            .find(|b| b.visible() && b.value())
            .map(|b| format!(" in {}", b.label()))
            .unwrap_or_default();
        if focused(&self.find) {
            let hint = if self.find_readonly.visible() {
                format!(", {}", self.find_readonly.label())
            } else {
                String::new()
            };
            return Some((
                &self.find,
                format!("Find{scope}, {}{hint}", self.find_count.label()),
            ));
        }
        focused(&self.replace).then(|| (&self.replace, format!("Replace{scope}")))
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_visible_find_match(&self, range: Range<i32>) -> Result<(), String> {
        let bar = &self.find_group;
        let (x, y) = self.editor.position_to_xy(range.start);
        let (end, last_y) = self.editor.position_to_xy(range.end);
        let h = appearance::row_geometry(&self.editor, self.line_spacing.get()).0;
        if x < self.editor.x() + self.editor.linenumber_width()
            || last_y < y
            || last_y + h > self.editor.y() + self.editor.h()
            || end > self.editor.x() + self.editor.w()
            || y < self.editor.y()
            || y + h > self.editor.y() + self.editor.h()
            || (x < bar.x() + bar.w() && end > bar.x() && y < bar.y() + bar.h() && y + h > bar.y())
        {
            return Err(format!(
                "Hidden hit at {x}..{end}, {y} in editor {},{} with Find at {},{} {}x{}",
                self.editor.x(),
                self.editor.y(),
                bar.x(),
                bar.y(),
                bar.w(),
                bar.h()
            ));
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_find_placement(&self, docked: bool) -> Result<(), String> {
        let next = &self.find_next;
        let prev = &self.find_previous;
        let close = &self.find_close;
        let bar = &self.find_group;
        if self.find_docked != docked
            || (bar.y() + bar.h() < self.editor.y()) != docked
            || prev.x() != self.window.w() - 106
            || next.x() != prev.x() + 28
            || close.x() != next.x() + 28
            || next.y() != self.tab_height + if self.split { split_header::HEIGHT } else { 0 } + 12
        {
            return Err(format!(
                "Find placement docked {}, expected {docked}, next at {},{}",
                self.find_docked,
                next.x(),
                next.y()
            ));
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_find_count(&self, expected: &str) -> Result<(), String> {
        let label = &self.find_count;
        d::set_font(label.label_font(), label.label_size());
        if label.label() != expected
            || d::width(expected) > f64::from(label.w())
            || self.find_border.x() + self.find_border.w() > label.x()
            || label.x() + label.w() > self.find_case.x()
            || self.replace_shown
                && self.replace_border.x() + self.replace_border.w() > self.replace_one.x()
            || self.large_mode
                && (self.replace_shown || !self.find_case.visible() || !self.find_regex.visible())
            || self.large_mode && self.find_group.y() + self.find_group.h() > self.editor.y()
            || self.large_mode
                && self.find_group.y() < self.large_label.y() + self.large_label.h()
                && self.find_group.x() + self.find_group.w() > self.large_label.x()
            || self.find.w() < 65
            || self.find_group.x() < 0
            || !self.find.has_focus()
        {
            return Err(format!(
                "Find label {:?} ({}) or input clipped, focus {}",
                label.label(),
                label.w(),
                self.find.has_focus()
            ));
        }
        Ok(())
    }
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_find_controls(&self, shortcut: &str) -> Result<(), String> {
        let gap = self.find_close.x() - self.find_next.x() - self.find_next.w();
        let replace_gap = self.replace_one.x() - self.replace_border.x() - self.replace_border.w();
        let tooltip = self.find_regex.tooltip().unwrap_or_default();
        eprintln!("Find gaps {gap}, {replace_gap}, regex hint {tooltip:?}");
        let label = "Regular expression (on)";
        let expected = if shortcut.is_empty() {
            label.to_owned()
        } else {
            format!("{label} ({shortcut})")
        };
        if !(1..=8).contains(&gap)
            || !(6..=12).contains(&replace_gap)
            || tooltip != expected
            || !self.find_regex.value()
        {
            return Err("Find spacing, option state or shortcut changed".into());
        }
        self.qa_find_count("1 of 99")
    }
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_find_scope(&self, side: usize, readonly: bool) -> bool {
        self.find_group.visible()
            && self.find_group.y() + self.find_group.h() <= self.workbench_bounds().1
            && self.find_sides[side].visible()
            && self.find_sides[side].value()
            && !self.find_sides[1 - side].value()
            && self.find_readonly.visible() == (readonly && self.replace_shown)
            && self.replace.visible() == (self.replace_shown && !readonly)
            && self.replace_one.active() != readonly
            && self.replace_all.active() != readonly
    }

    pub fn find_scope(&mut self, names: [&str; 2], side: usize, hint: Option<&str>) {
        for (i, b) in self.find_sides.iter_mut().enumerate() {
            b.set_label(names[i]);
            b.set_value(i == side);
            b.set_tooltip(&format!("Search the {} pane", names[i].to_lowercase()));
            b.redraw();
        }
        self.find_readonly.set_label(hint.unwrap_or_default());
        set_visible(
            &mut self.find_readonly,
            hint.is_some() && self.replace_shown,
        );
        self.find.set_tooltip(&format!("Find in {}", names[side]));
        self.show_replace_fields(self.replace_shown && hint.is_none());
        self.replace
            .set_tooltip(&format!("Replace in {}", names[side]));
    }

    fn update_find_hints(&mut self) {
        let profile = self.profile.get();
        for (button, action, on, off) in [
            (
                &mut self.find_case,
                Action::MatchCase,
                "Match case (on)",
                "Match case (off)",
            ),
            (
                &mut self.find_regex,
                Action::Regex,
                "Regular expression (on)",
                "Regular expression (off)",
            ),
        ] {
            let label = if button.value() { on } else { off };
            name_icon_button(button, label, &action.tooltip(label, profile));
        }
    }

    pub fn set_find_status(&mut self, status: &str, case: bool, regex: bool, can_replace: bool) {
        // Reserve both ordinals at the width of the largest decimal digit.
        // Navigation from 9 to 10 must never move the controls. Keep this
        // space between edits until Find is closed.
        if self.find_open() && status != self.find_count.label() {
            d::set_font(Font::Helvetica, 12);
            let needed = if let Some((_, total)) = status.split_once(" of ") {
                let digits = total.bytes().filter(u8::is_ascii_digit).count();
                let separators = total.matches(',').count();
                let widest = ('0'..='9')
                    .map(|n| d::width(&n.to_string()))
                    .fold(0., f64::max);
                2. * (digits as f64 * widest + separators as f64 * d::width(","))
                    + d::width(" of ")
                    + d::width(total.trim_start_matches(|c: char| c.is_ascii_digit() || c == ','))
            } else {
                d::width(status)
            };
            let reserve = (needed.ceil() as i32 + 4).min(190);
            if reserve > self.find_reserve {
                self.find_reserve = reserve;
                let width = self.window.w();
                let inset = if self.writing.get() {
                    0
                } else {
                    self.project.inset(width)
                };
                self.layout_find(width, inset, self.find_group.y());
                if !self.workbench_active && !self.large_mode && !self.find_docked {
                    self.reveal_find_selection();
                }
                self.find_group.redraw();
            }
        }
        self.find_count.set_label(status);
        self.find_case.set_value(case);
        self.find_regex.set_value(regex);
        self.update_find_hints();
        for button in [&mut self.replace_one, &mut self.replace_all] {
            if can_replace {
                button.activate();
            } else {
                button.deactivate();
            }
        }
    }

    fn show_replace_fields(&mut self, show: bool) {
        set_visible(&mut self.replace_border, show);
        set_visible(&mut self.replace, show);
        set_visible(&mut self.replace_one, show);
        set_visible(&mut self.replace_all, show);
    }

    pub fn show_find(&mut self, replace: bool) {
        self.find_shown.set(true);
        self.replace_shown = replace;
        self.find_group.show();
        self.show_replace_fields(replace);
        set_visible(&mut self.replace_label, replace);
        self.layout();
        let _ = self.find.take_focus();
        let _ = self.find.set_mark(0);
        let _ = self.find.set_position(self.find.value().len() as i32);
        self.window.redraw();
    }

    pub fn find_open(&self) -> bool {
        self.find_shown.get()
    }

    pub fn find_generation(&self) -> u64 {
        self.find_generation.get()
    }

    // Field callbacks are queued. Discard events from a previous owner or
    // edits that have already been read into an explicit replacement.
    pub fn invalidate_field_events(&self) {
        self.find_generation
            .set(self.find_generation().wrapping_add(1));
    }

    pub fn hide_find(&mut self) {
        self.invalidate_field_events();
        self.find_shown.set(false);
        self.find_reserve = 0;
        self.find_docked = false;
        self.find_group.hide();
        self.find.set_tooltip("Find in this document");
        self.replace.set_tooltip("Replacement text");
        self.layout();
        if !self.workbench_active {
            let _ = self.editor.take_focus();
        }
        self.window.redraw();
    }

    pub(super) fn show_folder_palette(&mut self, folder: &std::path::Path) {
        d::set_font(Font::HelveticaBold, 13);
        let available = (self.window.w() - 180).clamp(90, 385);
        let label = folder.display().to_string();
        self.show_palette(&format!("Open File in {}", path_tail(&label, available)));
        self.palette_input
            .set_tooltip(&format!("Search files in {label} and its subfolders"));
    }

    pub fn palette_visible(&self) -> bool {
        self.palette_shown.get()
    }
    pub fn cover_source(&mut self) {
        self.source_cover.show();
        self.window.redraw();
    }
    pub fn show_palette(&mut self, title: &str) {
        self.source_cover.hide();
        self.palette_entering = !self.palette_shown.replace(true);
        if self.palette_entering {
            self.palette_focus = app::focus().map(|widget| widget.as_base_widget());
        }
        self.palette_title.set_label(title);
        self.palette_progress.hide();
        self.palette_hover.set(None);
        self.row_data.borrow_mut().clear();
        self.layout_palette();
        self.palette_input.set_tooltip(match title {
            MASKED => "Search configuration keys",
            TOOLBAR => "Filter toolbar actions",
            title if title.starts_with("Paste Special") => "Filter paste actions",
            title if title.starts_with("JSON changes") => {
                "Search all changes in this branch by path, key or value"
            }
            title if title.starts_with("JSON tree") => "Filter JSON keys and values",
            title if title.starts_with("Paste JSON") => "Filter JSON keys and values",
            "Clipboard History · This window" => "Filter clipboard previews",
            "Editor Font" => "Search fonts",
            "Global Scratchpad Shortcut" => "Choose a system shortcut while AirEdit is running",
            "Shortcut Profile" => "Search shortcut profiles",
            "Remap Shortcut" => "Search commands to remap",
            title if title.starts_with("Set shortcut for ") => "Search by key or command",
            "Change Indentation" => "Search spaces, tabs or project settings",
            "Change Tab Width" => "Type a width from 1 to 16",
            "Save Encoding" | "Open with Encoding" => "Search text encodings",
            title if title.starts_with("Open with Encoding · ") => "Search text encodings",
            "Theme" => "Search themes",
            "Switch Tab" => "Search open tabs by filename or folder",
            "Folder Edit Timeline" => "Search previous edits by file name or date",
            _ => "Search files or commands",
        });
        self.palette_input.set_value("");
        self.palette_group.show();

        let _ = self.palette_input.take_focus();
        appearance::redraw_region(&self.palette_group, 2);
    }

    pub fn show_icon_licenses(&self) {
        let p = self.colors.get();
        let mut window = Window::default()
            .with_size(640, 450)
            .with_label("Third-party Icon Licenses");
        window.make_modal(true);
        window.set_color(p.paper);
        let mut border = Frame::new(15, 15, 610, 420, None);
        let mut licenses = MultilineInput::new(22, 20, 597, 407, None);
        input_border(&mut border, &licenses, &self.colors);
        licenses.set_value(crate::icons::LICENSES);
        licenses.set_readonly(true);
        let theme = self.colors.clone();
        licenses.super_handle_first(false);
        licenses.handle(move |field, event| popup::field(field, event, &theme));
        licenses.set_wrap(true);
        apply_input_theme(&mut licenses, p);
        licenses.set_text_size(13);
        let mut content = licenses.clone();
        window.resize_callback(move |_, _, _, w, h| {
            border.resize(15, 15, w - 30, h - 30);
            content.resize(22, 20, w - 44, h - 40);
        });
        window.size_range(400, 280, 0, 0);
        window.end();
        let mut restore_focus = self.modal_return();
        window.set_callback(move |window| {
            window.hide();
            app::delete_widget(window.clone());
            restore_focus();
        });
        window.super_handle_first(false);
        window.handle(|window, event| {
            if event == Event::KeyDown && app::event_key() == Key::Escape {
                window.do_callback();
                true
            } else {
                false
            }
        });
        window.show();
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        crate::editor::visual_qa::native::isolate(&window);
        crate::theme::apply_window(&window, p.theme);
        let _ = licenses.take_focus();
    }

    pub fn hide_palette(&mut self) {
        self.palette_hover.set(None);
        self.palette_shown.set(false);
        appearance::redraw_region(&self.palette_group, 2);
        self.source_cover.hide();
        self.palette_group.hide();
        // Hidden rows can hold clipboard values or private search terms.
        self.row_data.borrow_mut().clear();
        self.palette_input.set_value("");
        self.palette_back.hide();
        if let Some(mut widget) = self.palette_focus.take()
            && !widget.was_deleted()
            && visible_in_window(&widget, &self.window)
        {
            let _ = widget.take_focus();
        } else if !self.workbench_active && !self.settings_open.get() {
            let _ = self.editor.take_focus();
        }
        self.window.redraw();
    }

    // Consume this exactly once, in the first update after a native key event.
    pub fn typing_start(&self) -> Option<i32> {
        let (right, pos) = self.typing.take()?;
        (right == self.right_pane && self.can_repaint_line()).then_some(pos)
    }

    pub(crate) fn can_repaint_line(&self) -> bool {
        !self.word_wrap[0]
            && !self.large_mode
            && !(self.split && self.linked)
            && !self.workbench_active
            && !self.palette_shown.get()
            && !self.settings_open.get()
            && !self.find_shown.get()
            && self.display_marks.get() == (false, false)
            && self.multi.borrow().is_empty()
            && self.editor.has_focus()
            && app::compose_state() == 0
    }

    pub(crate) fn set_match_end(&mut self, end: Option<i32>) {
        let old = self.match_end.replace(end);
        // A whole-line hit can have identical style bytes before and after
        // moving the caret. Retire its trailing fill even in that case.
        if old != end && !self.workbench_active {
            self.editor.redraw();
        }
    }

    pub fn redraw_styles(&mut self, start: i32, end: i32) {
        if self.palette_shown.get()
            || (self.split && self.linked)
            || self.display_marks.get() != (false, false)
            || !self.multi.borrow().is_empty()
            || start >= end
        {
            self.redraw_editor();
        } else if !self.workbench_active && self.editor.has_buffer() {
            self.editor.redisplay_range(start, end);
        }
    }

    pub fn redraw_editor(&mut self) {
        if self.palette_shown.get() {
            self.window.redraw();
        } else if !self.workbench_active {
            self.editor.redraw();
            if self.split {
                self.other_editor.redraw();
            }
        }
    }

    pub(crate) fn palette_caption(&mut self, title: &str) {
        self.palette_title.set_label(title);
    }

    pub(crate) fn reading_files(&mut self) {
        self.palette_progress.show();
    }

    pub fn search_pending(&mut self) {
        self.palette_progress.hide();
        if self.row_data.borrow().is_empty() {
            self.set_rows(Vec::new(), 0, "Searching…");
        } else {
            // Keep the last results in place until the worker has replacements.
            // The controller clears their actions immediately.
            self.row_selected.set(usize::MAX);
            self.palette_rows.redraw();
            self.palette_footer.set_label("Updating results…");
        }
    }

    pub fn set_rows(&mut self, rows: Vec<Row>, selected: usize, empty: &str) {
        self.palette_progress.hide();
        let opening = std::mem::take(&mut self.palette_entering);
        self.palette_hover.set(None);
        self.palette_footer.set_label(palette_hints());
        *self.row_data.borrow_mut() = rows;
        self.row_selected.set(selected);
        self.palette_status.set_label(empty);
        self.layout_palette();
        if opening && !self.settings_open.get() {
            crate::motion::enter(&self.palette_group, 0, -10);
        }
        self.scroll_to_palette_row(selected.saturating_sub(self.palette_visible_rows() - 1));
        appearance::redraw_region(&self.palette_group, 2);
    }

    // Search results from open documents are a stable prefix. The file
    // pass can qualify their paths and append rows without restarting the
    // palette animation or resetting a partially scrolled row.
    pub(crate) fn extend_search_rows(&mut self, rows: Vec<Row>, selected: usize) {
        let offset = self.palette_rows.scrollbar().value();
        let scrolling = self.row_data.borrow().len() > self.palette_visible_rows();
        self.palette_progress.hide();
        self.row_selected.set(selected);
        *self.row_data.borrow_mut() = rows;
        self.layout_palette();
        self.scroll_palette_pixels(if scrolling { offset } else { 0. });
        appearance::redraw_region(&self.palette_group, 2);
    }

    pub fn palette_conflict(&mut self, owner: &str) {
        self.palette_warning(&format!(
            "Already assigned to {owner}. Choose another shortcut."
        ));
    }
    pub fn palette_warning(&mut self, message: &str) {
        self.notice("");
        self.palette_footer.set_label(message);
        self.palette_footer.redraw();
    }

    pub fn palette_selection(&mut self, index: usize) {
        if self.palette_footer.label() != palette_hints() {
            self.palette_footer.set_label(palette_hints());
            self.palette_footer.redraw();
        }
        self.palette_hover.set(None);
        self.row_selected.set(index);
        let offset = self.palette_rows.scrollbar().value();
        let top = index as f64 * 32.;
        if top < offset {
            self.scroll_to_palette_row(index);
        } else if top + 32. > offset + f64::from(self.palette_rows.h()) {
            self.scroll_to_palette_row(index.saturating_sub(self.palette_visible_rows() - 1));
        }
        self.palette_rows.redraw();
    }

    // A trackpad can leave a partially visible row. FLTK's row_position()
    // caches a row index and can skip the move after a pixel scroll.
    fn scroll_to_palette_row(&mut self, row: usize) {
        self.scroll_palette_pixels(row as f64 * 32.);
    }

    fn scroll_palette_pixels(&mut self, offset: f64) {
        let mut bar = self.palette_rows.scrollbar();
        if bar.visible() && bar.maximum() > 0. {
            let pos = offset.min(bar.maximum());
            if bar.value() != pos {
                bar.set_value(pos);
                bar.do_callback();
            }
        }
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_key_hint(&self, expected: &str) -> bool {
        visible_in_window(&self.palette_input, &self.window)
            && self
                .row_data
                .borrow()
                .first()
                .is_some_and(|row| row.shortcut == expected)
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_palette_scroll(&mut self, to: Option<f64>) -> f64 {
        if let Some(offset) = to {
            self.scroll_palette_pixels(offset);
        }
        self.palette_rows.scrollbar().value()
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_picker_row(&self, index: usize) -> bool {
        let bar = self.palette_rows.scrollbar();
        let top = index as f64 * 32. - bar.value();
        bar.visible()
            && top >= 0.
            && top + 32. <= f64::from(self.palette_rows.h())
            && (bar.h() - 2 * bar.w()) as f32 * bar.slider_size() >= 19.
    }

    fn palette_visible_rows(&self) -> usize {
        if self.settings_open.get() {
            return ((self.settings_region.3 - 119) / 32).max(1) as usize;
        }
        let extra = if self.inspector_picker() { 58 } else { 0 };
        ((self.window.h() - FOOTER - 135 - extra) / 32).clamp(1, PALETTE_ROWS as i32) as usize
    }

    fn inspector_picker(&self) -> bool {
        !self.settings_open.get()
            && picker::Panel::from_title(&self.palette_title.label()).is_some()
    }

    fn layout_palette(&mut self) {
        self.source_cover.resize(
            0,
            self.tab_height,
            self.window.w(),
            self.window.h() - self.tab_height,
        );
        let w = if self.palette_title.label() == "Command Palette" {
            (self.window.w() * 44 / 100).clamp(470, 610)
        } else {
            (self.window.w() * 53 / 100).clamp(480, 690)
        }
        .min(self.window.w() - 16);
        let x = (self.window.w() - w) / 2;
        let preferred_y = self.tab_height
            + 12
            + if self.document_bar.visible() {
                self.document_bar.h()
            } else {
                0
            };
        let count = self.row_data.borrow().len();
        let visible = count.clamp(1, self.palette_visible_rows());
        let panel = self.inspector_picker();
        let bar = if panel { 137 } else { 79 };
        let h = bar + visible as i32 * 32 + 40;
        let y = if panel {
            self.tab_height + 32
        } else {
            preferred_y
        }
        .min(self.window.h() - h - FOOTER - 8)
        .max(8);
        let nested = self.settings_open.get() && self.palette_shown.get();
        let (x, y, w, h) = if nested {
            self.settings_region
        } else {
            (x, y, w, h)
        };
        let back = if nested { 36 } else { 0 };
        set_visible(&mut self.palette_back, nested);
        self.palette_back.resize(x + 10, y + 14, 32, 32);
        if self.palette_group.visible() {
            appearance::redraw_region(&self.palette_group, 2);
        }
        self.palette_group.resize(x, y, w, h);
        self.palette_background.resize(x, y, w, h);
        let top = y + if panel { 52 } else { 0 };
        self.palette_input_border
            .resize(x + back + 13, top + 13, w - back - 26, 34);
        self.palette_input
            .resize(x + back + 43, top + 17, w - back - 64, 26);
        self.palette_search.resize(x + back + 23, top + 22, 16, 16);
        if panel {
            self.palette_title.resize(x + 17, y + 12, w - 34, 119);
        } else {
            self.palette_title.resize(x + 17, y + 50, w - 34, 24);
        }
        self.palette_status.resize(x + 17, y + bar, w - 34, 32);
        self.palette_progress.resize(x + w - 138, y + 50, 120, 24);
        if count == 0 {
            self.palette_status.show();
        } else {
            self.palette_status.hide();
        }
        let p = self.colors.get();
        self.palette_rows.set_color(p.paper);
        appearance::scrollbars(
            [
                self.palette_rows.scrollbar(),
                self.palette_rows.hscrollbar(),
            ],
            p.paper,
            p,
        );
        self.palette_rows
            .resize(x + 9, y + bar, w - 18, visible as i32 * 32);
        self.palette_rows.set_rows(count as i32);
        self.palette_rows.set_row_height_all(32);
        self.palette_rows
            .set_col_width(0, w - 18 - if count > visible { 9 } else { 0 });
        set_visible(&mut self.palette_rows, count > 0);
        self.palette_footer.resize(x + 17, y + h - 33, w - 34, 29);
    }
}

fn palette_navigation() -> Option<Message> {
    match app::event_key() {
        Key::Up => Some(Message::PaletteMove(-1)),
        Key::Down => Some(Message::PaletteMove(1)),
        Key::PageUp => Some(Message::PaletteMove(-(PALETTE_ROWS as i32))),
        Key::PageDown => Some(Message::PaletteMove(PALETTE_ROWS as i32)),
        Key::Enter | Key::KPEnter => Some(Message::PalettePick(usize::MAX)),
        Key::Escape => Some(Message::PaletteClose),
        _ => None,
    }
}

/// Measure a single line in the editor's active font, including tab stops.
pub(crate) fn line_advance(editor: &fltk::text::TextEditor, prefix: &str) -> f64 {
    d::set_font(editor.text_font(), editor.text_size());
    let mut segments = prefix.split('\t');
    let mut x = d::width(segments.next().unwrap_or_default());
    if prefix.contains('\t') {
        // FLTK aligns the next character to a tab stop in pixels.
        let tab = (d::width("Mitg") / 4.
            * f64::from(editor.buffer().map_or(4, |b| b.tab_distance())))
        .max(1.);
        for segment in segments {
            x = ((x / tab).floor() + 1.) * tab + d::width(segment);
        }
    }
    x
}

// Keep the matching term in view when the file name or line is long.
// Paint behind the complete shaped label instead of laying out three runs.
fn search_title<'a>(
    text: &'a str,
    span: &Range<usize>,
    (x, y, w, h): (i32, i32, i32, i32),
    p: Palette,
) -> std::borrow::Cow<'a, str> {
    let before = &text[..span.start];
    let word = &text[span.clone()];
    let available = w - d::width(word).ceil() as i32 - 14;
    let (title, start) = if d::width(before) <= f64::from(available) {
        (title_prefix(text, w), span.start)
    } else {
        let context = path_tail(before, available.max(0).min(w / 2));
        let mut left = context.as_ref();
        // When possible start at a token boundary. Avoid exposing a random
        // fragment of an identifier at the beginning of every result.
        if let Some(rest) = left.strip_prefix('…') {
            left = rest
                .char_indices()
                .take(8)
                .find_map(|(i, c)| matches!(c, ' ' | '.' | '/' | '\\').then(|| &rest[i + 1..]))
                .unwrap_or(rest);
        }
        let label = format!("…{}{}", left, &text[span.start..]);
        (
            std::borrow::Cow::Owned(title_prefix(&label, w).into_owned()),
            "…".len() + left.len(),
        )
    };
    if title.get(start..start + word.len()) == Some(word)
        && let Some(mark) = titles::mark_range(&title, start..start + word.len())
    {
        let left = d::width(&title[..mark.start]).round() as i32;
        let right = d::width(&title[..mark.end]).round() as i32;
        d::set_draw_color(p.find);
        appearance::fill_rounded(x + left - 1, y + (h - 18) / 2, right - left + 2, 18, 3);
    }
    title
}

pub(crate) fn title_prefix(text: &str, width: i32) -> std::borrow::Cow<'_, str> {
    titles::elide(text, width, false, d::width)
}

fn path_tail(text: &str, width: i32) -> std::borrow::Cow<'_, str> {
    titles::elide(text, width, true, d::width)
}

fn action_button(
    label: &str,
    glyph: Option<Control>,
    look: ButtonLook,
    action: Action,
    sender: Sender<Message>,
    colors: &Colors,
) -> Button {
    let mut button = appearance::button(label, glyph, look, colors);
    button.set_callback(move |_| sender.send(Message::Do(action)));
    button
}

pub(crate) fn action_icon(action: Action) -> Control {
    use crate::tools::Tool as Transform;
    use Action::*;
    // Keep this exhaustive. App actions share one glyph across Commands,
    // Search Everywhere, shortcut settings and the remapping picker.
    match action {
        New | NewProjectFile => Control::NewFile,
        NewWindow | RecoverWindow => Control::Window,
        Private | ToggleReadOnly => Control::Lock,
        Writing => Control::Focus,
        Layout | Density(_) => Control::Density,
        NewNote | Scratchpad => Control::Note,
        Notes => Control::Notes,
        ImportRecipe => Control::Import,
        ExportRecipe => Control::Export,
        PreviewRecipe | LoadMacro | AppendMacro | BatchMacro => Control::Workflow,
        Bookmark | Bookmarks => Control::Bookmark,
        SearchAll | FolderFind => Control::SearchFolder,
        Compare(command) => {
            use crate::actions::CompareCommand::*;
            match command {
                Previous => Control::Up,
                Next => Control::Down,
                CopyLeft => Control::Back,
                CopyRight => Control::Forward,
                Swap => Control::Compare,
                Rescan => Control::Reload,
                IgnoreWhitespace => Control::Checkbox,
            }
        }
        Back | PreviousPane | PreviousTab | LargePrevious => Control::Back,
        Forward | StepTab(_) | RecentTabs | NextTab | NextPane | LargeNext => Control::Forward,
        SaveSnippet | Snippets | Templates | Definition | CompleteSymbol => Control::Code,
        Hex => Control::Binary,
        Clip | Clips | ToggleClipboardHistory | PasteSpecial => Control::Clipboard,
        ClearClips | DeleteMacro | DeleteRule | DeleteWorkspace | ClearLocalHistory => {
            Control::Delete
        }
        Summary | ExplainChange => Control::Text,
        ProjectStyle | SelectTabWidth | ConfigureServer | Rules => Control::Sliders,
        ProjectIndent => Control::OpenFolder,
        Print => Control::Print,
        ExportPdf => Control::Export,
        Table => Control::Table,
        SqlDialect | SetSqlDialect(..) => Control::Database,
        ValidateConfig => Control::Checkbox,
        PreviewSvg => Control::Document,
        JsonTree | XmlOutline | MaskConfig => Control::Tree,
        PreviewFormat => Control::Compare,
        Spelling => Control::Spelling,
        Counts | LogCounts => Control::Count,
        ListDiff | WordDiff | JsonChanges | ReviewDisk | NewComparison | SuggestKeys
        | CompareFile | CompareFolders => Control::Compare,
        Remap | SelectProfile | Profile(_) | ResetBindings | AssignMacro | CaptureKey => {
            Control::Keyboard
        }
        CloseFolder | Close | CloseOthers | CloseRight | Quit | HideFind => Control::Close,
        OpenRecent | ReopenTab | Timeline | LocalHistory | ToggleHistory => Control::History,
        Undo | UndoLines | UndoBatch => Control::Undo,
        Redo => Control::Redo,
        NextMatch | MoveLineDown => Control::Down,
        LargeEnd => Control::GoToEnd,
        PreviousMatch | MoveLineUp => Control::Up,
        GoToLine | LargeJump => Control::Reveal,
        AddNextCursor | AddAllCursors | AddCursorAbove | AddCursorBelow => Control::Cursor,
        MatchCase => Control::Case,
        Regex | TestRegex => Control::Regex,
        RenameSymbol | RenameMacro | EditLargeFile | EditLargePage | EditResults | RedactChange => {
            Control::Edit
        }
        ToggleComment => Control::Comment,
        FormatDocument => Control::Text,
        FormatSelection => Control::Edit,
        TogglePin => Control::Pin,
        ProjectLanguage => Control::Languages,
        QuickActions | CustomizeToolbar | ToggleToolbarPin(_) => Control::Sliders,
        LocateIssue(..) => Control::Warning,
        ToggleWrap | FileWrap => Control::Wrap,
        ToggleIndent | SelectIndentation => Control::Indent,
        TogglePairing => Control::Pairing,
        ToggleWhitespace => Control::Whitespace,
        DataLens | ToggleMatches => Control::Search,
        TogglePasteHints => Control::Clipboard,
        ToggleGuides => Control::Guides,
        CodeFolds | FoldAll => Control::CollapseAll,
        UnfoldAll => Control::ExpandAll,
        Duplicate => Control::Copy,
        FontIncrease => Control::Plus,
        FontDecrease => Control::Minus,
        FontReset => Control::FontSize,
        SelectFont => Control::Font,
        ToggleMotion => Control::Motion,
        ToggleLigatures => Control::Ligatures,
        ToggleMinimap => Control::Minimap,
        ToggleInspector => Control::Sliders,
        LineSpacing(_) => Control::LineHeight,
        SelectTheme | Accent(_) | ImportTheme | ExportTheme | RemoveTheme => Control::Palette,
        Theme(_) => Control::Appearance,
        SelectLanguage => Control::Languages,
        SelectEncoding | Encoding(_) | OpenEncoded => Control::Binary,
        SelectLineEnding | LineEnding(_) => Control::Wrap,
        Save | SaveAll | SaveAs | SaveWorkspace | SaveMacro | SaveRule | ApplyLargePage => {
            Control::Save
        }
        GitHistory | GitChanges => Control::Branch,
        PreviewMarkdown | ToggleSplit | WidenPane | NarrowPane | BalancePanes => Control::Split,
        Settings => Control::Gear,
        CheckUpdates => Control::Reload,
        ToggleUpdates => Control::History,
        Open | IconLicenses => Control::Document,
        FilterFiles => Control::SearchFolder,
        OpenFolder | NewProjectFolder | BrowsePath | ToggleProject | OpenWorkspace => {
            Control::OpenFolder
        }
        ReloadFile | LargeReload => Control::Reload,
        Find | QuickOpen | ReviewResults | FollowLog => Control::Search,
        Replace | ReplaceOne => Control::Replace,
        FolderReplace | ReplaceAll => Control::ReplaceAll,
        Tabs => Control::Tabs,
        StartMacro => Control::Record,
        StopMacro => Control::Stop,
        PlayMacro | RunMacro | Slot(_) => Control::Play,
        Diagnostics => Control::Warning,
        Commands => Control::Commands,
        ToggleQuitPrompt => Control::Save,
        JsonTools | ToggleJsonRecovery => Control::Pairing,
        Tool(transform) => match transform {
            Transform::JsonFormat => Control::Pairing,
            Transform::JsonValidate => Control::Check,
            Transform::XmlFormat => Control::Code,
            Transform::SqlFormat | Transform::SqlWith(_) => Control::Database,
            Transform::Base64Encode | Transform::Base64Decode | Transform::Sha256 => {
                Control::Binary
            }
            Transform::UrlEncode | Transform::UrlDecode => Control::Code,
            Transform::Uppercase | Transform::Lowercase => Control::Case,
            Transform::SortLines => Control::Sort,
            Transform::UniqueLines => Control::Check,
            Transform::TrimLines => Control::Whitespace,
            Transform::Timestamp => Control::History,
        },
    }
}

pub(crate) fn name_action_button(button: &mut Button, name: &str, action: Action) {
    name_icon_button(button, name, &action.tooltip(name, Profile::Native));
}

pub(crate) fn name_icon_button(button: &mut Button, name: &str, tooltip: &str) {
    button.set_label(name);
    button.set_tooltip(tooltip);
}

fn draw_palette_footer(frame: &Frame, title: &str, p: Palette) {
    let (x, y, w, h) = (frame.x(), frame.y(), frame.w(), frame.h());
    d::set_draw_color(p.paper);
    d::draw_rectf(x, y, w, h);
    let label = frame.label();
    if label != palette_hints() {
        d::set_font(Font::Helvetica, 12);
        d::set_draw_color(p.muted);
        d::draw_text2(
            &label,
            x,
            y,
            w,
            h,
            Align::Inside | Align::Center | Align::Clip,
        );
        return;
    }
    let enter = actions::shortcuts::ENTER;
    let hints = [
        ("↑↓", "Navigate"),
        (
            enter,
            match title {
                "Command Palette" => "Run",
                MASKED => "Review line",
                TOOLBAR => "Toggle pin",
                _ => "Select",
            },
        ),
        (actions::shortcuts::ESC, "Close"),
    ];
    let columns = hints.map(|(key, action)| {
        let cap = shortcut_width(key);
        let text = d::width(action).ceil() as i32 + 2;
        (key, action, cap, text)
    });
    let width: i32 = columns.iter().map(|(_, _, cap, text)| cap + 6 + text).sum();
    let gap = ((w - width) / 2).clamp(0, 20);
    let mut left = x + (w - width) / 2 - gap;
    for (key, action, cap, text) in columns {
        draw_shortcut(key, left + cap, y + h / 2, p);
        d::set_draw_color(p.ink);
        d::draw_text2(
            action,
            left + cap + 6,
            y,
            text,
            h,
            Align::Inside | Align::Left | Align::Clip,
        );
        left += cap + 6 + text + gap;
    }
}

pub(crate) fn shortcut_width(hint: &str) -> i32 {
    if hint.is_empty() {
        return 0;
    }
    d::set_font(Font::Helvetica, 12);
    let content = if let Some((prefix, key)) = hint.split_once('⌘') {
        d::width(prefix).ceil() as i32 + 16 + d::width(key).ceil() as i32
    } else {
        d::width(hint).ceil() as i32
    };
    content + 12
}

pub(crate) fn draw_shortcut(hint: &str, right: i32, center_y: i32, p: Palette) -> i32 {
    let width = shortcut_width(hint);
    if width == 0 {
        return 0;
    }
    let x = right - width;
    let y = center_y - 9;
    d::set_draw_color(Color::color_average(p.line, p.muted, 0.8));
    appearance::fill_rounded(x, y, width, 18, 4);
    d::set_draw_color(Color::color_average(p.paper, p.chrome, 0.45));
    appearance::fill_rounded(x + 1, y + 1, width - 2, 16, 3);
    d::set_draw_color(p.ink);
    let align = Align::Inside | Align::Left | Align::Clip;
    if let Some((prefix, key)) = hint.split_once('⌘') {
        let leading = d::width(prefix).ceil() as i32;
        d::draw_text2(prefix, x + 6, y, leading, 18, align);
        Control::CommandKey.draw(
            (x + 12 + leading, center_y),
            Size::Small,
            p.theme,
            p.ink,
            false,
        );
        d::draw_text2(key, x + 22 + leading, y, width - 28 - leading, 18, align);
    } else {
        d::draw_text2(hint, x + 6, y, width - 12, 18, align);
    }
    width
}

fn tab_strip(p: Palette) -> Color {
    match p.theme {
        Theme::Slate => Color::color_average(p.paper, p.chrome, 0.83),
        _ => Color::color_average(p.chrome, p.paper, 0.75),
    }
}

pub(crate) fn panel(colors: &Colors, chrome: bool, footer: bool) -> Frame {
    let mut panel = Frame::new(0, 0, 0, 0, None);
    let colors = colors.clone();
    panel.draw(move |widget| {
        let p = colors.get();
        d::set_draw_color(if chrome { p.chrome } else { p.paper });
        d::draw_rectf(widget.x(), widget.y(), widget.w(), widget.h());
        d::set_draw_color(p.line);
        let y = if footer {
            widget.y()
        } else {
            widget.y() + widget.h() - 1
        };
        d::draw_line(widget.x(), y, widget.x() + widget.w(), y);
    });
    panel
}

pub(crate) fn input() -> Input {
    let mut input = Input::new(0, 0, 0, 0, None);
    input.set_frame(FrameType::FlatBox);
    input.set_text_size(14);
    input
}

pub(crate) fn apply_input_theme(input: &mut impl InputExt, palette: Palette) {
    input.set_frame(FrameType::FlatBox);
    input.set_color(palette.paper);
    input.set_text_color(palette.ink);
    input.set_selection_color(palette.selection);
    input.set_cursor_color(palette.accent);
}

pub(crate) fn input_hint<I: InputExt + WidgetBase + Clone + 'static>(
    input: &mut I,
    hint: &'static str,
    multiline: bool,
    colors: &Colors,
) {
    let menu_colors = colors.clone();
    let colors = colors.clone();
    input.draw(move |input| {
        if input.has_focus() || !input.value().is_empty() {
            return;
        }
        let p = colors.get();
        let (y, h) = if multiline {
            (input.y() + 2, 20)
        } else {
            (input.y(), input.h())
        };
        d::set_font(Font::Helvetica, input.text_size());
        d::set_draw_color(p.muted);
        d::draw_text2(
            hint,
            input.x() + 3,
            y,
            input.w() - 6,
            h,
            Align::Inside | Align::Left | Align::Clip,
        );
    });
    input.super_handle_first(false);
    input.handle(move |input, event| {
        redraw_on_focus(input, event);
        popup::field(input, event, &menu_colors)
    });
}

pub(crate) fn input_border<I: InputExt + Clone + 'static>(
    frame: &mut Frame,
    input: &I,
    colors: &Colors,
) {
    let input = input.clone();
    let colors = colors.clone();
    frame.draw(move |widget| {
        let palette = colors.get();
        let (x, y, w, h) = (widget.x(), widget.y(), widget.w(), widget.h());
        let focused =
            app::focus().is_some_and(|focus| focus.as_widget_ptr() == input.as_widget_ptr());
        d::set_draw_color(palette.paper);
        appearance::fill_rounded(x, y, w, h, 6);
        d::set_draw_color(if focused {
            palette.accent
        } else {
            palette.line
        });
        d::draw_rounded_rect(x, y, w, h, 6);
    });
}

// The window may be inactive or minimized. Test the control and every
// enclosing panel, and require attachment to this editor window.
pub(crate) fn visible_in_window(widget: &impl WidgetExt, window: &Window) -> bool {
    if !widget.visible() {
        return false;
    }
    let mut current = widget.parent();
    while let Some(group) = current {
        if group.as_widget_ptr() == window.as_widget_ptr() {
            return true;
        }
        if !group.visible() {
            return false;
        }
        current = group.parent();
    }
    false
}

pub(crate) fn redraw_on_focus(widget: &impl WidgetExt, event: Event) {
    if matches!(event, Event::Focus | Event::Unfocus) {
        appearance::redraw_region(widget, 9);
    }
}

pub(crate) fn set_visible(widget: &mut impl WidgetExt, visible: bool) {
    if visible != widget.visible() {
        if visible {
            widget.show();
        } else {
            widget.hide();
        }
    }
}

// Spread any shortage across the widest labels first. Short names should
// never force a neighbor to lose its extension while there is room to show it.
fn fit_tabs(widths: &mut [i32], available: i32) {
    if widths.is_empty() || widths.iter().sum::<i32>() <= available {
        return;
    }
    let mut low = 0;
    let mut high = TAB_MAX;
    while low < high {
        let cap = (low + high + 1) / 2;
        if widths.iter().map(|&w| w.min(cap)).sum::<i32>() <= available {
            low = cap;
        } else {
            high = cap - 1;
        }
    }
    let mut extra = available - widths.iter().map(|&w| w.min(low)).sum::<i32>();
    for w in widths.iter_mut().filter(|w| **w > low) {
        *w = low + i32::from(extra > 0);
        extra = extra.saturating_sub(1);
    }
}

// Keep recognizable ends when comparing close variants such as CargoService
// and CargoService.old. A very narrow tab already has a language icon, so the
// distinguishing part of the stem takes precedence over the extension.
pub(crate) fn tab_label(label: &str, width: i32, measure: impl Fn(&str) -> f64) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let width = f64::from(width);
    if measure(label) <= width {
        return label.to_owned();
    }
    if label.starts_with("Compare: ") && measure("Compare") <= width {
        return "Compare".into();
    }
    // Prefer the distinguishing folder when the whole duplicate name
    // cannot fit. Keep a private tab's privacy prefix under all conditions.
    if let Some((name, folder)) = label.split_once(" · ")
        && name != "Private"
        && !folder.is_empty()
    {
        let budget = width - measure("… · ");
        let mut dir = "";
        for (i, ch) in folder.grapheme_indices(true) {
            if measure(&folder[..i + ch.len()]) > budget * 0.62 {
                break;
            }
            dir = &folder[..i + ch.len()];
        }
        // Prefer a complete stem over a cut-off extension. The adjacent
        // file icon carries the type and the folder distinguishes the pair.
        if !dir.is_empty()
            && let Some((stem, _)) = name.rsplit_once('.')
            && !stem.is_empty()
        {
            let candidate = format!("{stem} · {dir}");
            if measure(&candidate) <= width {
                return candidate;
            }
        }
        let mut prefix = "";
        for (i, ch) in name.grapheme_indices(true) {
            if measure(&name[..i + ch.len()]) + measure(dir) > budget {
                break;
            }
            prefix = &name[..i + ch.len()];
        }
        if !dir.is_empty() && !prefix.is_empty() {
            return format!("{prefix}… · {dir}");
        }
    }
    compact_name(label, width, measure)
}

// File lists and tabs share the same grapheme-safe middle truncation. File
// names in lists never carry the reserved Compare or duplicate-tab prefixes.
pub(crate) fn compact_name(label: &str, width: f64, measure: impl Fn(&str) -> f64) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if measure(label) <= width {
        return label.to_owned();
    }
    let (stem, extension) = match label.rsplit_once('.') {
        Some((name, ext))
            if !name.is_empty()
                && ext.len() <= 8
                && !ext.contains(' ')
                && !label.starts_with("Private · ") =>
        {
            let ext = &label[name.len()..];
            // Two files with the same stem must not silently lose their
            // distinguishing extensions in a crowded strip.
            let spare = width - measure(ext);
            let keep = spare >= measure("Ab…xyz");
            (name, if keep { ext } else { "" })
        }
        _ => (label, ""),
    };
    let mut tail = "";
    let budget = width - measure(extension) - measure("…");
    for (i, _) in stem.grapheme_indices(true).rev().take(4) {
        if measure(&stem[i..]) > budget * 0.45 {
            break;
        }
        tail = &stem[i..];
    }
    // Keep a letter before a compound extension so the ellipsis is
    // distinct from the dot in names like "CargoService.old.java".
    if tail.starts_with('.')
        && let Some((i, _)) = stem[..stem.len() - tail.len()]
            .grapheme_indices(true)
            .next_back()
        && measure(&stem[i..]) <= budget * 0.55
    {
        tail = &stem[i..];
    }
    let spare = budget - measure(tail);
    let mut head = "";
    for (i, cluster) in stem.grapheme_indices(true).take(64) {
        let candidate = &stem[..i + cluster.len()];
        if measure(candidate) > spare || candidate.len() + tail.len() >= stem.len() {
            break;
        }
        head = candidate;
    }
    format!("{head}…{tail}{extension}")
}

pub(crate) fn label(text: &str) -> Frame {
    let mut frame = Frame::new(0, 0, 0, 0, text);
    frame.set_label_size(13);
    frame.set_label_color(Color::Foreground);
    frame.set_align(Align::Inside | Align::Left | Align::Clip);
    frame
}

fn default_order() -> Vec<usize> {
    [4, 5, 6]
        .into_iter()
        .chain(7..7 + PINNABLE.len())
        .chain([0, 1, 2, 3])
        .collect()
}
impl Ui {
    pub fn restore_tools(&mut self, saved: &[usize]) {
        let mut order = Vec::new();
        for i in saved
            .iter()
            .copied()
            .take(self.chrome_buttons.len())
            .chain(default_order())
        {
            if i < self.chrome_buttons.len() && !order.contains(&i) {
                order.push(i);
            }
        }
        self.toolbar_order = order;
    }
    pub fn reorder_tool(&mut self, index: usize, x: i32, y: i32) -> bool {
        let Some(from) = self.toolbar_order.iter().position(|&i| i == index) else {
            return false;
        };
        let Some(to) = self.toolbar_order.iter().position(|&i| {
            let b = &self.chrome_buttons[i];
            b.visible()
                && (b.x() - 1..b.x() + b.w() + 1).contains(&x)
                && (b.y()..b.y() + b.h()).contains(&y)
        }) else {
            return false;
        };
        if from == to {
            return false;
        }
        self.toolbar_order.remove(from);
        self.toolbar_order.insert(to, index);
        self.layout();
        self.window.redraw();
        true
    }
}

#[cfg(test)]
mod tab_layout_tests {
    use super::*;
    #[test]
    fn narrow_search_results_preserve_the_end_of_file_names() {
        let measure = |s: &str| s.chars().count() as f64 * 7.;
        let name = compact_name("CargoService.old.java", 119., measure);
        assert!(name.starts_with("Cargo") && name.ends_with(".old.java") && name.contains('…'));
        assert!(measure(&name) <= 119.);
        assert!(!name.contains("…."));
        assert_eq!(tab_label("Orders.java · web", 99, measure), "Orders · web");
        assert_eq!(
            compact_name("Compare: notes", 110., measure),
            "Compare: notes"
        );
    }
    #[test]
    fn narrow_tabs_preserve_different_extensions_for_the_same_stem() {
        let measure = |s: &str| s.chars().count() as f64 * 7.;
        let a = tab_label("dispatch.log", 70, measure);
        let b = tab_label("dispatch.xml", 70, measure);
        assert!(a.ends_with(".log") && b.ends_with(".xml"));
        assert!(measure(&a) <= 70. && measure(&b) <= 70.);
    }

    #[test]
    fn crowded_tabs_distinguish_file_variants_without_splitting_graphemes() {
        use unicode_segmentation::UnicodeSegmentation;
        let measure = |s: &str| s.graphemes(true).count() as f64 * 7.;
        let a = tab_label("CargoService.java · api", 66, measure);
        let b = tab_label("CargoService.java · web", 66, measure);
        assert!(a.ends_with("api") && b.ends_with("web") && measure(&a) <= 66.);
        let old = tab_label("CargoService.old.java", 66, measure);
        let new = tab_label("CargoService.java", 66, measure);
        assert!(
            old.ends_with("old") && new.ends_with("ice"),
            "{old} / {new}"
        );
        assert_eq!(
            tab_label("Compare: CargoService.java", 66, measure),
            "Compare"
        );
        assert!(tab_label("CargoService.old.java", 106, measure).ends_with(".java"));
        assert_eq!(tab_label("👩🏽‍💻abcdefgक्ष", 35, measure), "👩🏽‍💻ab…क्ष");
    }

    #[test]
    fn same_prefix_and_suffix_need_distinct_titles() {
        let measure = |s: &str| s.chars().count() as f64 * 7.;
        for pair in [
            [
                "Compare: ShipmentProductionController.java",
                "Compare: ShipmentStagingController.java",
            ],
            [
                "Orders.java · shipment-production-api",
                "Orders.java · shipment-staging-api",
            ],
            [
                "ShipmentProductionController.java",
                "ShipmentStagingController.java",
            ],
        ] {
            let hints = titles::differences(&pair.map(str::to_string));
            for width in [65, 92, 132, 204] {
                let [a, b] = [0, 1].map(|i| titles::fit(pair[i], hints[i], width, measure));
                assert_ne!(a, b, "Ambiguous captions for {pair:?} at {width}");
                assert!(measure(&a) <= width as f64 && measure(&b) <= width as f64);
            }
        }
    }

    #[test]
    fn compact_duplicate_tabs_retain_the_environment() {
        let measure = |s: &str| s.chars().count() as f64 * 7.;
        let pair = ["production", "staging"]
            .map(|env| format!("DeliverySettings.json · shipment-{env}-api"));
        let offsets = titles::differences(&pair);
        for width in [77, 130, 205, 288] {
            for (i, env) in ["production", "staging"].iter().enumerate() {
                let caption = titles::fit(&pair[i], offsets[i], width, measure);
                assert!(caption.contains(env), "{width} pt: {caption}");
                assert!(measure(&caption) <= width as f64);
                if width >= 130 {
                    assert!(caption.starts_with("Del"));
                }
            }
        }
    }

    #[test]
    fn unified_captions_keep_graphemes_and_use_spare_room() {
        use unicode_segmentation::UnicodeSegmentation;
        let measure = |s: &str| s.graphemes(true).count() as f64 * 7.;
        let pair = ["Data.json · account-👩🏽‍💻-json", "Data.json · account-🧑🏻‍💻-json"];
        let offsets = titles::differences(&pair.map(str::to_string));
        let compact = titles::combined(pair, [offsets[0], offsets[1]], 147, measure);
        assert!(
            compact.contains("👩🏽‍💻") && compact.contains("🧑🏻‍💻"),
            "{compact}"
        );
        assert!(measure(&compact) <= 147.);
        for pair in [
            ["A", "DeliverySettings.json"],
            ["DeliverySettings.json", "A"],
        ] {
            assert_eq!(
                titles::combined(pair, [0, 0], 189, measure),
                pair.join("  →  ")
            );
        }
    }

    #[test]
    fn tab_fit_preserves_short_names_and_constrains_total_width() {
        let mut widths = [193, 116, 128, 207, 120];
        fit_tabs(&mut widths, 665);
        assert_eq!(widths, [151, 116, 128, 150, 120]);
        fit_tabs(&mut widths, 580);
        assert_eq!(widths, [116; 5]);
        fit_tabs(&mut widths, 1000);
        assert_eq!(widths, [116; 5]);
    }
}
