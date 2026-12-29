//! The strip, not a recycled button, owns a tab drag. Keep the identities
//! from pointer down and pointer up even when a scroll changes every slot.
use super::*;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
struct Press {
    id: u64,
    pinned: bool,
    start: (i32, i32),
    point: (i32, i32),
    dragging: bool,
}

#[derive(Default)]
pub(super) struct Pointer {
    press: Cell<Option<Press>>,
    pub(super) last_tab: Cell<Option<u64>>,
    pending: Cell<bool>,
    speed: Cell<i32>,
    last: Cell<Option<Instant>>,
    fraction: Cell<f64>,
}

// Only the inner edges scroll. Crossing into the toolbar or editor cancels
// the destination, so releasing outside the strip is always safe.
fn speed(x: i32, width: i32) -> i32 {
    if !(0..width).contains(&x) {
        return 0;
    }
    let zone = 44.min(width / 3);
    let distance = x.min(width - 1 - x);
    if distance >= zone {
        return 0;
    }
    let rate = 150 + 970 * (zone - distance).pow(2) / zone.pow(2);
    if x < width / 2 { -rate } else { rate }
}

impl Pointer {
    pub fn cancel(&self, strip: &Group) -> bool {
        self.speed.set(0);
        self.last.set(None);
        self.fraction.set(0.);
        if self.press.take().is_some() {
            appearance::redraw_region(strip, 0);
            return true;
        }
        false
    }

    fn arm(&self, sender: Sender<Message>) {
        if !self.pending.replace(true) {
            app::add_timeout3(crate::motion::FRAME, move |_| sender.send(Message::TabEdge));
        }
    }

    fn track(&self, strip: &Group, sender: Sender<Message>) {
        let Some(mut p) = self.press.get() else {
            return;
        };
        p.point = app::event_coords();
        let (x, y) = p.point;
        p.dragging |= (p.start.0 - x).abs() + (p.start.1 - y).abs() >= 7;
        self.press.set(Some(p));
        let rate = if p.dragging && (strip.y()..strip.y() + strip.h()).contains(&y) {
            speed(x - strip.x(), strip.w())
        } else {
            0
        };
        if self.speed.replace(rate).signum() != rate.signum() {
            self.last.set(Some(Instant::now()));
            self.fraction.set(0.);
        }
        if rate != 0 {
            self.arm(sender);
        }
        appearance::redraw_region(strip, 0);
    }

    fn step(&self, now: Instant) -> i32 {
        let dt = self.last.replace(Some(now)).map_or(0., |last| {
            now.saturating_duration_since(last)
                .min(Duration::from_millis(32))
                .as_secs_f64()
        });
        let distance = f64::from(self.speed.get()) * dt + self.fraction.get();
        self.fraction.set(distance.fract());
        distance as i32
    }

    pub fn pressed(&self, id: Option<u64>) -> bool {
        self.press
            .get()
            .is_some_and(|p| Some(p.id) == id && !p.dragging)
    }

    pub fn marker(
        &self,
        id: Option<u64>,
        pinned: bool,
        body: &Button,
        strip: &Group,
    ) -> Option<i32> {
        let p = self.press.get()?;
        if !p.dragging || Some(p.id) == id || p.pinned != pinned {
            return None;
        }
        let (x, y) = p.point;
        let left = body.x().max(strip.x());
        let right = (body.x() + body.w() + 2).min(strip.x() + strip.w());
        let hit_end = if id == self.last_tab.get() {
            strip.x() + strip.w()
        } else {
            right
        };
        if !(left..hit_end).contains(&x) || !(strip.y()..strip.y() + strip.h()).contains(&y) {
            return None;
        }
        Some(if x < body.x() + (body.w() + 2) / 2 {
            left
        } else {
            right - 4
        })
    }

