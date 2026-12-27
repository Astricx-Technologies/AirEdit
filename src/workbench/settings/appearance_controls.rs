use super::*;
use crate::appearance::Palette;

pub(super) fn surface(rect: (i32, i32, i32, i32), radius: i32, color: Color) {
    d::set_draw_color(color);
    appearance::fill_rounded(rect.0, rect.1, rect.2, rect.3, radius);
}

// Each button paints a slice of the same rounded track so a redraw of
// either neighbor cannot leave the old selection or double the border.
fn track(b: &Button, first: bool, last: bool, divider: bool, p: Palette) {
    let (x, y, w, h) = (b.x(), b.y(), b.w(), b.h());
    let left = if first { 0 } else { 8 };
    let right = if last { 0 } else { 8 };
    d::push_clip(x, y, w, h);
    surface((x - left, y, w + left + right, h), 7, p.line);
    surface(
        (x - left + 1, y + 1, w + left + right - 2, h - 2),
        6,
        p.chrome,
    );
    if !first && divider {
        d::set_draw_color(p.line);
        d::draw_rectf(x, y + 5, 1, h - 10);
    }
    d::pop_clip();
}

pub(super) fn segment(b: &Button, p: Palette, selected: bool, first: bool, last: bool) {
    let (x, y, w, h) = (b.x(), b.y(), b.w(), b.h());
    track(b, first, last, true, p);
    let focused = appearance::focused(b);
    if focused {
        surface((x, y, w, h), 7, p.ink);
    }
    let fill = if selected {
        if p.theme == Theme::HighContrast {
            p.accent
        } else {
            appearance::legible(p.accent, Color::White)
        }
    } else if b.value() || appearance::hovered(b) {
        p.focus
    } else {
        p.chrome
    };
    let inset = if focused { 2 } else { 1 };
    surface(
        (x + inset, y + inset, w - 2 * inset, h - 2 * inset),
        6,
        fill,
    );
    d::set_draw_color(appearance::legible(
        if selected { Color::White } else { p.ink },
        fill,
    ));
    d::set_font(Font::Helvetica, 13);
    d::draw_text2(&b.label(), x, y, w, h, Align::Center);
}

fn miniature(x: i32, y: i32, w: i32, h: i32, p: Palette) {
    surface((x, y, w, h), 5, p.paper);
    surface((x, y, w, 17), 5, p.chrome);
    d::draw_rectf(x, y + 9, w, 8);
    d::set_draw_color(p.line);
    d::draw_rectf(x, y + 16, w, 1);
    for i in 0..3 {
        appearance::disc(
            x + 9 + 8 * i,
            y + 8,
            2,
            Color::color_average(p.muted, p.chrome, 0.72),
        );
    }
    let start = x + 12;
    let available = w - 24;
    for (line, parts) in [
        [
            (0, 28, p.syntax[1]),
            (31, 23, p.syntax[4]),
            (57, 19, p.muted),
        ],
        [
            (9, 18, p.syntax[1]),
            (30, 24, p.syntax[6]),
            (57, 34, p.syntax[2]),
        ],
        [
            (9, 22, p.syntax[4]),
            (34, 16, p.muted),
            (53, 13, p.syntax[1]),
        ],
        [(0, 10, p.muted), (0, 0, p.paper), (0, 0, p.paper)],
    ]
    .into_iter()
    .enumerate()
    {
        for (offset, fraction, color) in parts {
            if fraction > 0 {
                surface(
                    (
                        start + offset * available / 100,
                        y + 24 + line as i32 * 9,
                        fraction * available / 100,
                        4,
                    ),
                    2,
                    color,
                );
            }
        }
    }
}

pub(super) fn preview(b: &Button, p: Palette, theme: Theme, selected: bool) {
    let (x, y, w, h) = (b.x(), b.y(), b.w(), b.h());
    surface(
        (x, y, w, h),
        8,
        if selected {
            p.accent
        } else if appearance::hovered(b) {
            p.muted
        } else {
            p.line
        },
    );
    surface(
        (x + 1, y + 1, w - 2, h - 2),
        7,
        if selected { p.accent } else { p.paper },
    );
    let inset = 4;
    if selected {
        surface((x + 2, y + 2, w - 4, h - 4), 6, p.paper);
    }
    let render = |mode| {
        miniature(
            x + inset,
            y + inset,
            w - 2 * inset,
            h - 2 * inset,
            Palette::new(mode),
        )
    };
    if theme == Theme::System {
        // Show automatic switching even when the OS currently matches Light.
        d::push_clip(x, y, w / 2, h);
        render(Theme::White);
        d::pop_clip();
        d::push_clip(x + w / 2, y, w - w / 2, h);
        render(Theme::Slate);
        d::pop_clip();
    } else {
        render(theme);
    }
}

pub(super) fn value(frame: &Frame, value: &str, p: Palette) {
    let (x, y, w, h) = (frame.x(), frame.y(), frame.w(), frame.h());
    d::set_draw_color(p.line);
    d::draw_rectf(x, y, w, h);
    d::set_draw_color(p.paper);
    d::draw_rectf(x + 1, y + 1, w - 2, h - 2);
    d::set_font(Font::Helvetica, 13);
    d::set_draw_color(p.ink);
    d::draw_text2(value, x, y, w, h, Align::Center);
}

pub(super) fn step(b: &Button, p: Palette, increment: bool, available: bool) {
    let (x, y, w, h) = (b.x(), b.y(), b.w(), b.h());
    track(b, !increment, increment, false, p);
    if appearance::focused(b) {
        surface((x, y, w, h), 6, p.accent);
        surface((x + 2, y + 2, w - 4, h - 4), 5, p.paper);
    } else if available && (b.value() || appearance::hovered(b)) {
        surface((x + 1, y + 1, w - 2, h - 2), 5, p.focus);
    }
    let icon = if increment {
        Control::Plus
    } else {
        Control::Minus
    };
    icon.draw(
        (x + w / 2, y + h / 2),
        crate::icons::Size::Compact,
        p.theme,
        if available {
            p.ink
        } else {
            Color::color_average(p.muted, p.chrome, 0.50)
        },
        false,
    );
}

pub(super) fn code_sample(frame: &Frame, size: i32, spacing: i32, p: Palette) {
    let (x, y, w, h) = (frame.x(), frame.y(), frame.w(), frame.h());
    surface((x, y, w, h), 7, p.line);
    surface((x + 1, y + 1, w - 2, h - 2), 6, p.paper);
    d::push_clip(x + 6, y + 3, w - 12, h - 6);
    // Match the styled editor, including its additional line-height entry.
    d::set_font(ui::EDITOR_FONT, size + spacing);
    let height = d::height();
    d::set_font(ui::EDITOR_FONT, size);
    let compact = d::width("let id = 42;") > f64::from(w - 24);
    let lines = if compact {
        [
            [("id", 4), (" = ", 0), ("42", 1)],
            [("id", 4), (" != ", 0), ("0", 1)],
        ]
    } else {
        [
            [("let ", 1), ("id = ", 0), ("42;", 4)],
            [("id ", 0), ("!= ", 1), ("0", 4)],
        ]
    };
    let dy = height.min((h - 4 - d::height()).max(1));
    let baseline = y + (h - dy + d::height()) / 2 - d::descent();
    for (line, tokens) in lines.into_iter().enumerate() {
        let mut left = (x + 12) as f64;
        for (part, style) in tokens {
            d::set_draw_color(p.syntax[style]);
            d::draw_text(part, left.round() as i32, baseline + line as i32 * dy);
            left += d::width(part);
        }
    }
    d::pop_clip();
}
