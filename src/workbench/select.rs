use super::*;
use fltk::enums::{Event, Key};
use std::cell::Cell;

type Icons = &'static [(&'static str, Control)];

pub(super) fn style(control: &mut Choice, colors: &Colors, icons: Icons) {
    style_with_icon(control, colors, icons, None);
}

pub(super) fn style_with_icon(
    control: &mut Choice,
    colors: &Colors,
    icons: Icons,
    fallback: Option<Control>,
) {
    let colors = colors.clone();
    control.super_draw(false);
    let open = Rc::new(Cell::new(false));
    let drawn = open.clone();
    let palette = colors.clone();
    control.draw(move |control| {
        let p = palette.get();
        let (x, y, w, h) = (control.x(), control.y(), control.w(), control.h());
        // A change of selection invalidates only the control. Paint the
        // paper first so successive draws cannot darken its curved edges.
        d::set_draw_color(p.paper);
        d::draw_rectf(x, y, w, h);
        let focused = drawn.get() || appearance::focused(control);
        let hovered = app::event_inside_widget(control) && control.active();
        d::set_draw_color(if focused || hovered {
            p.paper
        } else {
            p.chrome
        });
        appearance::fill_rounded(x, y, w, h, 6);
        d::set_draw_color(if focused {
            p.accent
        } else if hovered {
            p.muted
        } else {
            p.line
        });
        d::draw_rounded_rect(x, y, w, h, 6);
        if let Some(value) = control.choice() {
            let mut inset = 10;
            if let Some(icon) = icons
                .get(control.value() as usize)
                .map(|v| v.1)
                .or(fallback)
            {
                d::set_font(Font::Helvetica, 13);
                // Keep the label intact before spending space on the glyph.
                if d::width(&value).ceil() as i32 + 56 <= w {
                    icon.draw(
                        (x + 17, y + h / 2),
                        crate::icons::Size::Standard,
                        p.theme,
                        if control.active() {
                            appearance::legible(p.accent, p.chrome)
                        } else {
                            p.muted
                        },
                        false,
                    );
                    inset += 22;
                }
            }
            text(
                &value.replace("\\/", "/"),
                (x + inset, y, w - 23 - inset, h),
                Font::Helvetica,
                13,
                if control.active() { p.ink } else { p.muted },
            );
        }
        Control::Down.draw(
            (x + w - 14, y + h / 2),
            crate::icons::Size::Compact,
            p.theme,
            p.muted,
            false,
        );
    });
    control.super_handle_first(false);
    control.handle(move |control, event| {
        if !control.active() {
            return false;
        }
        if event == Event::Push
            || event == Event::KeyDown
                && matches!(
                    app::event_key(),
                    Key::Enter | Key::KPEnter | Key::Down | Key::Up
                )
            || event == Event::KeyDown && app::event_key() == Key::from_char(' ')
        {
            if !open.get() {
                show(control, &colors, open.clone(), icons);
            }
            return true;
        }
        if matches!(
            event,
            Event::Focus | Event::Unfocus | Event::Enter | Event::Leave
        ) {
            appearance::redraw_region(control, 1);
        }
        false
    });
}

fn show(control: &mut Choice, colors: &Colors, open: Rc<Cell<bool>>, icons: Icons) {
    use crate::ui::popup::{self, Anchor, Item};
    let Some(owner) = control.window() else {
        return;
    };
    let labels: Vec<_> = (0..control.size())
        .filter_map(|index| {
            control
                .text(index)
                .map(|text| (index, text.replace("\\/", "/")))
        })
        .collect();
    if labels.is_empty() || app::grab().is_some() {
        return;
    }
    let selected = labels
        .iter()
        .position(|(index, _)| *index == control.value());
    let entries = labels
        .iter()
        .map(|(id, label)| match icons.get(*id as usize) {
            Some((_, icon)) if *id != control.value() => Item::command(label, *icon),
            _ => Item::option(label.clone()),
        })
        .collect();
    let mut selector = control.clone();
    open.set(true);
    control.redraw();
    popup::show(
        Anchor::Control(
            owner.x() + control.x(),
            owner.y() + control.y(),
            control.w(),
            control.h(),
        ),
        entries,
        selected,
        colors,
        move |index| {
            open.set(false);
            if selector.was_deleted() {
                return;
            }
            selector.redraw();
            if let Some((id, _)) = labels.get(index) {
                selector.set_value(*id);
                selector.do_callback();
            }
        },
    );
}

pub(super) fn preview(control: &mut Choice, colors: &Colors, icons: Icons) {
    show(control, colors, Rc::new(Cell::new(false)), icons);
}
