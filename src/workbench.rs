use crate::{
    actions::{Action, Message},
    appearance::{self, ButtonLook, Colors},
    icons::{Control, FileIcon, PaletteIcon},
    ui,
};
use fltk::{
    app,
    button::Button,
    draw as d,
    enums::{Align, Color, Font, FrameType},
    frame::Frame,
    group::Group,
    menu::{Choice, MenuFlag},
    prelude::*,
    table::{Table, TableContext},
    valuator::{Scrollbar, ScrollbarType},
    window::Window,
};
use std::{cell::RefCell, rc::Rc};

pub(crate) mod lens;
mod preview;
mod reading;
pub use reading::{LiveLog, LogResult, Utility};
mod compare;
mod json_pad;
pub use json_pad::JsonPad;
pub(crate) mod delimited;
pub mod git;
pub(crate) mod grid;
pub(crate) mod hex;
pub(crate) mod json_diff;
pub(crate) mod keyed;
pub(crate) use compare::{COMPARE_WINDOW, CompareReuse, Source as CompareSource, review_ranges};
pub use compare::{CompareView, Comparison, PaneSource, PreparedComparison};
mod git_view;
mod select;
mod settings;

pub use git_view::{Event as GitEvent, GitView};
pub use settings::{Setting, SettingsState};

pub struct Page {
    pub group: Group,
    pub icon: PaletteIcon,
    pub git: Option<GitView>,
    pub hex: Option<Box<hex::View>>,
    pub json_pad: Option<JsonPad>,
    pub utility: Option<Utility>,
    pub comparison: Option<CompareView>,
    pub visual_choice: Option<Choice>,
    layout: Box<dyn FnMut(i32, i32, i32, i32)>,
}

impl Page {
    pub fn preview_choice(&mut self, colors: &Colors) {
        if let Some(choice) = self.visual_choice.as_mut() {
            let icons = if self.comparison.is_some() {
                compare::MODES
            } else {
                &[]
            };
            select::preview(choice, colors, icons);
        }
    }

    pub fn place(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.group.resize(x, y, w, h);
        let h = if let Some(view) = &mut self.comparison {
            view.place_history(x, y, w, h)
        } else {
            h
        };
        (self.layout)(x, y, w, h);
        if let Some(view) = self.hex.as_mut() {
            view.place(x, y, w, h);
        }
        if let Some(view) = &mut self.comparison {
            view.place_initial_view(y + h);
        } else if let Some(json) = self.json_pad.as_mut() {
            json.place_panes();
        }
    }

    pub fn settings(
        window: &Window,
        colors: &Colors,
        sender: app::Sender<Message>,
        state: SettingsState,
        profile: Rc<std::cell::Cell<crate::session::Profile>>,
        library: &crate::recipe::Library,
    ) -> Self {
        settings::create(window, colors, sender, state, profile, library)
    }

    pub fn close(mut self, window: &mut Window) {
        if let Some(view) = &mut self.comparison {
            view.detach();
        }
        self.group.hide();
        window.remove(&self.group);
        app::delete_widget(self.group);
    }
}

fn start(window: &Window) -> (Group, Frame) {
    window.begin();
    let group = Group::new(0, 0, 0, 0, None);
    let frame = Frame::new(0, 0, 0, 0, None);
    (group, frame)
}

fn surface(paper: &mut Frame, colors: &Colors) {
    let colors = colors.clone();
    paper.draw(move |frame| {
        d::set_draw_color(colors.get().paper);
        d::draw_rectf(frame.x(), frame.y(), frame.w(), frame.h());
    });
}

fn end(window: &Window, group: &mut Group) {
    group.end();
    window.end();
    group.hide();
}

fn button(text: &str, glyph: Option<Control>, look: ButtonLook, colors: &Colors) -> Button {
    appearance::button(text, glyph, look, colors)
}

fn action(
    text: &str,
    glyph: Option<Control>,
    look: ButtonLook,
    colors: &Colors,
    sender: app::Sender<Message>,
    action: Action,
) -> Button {
    let mut widget = button(text, glyph, look, colors);
    if !text.is_empty() && !action.hint(crate::session::Profile::Native).is_empty() {
        widget.set_tooltip(&action.tooltip(text, crate::session::Profile::Native));
    }
    widget.set_callback(move |_| sender.send(Message::Do(action)));
    widget
}

