use crate::{
    icons::{Control, Size},
    session::Theme,
};
use fltk::{
    app,
    button::Button,
    draw as d,
    enums::{Align, Color, Event, Font, FrameType, LabelType},
    prelude::*,
    table::{Table, TableContext},
    text::{StyleTableEntryExt, TextAttr},
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub theme: Theme,
    pub paper: Color,
    pub chrome: Color,
    pub ink: Color,
    pub muted: Color,
    pub line: Color,
    pub accent: Color,
    pub removed: Color,
    pub focus: Color,
    // Text selection must stand out even inside the tinted current line.
    // Lists, menus and pane headers keep the quieter focus color.
    pub selection: Color,
    pub highlight: Color,
    pub find: Color,
    pub syntax: [Color; 8],
}

// Keep selection text readable with bright accents and imported themes.
// Cache sRGB linearization so rendering a row requires no exponentiation.
pub(crate) fn luminance(color: Color) -> f32 {
    let (r, g, b) = color.to_rgb();
    rgb_luminance([r, g, b])
}

pub(crate) fn rgb_luminance([r, g, b]: [u8; 3]) -> f32 {
    static LINEAR: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    let linear = LINEAR.get_or_init(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    0.2126 * linear[r as usize] + 0.7152 * linear[g as usize] + 0.0722 * linear[b as usize]
}

pub fn legible(preferred: Color, on: Color) -> Color {
    let bg = luminance(on) + 0.05;
    let meets = |ink: Color| {
        let fg = luminance(ink) + 0.05;
        fg.max(bg) >= 4.5 * fg.min(bg)
    };
    if meets(preferred) {
        return preferred;
    }
    let end = if bg > 0.229 {
        Color::Black
    } else {
        Color::White
    };
    for step in 1..10 {
        let adjusted = Color::color_average(preferred, end, 1. - step as f32 / 10.);
        if meets(adjusted) {
            return adjusted;
        }
    }
    end
}

impl Palette {
    pub fn new(theme: Theme) -> Self {
        let theme = match theme {
            Theme::System => crate::theme::system(),
            Theme::Custom => Theme::White,
            theme => theme,
        };
        let c = Color::from_hex;
        let (paper, chrome, ink, muted, line, accent, focus, highlight, find, tones) = match theme {
            Theme::White => (
                0xffffff,
                0xf4f6f9,
                0x202635,
                0x606d81,
                0xdce2ea,
                0x0878ed,
                0xe5f1ff,
                0xdbebff,
                0xffedaa,
                [
                    0x202635, 0x095dd3, 0xa34514, 0x4d7156, 0x087969, 0x2958bc, 0x855200, 0x087969,
                ],
            ),
            Theme::Slate => (
                0x101319,
                0x161a20,
                0xe8eaee,
                0xa2adbc,
                0x303642,
                0x0a84ff,
                0x263f5d,
                0x1b2a3e,
                0x544422,
                [
                    0xe8eaee, 0x65c4fa, 0xf1ad73, 0x9aa8bb, 0x74ddcc, 0xf1d779, 0xa1c7fa, 0x85e0b6,
                ],
            ),
            Theme::HighContrast => (
                0x000000,
                0x141414,
                0xffffff,
                0xe1e1e1,
                0x888888,
                0x9debd9,
                0x15564e,
                0x202e35,
                0x5b4713,
                [
                    0xffffff, 0xe8c6ff, 0xffd86e, 0xd4e2eb, 0x8fdbff, 0xffa372, 0x9cffd8, 0xd3e4ee,
                ],
            ),
            Theme::System | Theme::Custom => unreachable!("theme was resolved"),
        };
        Self {
            theme,
            paper: c(paper),
            chrome: c(chrome),
            ink: c(ink),
            muted: c(muted),
            line: c(line),
            accent: c(accent),
            removed: c(match theme {
                Theme::White => 0xa13945,
                Theme::Slate => 0xf19aa4,
                Theme::HighContrast => 0xffa7ae,
                Theme::System | Theme::Custom => unreachable!("theme was resolved"),
            }),
            focus: c(focus),
            selection: c(match theme {
                Theme::White => 0x9fcaff,
                Theme::Slate => 0x305a86,
                Theme::HighContrast => 0x096e5c,
                Theme::System | Theme::Custom => unreachable!("theme was resolved"),
            }),
            highlight: c(highlight),
            find: c(find),
            syntax: tones.map(c),
        }
    }

    pub fn custom(theme: &crate::theme::Custom) -> Self {
        let mut palette = Self::new(theme.base.theme());
        let colors = &theme.colors;
        for (field, custom) in [
            (&mut palette.paper, colors.background),
            (&mut palette.chrome, colors.chrome),
            (&mut palette.ink, colors.text),
            (&mut palette.muted, colors.muted),
            (&mut palette.line, colors.border),
            (&mut palette.accent, colors.accent),
            (&mut palette.focus, colors.selection),
            (&mut palette.selection, colors.selection),
            (&mut palette.highlight, colors.active_line),
            (&mut palette.find, colors.find),
            (&mut palette.removed, colors.removed),
        ] {
            if let Some(color) = custom {
                *field = Color::from_hex(color.0);
            }
        }
        if let Some(syntax) = colors.syntax {
            palette.syntax = syntax.map(|color| Color::from_hex(color.0));
        } else if colors.text.is_some() {
            palette.syntax[0] = palette.ink;
        }
        palette
    }

    pub fn editor_styles(self, font: Font, size: i32) -> Vec<StyleTableEntryExt> {
        let mut styles = Vec::with_capacity(20);
        for (attr, bgcolor) in [
            (TextAttr::None, self.paper),
            (TextAttr::BgColorExt, self.highlight),
        ] {
            for color in self.syntax {
                styles.push(StyleTableEntryExt {
                    color,
                    font,
                    size,
                    attr,
                    bgcolor,
                });
            }
        }
        for bgcolor in [self.find, self.selection, self.selection, self.find] {
            styles.push(StyleTableEntryExt {
                color: legible(self.ink, bgcolor),
                font,
                size,
                attr: TextAttr::BgColor,
                bgcolor,
            });
        }
        styles
    }

    pub fn spaced_editor_styles(
        self,
        font: Font,
        size: i32,
        spacing: i32,
    ) -> Vec<StyleTableEntryExt> {
        let mut styles = self.editor_styles(font, size);
        // U–W are used only by editable review drafts. Keep the shared
        // comparison and JSON style tables unchanged.
        for (color, tint) in [
            (self.syntax[1], self.accent),
            (self.muted, self.muted),
            (self.syntax[4], self.syntax[4]),
        ] {
            styles.push(StyleTableEntryExt {
                color,
                font,
                size,
                attr: TextAttr::BgColorExt,
                bgcolor: Color::color_average(self.paper, tint, 0.92),
            });
        }
        if spacing > 0 {
            styles.push(StyleTableEntryExt {
                size: size + spacing,
                ..styles[0]
            });
        }
        styles
    }
}

pub type Colors = Rc<Cell<Palette>>;

#[derive(Clone, Copy)]
pub enum ButtonLook {
    Quiet,
    Outline,
    Primary,
    Destructive,
    Menu,
}

pub fn button(label: &str, glyph: Option<Control>, look: ButtonLook, colors: &Colors) -> Button {
    adaptive_button(label, glyph, glyph, look, colors)
}

pub fn adaptive_button(
    label: &str,
    glyph: Option<Control>,
    compact: Option<Control>,
    look: ButtonLook,
    colors: &Colors,
) -> Button {
    let mut button = Button::new(0, 0, 0, 0, label);
    custom_button(&mut button);
    let colors = colors.clone();
    let icon_only = label.is_empty() && glyph.is_some();
    button.draw(move |widget| {
        let palette = colors.get();
        let (x, y, w, h) = (widget.x(), widget.y(), widget.w(), widget.h());
        let hovered = hovered(widget);
        let focused = focused(widget);
        let label = widget.label();
        // Compact toolbars keep their accessible names even when there
        // is only room for the icon and its pointer target.
        let glyph = if w <= 32 { compact } else { glyph };
        let icon_only = icon_only || (glyph.is_some() && w <= 32);
        let menu = matches!(look, ButtonLook::Menu);
        let text_size = if h <= 26 { 13 } else { 14 };
        let caret = menu && widget.active();
        let label_width = if menu {
            d::set_font(Font::Helvetica, text_size);
            (d::width(&label).ceil() as i32 + 2).min(w - 38)
        } else {
            w
        };
        let leading = if glyph.is_some() { 22 } else { 0 };
        let trailing = if caret { 16 } else { 0 };
        let menu_x = x + (w - leading - label_width - trailing) / 2;
        let primary = matches!(look, ButtonLook::Primary) && widget.active();
        let destructive = matches!(look, ButtonLook::Destructive) && widget.active();
        let fill = if primary && palette.theme != Theme::HighContrast {
            Color::color_average(
                palette.accent,
                Color::Black,
                if widget.value() {
                    0.68
                } else if hovered {
                    0.75
                } else {
                    0.84
                },
            )
        } else {
            palette.accent
        };
        let text = if primary {
            legible(
                if palette.theme == Theme::HighContrast {
                    palette.paper
                } else {
                    Color::White
                },
                fill,
            )
        } else if destructive {
            palette.removed
        } else if widget.active() {
            palette.ink
        } else {
            palette.muted
        };
        if primary || widget.value() || (widget.active() && hovered) {
            d::set_draw_color(if primary {
                fill
            } else if destructive {
                Color::color_average(palette.paper, palette.removed, 0.88)
            } else {
                palette.focus
            });
            fill_rounded(x, y, w, h, 6);
        }
        if focused || matches!(look, ButtonLook::Outline) {
            d::set_draw_color(if focused {
                palette.accent
            } else {
                palette.line
            });
            d::draw_rounded_rect(x, y, w, h, 6);
        }
        let trailing = !icon_only && !menu && glyph == Some(Control::Forward);
        if let Some(glyph) = glyph {
            let tint = if !primary && widget.active() && (hovered || focused || widget.value()) {
                legible(
                    palette.accent,
                    if hovered || widget.value() {
                        palette.focus
                    } else {
                        palette.paper
                    },
                )
            } else {
                text
            };
            glyph.draw(
                (
                    if icon_only {
                        x + w / 2
                    } else if trailing {
                        x + w - 17
                    } else if menu {
                        menu_x + 9
                    } else {
                        x + 17
                    },
                    y + h / 2,
                ),
                if glyph == Control::Regex {
                    Size::Compact
                } else if icon_only && w >= 26 && h >= 26 {
                    Size::Standard
                } else if h <= 28 {
                    Size::Compact
                } else {
                    Size::Standard
                },
                palette.theme,
                tint,
                widget.value(),
            );
        }
        if !icon_only {
            let gutter = if glyph.is_some() { 30 } else { 0 };
            d::set_draw_color(text);
            d::set_font(Font::Helvetica, text_size);
            d::draw_text2(
                &label,
                if menu {
                    menu_x + leading
                } else if trailing {
                    x + 10
                } else {
                    x + gutter
                },
                y,
                if menu { label_width } else { w - gutter },
                h,
                if gutter > 0 || menu {
                    Align::Left | Align::Inside | Align::Clip
                } else {
                    Align::Center
                },
            );
            if caret {
                Control::Down.draw(
                    (menu_x + leading + label_width + 8, y + h / 2),
                    Size::Compact,
                    palette.theme,
                    text,
                    false,
                );
            }
        }
    });
    button
}

pub fn custom_button(button: &mut Button) {
    button.super_draw(false);
    button.set_frame(FrameType::NoBox);
    button.set_down_frame(FrameType::NoBox);
    button.set_label_type(LabelType::None);
    button.handle(|widget, event| {
        if matches!(
            event,
            Event::Enter | Event::Leave | Event::Focus | Event::Unfocus
        ) {
            redraw_region(widget, 0);
        }
        false
    });
}

pub fn redraw_region(widget: &impl WidgetExt, padding: i32) {
    if let Some(mut window) = widget.window() {
        window.set_damage_area(
            fltk::enums::Damage::All,
            widget.x() - padding,
            widget.y() - padding,
            widget.w() + padding * 2,
            widget.h() + padding * 2,
        );
    }
}

thread_local! {
    static KEYBOARD_FOCUS: Cell<bool> = const { Cell::new(false) };
}

pub fn record_input(event: Event) {
    match event {
        Event::Push => KEYBOARD_FOCUS.set(false),
        Event::KeyDown
            if matches!(
                app::event_key(),
                fltk::enums::Key::Tab | fltk::enums::Key::Up | fltk::enums::Key::Down
            ) =>
        {
            KEYBOARD_FOCUS.set(true);
        }
        _ => (),
    }
}

pub fn hovered(button: &impl WidgetExt) -> bool {
    app::event_inside_widget(button)
        && app::belowmouse::<fltk::widget::Widget>()
            .is_some_and(|other| other.as_widget_ptr() == button.as_widget_ptr())
}

pub fn reveal_focus() {
    KEYBOARD_FOCUS.set(true);
}

pub fn keyboard_focus() -> bool {
    KEYBOARD_FOCUS.get()
}

pub fn focused(widget: &impl WidgetExt) -> bool {
    keyboard_focus() && widget.has_focus()
}

/// FLTK uses the tallest style for the row and aligns the text baseline
/// against its bottom. Keep gutter controls on the text when adding leading.
pub(crate) fn row_geometry(editor: &fltk::text::TextEditor, spacing: i32) -> (i32, i32) {
    d::set_font(editor.text_font(), editor.text_size());
    let ink = d::height();
    if spacing == 0 {
        return (ink, 0);
    }
    d::set_font(editor.text_font(), editor.text_size() + spacing);
    let height = d::height().max(ink);
    (height, height - ink)
}

pub(crate) fn disc(cx: i32, cy: i32, r: i32, color: Color) {
    d::set_draw_color(color);
    d::begin_polygon();
    d::draw_circle(f64::from(cx), f64::from(cy), f64::from(r));
    d::end_polygon();
}

pub(crate) fn draw_switch(x: i32, y: i32, position: f32, p: Palette) {
    switch_track(x, y, position, p, 34, 18)
}

pub(crate) fn settings_switch(x: i32, y: i32, position: f32, p: Palette) {
    switch_track(x, y, position, p, 39, 22)
}

fn switch_track(x: i32, y: i32, position: f32, p: Palette, w: i32, h: i32) {
    let off = Color::color_average(p.muted, p.paper, 0.52);
    d::set_draw_color(Color::color_average(p.accent, off, position));
    let radius = h / 2;
    fill_rounded(x, y, w, h, radius);
    disc(
        x + radius + ((w - h) as f32 * position).round() as i32,
        y + radius,
        radius - 2,
        Color::White,
    );
}

/// Paint a rounded surface with circular corners at the current display scale.
pub(crate) fn fill_rounded(x: i32, y: i32, w: i32, h: i32, radius: i32) {
    if w <= 0 || h <= 0 {
        return;
    }
    let r = f64::from(radius).min(f64::from(w.min(h)) / 2.);
    let (left, top) = (f64::from(x) + r, f64::from(y) + r);
    let (right, bottom) = (f64::from(x + w) - r, f64::from(y + h) - r);
    d::begin_polygon();
    d::draw_arc2(left, top, r, 90., 180.);
    d::draw_arc2(left, bottom, r, 180., 270.);
    d::draw_arc2(right, bottom, r, 270., 360.);
    d::draw_arc2(right, top, r, 0., 90.);
    d::end_polygon();
}

// FLTK hardcodes BorderBox for tooltip windows. Retain its one-point
// insets, with a low-contrast edge that follows the actual surface color.
pub(crate) fn install_border_box() {
    fn draw_border(x: i32, y: i32, w: i32, h: i32, color: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        d::set_draw_color(color);
        d::draw_rectf(x, y, w, h);
        d::set_draw_color(Color::color_average(
            Color::contrast(Color::Black, color),
            color,
            0.18,
        ));
        d::draw_rect(x, y, w, h);
    }
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| app::set_frame_type_cb(FrameType::BorderBox, draw_border, 1, 1, 2, 2));
}

