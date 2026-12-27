//! One strip of measured tabs. A wheel moves between tab edges, while a
//! trackpad supplies pixel deltas and its own momentum. Recycle only the
//! visible widgets, keeping text measurement out of the scroll handler.
use super::{
    TAB_CLOSE_OFFSET, TAB_DIRTY_SPACE, TAB_ELASTIC, TAB_MAX, TAB_MIN, TAB_SLOTS, TAB_SWITCHER,
    TabInfo, Ui, tab_caption_start,
};
use fltk::{draw, enums::Font, prelude::WidgetExt};
use std::time::Instant;

// A horizontal swipe usually has some vertical drift. Follow the stronger
// axis, keeping the existing direction through small diagonal fluctuations.
#[derive(Default)]
pub(super) struct Gesture {
    vertical: bool,
    last: Option<Instant>,
    points: crate::motion::Steps,
}

impl Gesture {
    pub fn advance(&mut self, x: f64, y: f64) -> i32 {
        if !x.is_finite() || !y.is_finite() || (x == 0. && y == 0.) {
            return 0;
        }
        let now = Instant::now();
        let fresh = self
            .last
            .replace(now)
            .is_none_or(|time| now.duration_since(time).as_millis() >= 180);
        let vertical = if fresh {
            x.abs() < y.abs()
        } else if self.vertical {
            x.abs() < 1.6 * y.abs()
        } else {
            1.6 * x.abs() < y.abs()
        };
        if fresh || self.vertical != vertical {
            self.vertical = vertical;
            self.points = Default::default();
        }
        self.points.advance(if vertical { y } else { x }, 1)
    }
}

#[derive(Default, PartialEq)]
enum Navigation {
    #[default]
    Follow,
    Wheel,
    Pan,
}

#[derive(Default)]
pub(super) struct Scroll {
    natural: Vec<i32>,
    edges: Vec<i32>,
    available: i32,
    viewport: i32,
    position: i32,
    limit: i32,
    navigation: Navigation,
    flight: Option<(i32, i32, Instant)>,
}

pub(super) struct View {
    pub first: usize,
    pub partial: i32,
    pub widths: [i32; TAB_SLOTS],
    pub count: usize,
    pub width: i32,
    pub overflow: bool,
}

impl Scroll {
    pub fn follow_active(&mut self) {
        self.navigation = Navigation::Follow;
        self.flight = None;
    }

    pub fn moving(&self) -> bool {
        self.flight.is_some()
    }

    pub fn position(&self) -> usize {
        self.position as usize
    }

    pub fn measure(&mut self, previous: &[TabInfo], tabs: &[TabInfo]) {
        // The dirty marker is included even on clean documents. Typing the
        // first character or saving a file must never move the close button.
        if previous.len() == tabs.len()
            && previous
                .iter()
                .zip(tabs)
                .all(|(a, b)| a.label == b.label && a.pinned == b.pinned)
        {
            return;
        }
        draw::set_font(Font::Helvetica, 13);
        self.natural.clear();
        self.natural.extend(tabs.iter().map(|tab| {
            // Include both controls even on clean tabs. Store the width of
            // the label and its controls without the optional outer spacing.
            let chrome = tab_caption_start(tab.pinned) + TAB_CLOSE_OFFSET + TAB_DIRTY_SPACE;
            (draw::width(&tab.label).ceil() as i32 + chrome).min(TAB_MAX)
        }));
        self.available = 0;
    }

    fn arrange(&mut self, available: i32) {
        let total = self.natural.len();
        self.available = available;
        self.follow_active();
        self.edges.clear();
        self.edges.push(0);
        if total <= TAB_SLOTS {
            let mut widths = [0; TAB_SLOTS];
            let mut minimum = 0;
            for (width, &ink) in widths.iter_mut().zip(&self.natural) {
                *width = (ink + TAB_ELASTIC).clamp(TAB_MIN, TAB_MAX);
                minimum += ink.max(TAB_MIN);
            }
            if total <= 1 || minimum <= available {
                // Keep the regular spacing if possible. When several tabs
                // must give up a few points, share the reduction without
                // shortening a single caption or hiding the close control.
                super::fit_tabs(&mut widths[..total], available);
                if total > 1 {
                    let mut spare = available - minimum;
                    for (width, &ink) in widths.iter_mut().zip(&self.natural) {
                        let base = ink.max(TAB_MIN);
                        let extra = (*width - base).clamp(0, spare);
                        *width = base + extra;
                        spare -= extra;
                    }
                }
                self.viewport = available;
                self.position = 0;
                self.limit = 0;
                for width in &widths[..total] {
                    self.edges.push(self.edges.last().unwrap() + width);
                }
                return;
            }
        }
        let slots = TAB_SLOTS as i32 - 1;
        self.viewport = (available - TAB_SWITCHER).clamp(1, slots * TAB_MAX);
        // Leave one recycled widget for a partially visible leading tab.
        let min = (self.viewport + slots - 1) / slots;
        let mut end = 0;
        // Use the same compact edges for pan, wheel, keyboard and hit
        // testing. An extra trailing label can now fit without a jump.
        for &natural in &self.natural {
            end += natural.max(TAB_MIN).clamp(min, self.viewport);
            self.edges.push(end);
        }
        // The last stop starts at a full tab and exposes the last close
        // control. A continuous pan between stops may clip either edge.
        self.limit = self.edges[self.edges.partition_point(|&x| x < end - self.viewport)];
    }

