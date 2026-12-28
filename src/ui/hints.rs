//! A painted hint has no native window, focus or mouse target of its own.
use super::*;
use std::time::{Duration, Instant};

const DELAY: Duration = Duration::from_millis(480);

#[derive(Default)]
pub(super) struct Hints {
    pending: Cell<Option<(Instant, i32, i32)>>,
    armed: Cell<bool>,
    shown: RefCell<Option<Hint>>,
}

struct Hint {
    x: i32,
    y: i32,
    w: i32,
    text: String,
    owner: fltk::widget::Widget,
}

impl Hint {
    fn invalidate(&self, window: &mut Window) {
        window.set_damage_area(fltk::enums::Damage::All, self.x, self.y, self.w, 26);
    }
}

impl Hints {
    pub fn clear(&self, window: &mut Window) {
        self.pending.set(None);
        if let Some(old) = self.shown.take() {
            old.invalidate(window);
        }
    }

    pub fn handle(self: &Rc<Self>, window: &mut Window, event: Event) {
        match event {
            Event::Enter | Event::Move => (),
            Event::Push
            | Event::Drag
            | Event::Leave
            | Event::Unfocus
            | Event::Hide
            | Event::KeyDown
            | Event::Shortcut
            | Event::MouseWheel => {
                self.clear(window);
                return;
            }
            _ => return,
        }
        let (x, y) = (app::event_x(), app::event_y());
        if let Some(hint) = self.shown.borrow().as_ref()
            && !hint.owner.was_deleted()
            && app::event_inside_widget(&hint.owner)
            && app::belowmouse::<fltk::widget::Widget>()
                .is_some_and(|w| w.as_widget_ptr() == hint.owner.as_widget_ptr())
            && hint.owner.tooltip().as_deref() == Some(hint.text.as_str())
            && (x < hint.x || x >= hint.x + hint.w || y < hint.y || y >= hint.y + 26)
        {
            return;
        }
        self.clear(window);
        self.pending.set(Some((Instant::now(), x, y)));
        if self.armed.replace(true) {
            return;
        }
        // A burst of mouse moves reuses one timer. Resolve the target after
        // dispatch so the underlying FLTK child has already handled Enter.
        let state = self.clone();
        let mut window = window.clone();
        app::add_timeout3(DELAY.as_secs_f64(), move |handle| {
            state.armed.set(false);
            if window.was_deleted() || !window.shown() {
                return;
            }
            let Some((start, x, y)) = state.pending.get() else {
                return;
            };
            if let Some(left) = DELAY.checked_sub(start.elapsed()) {
                state.armed.set(true);
                app::repeat_timeout3(left.as_secs_f64(), handle);
                return;
            }
            state.pending.set(None);
            if let Some(owner) = app::belowmouse::<fltk::widget::Widget>() {
                state.show(&mut window, owner, x, y);
            }
        });
    }

    pub fn show(&self, window: &mut Window, owner: fltk::widget::Widget, x: i32, y: i32) {
        if owner.was_deleted()
            || !visible_in_window(&owner, window)
            || window.w() < 60
            || window.h() < 40
        {
            return;
        }
        let Some(text) = owner.tooltip().filter(|t| !t.is_empty()) else {
            return;
        };
        self.clear(window);
        d::set_font(Font::Helvetica, 12);
        let w = (d::width(&text).ceil() as i32 + 22).min(window.w() - 12);
        let hint = Hint {
            x: (x + 10).clamp(6, window.w() - w - 6),
            y: if y + 50 > window.h() {
                (y - 36).max(6)
            } else {
                y + 18
            },
            w,
            text,
            owner,
        };
        hint.invalidate(window);
        self.shown.replace(Some(hint));
    }

    pub fn draw(&self, palette: Palette) {
        let shown = self.shown.borrow();
        let Some(Hint {
            x,
            y,
            w,
            text,
            owner,
        }) = shown.as_ref()
        else {
            return;
        };
        if owner.was_deleted() || !owner.visible_r() || !d::not_clipped(*x, *y, *w, 26) {
            return;
        }
        d::set_draw_color(palette.line);
        appearance::fill_rounded(*x, *y, *w, 26, 7);
        d::set_draw_color(palette.chrome);
        appearance::fill_rounded(x + 1, y + 1, w - 2, 24, 6);
        d::set_font(Font::Helvetica, 12);
        d::set_draw_color(palette.ink);
        let label = text.replace(['\n', '\r'], " ");
        d::draw_text2(
            &path_tail(&label, w - 18),
            x + 9,
            *y,
            w - 18,
            26,
            Align::Inside | Align::Left | Align::Clip,
        );
    }

    pub fn visible(&self) -> bool {
        self.shown.borrow().is_some()
    }
}