/// FLTK draws the outer table frame over its children. A filled outer box
/// hides both scrollbars. The inner table still paints the cells and blanks.
pub fn table_cells(
    table: &mut Table,
    mut draw: impl FnMut(&mut Table, TableContext, i32, i32, i32, i32, i32, i32) + 'static,
) {
    table.set_frame(FrameType::NoBox);
    table.draw_cell(move |table, context, row, col, x, y, w, h| {
        // Recalculated by FLTK on every table resize. Adjust the real slider
        // before its paint so mouse hit testing agrees with the visible thumb.
        if context == TableContext::StartPage {
            for mut bar in [table.scrollbar(), table.hscrollbar()] {
                if !bar.visible() {
                    continue;
                }
                let track = bar.w().max(bar.h()) - 2 * bar.w().min(bar.h());
                if track > 0 {
                    let min = (20.0 / track as f32).min(0.5);
                    if bar.slider_size() < min {
                        bar.set_slider_size(min);
                    }
                }
            }
        }
        draw(table, context, row, col, x, y, w, h);
    });
}

pub fn scrollbars<const N: usize>(
    bars: [fltk::valuator::Scrollbar; N],
    surface: Color,
    palette: Palette,
) {
    const FREE: FrameType = FrameType::FreeBoxType;
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        app::set_frame_type_cb(FREE, draw_scroll_thumb, 0, 0, 0, 0);
        app::set_frame_type_cb(
            FrameType::by_index(FREE.as_i32() as usize + 1),
            draw_scroll_thumb,
            0,
            0,
            0,
            0,
        );
    });
    for mut scrollbar in bars {
        scrollbar.set_frame(FrameType::FlatBox);
        scrollbar.set_slider_frame(FREE);
        scrollbar.set_color(surface);
        scrollbar.set_label_color(surface);
        scrollbar.set_selection_color(Color::color_average(palette.muted, surface, 0.62));
    }
}

