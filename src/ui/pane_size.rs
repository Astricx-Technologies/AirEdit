//! A divider owns a preferred proportion, independent of the current sidebar
//! and window bounds. A comparison has its own grip above the transfer buttons.
use super::*;
use std::time::Instant;

const MIN_PANE: i32 = 200;
const STEP: f32 = 0.08;
const DURATION: f32 = 0.19;

fn limit(w: i32, gap: i32, fraction: f32, stacked: bool) -> f32 {
    let minimum = if stacked { 80 } else { MIN_PANE };
    let min = ((minimum + (gap + 1) / 2) as f32 / w.max(1) as f32).clamp(0.25, 0.5);
    fraction.clamp(min, 1. - min)
}

fn target(current: f32, right: bool, action: Action) -> f32 {
    let delta = if right { -STEP } else { STEP };
    match action {
        Action::WidenPane => current + delta,
        Action::NarrowPane => current - delta,
        _ => 0.5,
    }
}

pub(crate) struct Sizing {
    sender: Sender<Message>,
    page: Option<u64>,
    gap: i32,
    fraction: Cell<f32>,
    stacked: Cell<bool>,
    other_fraction: Cell<f32>,
    pending: Cell<Option<i32>>,
    tween: Cell<Option<(Instant, f32, f32)>>,
    scheduled: Cell<bool>,
}

impl Sizing {
    pub(crate) fn new(sender: Sender<Message>, page: Option<u64>, gap: i32) -> Rc<Self> {
        Rc::new(Self {
            sender,
            page,
            gap,
            fraction: Cell::new(0.5),
            stacked: Cell::default(),
            other_fraction: Cell::new(0.5),
            pending: Cell::default(),
            tween: Cell::default(),
            scheduled: Cell::default(),
        })
    }

    // JSON Tools can switch orientation during a window or sidebar resize.
    // Remember the user's horizontal and vertical proportions separately.
    pub(crate) fn stack(&self, stacked: bool) {
        if self.stacked.replace(stacked) != stacked {
            self.restore(self.other_fraction.replace(self.preferred()));
        }
    }

    fn constrained(&self, width: i32, value: f32) -> f32 {
        limit(width, self.gap, value, self.stacked.get())
    }

    pub(crate) fn middle(&self, width: i32) -> i32 {
        (width as f32 * self.constrained(width, self.fraction.get())).round() as i32
    }

    // A swapped file keeps its own share of the available space.
    pub(crate) fn preferred(&self) -> f32 {
        self.tween
            .get()
            .map_or(self.fraction.get(), |(_, _, goal)| goal)
    }
    pub(crate) fn restore(&self, fraction: f32) {
        self.cancel();
        self.fraction.set(fraction);
    }

    pub(super) fn cancel(&self) {
        self.pending.set(None);
        self.tween.set(None);
    }

    fn schedule(&self, animate: bool) {
        if !self.scheduled.replace(true) {
            let (sender, page) = (self.sender, self.page);
            let send = move || sender.send(Message::ResizePanes(page));
            if animate {
                app::add_timeout3(crate::motion::FRAME, move |_| send());
            } else {
                send();
            }
        }
    }

    fn animate(&self, goal: f32) {
        let from = self.fraction.get();
        self.pending.set(None);
        self.tween.set(Some((Instant::now(), from, goal)));
        self.schedule(false);
    }

    pub(crate) fn adjust(&self, action: Action, right: bool, width: i32) {
        let current = self.constrained(width, self.preferred());
        self.animate(self.constrained(width, target(current, right, action)));
    }

    pub(super) fn drag(&self, x: i32) {
        self.tween.set(None);
        self.pending.set(Some(x));
        self.schedule(false);
    }

    // Consume only the last position in a burst. Timers send a page id,
    // never a pointer to the old controls after closing or swapping files.
    pub(crate) fn advance(&self, start: i32, width: i32) -> i32 {
        self.scheduled.set(false);
        if let Some(x) = self.pending.take() {
            let part = (x - start) as f32 / width.max(1) as f32;
            self.fraction.set(self.constrained(width, part));
        } else if let Some((time, from, to)) = self.tween.get() {
            let t = time.elapsed().as_secs_f32() / DURATION;
            if t >= 1. || from == to || crate::motion::reduced() {
                self.tween.set(None);
                self.fraction.set(to);
            } else {
                self.fraction
                    .set(from + (to - from) * crate::motion::spring(t));
                self.schedule(true);
            }
        }
        start + self.middle(width)
    }

