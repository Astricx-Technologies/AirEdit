//! Footer controls share an in-window hint. A separate tooltip window can end
//! up underneath the pointer when the footer sits against the screen edge.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Hint {
    Indentation,
    Wrap(bool),
}

impl Hint {
    pub fn label(self) -> &'static str {
        match self {
            Self::Indentation => "Change indentation",
            Self::Wrap(true) => "Turn word wrap off",
            Self::Wrap(false) => "Turn word wrap on",
        }
    }
}

pub(super) fn control(
    button: &mut Button,
    colors: &Colors,
    hint: &Rc<Cell<Option<Hint>>>,
    notice: &Frame,
    wrap: bool,
) {
    let mut notice = notice.clone();
    let hint = hint.clone();
    let inside = Rc::new(Cell::new(crate::motion::Hover::new()));
    let hover = inside.clone();
    button.handle(move |button, event| {
        match event {
            Event::Enter => {
                crate::motion::Hover::retarget(&hover, button, true);
                hint.set(Some(if wrap {
                    Hint::Wrap(button.value())
                } else {
                    Hint::Indentation
                }));
                notice.redraw();
            }
            Event::Hide | Event::Leave => {
                crate::motion::Hover::retarget(&hover, button, false);
                // A delayed Leave must not clear the adjacent control's hint.
                if hint
                    .get()
                    .is_some_and(|h| matches!(h, Hint::Wrap(_)) == wrap)
                {
                    hint.set(None);
                    notice.redraw();
                }
            }
            Event::Focus | Event::Unfocus => (),
            _ => return false,
        }
        button.redraw();
        false
    });
    let colors = colors.clone();
    button.draw(move |button| {
        let p = colors.get();
        let (x, y, w, h) = (button.x(), button.y(), button.w(), button.h());
        d::set_draw_color(p.chrome);
        d::draw_rectf(x, y, w, h);
        let on = wrap && button.value();
        let hover = inside.get().value();
        if hover > 0. || on {
            d::set_draw_color(if on {
                p.focus
            } else {
                Color::color_average(p.focus, p.chrome, 0.55 * hover)
            });
            appearance::fill_rounded(x, y, w, h, 6);
        }
        if appearance::focused(button) {
            d::set_draw_color(p.accent);
            d::draw_rounded_rect(x + 1, y + 1, w - 2, h - 2, 5);
        }
        if wrap {
            let color = if on {
                appearance::legible(p.accent, p.focus)
            } else {
                p.muted
            };
            Control::Wrap.draw((x + w / 2, y + h / 2), Size::Compact, p.theme, color, on);
        } else {
            d::set_font(Font::Helvetica, 13);
            d::set_draw_color(p.ink);
            d::draw_text2(
                &button.label(),
                x,
                y,
                w,
                h,
                Align::Center | Align::Inside | Align::Clip,
            );
        }
    });
}

pub(super) fn branch_width(text: i32, width: i32, reserved: i32) -> i32 {
    // The menu glyph, chevron and padding take 48 points. Leave room for
    // short notices, including the permanent private-tab recovery warning.
    (text + 48).clamp(74, (width - reserved - 50 - 130).max(74))
}

#[test]
fn git_labels_use_the_available_footer_space() {
    assert_eq!(branch_width(31, 1100, 490), 79);
    assert_eq!(branch_width(230, 1100, 490), 278);
    assert_eq!(branch_width(820, 1100, 490), 430);
    assert_eq!(branch_width(230, 680, 490), 74);
}
