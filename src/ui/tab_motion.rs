//! The strip is a single animation. Hit targets and ink always use the same
//! integer edges, even when a second command interrupts a transition.
use super::*;
use std::time::Instant;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub left: i32,
    pub width: i32,
}

impl Span {
    fn end(self) -> i32 {
        self.left + self.width
    }
    fn towards(self, to: Self, t: f32) -> Self {
        let mix = |a: i32, b: i32| a + ((b - a) as f32 * t).round() as i32;
        let left = mix(self.left, to.left);
        Self {
            left,
            width: mix(self.end(), to.end()) - left,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) struct Layout {
    items: [(Option<u64>, Span); TAB_SLOTS],
    marker: Option<Span>,
    viewport: (i32, i32, usize, i32),
}

impl Layout {
    pub fn new(width: i32, inset: i32, offset: usize, height: i32) -> Self {
        Self {
            viewport: (width, inset, offset, height),
            ..Self::default()
        }
    }
    pub fn add(&mut self, column: usize, id: u64, left: i32, width: i32, active: bool) {
        let span = Span { left, width };
        self.items[column] = (Some(id), span);
        if active {
            self.marker = Some(span);
        }
    }
    // Keep the longest ordered sequence in place. A new or dragged tab
    // unfolds in its gap without ever passing over another close button.
    fn origin(mut self, previous: Self) -> Self {
        let mut lengths = [0; TAB_SLOTS];
        let mut parent = [None; TAB_SLOTS];
        let mut best = None;
        for i in 0..TAB_SLOTS {
            let Some(id) = self.items[i].0 else { break };
            let Some((_, old)) = previous.items.iter().find(|(key, _)| *key == Some(id)) else {
                continue;
            };
            self.items[i].1 = *old;
            lengths[i] = 1;
            for j in 0..i {
                if lengths[j] >= lengths[i] && self.items[j].1.end() <= old.left {
                    lengths[i] = lengths[j] + 1;
                    parent[i] = Some(j);
                }
            }
            if best.is_none_or(|j| lengths[i] > lengths[j]) {
                best = Some(i);
            }
        }
        let mut keep = [false; TAB_SLOTS];
        while let Some(i) = best {
            keep[i] = true;
            best = parent[i];
        }
        let mut edge = self.viewport.1 + 7;
        for ((id, span), kept) in self.items.iter_mut().zip(keep) {
            if id.is_none() {
                break;
            }
            if !kept {
                *span = Span {
                    left: edge,
                    width: 0,
                };
            }
            edge = span.end();
        }
        if self.marker.is_some() {
            self.marker = previous.marker.or(self.marker);
        }
        self
    }
    fn towards(mut self, goal: Self, t: f32) -> Self {
        for ((_, span), (_, new)) in self.items.iter_mut().zip(goal.items) {
            *span = span.towards(new, t);
        }
        self.marker = self
            .marker
            .zip(goal.marker)
            .map(|(from, to)| from.towards(to, t));
        self
    }
}

#[derive(Default)]
struct Transition {
    current: Layout,
    goal: Layout,
    flight: Option<(Layout, Instant)>,
}

impl Transition {
    fn retarget(&mut self, goal: Layout, animate: bool, now: Instant) {
        // Opening a file over the single Untitled placeholder replaces
        // the slot. Growing it from zero briefly hides the name and close
        // target, even when the file was ready for the very first frame.
        let replaces_only_tab = self.current.items[1].0.is_none()
            && goal.items[1].0.is_none()
            && self.current.items[0].0 != goal.items[0].0;
        if !animate
            || replaces_only_tab
            || self.current.viewport != goal.viewport
            || self.current.items[0].0.is_none()
        {
            self.current = goal;
            self.flight = None;
        } else if goal != self.goal {
            let start = goal.origin(self.current);
            self.current = start;
            self.flight = (start != goal).then_some((start, now));
        }
        self.goal = goal;
    }
    fn advance(&mut self, now: Instant, reduced: bool) {
        if let Some((from, start)) = self.flight {
            let t = now.duration_since(start).as_secs_f32() / 0.210;
            if reduced || t >= 1. {
                self.current = self.goal;
                self.flight = None;
            } else {
                self.current = from.towards(self.goal, crate::motion::spring(t));
            }
        }
    }
}

pub(super) struct Strip {
    motion: Transition,
    pub(super) sender: Sender<Message>,
    pub(super) pointer: Rc<tab_drag::Pointer>,
    pub marker: Rc<Cell<Option<Span>>>,
    pub painted: Rc<Cell<bool>>,
    pending: bool,
}
impl Strip {
    pub fn new(sender: Sender<Message>) -> Self {
        Self {
            motion: Transition::default(),
            sender,
            pointer: Rc::default(),
            marker: Rc::default(),
            painted: Rc::default(),
            pending: false,
        }
    }
    pub fn clear(&mut self) {
        self.motion = Transition::default();
        self.marker.set(None);
    }
}

impl Ui {
    pub(super) fn position_tabs(&mut self, goal: Layout) {
        // Before the first draw there is no visible tab to animate from.
        let animate = !self.tab_scroll.moving()
            && self.strip.painted.get()
            && self.window.shown()
            && !crate::motion::reduced();
        self.strip.motion.retarget(goal, animate, Instant::now());
        self.paint_strip();
    }
    pub fn tab_frame(&mut self) {
        self.strip.pending = false;
        if self
            .tab_scroll
            .advance(Instant::now(), crate::motion::reduced())
        {
            self.layout_strip_only();
            return;
        }
        if self.strip.motion.flight.is_none() {
            return;
        }
        self.strip
            .motion
            .advance(Instant::now(), crate::motion::reduced());
        self.paint_strip();
    }
    fn paint_strip(&mut self) {
        let strip = &mut self.strip;
        let layout = strip.motion.current;
        let h = self.tab_height - 6;
        let mut changed = strip.marker.replace(layout.marker) != layout.marker;
        for (slot, (id, span)) in self.slots.iter_mut().zip(layout.items) {
            let visible = id.is_some() && span.width >= 56;
            changed |= slot.body.visible() != visible;
            set_visible(&mut slot.body, visible);
            set_visible(&mut slot.close, visible);
            if !visible {
                continue;
            }
            let x = span.left;
            let w = span.width - 2;
            if (slot.body.x(), slot.body.y(), slot.body.w(), slot.body.h()) != (x, 3, w, h) {
                slot.body.resize(x, 3, w, h);
                let size = if self.compact { 22 } else { 28 };
                slot.close.resize(
                    span.end() - TAB_CLOSE_OFFSET,
                    (self.tab_height - size) / 2,
                    size,
                    size,
                );
                if !app::event_inside_widget(&slot.close) {
                    slot.close_hover.set(false);
                }
                if !app::event_inside_widget(&slot.body) {
                    crate::motion::Hover::retarget(&slot.hover, &slot.body, false);
                }
                changed = true;
            }
        }
        if changed {
            // Whole-window damage combines with pending text input and forces
            // both editor panes to paint on every spring tick. Invalidate the
            // strip and all controls that share its background together.
            if self.palette_group.visible() && self.palette_group.y() <= self.tab_height {
                appearance::redraw_region(&self.tabs_background, 0);
            } else {
                self.tabs_background.redraw();
                self.tab_view.redraw();
                self.new_tab.redraw();
                if self.switch_tab.visible() {
                    self.switch_tab.redraw();
                }
                for button in &mut self.chrome_buttons {
                    button.redraw();
                }
            }
        }
        if (strip.motion.flight.is_some() || self.tab_scroll.moving()) && !strip.pending {
            strip.pending = true;
            let sender = strip.sender;
            app::add_timeout3(crate::motion::FRAME, move |_| {
                sender.send(Message::TabFrame)
            });
        }
    }
}

impl Ui {
    pub fn check_strip(&self) -> Result<bool, String> {
        let motion = &self.strip.motion;
        let inside = self.tab_view.x()..self.tab_view.x() + self.tab_view.w();
        if self.tab_index_at(inside.start - 1, 10).is_some()
            || self.tab_index_at(inside.end, 10).is_some()
        {
            return Err("Clipped tab responds outside its strip".into());
        }
        let mut edge = i32::MIN;
        for (column, slot) in self.slots.iter().enumerate() {
            let (id, span) = motion.current.items[column];
            if slot.id.get() != id || slot.close.visible() != slot.body.visible() {
                return Err("Recycled tab changed identity or close visibility".into());
            }
            if !slot.body.visible() {
                continue;
            }
            let close_x = slot.close.x() + 5;
            let visible_x = slot.body.x().max(inside.start);
            let index = column + self.tab_offset;
            if slot.body.x() < edge
                || (visible_x < span.end().min(inside.end)
                    && self.tab_index_at(visible_x, 10) != Some(index))
                || slot.body.x() != span.left
                || slot.close.x() + TAB_CLOSE_OFFSET != span.end()
                || slot.close.x() + slot.close.w() > slot.body.x() + slot.body.w()
                || slot.close.w() != if self.compact { 22 } else { 28 }
                || slot.close.h() != slot.close.w()
                || self.tab_index_at(close_x, slot.close.y() + 5)
                    != inside.contains(&close_x).then_some(index)
            {
                return Err(format!("Tab {column} has a detached close target"));
            }
            if motion.flight.is_none() && slot.active.get() && self.strip.marker.get() != Some(span)
            {
                return Err("Marker missed the active tab".into());
            }
            edge = span.end();
        }
        Ok(motion.flight.is_some() || self.tab_scroll.moving())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    fn tabs(ids: &[u64], active: u64) -> Layout {
        let mut row = Layout::new(1150, 0, 0, 36);
        let mut x = 7;
        for (col, &id) in ids.iter().enumerate() {
            let w = 120 + id as i32 * 9;
            row.add(col, id, x, w, id == active);
            x += w;
        }
        row
    }
    #[test]
    fn opening_in_place_draws_the_whole_tab_on_the_first_frame() {
        let mut motion = Transition::default();
        let now = Instant::now();
        motion.retarget(tabs(&[1], 1), false, now);
        let file = tabs(&[2], 2);
        motion.retarget(file, true, now);
        assert_eq!(motion.current, file);
        assert!(motion.flight.is_none());
        motion.retarget(tabs(&[2, 3], 3), true, now);
        assert!(motion.flight.is_some());
    }

    #[test]
    fn interrupt_reorder_insert_close_and_retarget_active_marker() {
        let mut m = Transition::default();
        let start = Instant::now();
        m.retarget(tabs(&[1, 2, 3], 1), true, start);
        assert!(m.flight.is_none());
        for (step, goal) in [
            tabs(&[1, 4, 2, 3], 4),
            tabs(&[3, 1, 4, 2], 3),
            tabs(&[3, 1, 2], 2),
            tabs(&[2, 1, 3], 1),
        ]
        .into_iter()
        .enumerate()
        {
            let now = start + Duration::from_millis(step as u64 * 80);
            let marker = m.current.marker;
            m.retarget(goal, true, now);
            assert_eq!(m.current.marker, marker);
            for t in [1, 16, 32, 48, 64, 80] {
                let tick = now + Duration::from_millis(t);
                m.advance(tick, false);
                m.retarget(goal, true, tick);
                assert_eq!(m.flight.unwrap().1, now);
                let mut edge = 7;
                for (id, span) in m.current.items {
                    if id.is_none() {
                        break;
                    }
                    assert!(span.left >= edge && span.width >= 0);
                    edge = span.end();
                }
            }
        }
        m.advance(start + Duration::from_millis(465), false);
        assert_eq!(m.current, m.goal);
        assert!(m.flight.is_none());
    }
    #[test]
    fn viewport_and_reduced_motion_take_effect_immediately() {
        let mut m = Transition::default();
        let now = Instant::now();
        m.retarget(tabs(&[1, 2], 1), true, now);
        m.retarget(tabs(&[1, 2], 2), true, now);
        assert!(m.flight.is_some());
        m.advance(now, true);
        assert_eq!(m.current, m.goal);
        assert!(m.flight.is_none());
        let mut resized = tabs(&[1, 2], 1);
        resized.viewport.0 -= 1;
        m.retarget(resized, true, now);
        assert_eq!(m.current, resized);
        assert!(m.flight.is_none());
    }
}