    fn aligned(&self, active: usize, position: i32) -> i32 {
        let i = active.min(self.natural.len() - 1);
        let earliest = self.edges[i + 1] - self.viewport;
        let min = self.edges.partition_point(|&x| x < earliest);
        let current = self
            .edges
            .partition_point(|&x| x <= position)
            .saturating_sub(1);
        self.edges[current.clamp(min, i)].min(self.limit)
    }

    // Scroll a nearby file into the strip. Distant selections, wraparound,
    // resize and changes to the set of documents always reveal immediately.
    pub fn select(&mut self, index: usize, animate: bool, now: Instant) {
        self.follow_active();
        if animate && self.available > 0 && self.limit > 0 {
            let end = self.aligned(index, self.position);
            if (1..=TAB_MAX).contains(&(end - self.position).abs()) {
                self.flight = Some((self.position, end, now));
            }
        }
    }

    pub fn layout(&mut self, available: i32, active: usize) -> View {
        if self.available != available {
            self.arrange(available);
        }
        if self.limit > 0 && self.navigation == Navigation::Follow && !self.moving() {
            self.position = self.aligned(active, self.position);
        }
        let first = self.edges.partition_point(|&x| x <= self.position) - 1;
        let partial = self.position - self.edges[first];
        let mut widths = [0; TAB_SLOTS];
        let mut count = 0;
        // Keep natural geometry while swiping, even when a pan crosses a
        // tab boundary. At a settled wheel stop or after revealing the
        // active tab, only show a trailing tab if its controls fit. Fit the
        // label locally so selecting it can still reveal its full width.
        let settled = self.position == 0 || (self.navigation != Navigation::Pan && !self.moving());
        for pair in self.edges[first..].windows(2) {
            let space = self.position + self.viewport - pair[0];
            if space <= 0 {
                break;
            }
            let width = pair[1] - pair[0];
            if settled && width > space && space < TAB_MIN {
                break;
            }
            widths[count] = if settled { width.min(space) } else { width };
            count += 1;
        }
        View {
            first,
            partial,
            widths,
            count,
            width: self.viewport,
            overflow: self.limit > 0,
        }
    }

    pub fn pan(&mut self, points: i32) -> bool {
        self.flight = None;
        let next = self.position.saturating_add(points).clamp(0, self.limit);
        if next == self.position {
            return false;
        }
        self.navigation = Navigation::Pan;
        self.position = next;
        true
    }

    pub fn wheel(&mut self, steps: i32, now: Instant, reduced: bool) -> bool {
        if steps == 0 || self.limit == 0 {
            return false;
        }
        // A reversal starts from the live position. Repeated ticks in the
        // same direction advance the pending destination by entire tabs.
        let base = self
            .flight
            .filter(|&(_, to, _)| (to - self.position).signum() == steps.signum())
            .map_or(self.position, |(_, to, _)| to);
        let column = if steps > 0 {
            self.edges.partition_point(|&x| x <= base) - 1
        } else {
            self.edges.partition_point(|&x| x < base)
        };
        let target = column.saturating_add_signed(steps as isize);
        let end = self
            .edges
            .get(target)
            .copied()
            .unwrap_or(self.limit)
            .min(self.limit);
        if reduced || end == self.position {
            let changed = end != self.position || self.flight.is_some();
            self.flight = None;
            self.position = end;
            if changed {
                self.navigation = Navigation::Wheel;
            }
            return changed;
        }
        if end == base {
            return false;
        }
        self.flight = Some((self.position, end, now));
        self.navigation = Navigation::Wheel;
        true
    }

