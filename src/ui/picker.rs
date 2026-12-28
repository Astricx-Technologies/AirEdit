//! Specialized inspectors keep the same search, keyboard and focus handling
//! as Quick Open. A masked row never stores the value or its length.
use super::*;

pub(crate) const MASKED: &str = "Masked values · Inspect configuration";
pub(crate) const TOOLBAR: &str = "Customize toolbar";

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Panel {
    Keys,
    Tools,
}
impl Panel {
    pub fn from_title(title: &str) -> Option<Self> {
        match title {
            MASKED => Some(Self::Keys),
            TOOLBAR => Some(Self::Tools),
            _ => None,
        }
    }

    pub fn caption(self, frame: &Frame, p: Palette) {
        let (x, y, w) = (frame.x(), frame.y(), frame.w());
        let (icon, heading, hint, column) = match self {
            Self::Keys => (
                Control::Lock,
                "Configuration",
                "Values stay hidden until you choose a source line.",
                "Key",
            ),
            Self::Tools => (
                Control::Sliders,
                TOOLBAR,
                "Pin actions here. Drag them on the toolbar to reorder.",
                "Action",
            ),
        };
        d::set_draw_color(p.chrome);
        appearance::fill_rounded(x, y + 3, 36, 36, 9);
        icon.draw(
            (x + 18, y + 21),
            Size::FileTab,
            p.theme,
            appearance::legible(p.accent, p.chrome),
            false,
        );
        line(
            heading,
            (x + 47, y, w - 48, 22),
            Font::HelveticaBold,
            16,
            p.ink,
        );
        line(
            hint,
            (x + 47, y + 22, w - 48, 19),
            Font::Helvetica,
            12,
            p.muted,
        );
        d::set_draw_color(p.line);
        d::draw_line(x, y + 117, x + w, y + 117);
        line(
            column,
            (x + 27, y + 91, w / 2, 24),
            Font::HelveticaBold,
            12,
            p.muted,
        );
        match self {
            Self::Keys => {
                line(
                    "Value",
                    (x + w - 196, y + 91, 88, 24),
                    Font::HelveticaBold,
                    12,
                    p.muted,
                );
                line(
                    "Source",
                    (x + w - 81, y + 91, 72, 24),
                    Font::HelveticaBold,
                    12,
                    p.muted,
                );
            }
            Self::Tools => {
                line(
                    "Pinned",
                    (x + w - 70, y + 91, 61, 24),
                    Font::HelveticaBold,
                    12,
                    p.muted,
                );
            }
        }
    }
}

fn line(value: &str, (x, y, w, h): (i32, i32, i32, i32), font: Font, size: i32, color: Color) {
    d::set_font(font, size);
    d::set_draw_color(color);
    d::draw_text2(
        &title_prefix(value, w.max(1)),
        x,
        y,
        w.max(1),
        h,
        Align::Inside | Align::Left | Align::Clip,
    );
}

pub(super) fn inspector_row(
    data: &Row,
    area: (i32, i32, i32, i32),
    p: Palette,
    active: bool,
) -> bool {
    let (x, y, w, h) = area;
    let ink = if active {
        appearance::legible(p.accent, p.focus)
    } else {
        p.ink
    };
    match data.sample {
        Some(Sample::Masked(number)) => {
            line(&data.title, (x + 35, y, w - 237, h), EDITOR_FONT, 13, ink);
            // Identical marks for every row, including empty and nested values.
            d::set_draw_color(p.muted);
            for i in 0..6 {
                appearance::fill_rounded(x + w - 204 + i * 8, y + h / 2 - 2, 4, 4, 2);
            }
            line(
                &format!("Line {number}"),
                (x + w - 89, y, 83, h),
                Font::Helvetica,
                12,
                ink,
            );
        }
        Some(Sample::Tool(pinned)) => {
            let end = x + w - 76;
            let cap = draw_shortcut(data.shortcut, end, y + h / 2, p);
            line(
                &data.title,
                (x + 35, y, w - 123 - cap, h),
                Font::Helvetica,
                13,
                ink,
            );
            let glyph = if pinned {
                Control::CheckedBox
            } else {
                Control::EmptyBox
            };
            glyph.draw(
                (x + w - 49, y + h / 2),
                Size::Standard,
                p.theme,
                if pinned {
                    appearance::legible(p.accent, p.focus)
                } else {
                    p.muted
                },
                pinned,
            );
        }
        _ => return false,
    }
    true
}