    pub fn attach(self: &Rc<Self>, group: &mut Group, slots: &[TabSlot], sender: Sender<Message>) {
        let targets: Vec<_> = slots
            .iter()
            .map(|s| {
                (
                    s.body.clone(),
                    s.close.clone(),
                    s.id.clone(),
                    s.pinned.clone(),
                )
            })
            .collect();
        let pointer = self.clone();
        let mut blank_click = false;
        group.super_handle_first(false);
        group.handle(move |strip, event| {
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if matches!(event, Event::Drag | Event::Released) {
                crate::editor::visual_qa::native::use_test_point();
            }
            let hit = |dragging: bool| {
                let (x, y) = app::event_coords();
                if !(strip.y()..strip.y() + strip.h()).contains(&y)
                    || !(strip.x()..strip.x() + strip.w()).contains(&x)
                {
                    return None;
                }
                targets.iter().find_map(|(body, close, id, pinned)| {
                    let end = if dragging && id.get() == pointer.last_tab.get() {
                        strip.x() + strip.w()
                    } else {
                        body.x() + body.w() + 2
                    };
                    if !body.visible() || !(body.x()..end).contains(&x) {
                        return None;
                    }
                    Some((
                        id.get()?,
                        pinned.get(),
                        app::event_inside_widget(close),
                        x >= body.x() + (body.w() + 2) / 2,
                    ))
                })
            };
            match event {
                Event::Push => {
                    pointer.cancel(strip);
                    let started_on_blank = std::mem::take(&mut blank_click);
                    let Some((id, pinned, close, _)) = hit(false) else {
                        if !app::event_inside_widget(strip)
                            || app::event_mouse_button() != app::MouseButton::Left
                            || popup::is_context(event)
                        {
                            return false;
                        }
                        // Both clicks must land on free space. Closing the last
                        // visible tab can uncover blank space under the pointer.
                        match app::event_clicks_num() {
                            0 => blank_click = true,
                            1 if started_on_blank => sender.send(Message::Do(Action::New)),
                            _ => {}
                        }
                        return true;
                    };
                    if popup::is_context(event) {
                        sender.send(Message::TabMenu(id));
                    } else if app::event_mouse_button() == app::MouseButton::Middle {
                        sender.send(Message::TabClose(id));
                    } else if app::event_mouse_button() == app::MouseButton::Left {
                        if close {
                            return false;
                        }
                        let point = app::event_coords();
                        pointer.press.set(Some(Press {
                            id,
                            pinned,
                            point,
                            start: point,
                            dragging: false,
                        }));
                        appearance::redraw_region(strip, 0);
                    }
                    true
                }
                Event::Drag if pointer.press.get().is_some() => {
                    pointer.track(strip, sender);
                    true
                }
                Event::Released => {
                    let Some(p) = pointer.press.get() else {
                        return false;
                    };
                    pointer.cancel(strip);
                    if let Some((target, pinned, close, after)) = hit(p.dragging) {
                        if p.dragging && p.id != target && p.pinned == pinned {
                            sender.send(Message::TabReorder(p.id, target, after));
                        } else if !p.dragging && p.id == target && !close {
                            sender.send(Message::Tab(p.id));
                        }
                    }
                    true
                }
                _ => false,
            }
        });
    }
}

impl Ui {
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_tab_edges(&self) -> (i32, i32) {
        (
            self.tab_view.x() + 2,
            self.tab_view.x() + self.tab_view.w() - 3,
        )
    }

    pub fn tab_edge(&mut self) {
        let pointer = self.strip.pointer.clone();
        pointer.pending.set(false);
        if pointer.speed.get() == 0 || !self.tab_view.visible_r() {
            return;
        }
        let delta = pointer.step(Instant::now());
        if delta != 0 {
            if !self.tab_scroll.pan(delta) {
                return;
            }
            self.layout_strip_only();
        }
        pointer.arm(self.strip.sender);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edge_scroll_accelerates_and_stops_outside_strip() {
        for w in [1, 64, 400, 1200] {
            assert_eq!(speed(-1, w), 0);
            assert_eq!(speed(w, w), 0);
            assert_eq!(speed(w / 2, w), 0);
            for x in 0..w {
                assert_eq!(speed(x, w), -speed(w - 1 - x, w));
            }
        }
        assert!(speed(0, 400) < speed(20, 400) && speed(20, 400) < 0);
        assert_eq!(speed(44, 400), 0);
    }

    #[test]
    fn edge_scroll_uses_elapsed_time_and_caps_stalls() {
        let pointer = Pointer::default();
        pointer.speed.set(625);
        let start = Instant::now();
        for (n, ms) in [(10, 16), (20, 8)] {
            pointer.last.set(Some(start));
            let distance: i32 = (1..=n)
                .map(|i| pointer.step(start + Duration::from_millis(ms * i)))
                .sum();
            assert_eq!(distance, 100);
        }
        assert_eq!(pointer.step(start + Duration::from_secs(1)), 20);
    }
}