fn caption(frame: &mut Frame, value: &str, colors: &Colors, bold: bool) {
    frame.set_label(value);
    let colors = colors.clone();
    frame.draw(move |frame| {
        let p = colors.get();
        d::set_draw_color(p.chrome);
        d::draw_rectf(frame.x(), frame.y(), frame.w(), frame.h());
        d::set_draw_color(p.line);
        d::draw_line(
            frame.x(),
            frame.y() + frame.h() - 1,
            frame.x() + frame.w(),
            frame.y() + frame.h() - 1,
        );
        text(
            &frame.label(),
            (frame.x() + 12, frame.y(), frame.w() - 20, frame.h()),
            if bold {
                Font::HelveticaBold
            } else {
                Font::Helvetica
            },
            13,
            p.ink,
        );
    });
}

fn text(value: &str, (x, y, w, h): (i32, i32, i32, i32), font: Font, size: i32, color: Color) {
    d::set_draw_color(color);
    d::set_font(font, size);
    d::draw_text2(value, x, y, w, h, Align::Inside | Align::Left | Align::Clip);
}

fn themed_label(value: &str, colors: &Colors) -> Frame {
    let mut label = ui::label(value);
    label.super_draw(false);
    let palette = colors.clone();
    label.draw(move |label| {
        let p = palette.get();
        text(
            &label.label(),
            (label.x(), label.y(), label.w(), label.h()),
            Font::Helvetica,
            13,
            p.ink,
        );
    });
    label
}

fn choice(labels: &[&str], colors: &Colors) -> Choice {
    picker(labels.iter().copied(), &[], colors)
}

fn picker<'a>(
    labels: impl Iterator<Item = &'a str>,
    icons: &'static [(&str, Control)],
    colors: &Colors,
) -> Choice {
    let mut pick = Choice::new(0, 0, 0, 0, None);
    pick.set_text_size(13);
    pick.set_color(colors.get().chrome);
    pick.set_text_color(colors.get().ink);
    select::style(&mut pick, colors, icons);
    for label in labels {
        // Add raw menu entries so path and branch slashes remain text.
        pick.add(label, fltk::enums::Shortcut::None, MenuFlag::Normal, |_| {});
    }
    pick.set_value(0);
    pick
}

fn columns(source: &str) -> usize {
    source
        .chars()
        .map(|ch| match ch {
            '\t' => 4,
            ch if ch.is_ascii() => 1,
            _ => 2,
        })
        .sum()
}

fn code_width(columns: usize) -> i32 {
    d::set_font(ui::EDITOR_FONT, 13);
    (d::width("M") * columns as f64).ceil() as i32
}