    pub fn advance(&mut self, now: Instant, reduced: bool) -> bool {
        let Some((from, to, start)) = self.flight else {
            return false;
        };
        let t = now.duration_since(start).as_secs_f32() / 0.130;
        self.position = from + ((to - from) as f32 * crate::motion::spring(t)).round() as i32;
        if reduced || t >= 1. || self.position == to {
            self.position = to;
            self.flight = None;
        }
        true
    }
}

impl Ui {
    // Exercise the actual measured label, including room for the dirty marker.
    pub(crate) fn qa_tab_caption(&self, label: &str) -> Result<i32, String> {
        let slot = self
            .slots
            .iter()
            .find(|s| s.body.visible() && s.body.label() == label)
            .ok_or_else(|| format!("Missing visible tab {label}"))?;
        let body = &slot.body;
        let close = &slot.close;
        let left = body.x() + tab_caption_start(slot.pinned.get());
        let room = close.x() - left - TAB_DIRTY_SPACE;
        draw::set_font(Font::Helvetica, 13);
        if body.x() < self.tab_view.x()
            || close.x() + TAB_CLOSE_OFFSET > self.tab_view.x() + self.tab_view.w()
            || !close.visible()
            || draw::width(label).ceil() as i32 > room
            || super::titles::fit(label, slot.difference.get(), room, draw::width) != label
        {
            return Err(format!(
                "Clipped label or close control for {label} with {room} pt of text space"
            ));
        }
        if slot.active.get() {
            let view_end = self.tab_view.x() + self.tab_view.w();
            let mut end = self.tab_view.x();
            for visible in self.slots.iter().filter(|s| s.body.visible()) {
                end = visible.close.x() + TAB_CLOSE_OFFSET;
                if visible.body.x() < self.tab_view.x() || end > view_end {
                    return Err("A settled tab is clipped beside the toolbar".into());
                }
            }
            eprintln!("Tab content edge x={end} viewport={view_end}");
            eprintln!("Tab active ink x={} width={}", body.x() + 1, body.w() - 2);
        }
        Ok(close.x())
    }

    // The user can move a background document away from the active tab.
    // Keep the drop in view until typing or switching requests the active tab.
    pub fn reveal_drop(&mut self, first: usize, destination: usize) {
        if self.tab_scroll.limit == 0 {
            return;
        }
        let start = self.tab_scroll.edges[first];
        self.tab_scroll.position = self.tab_scroll.aligned(destination, start);
        self.tab_scroll.navigation = Navigation::Wheel;
        self.tab_scroll.flight = None;
        self.layout_strip_only();
    }

    pub fn scroll_tabs(&mut self, steps: i32) {
        if self
            .tab_scroll
            .wheel(steps, Instant::now(), crate::motion::reduced())
        {
            self.layout_strip_only();
        }
    }

    pub fn pan_tabs(&mut self, points: i32) {
        if self.tab_scroll.pan(points) {
            self.layout_strip_only();
        }
    }

    pub fn reveal_active_tab(&mut self) {
        if self.tab_scroll.navigation != Navigation::Follow {
            self.tab_scroll.follow_active();
            self.layout_strip_only();
        }
    }