pub fn editor_scrollbars(editor: &fltk::text::TextEditor, surface: Color, palette: Palette) {
    if let Some(pair) = text_scrollbars(editor) {
        scrollbars(pair, surface, palette);
    }
}

/// Return the visible content height so the gutter and text decorations
/// stop at the same bottom edge as the toolkit's clipped text.
pub fn clean_editor_rails(editor: &fltk::text::TextEditor, surface: Color) -> i32 {
    let Some([horizontal, vertical]) = text_scrollbars(editor) else {
        return editor.h();
    };
    d::set_draw_color(surface);
    for bar in [&horizontal, &vertical] {
        if bar.visible() && (bar.maximum() - bar.minimum()).abs() < 1.0 {
            d::draw_rectf(bar.x(), bar.y(), bar.w(), bar.h());
        }
    }
    if horizontal.visible() {
        // FLTK fills the space beneath the line-number gutter with its
        // default background. Match the rail on both sides of the editor.
        d::draw_rectf(
            editor.x(),
            horizontal.y(),
            (horizontal.x() - editor.x()).max(0),
            horizontal.h(),
        );
        if vertical.visible() {
            d::draw_rectf(vertical.x(), horizontal.y(), vertical.w(), horizontal.h());
        }
        return (horizontal.y() - editor.y()).clamp(0, editor.h().max(0));
    }
    editor.h()
}