fn fit_compare_scrollbar(scrollbar: &mut Scrollbar, available: i32, columns: usize, size: i32) {
    d::set_font(ui::EDITOR_FONT, size);
    let content = (d::width("M") * columns as f64).ceil() as i32;
    let overflow = (content - available).max(0);
    scrollbar.set_bounds(0.0, f64::from(overflow));
    let minimum = 26. / (scrollbar.w() - 18).max(52) as f32;
    scrollbar
        .set_slider_size((available.max(1) as f32 / content.max(1) as f32).clamp(minimum, 1.0));
    scrollbar.set_value(scrollbar.value().clamp(0.0, f64::from(overflow)));
    if overflow == 0 {
        scrollbar.hide();
    } else {
        scrollbar.show();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Normal,
    Removed,
    Added,
    Header,
}

#[derive(Clone)]
pub struct Line {
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub text: String,
    pub style: Vec<u8>,
    pub mark: Mark,
}

/// Keep spoken row names short even for a large CSV field or a log line.
#[cfg(any(target_os = "macos", windows, test))]
fn spoken_excerpt(value: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if value.is_empty() {
        return "blank".to_owned();
    }
    let mut end = value.len().min(1024);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    let mut limit = 0;
    for (i, part) in value[..end].grapheme_indices(true).take(240) {
        if i + part.len() == end && end < value.len() {
            break;
        }
        limit = i + part.len();
    }
    let mut result = value[..limit].to_owned();
    if limit < value.len() {
        result.push('…');
    }
    result
}

#[test]
fn spoken_rows_limit_work_without_splitting_joined_characters() {
    assert_eq!(spoken_excerpt(""), "blank");
    let joined = "👩🏽‍💻";
    let prefix = "x".repeat(239);
    assert_eq!(
        spoken_excerpt(&format!("{prefix}{joined}z")),
        format!("{prefix}{joined}…")
    );
    assert_eq!(
        spoken_excerpt(&format!("a{}", "\u{301}".repeat(100_000))),
        "…"
    );
    assert_eq!(spoken_excerpt(&"a".repeat(240)), "a".repeat(240));
}

fn table() -> Table {
    let mut table = Table::new(0, 0, 0, 0, None);
    table.end();
    table.set_scrollbar_size(9);
    table.set_row_height_all(19);
    table
}

fn draw_diff_line(
    line: Option<&Line>,
    (x, y, w, h): (i32, i32, i32, i32),
    p: crate::appearance::Palette,
    unified_gutter: Option<i32>,
    one_sided: Option<bool>,
    offset: i32,
    size: i32,
) {
    let mark = line.map_or(Mark::Normal, |line| line.mark);
    let (sign_color, surface) = match mark {
        Mark::Normal => (p.ink, p.paper),
        Mark::Header => (p.ink, p.highlight),
        Mark::Added | Mark::Removed => {
            compare::change_colors(p, one_sided.unwrap_or(matches!(mark, Mark::Added)))
        }
    };
    d::push_clip(x, y, w, h);
    d::set_draw_color(surface);
    d::draw_rectf(x, y, w, h);
    if let Some(line) = line {
        let unified = unified_gutter.is_some();
        let width = unified_gutter.unwrap_or(40);
        let number = |number: Option<usize>| number.map_or(String::new(), |n| n.to_string());
        let (first, second) = if unified {
            (line.old, line.new)
        } else {
            (line.old.or(line.new), None)
        };
        d::set_font(ui::EDITOR_FONT, (size - 2).max(10));
        d::set_draw_color(p.muted);
        let column = if unified { width / 2 } else { 36 };
        d::draw_text2(&number(first), x + 4, y, column - 9, h, Align::Right);
        if unified {
            d::draw_text2(
                &number(second),
                x + column + 4,
                y,
                column - 9,
                h,
                Align::Right,
            );
        }
        let sign = match mark {
            Mark::Added => "+",
            Mark::Removed => "−",
            _ => "",
        };
        text(sign, (x + width, y, 13, h), ui::EDITOR_FONT, 12, sign_color);
        d::set_font(ui::EDITOR_FONT, size);
        let left = x + width + 14;
        let mut at = left - offset;
        d::push_clip(left, y, (w - width - 14).max(1), h);
        let mut start = 0;
        while start < line.text.len() && at < x + w {
            let style = line.style.get(start).copied().unwrap_or(b'A');
            let end = if start >= line.style.len() {
                line.text.len()
            } else {
                line.text[start..]
                    .char_indices()
                    .skip(1)
                    .find_map(|(offset, _)| {
                        (line.style.get(start + offset).copied().unwrap_or(b'A') != style)
                            .then_some(start + offset)
                    })
                    .unwrap_or(line.text.len())
            };
            let segment = &line.text[start..end];
            let expanded = if segment.contains('\t') {
                std::borrow::Cow::Owned(segment.replace('\t', "    "))
            } else {
                segment.into()
            };
            let color = p
                .syntax
                .get(style.saturating_sub(b'A') as usize)
                .copied()
                .unwrap_or(p.ink);
            let width = d::width(&expanded).ceil() as i32;
            if at + width > left {
                let color = if style == crate::syntax::CURRENT_MATCH {
                    d::set_draw_color(p.selection);
                    d::draw_rectf(at, y, width, h);
                    appearance::legible(p.ink, p.selection)
                } else {
                    color
                };
                text(
                    &expanded,
                    (at, y, width + 1, h),
                    ui::EDITOR_FONT,
                    size,
                    color,
                );
            }
            at += width;
            start = end;
        }
        d::pop_clip();
    }
    d::pop_clip();
}

struct CodePad {
    editor: fltk::text::TextEditor,
    buffer: Rc<crate::buffer::Buffer>,
    styles: Rc<crate::buffer::Buffer>,
}

impl CodePad {
    fn new(colors: &Colors, source: &str) -> Self {
        Self::shared(colors, Rc::new(crate::buffer::Buffer::new(source, true)))
    }
    fn shared(colors: &Colors, buffer: Rc<crate::buffer::Buffer>) -> Self {
        Self::with_wrap(colors, buffer, true)
    }

    fn with_wrap(colors: &Colors, buffer: Rc<crate::buffer::Buffer>, wrap: bool) -> Self {
        let mut editor = crate::motion::editor();
        let styles = Rc::new(crate::buffer::Buffer::new("", false));
        crate::buffer::Buffer::attach(&editor, Some(&buffer));
        editor.set_text_font(ui::EDITOR_FONT);
        editor.set_text_size(13);
        editor.set_linenumber_font(ui::EDITOR_FONT);
        editor.set_linenumber_size(11);
        editor.maintain_absolute_top_line_number(true);
        editor.set_linenumber_width(42);
        editor.set_linenumber_align(Align::Right);
        editor.set_linenumber_format("%d  ");
        editor.set_frame(FrameType::FlatBox);
        editor.set_scrollbar_size(9);
        if wrap {
            editor.wrap_mode(fltk::text::WrapMode::AtBounds, 0);
        }
        let p = colors.get();
        editor.set_color(p.paper);
        editor.set_text_color(p.ink);
        editor.set_linenumber_fgcolor(p.muted);
        editor.set_linenumber_bgcolor(p.paper);
        editor.set_selection_color(p.selection);
        editor.set_cursor_color(p.accent);
        styles.attach_styles(&editor, &p.editor_styles(ui::EDITOR_FONT, 13));
        Self {
            editor,
            buffer,
            styles,
        }
    }

    fn apply_theme(&mut self, p: crate::appearance::Palette) {
        self.apply_metrics(p, 13, 0);
    }

    fn apply_metrics(&mut self, p: crate::appearance::Palette, size: i32, spacing: i32) {
        self.editor.set_text_font(ui::EDITOR_FONT);
        self.editor.set_text_size(size);
        self.editor.set_linenumber_font(ui::EDITOR_FONT);
        self.editor.set_linenumber_size((size - 2).max(10));
        self.editor.set_linenumber_width((size * 3).max(42));
        self.editor.set_color(p.paper);
        self.editor.set_text_color(p.ink);
        self.editor.set_linenumber_fgcolor(p.muted);
        self.editor.set_linenumber_bgcolor(p.paper);
        self.editor.set_selection_color(p.selection);
        self.editor.set_cursor_color(p.accent);
        appearance::editor_scrollbars(&self.editor, p.paper, p);
        self.styles.attach_styles(
            &self.editor,
            &p.spaced_editor_styles(ui::EDITOR_FONT, size, spacing),
        );
    }

    fn protect(&mut self, colors: &Colors, sender: app::Sender<Message>) {
        self.bind_events(colors, sender, true, Rc::default());
    }

    fn bind_events(
        &mut self,
        colors: &Colors,
        sender: app::Sender<Message>,
        readonly: bool,
        spacing: Rc<std::cell::Cell<i32>>,
    ) {
        self.editor.super_handle_first(false);
        let palette = colors.clone();
        #[cfg(target_os = "macos")]
        let input_spacing = spacing.clone();
        self.editor.draw(move |editor| {
            let p = palette.get();
            appearance::clean_editor_rails(editor, p.paper);
            #[cfg(target_os = "macos")]
            if !readonly {
                let (_, top) = appearance::row_geometry(editor, input_spacing.get());
                ui::composition::draw(editor, p, top);
            }
        });
        let theme = colors.clone();
        let mut wheel = crate::motion::Wheel::default();
        self.editor.handle(move |editor, event| match event {
            _ if wheel.handle(editor, event, spacing.get()) => true,
            _ if ui::popup::code(editor, event, &theme, readonly) => true,
            #[cfg(target_os = "macos")]
            _ if !readonly && ui::composition::handle(editor, event, None) => true,
            fltk::enums::Event::KeyDown
                if crate::buffer::Buffer::handle_cluster_key(editor, readonly) =>
            {
                true
            }
            _ if !readonly => false,
            fltk::enums::Event::Paste => true,
            fltk::enums::Event::KeyDown => {
                use fltk::enums::Key;
                if let Some(action) = crate::actions::shortcuts::workbench_shortcut(false) {
                    sender.send(Message::Do(action));
                    return true;
                }
                let key = app::event_key();
                let primary = if cfg!(target_os = "macos") {
                    app::is_event_command()
                } else {
                    app::is_event_ctrl()
                };
                !(matches!(
                    key,
                    Key::Left
                        | Key::Right
                        | Key::Up
                        | Key::Down
                        | Key::Home
                        | Key::End
                        | Key::PageUp
                        | Key::PageDown
                ) || primary && [Key::from_char('a'), Key::from_char('c')].contains(&key))
            }
            _ => false,
        });
    }
}

impl Drop for CodePad {
    fn drop(&mut self) {
        if !self.editor.was_deleted() {
            crate::buffer::Buffer::attach(&self.editor, None);
        }
    }
}