    pub(super) fn layout_strip_only(&mut self) {
        let width = self.window.w();
        self.layout_tabs(width, self.project.inset(width));
    }
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
impl Ui {
    pub(crate) fn qa_tab_switch_point(&self) -> Result<(i32, i32), String> {
        let b = &self.switch_tab;
        if !b.visible() || !b.tooltip().is_some_and(|s| s.contains("Switch Tab")) {
            return Err("Overflow switcher hidden or not labelled".into());
        }
        Ok((b.x() + b.w() / 2, b.y() + b.h() / 2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn selecting_the_next_hidden_tab_slides_from_the_live_offset() {
        let mut s = Scroll {
            natural: vec![160; 24],
            ..Default::default()
        };
        let now = Instant::now();
        let available = TAB_SWITCHER + 480;
        s.layout(available, 2);
        s.select(3, true, now);
        assert!(s.moving());
        s.layout(available, 3);
        assert_eq!(s.position, 0);
        let mid = now + Duration::from_millis(32);
        assert!(s.advance(mid, false));
        let partial = s.layout(available, 3).partial;
        assert!((1..160).contains(&partial));
        s.select(2, true, mid);
        assert_eq!(s.layout(available, 2).partial, partial);
        assert!(s.advance(mid, true));
        assert_eq!(s.layout(available, 2).partial, 0);
        s.select(3, false, mid);
        assert_eq!(s.layout(available, 3).first, 1);
        assert!(!s.moving());
        s.select(23, true, mid);
        assert_eq!(s.layout(available, 23).first, 21);
        assert!(!s.moving());
        s.select(20, true, mid);
        assert!(s.moving());
        assert!(s.pan(-9));
        assert!(!s.moving());
        assert_eq!(s.layout(available, 20).partial, 151);
    }

    #[test]
    fn diagonal_swipes_neither_cancel_nor_multiply_the_distance() {
        let mut gesture = Gesture::default();
        assert_eq!(gesture.advance(5., -5.), 5);
        assert_eq!(gesture.advance(4., 5.), 4);
        assert_eq!(gesture.advance(-6., 5.), -6);
        assert_eq!(gesture.advance(0., -3.), -3);
        assert_eq!(gesture.advance(4., -3.), -3);
        assert_eq!(gesture.advance(-0.5, 0.), 0);
        assert_eq!(gesture.advance(-0.5, 0.1), -1);
        assert_eq!(gesture.advance(0., -0.8), 0);
        assert_eq!(gesture.advance(-0.5, 0.), 0);
        gesture.last = Some(Instant::now() - Duration::from_millis(220));
        assert_eq!(gesture.advance(5., -6.), -6);
    }

    #[test]
    fn every_selected_document_fits_in_both_directions() {
        let mut s = Scroll {
            natural: (0..96).map(|i| 116 + (i * 53) % 133).collect(),
            ..Default::default()
        };
        for available in [150, 250, 340, 730, 1006, 1930, 4800] {
            for active in (0..96).chain((0..96).rev()) {
                s.follow_active();
                let v = s.layout(available, active);
                assert_eq!(v.partial, 0);
                assert!((v.first..v.first + v.count).contains(&active));
                assert!(v.widths[..=active - v.first].iter().sum::<i32>() <= v.width);
                assert!(v.widths[active - v.first] >= s.natural[active].min(v.width));
            }
        }
    }

    #[test]
    fn aligned_stops_never_leave_a_partial_icon_or_close_button() {
        for space in 1..=174 {
            let mut s = Scroll {
                natural: vec![174; 20],
                ..Default::default()
            };
            let width = TAB_SWITCHER + 3 * 174 + space;
            let v = s.layout(width, 2);
            assert_eq!(v.count, if space < TAB_MIN { 3 } else { 4 });
            assert_eq!(v.widths[3], if space < TAB_MIN { 0 } else { space });
            assert!(s.wheel(1, Instant::now(), true));
            let stepped = s.layout(width, 2);
            assert_eq!(stepped.first, 1);
            assert_eq!(stepped.widths, v.widths);
            assert!(s.pan(1));
            let moving = s.layout(width, 2);
            assert_eq!(moving.partial, 1);
            assert_eq!(moving.widths[3], 174);
            assert!(s.pan(173));
            let crossing = s.layout(width, 2);
            assert_eq!(crossing.partial, 0);
            assert_eq!(crossing.widths[3], 174);
            s.follow_active();
            assert_eq!(s.layout(width, 2).widths, v.widths);
        }
    }

    #[test]
    fn wheel_targets_the_next_actual_edge_after_panning() {
        let mut s = Scroll {
            natural: vec![116, 243, 146, 202, 132, 194],
            ..Default::default()
        };
        let now = Instant::now();
        assert!(s.layout(550, 0).overflow);
        assert!(s.wheel(1, now, true));
        assert_eq!(s.position, 116);
        assert!(s.pan(19));
        assert!(s.wheel(1, now, true));
        assert_eq!(s.position, 359);
        assert!(s.pan(-1));
        assert!(s.wheel(-1, now, true));
        assert_eq!(s.position, 116);
        assert!(s.wheel(-1, now, true));
        assert_eq!(s.position, 0);
    }

    #[test]
    fn close_buttons_keep_their_room_before_overflow() {
        let mut s = Scroll {
            // Ink widths before the optional five points of padding.
            natural: vec![175, 113, 117, 202],
            ..Default::default()
        };
        let v = s.layout(623, 2);
        assert!(!v.overflow);
        assert_eq!(v.widths[..4], [180, 118, 122, 203]);
        let v = s.layout(610, 2);
        assert!(!v.overflow);
        assert_eq!(&v.widths[..4], &[175, 116, 117, 202]);
        let v = s.layout(605, 2);
        assert!(v.overflow);
        assert_eq!(&v.widths[..4], &[175, 116, 117, 168]);
        assert_eq!(v.widths.iter().sum::<i32>(), v.width);
        s.follow_active();
        let v = s.layout(605, 3);
        assert_eq!(v.widths[3 - v.first], 202);
    }

    #[test]
    fn trailing_draft_retains_its_caption_when_padding_can_be_reclaimed() {
        let mut scroll = Scroll {
            natural: vec![167; 127],
            ..Default::default()
        };
        scroll.natural.push(134);
        let available = 977 + TAB_SWITCHER;
        let view = scroll.layout(available, 126);
        assert_eq!((view.first, view.count), (122, 6));
        assert_eq!(&view.widths[..6], &[167, 167, 167, 167, 167, 134]);
        let position = scroll.position;
        scroll.select(127, true, Instant::now());
        assert_eq!(scroll.layout(available, 127).widths, view.widths);
        assert_eq!(scroll.position, position);
        assert!(!scroll.moving());
    }

    #[test]
    fn one_row_fits_all_labels_until_the_last_point_of_spare_space_is_gone() {
        let mut s = Scroll {
            natural: vec![62, 139, 242, 162, 89, 152],
            ..Default::default()
        };
        let minimum = [116, 139, 242, 162, 116, 152];
        let required = minimum.iter().sum::<i32>();
        for width in (required..=required + 30).rev() {
            let view = s.layout(width, 4);
            assert!(!view.overflow);
            assert_eq!(view.count, minimum.len());
            assert!(view.widths.iter().sum::<i32>() <= width);
            assert!(
                view.widths
                    .iter()
                    .zip(minimum)
                    .all(|(&actual, min)| actual >= min)
            );
        }
        assert!(s.layout(required - 1, 4).overflow);
    }

    #[test]
    fn interrupts_at_live_position_and_respects_reduced_motion() {
        let mut s = Scroll {
            natural: vec![174; 100],
            ..Default::default()
        };
        s.natural[0] = 121;
        let layout = s.layout(1006, 0);
        let now = Instant::now();
        let mid = now + Duration::from_millis(25);
        let end = now + Duration::from_millis(200);
        assert!(s.wheel(1, now, false));
        assert!(s.advance(mid, false));
        assert!((1..layout.widths[0]).contains(&s.position));
        assert!(s.wheel(-1, mid, false));
        assert!(s.advance(end, false));
        assert_eq!(s.position, 0);
        assert!(!s.moving());
        assert!(s.wheel(1, end, false));
        assert!(s.wheel(1, end, false));
        assert!(s.advance(end, true));
        assert_eq!(s.position, layout.widths[0] + layout.widths[1]);
        assert!(!s.moving());
        assert!(s.wheel(1, end, false));
        assert!(s.pan(-1));
        assert!(!s.moving());
        assert_eq!(s.position, layout.widths[0] + layout.widths[1] - 1);
        assert!(s.wheel(1, end, true));
        assert_eq!(s.position, layout.widths[0] + layout.widths[1]);
    }

    #[test]
    fn recycled_slots_clip_partial_tabs_and_follow_focus_across_resizes() {
        let mut s = Scroll {
            natural: (0..100).map(|i| 116 + i * 13 % 130).collect(),
            ..Default::default()
        };
        for width in [1006, 515, 4096, 744, 280, 192, 1, 1500] {
            let v = s.layout(width, 99);
            assert_eq!(v.first + v.count, 100);
            assert_eq!(v.partial, 0);
            for delta in [-1, -60, -190, -250, i32::MIN, 77, 600, i32::MAX] {
                s.pan(delta);
                let v = s.layout(width, 99);
                assert!(v.count <= TAB_SLOTS && v.first + v.count <= 100);
                assert!((0..v.widths[0]).contains(&v.partial));
                let drawn = v.widths.iter().sum::<i32>() - v.partial;
                if s.position == 0 {
                    assert!(drawn <= v.width && v.width - drawn < TAB_MIN);
                } else {
                    assert!(drawn >= v.width || v.first + v.count == 100);
                }
                assert!(drawn - v.widths[v.count - 1] < v.width);
            }
            s.pan(i32::MIN);
            s.follow_active();
        }
        s.natural.truncate(4);
        let v = s.layout(1006, 1);
        assert_eq!((v.first, v.count, v.overflow), (0, 4, false));
        assert!(!s.pan(1));
        assert!(!s.wheel(-1, Instant::now(), false));
    }
}