pub(crate) fn text_scrollbars(editor: &impl DisplayExt) -> Option<[fltk::valuator::Scrollbar; 2]> {
    // Fl_Text_Display creates these two scrollbars before any derived children.
    let group = editor.as_group()?;
    let (horizontal, vertical) = (group.child(0)?, group.child(1)?);
    Some(unsafe {
        [
            fltk::valuator::Scrollbar::from_widget_ptr(horizontal.as_widget_ptr()),
            fltk::valuator::Scrollbar::from_widget_ptr(vertical.as_widget_ptr()),
        ]
    })
}

fn draw_scroll_thumb(x: i32, y: i32, w: i32, h: i32, color: Color) {
    // FLTK also uses the slider box for the square line-step areas at either end.
    // Keep those areas visually quiet while preserving its normal input behavior.
    if w <= 0 || h <= 0 || w == h {
        return;
    }
    let horizontal = w > h;
    let inset = if horizontal {
        (h - 5).max(0) / 2
    } else {
        (w - 5).max(0) / 2
    };
    let (x, y, w, h) = if horizontal {
        (x, y + inset, w, (h - 2 * inset).max(1))
    } else {
        (x + inset, y, (w - 2 * inset).max(1), h)
    };
    d::set_draw_color(color);
    d::draw_rounded_rectf(x, y, w, h, 2);
}