    pub(crate) fn grip(self: &Rc<Self>, colors: &Colors) -> Frame {
        let mut grip = Frame::new(0, 0, 0, 0, None);
        let theme = colors.clone();
        let hover = Rc::new(Cell::new(false));
        let active = hover.clone();
        let wide = self.gap > 8;
        grip.set_tooltip("Drag to resize panes · Double-click to balance");
        grip.super_draw(false);
        grip.draw(move |frame| {
            let p = theme.get();
            let (x, y, w, h) = (frame.x(), frame.y(), frame.w(), frame.h());
            // A centered divider can move out from under a stationary pointer
            // without a Leave event. Check both hit testing and popup ownership.
            let over = active.get()
                && app::event_inside_widget(frame)
                && app::belowmouse::<Frame>()
                    .is_some_and(|w| w.as_widget_ptr() == frame.as_widget_ptr());
            d::set_draw_color(if over {
                Color::color_average(p.accent, p.chrome, 0.12)
            } else {
                p.chrome
            });
            d::draw_rectf(x, y, w, h);
            d::set_draw_color(p.line);
            if h < w && !wide {
                d::draw_rectf(x, y, w, 1);
                d::draw_rectf(x, y + h - 1, w, 1);
                d::set_draw_color(if over { p.accent } else { p.muted });
                for dx in [-5, 0, 5] {
                    appearance::fill_rounded(x + w / 2 + dx - 1, y + h / 2 - 1, 3, 3, 1);
                }
                return;
            }
            d::draw_rectf(x, y, 1, h);
            d::draw_rectf(x + w - 1, y, 1, h);
            if wide {
                d::draw_rectf(x, y + h - 1, w, 1);
            }
            d::set_draw_color(if over { p.accent } else { p.muted });
            for offset in [-5, 0, 5] {
                let top = y + h / 2 + offset - 1;
                if wide {
                    for dx in [-3, 2] {
                        appearance::fill_rounded(x + w / 2 + dx, top, 2, 2, 1);
                    }
                } else {
                    appearance::fill_rounded(x + w / 2 - 1, top, 3, 3, 1);
                }
            }
        });
        let sizing = self.clone();
        let mut origin = None;
        grip.handle(move |frame, event| {
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if matches!(event, Event::Drag | Event::Released) {
                crate::editor::visual_qa::native::use_test_point();
            }
            let stacked = sizing.stacked.get();
            let pointer = if stacked {
                app::event_y()
            } else {
                app::event_x()
            };
            let indicate = |frame: &mut Frame, over: bool| {
                if hover.replace(over) != over {
                    if let Some(mut window) = frame.window() {
                        window.set_cursor(if over {
                            if stacked {
                                fltk::enums::Cursor::NS
                            } else {
                                fltk::enums::Cursor::WE
                            }
                        } else {
                            fltk::enums::Cursor::Default
                        });
                    }
                    frame.redraw();
                }
            };
            match event {
                Event::Push
                    if app::event_mouse_button() == app::MouseButton::Left
                        && !popup::is_context(event) =>
                {
                    if app::event_clicks() {
                        origin = None;
                        indicate(frame, false);
                        sizing.animate(0.5);
                    } else {
                        sizing.cancel();
                        let mid = if stacked {
                            frame.y() + frame.h() / 2
                        } else {
                            frame.x() + frame.w() / 2
                        };
                        origin = Some((pointer, mid, false, stacked));
                    }
                    true
                }
                Event::Drag | Event::Released => {
                    let finish = event == Event::Released;
                    let grabbed = origin.is_some();
                    if let Some((at, mid, moved, vertical)) = origin.take()
                        && vertical == stacked
                    {
                        // Preserve the grab offset even at the edge of the 44 pt handle.
                        let dx = pointer - at;
                        let moved = moved || dx.abs() >= 2;
                        if !finish {
                            origin = Some((at, mid, moved, stacked));
                        }
                        if moved {
                            sizing.drag(mid + dx);
                        }
                    }
                    if finish {
                        indicate(frame, grabbed && app::event_inside_widget(frame));
                    }
                    true
                }
                Event::Enter | Event::Move | Event::Leave => {
                    indicate(frame, event != Event::Leave || origin.is_some());
                    true
                }
                Event::Hide | Event::Deactivate => {
                    origin = None;
                    sizing.restore(sizing.preferred());
                    indicate(frame, false);
                    false
                }
                _ => false,
            }
        });
        grip
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_columns_stay_usable_when_the_sidebar_takes_space() {
        for gap in [7, 44] {
            for width in 596..=2100 {
                for ratio in [0., 0.25, 0.5, 0.75, 1.] {
                    let center = (limit(width, gap, ratio, false) * width as f32).round() as i32;
                    let left = center - gap / 2;
                    let right = width - left - gap;
                    assert!(left >= MIN_PANE && right >= MIN_PANE);
                    if ratio == 0.5 {
                        assert!((left - right).abs() <= 2);
                    }
                }
            }
        }
    }

    #[test]
    fn keyboard_adjustments_follow_the_focused_document() {
        for right in [true, false] {
            let wider = target(0.5, right, Action::WidenPane);
            assert_eq!(wider < 0.5, right);
            assert!((target(wider, right, Action::NarrowPane) - 0.5).abs() < 0.0001);
            assert_eq!(target(wider, right, Action::BalancePanes), 0.5);
        }
    }
}
