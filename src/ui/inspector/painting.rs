use super::*;

fn caption(text: &str, bounds: (i32, i32, i32, i32), color: Color, size: i32, bold: bool) {
    let (x, y, w, h) = bounds;
    d::set_font(
        if bold {
            Font::HelveticaBold
        } else {
            Font::Helvetica
        },
        size,
    );
    d::set_draw_color(color);
    let label = compact_name(text, w as f64, d::width);
    d::draw_text2(
        &label,
        x,
        y,
        w,
        h,
        Align::Inside | Align::Left | Align::Clip,
    );
}

pub(super) fn paint(frame: &Frame, info: &Summary, p: Palette) {
    let (x, y, w, h) = (frame.x(), frame.y(), frame.w(), frame.h());
    d::set_draw_color(p.chrome);
    d::draw_rectf(x, y, w, h);
    d::set_draw_color(p.line);
    d::draw_line(x, y, x, y + h - 1);
    for offset in [35, 104, row_bounds(4, h).0 - 5, row_bounds(6, h).0 - 5] {
        let edge = if offset == 35 { 1 } else { 15 };
        d::draw_line(x + edge, y + offset, x + w - edge, y + offset);
    }
    Control::Sliders.draw((x + 23, y + 18), Size::Compact, p.theme, p.muted, false);
    caption("File Inspector", (x + 40, y, w - 82, 36), p.ink, 13, true);
    if let Some(identity) = &info.identity {
        if identity.private {
            Control::Lock.draw((x + 24, y + 53), Size::Standard, p.theme, p.ink, false);
        } else if let Some(icon) = info.icon {
            icon.draw((x + 24, y + 53), Size::FileTab, p.theme, p.chrome);
        }
        caption(
            &identity.name,
            (x + 40, y + 42, w - 54, 22),
            p.ink,
            13,
            true,
        );
        let muted = appearance::legible(p.muted, p.chrome);
        caption(
            &identity.short_location(),
            (x + 16, y + 63, w - 29, 18),
            muted,
            12,
            false,
        );
        caption(&info.status, (x + 16, y + 81, w - 29, 18), muted, 12, false);
    }
    caption(
        "Text settings",
        (x + 16, y + 108, w - 32, 23),
        appearance::legible(p.muted, p.chrome),
        12,
        true,
    );
}

pub(super) fn paint_field(
    b: &Button,
    name: &str,
    action: Action,
    p: Palette,
    motion: &Rc<Cell<crate::motion::Hover>>,
) {
    let (x, y, w, h) = (b.x(), b.y(), b.w(), b.h());
    let cy = y + h / 2;
    let focus = appearance::focused(b);
    let hover = b.active() && appearance::hovered(b);
    let surface = if focus || hover { p.focus } else { p.chrome };
    d::set_draw_color(p.chrome);
    d::draw_rectf(x, y, w, h);
    if focus || hover {
        d::set_draw_color(surface);
        appearance::fill_rounded(x, y + 1, w, h - 2, 6);
        if focus {
            d::set_draw_color(p.accent);
            d::draw_rounded_rect(x, y + 1, w - 1, h - 3, 6);
        }
    }
    let ink = appearance::legible(if b.active() { p.ink } else { p.muted }, surface);
    let muted = appearance::legible(p.muted, surface);
    if action == Action::Counts {
        action_icon(action).draw((x + 13, cy), Size::Compact, p.theme, muted, false);
        caption(name, (x + 29, y, w - 45, h), ink, 12, false);
        Control::Right.draw((x + w - 9, cy), Size::Small, p.theme, muted, false);
        return;
    }
    let label = b.label();
    let value = label.strip_prefix(name).unwrap_or_default().trim();
    if matches!(action, Action::ToggleReadOnly | Action::ToggleWrap) {
        crate::motion::Hover::retarget(motion, b, value == "On");
        action_icon(action).draw((x + 14, cy), Size::Compact, p.theme, muted, false);
        caption(name, (x + 29, y, w - 75, h), ink, 12, false);
        appearance::draw_switch(x + w - 38, cy - 9, motion.get().value(), p);
        return;
    }
    d::set_font(Font::Helvetica, 12);
    let label_width = d::width("Line endings").ceil() as i32 + 14;
    let left = x + label_width;
    let field_width = w - label_width - 3;
    caption(name, (x + 6, y, label_width - 8, h), ink, 12, false);
    let height = (h - 5).min(24);
    let box_y = cy - height / 2;
    let field = p.paper;
    d::set_draw_color(field);
    appearance::fill_rounded(left, box_y, field_width, height, 5);
    d::set_draw_color(if hover { p.accent } else { p.line });
    d::draw_rounded_rect(left, box_y, field_width - 1, height - 1, 5);
    let glyph = if !b.active() {
        Control::Lock
    } else {
        Control::Down
    };
    let color = appearance::legible(ink, field);
    glyph.draw(
        (left + field_width - 13, cy),
        Size::Small,
        p.theme,
        color,
        false,
    );
    caption(
        value,
        (left + 8, box_y, field_width - 30, height),
        color,
        12,
        false,
    );
}