#[cfg(test)]
mod selection_tests {
    use super::*;

    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn current_match_stands_out_inside_the_active_line() {
        for theme in [Theme::White, Theme::Slate, Theme::HighContrast] {
            let p = Palette::new(theme);
            let styles = p.editor_styles(Font::Courier, 14);
            let style = |code: u8| styles[(code - crate::syntax::NORMAL) as usize];
            let current = style(crate::syntax::CURRENT_MATCH);
            assert_eq!(current.bgcolor, p.selection);
            assert_eq!(style(crate::syntax::CURSOR_SELECTION).bgcolor, p.selection);
            assert_ne!(current.bgcolor, style(crate::syntax::MATCH).bgcolor);
            assert!(contrast(current.bgcolor, p.highlight) >= 1.4);
            assert!(contrast(current.color, current.bgcolor) >= 4.5);
        }
    }

    #[test]
    fn imported_selection_is_retained_and_match_ink_stays_readable() {
        let theme: crate::theme::Custom = serde_json::from_str(
            r##"{"name":"Example", "colors":{"selection":"#203040","text":"#203040"}}"##,
        )
        .unwrap();
        let p = Palette::custom(&theme);
        assert_eq!(p.selection, Color::from_hex(0x203040));
        assert_eq!(p.focus, p.selection);
        let style = p.editor_styles(Font::Courier, 14)
            [(crate::syntax::CURRENT_MATCH - crate::syntax::NORMAL) as usize];
        assert!(contrast(style.color, style.bgcolor) >= 4.5);
    }
}
