use fltk::{app, button::Button, enums::Damage, prelude::*};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

mod viewport;
pub(crate) use viewport::{editor, offset, request_offset, reset_viewport};

// An upper bound for short, interaction-driven transitions. No idle frame loop.
pub const FRAME: f64 = 1. / 120.;
const HOVER_SECONDS: f32 = 0.095;

pub fn spring(progress: f32) -> f32 {
    let response = |v: f32| 1. - (1. + 7. * v) * (-7. * v).exp();
    response(progress.clamp(0., 1.)) / response(1.)
}

#[derive(Clone, Copy)]
pub struct Hover {
    start: Instant,
    origin: f32,
    target: f32,
    ticking: bool,
    duration: f32,
}

impl Hover {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            origin: 0.,
            target: 0.,
            ticking: false,
            duration: HOVER_SECONDS,
        }
    }

    pub fn at(enabled: bool) -> Self {
        let value = f32::from(u8::from(enabled));
        Self {
            duration: 0.225,
            origin: value,
            target: value,
            ..Self::new()
        }
    }

    pub fn value(self) -> f32 {
        let progress = (self.start.elapsed().as_secs_f32() / self.duration).min(1.);
        self.origin + (self.target - self.origin) * spring(progress)
    }

    pub fn retarget(state: &Rc<Cell<Self>>, widget: &Button, inside: bool) {
        let previous = state.get();
        let target = if inside { 1. } else { 0. };
        if target == previous.target {
            return;
        }
        let reduced = reduced();
        state.set(Self {
            start: Instant::now(),
            origin: if reduced { target } else { previous.value() },
            target,
            ticking: previous.ticking || !reduced,
            duration: previous.duration,
        });
        crate::appearance::redraw_region(widget, 0);
        if reduced || previous.ticking {
            return;
        }
        let state = state.clone();
        let widget = widget.clone();
        app::add_timeout3(FRAME, move |handle| {
            if widget.was_deleted() {
                return;
            }
            crate::appearance::redraw_region(&widget, 0);
            let mut animation = state.get();
            if animation.start.elapsed().as_secs_f32() < animation.duration
                && animation.origin != animation.target
            {
                app::repeat_timeout3(FRAME, handle);
            } else {
                animation.ticking = false;
                state.set(animation);
            }
        });
    }
}

static REDUCED: OnceLock<bool> = OnceLock::new();

static APP_REDUCED: AtomicBool = AtomicBool::new(false);
pub fn reduce_motion(reduce: bool) {
    APP_REDUCED.store(reduce, Ordering::Relaxed);
}

pub fn reduced() -> bool {
    APP_REDUCED.load(Ordering::Relaxed) || *REDUCED.get_or_init(crate::theme::reduced_motion)
}

/// A normalized distance keeps the explorer aligned when the window changes size mid-slide.
#[derive(Default)]
pub struct Slide {
    pub fraction: f32,
    transition: Option<(Instant, f32, f32)>,
}

impl Slide {
    pub fn settle(&mut self, open: bool) {
        self.transition = None;
        self.fraction = f32::from(u8::from(open));
    }

    pub fn start(&mut self, open: bool) -> bool {
        let destination = f32::from(u8::from(open));
        let running = self.transition.is_some();
        if reduced() {
            self.fraction = destination;
            self.transition = None;
            return false;
        }
        self.transition = Some((Instant::now(), self.fraction, destination));
        !running
    }

    pub fn advance(&mut self) -> bool {
        let Some((start, origin, destination)) = self.transition else {
            return false;
        };
        let duration = 0.235 * (origin - destination).abs().sqrt().max(0.25);
        let progress = (start.elapsed().as_secs_f32() / duration).min(1.0);
        self.fraction = origin + (destination - origin) * spring(progress);
        if progress >= 1.0 || reduced() {
            self.fraction = destination;
            self.transition = None;
            return false;
        }
        true
    }
}

/// A short, on-demand response that never changes layout or hit testing.
/// A rapid sequence of interactions reuses the same timer and widget.
#[derive(Clone, Default)]
pub(crate) struct Feedback(Rc<Cell<Option<Instant>>>);

impl Feedback {
    const SECONDS: f32 = 0.145;

    pub(crate) fn progress(&self) -> f32 {
        self.0.get().map_or(1., |start| {
            spring(start.elapsed().as_secs_f32() / Self::SECONDS)
        })
    }

    pub(crate) fn play<W: WidgetExt + Clone + 'static>(
        &self,
        widget: &W,
        mut invalidate: impl FnMut(&mut W) + 'static,
    ) {
        if reduced() || !widget.visible_r() || self.0.replace(Some(Instant::now())).is_some() {
            return;
        }
        let mut widget = widget.clone();
        let state = self.0.clone();
        app::add_timeout3(FRAME, move |timer| {
            if widget.was_deleted() || !widget.visible_r() {
                state.set(None);
                return;
            }
            if !reduced()
                && state
                    .get()
                    .is_some_and(|t| t.elapsed().as_secs_f32() < Self::SECONDS)
            {
                app::repeat_timeout3(FRAME, timer);
            } else {
                state.set(None);
            }
            invalidate(&mut widget);
        });
    }
}

/// Stop on relayout, interruption, or disposal. A new transition owns the new bounds.
pub fn enter<W: WidgetExt + Clone + 'static>(widget: &W, dx: i32, dy: i32) {
    if reduced() || (dx == 0 && dy == 0) {
        return;
    }
    let mut widget = widget.clone();
    let (x, y) = (widget.x(), widget.y());
    let mut expected = (x + dx, y + dy);
    crate::appearance::redraw_region(&widget, 2);
    widget.set_pos(expected.0, expected.1);
    crate::appearance::redraw_region(&widget, 2);
    let mut slide = Slide::default();
    slide.start(true);
    app::add_timeout3(FRAME, move |handle| {
        if widget.was_deleted() || !widget.visible() || (widget.x(), widget.y()) != expected {
            return;
        }
        let running = slide.advance();
        let offset = 1. - slide.fraction;
        let next = (
            x + (dx as f32 * offset).round() as i32,
            y + (dy as f32 * offset).round() as i32,
        );
        if next != expected {
            // Repaint the exposed edge as well as the new position. A full
            // parent redraw also reshapes all visible code behind the panel.
            crate::appearance::redraw_region(&widget, 2);
            widget.set_pos(next.0, next.1);
            crate::appearance::redraw_region(&widget, 2);
            expected = next;
        }
        if running {
            app::repeat_timeout3(FRAME, handle)
        }
    });
}

/// Accumulate precise wheel points before advancing discrete items. A new
/// gesture or reversal must not pay off the remainder of the previous one.
#[derive(Default)]
pub(crate) struct Steps {
    remainder: f64,
    unit: i32,
    last: Option<Instant>,
}

impl Steps {
    /// A detent changes one point regardless of the OS lines-per-notch setting.
    /// A trackpad emits many small deltas and can dispatch both axes separately.
    pub(crate) fn font_step(&mut self, lines: i32, precise: Option<(f64, f64)>) -> i32 {
        if let Some((_, dy)) = precise {
            -self.advance(dy, 32).signum()
        } else {
            *self = Self::default();
            -lines.signum()
        }
    }

    pub fn advance(&mut self, points: f64, unit: i32) -> i32 {
        if points == 0. || !points.is_finite() || unit <= 0 {
            return 0;
        }
        let now = Instant::now();
        if self
            .last
            .replace(now)
            .is_some_and(|at| now.duration_since(at).as_millis() >= 180)
            || self.remainder.signum() != points.signum()
            || self.unit != unit
        {
            self.remainder = 0.;
        }
        self.unit = unit;
        let unit = f64::from(unit);
        self.remainder += points;
        let steps = (self.remainder / unit).trunc();
        self.remainder -= steps * unit;
        steps as i32
    }
}

// Keep the row and its pixel offset together across a queued frame. Even
// an eight-million-line file fits comfortably in a signed 64-bit distance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct View {
    row: i32,
    inset: i32,
}
impl View {
    fn shift(self, delta: i64, pitch: i32, min: i32, max: i32) -> Self {
        let pitch = i64::from(pitch);
        let position = (i64::from(self.row) * pitch + i64::from(self.inset) + delta)
            .clamp(i64::from(min) * pitch, i64::from(max) * pitch);
        Self {
            row: (position / pitch) as i32,
            inset: (position % pitch) as i32,
        }
    }

    fn apply(self, editor: &fltk::text::TextEditor, bar: &mut fltk::valuator::Scrollbar, x: i32) {
        if bar.value() as i32 == self.row {
            // The first visible line is unchanged. No line layout is needed.
            request_offset(editor, self.row, self.inset);
        } else {
            bar.set_value(f64::from(self.row));
            scroll_at(&mut editor.clone(), self.row, x, self.inset);
        }
    }
}

#[derive(Clone, Copy)]
struct QueuedScroll {
    origin: View,
    target: View,
    pitch: i32,
}

/// Apply the first wheel step immediately, then combine trackpad events
/// arriving within a frame. Preserve sub-point horizontal gestures too.
#[derive(Default)]
pub struct Wheel {
    pending: Rc<Cell<Option<QueuedScroll>>>,
    rows: Steps,
    pixels: Steps,
    attachment: usize,
}
impl Wheel {
    pub fn handle(
        &mut self,
        editor: &fltk::text::TextEditor,
        event: fltk::enums::Event,
        spacing: i32,
    ) -> bool {
        use fltk::enums::Event;
        if matches!(
            event,
            Event::Push | Event::KeyDown | Event::Hide | Event::Unfocus
        ) {
            self.cancel();
        }
        if event != Event::MouseWheel {
            return false;
        }
        if app::is_event_ctrl() || app::is_event_command() {
            self.cancel();
            return false;
        }
        let shift = app::is_event_shift();
        if let Some((dx, dy)) = precise_scroll_points() {
            return self.scroll_points(editor, dx, dy, shift, spacing);
        }
        self.rows = Steps::default();
        self.pixels = Steps::default();
        let dx = app::event_dx_value();
        let dy = app::event_dy_value();
        if dx != 0 || shift {
            let across = if dx != 0 { dx } else { dy };
            return self.scroll_across(editor, f64::from(across) * 18.);
        }
        dy != 0 && self.scroll(editor, dy)
    }

    pub(crate) fn scroll_points(
        &mut self,
        editor: &fltk::text::TextEditor,
        dx: f64,
        dy: f64,
        shift: bool,
        spacing: i32,
    ) -> bool {
        self.check_attachment(editor);
        if dx != 0. || shift {
            return self.scroll_across(editor, if dx == 0. { dy } else { dx });
        }
        if dy == 0. {
            return true;
        }
        // Use the actual styled row pitch, including the current line spacing.
        let (height, _) = crate::appearance::row_geometry(editor, spacing);
        let pitch = height.max(1);
        let precise = viewport::precise_offset(editor).is_some();
        let delta = self.rows.advance(dy, if precise { 1 } else { pitch });
        delta == 0
            || self.scroll_vertical(editor, i64::from(delta), if precise { pitch } else { 1 })
    }

    fn cancel(&mut self) {
        self.pending.set(None);
        self.rows = Steps::default();
        self.pixels = Steps::default();
    }

    pub(crate) fn scroll_across(&mut self, editor: &fltk::text::TextEditor, points: f64) -> bool {
        self.check_attachment(editor);
        let Some([mut bar, vertical]) = crate::appearance::text_scrollbars(editor) else {
            return false;
        };
        // Swallow a horizontal gesture on a wrapped document rather than
        // allowing FLTK to turn it into a vertical line jump.
        if !bar.visible() {
            self.pixels = Steps::default();
            return true;
        }
        let next = (bar.value() + f64::from(self.pixels.advance(points, 1)))
            .clamp(bar.minimum(), bar.maximum());
        if next != bar.value() {
            bar.set_value(next);
            scroll_at(
                &mut editor.clone(),
                (vertical.value() as i32).max(1),
                next as i32,
                offset(editor),
            );
        }
        true
    }

    fn check_attachment(&mut self, editor: &fltk::text::TextEditor) {
        let current = crate::buffer::Buffer::attachment(editor);
        if self.attachment != current {
            self.cancel();
            self.attachment = current;
        }
    }

    pub(crate) fn scroll(&mut self, editor: &fltk::text::TextEditor, dy: i32) -> bool {
        self.check_attachment(editor);
        self.scroll_vertical(editor, i64::from(dy) * 3, 1)
    }

    fn scroll_vertical(&mut self, editor: &fltk::text::TextEditor, delta: i64, pitch: i32) -> bool {
        let Some([across, mut bar]) = crate::appearance::text_scrollbars(editor) else {
            return false;
        };
        if !bar.visible() || bar.maximum() <= bar.minimum() {
            return false;
        }
        let pos = View {
            row: bar.value() as i32,
            inset: offset(editor),
        };
        let min = bar.minimum() as i32;
        let max = bar.maximum() as i32;
        if let Some(mut queue) = self.pending.get()
            && queue.origin == pos
            && queue.pitch == pitch
        {
            queue.target = queue.target.shift(delta, pitch, min, max);
            self.pending.set(Some(queue));
            return true;
        }
        self.pending.set(None);
        let next = View {
            row: pos.row,
            inset: if pitch == 1 { 0 } else { pos.inset },
        }
        .shift(delta, pitch, min, max);
        if next == pos {
            return true;
        }
        // Preserve the requested horizontal position until the next paint.
        next.apply(editor, &mut bar, across.value() as i32);
        if next.row == pos.row {
            return true;
        }
        self.pending = Rc::default();
        let editor = editor.clone();
        let state = self.pending.clone();
        state.set(Some(QueuedScroll {
            origin: next,
            target: next,
            pitch,
        }));
        let attachment = self.attachment;
        app::add_timeout3(FRAME, move |_| {
            if bar.was_deleted()
                || editor.was_deleted()
                || crate::buffer::Buffer::attachment(&editor) != attachment
            {
                return;
            }
            if let Some(QueuedScroll {
                origin,
                target,
                pitch,
            }) = state.take()
                && origin != target
                && bar.value() as i32 == origin.row
                && offset(&editor) == origin.inset
                && bar.visible()
                && editor.visible()
                && !across.was_deleted()
                && bar.maximum() > bar.minimum()
            {
                let next = target.shift(0, pitch, bar.minimum() as i32, bar.maximum() as i32);
                next.apply(&editor, &mut bar, across.value() as i32);
            }
        });
        true
    }
}

// Fl_Text_Display::scroll queues a layout pass and marks the entire
// widget dirty. With FL_DAMAGE_ALL the pinned toolkit does the same layout
// twice, including several full-width measurements of each visible line.
// For an isolated viewport move, repaint the text, cursor, gutter and both
// scrollbars. Leave any pending invalidation (resize, new font, etc.) alone.
// The toolkit itself requests a full repaint on scrollbar geometry changes.
pub(crate) fn scroll_to(editor: &mut fltk::text::TextEditor, row: i32, horizontal: i32) {
    scroll_at(editor, row, horizontal, 0)
}

pub(crate) fn scroll_at(
    editor: &mut fltk::text::TextEditor,
    row: i32,
    horizontal: i32,
    inset: i32,
) {
    request_offset(editor, row, inset);
    #[cfg(native_viewport)]
    if viewport::pan(editor, row, horizontal) {
        return;
    }
    let before = editor.damage_type();
    editor.scroll(row, horizontal);
    if let Some(repaint) = viewport_repaint(before, editor.damage_type()) {
        editor.clear_damage();
        editor.set_damage_type(repaint);
    }
}

fn viewport_repaint(before: Damage, after: Damage) -> Option<Damage> {
    // Updating either scrollbar already sets Child. A second axis in
    // the same gesture can also find Expose from the first axis. Both
    // requests are preserved by the normal viewport paint below.
    let viewport = Damage::Expose | Damage::Child;
    (viewport.contains(before) && after.contains(Damage::All))
        .then_some((after - Damage::All) | viewport)
}

impl Steps {
    // FLTK's table and text view offsets are integral even though the
    // underlying valuators accept doubles. Consume smaller gestures here
    // so they never fall through to FLTK's whole-line wheel handler.
    pub fn scroll_pixels(&mut self, bar: &mut fltk::valuator::Scrollbar, amount: f64) -> bool {
        bar.visible_r() && self.move_bar(bar, amount)
    }

    fn move_bar(&mut self, bar: &mut fltk::valuator::Scrollbar, amount: f64) -> bool {
        if amount == 0. || !amount.is_finite() {
            return false;
        }
        let current = bar.value();
        let next =
            (current + f64::from(self.advance(amount, 1))).clamp(bar.minimum(), bar.maximum());
        if current != next {
            bar.set_value(next);
            bar.do_callback();
        }
        true
    }
}

/// Keep the two axes independent. In particular a partial horizontal
/// movement must never advance the first row of a search or review list.
#[derive(Default)]
pub(crate) struct PixelWheel {
    x: Steps,
    y: Steps,
}

impl PixelWheel {
    pub fn table(&mut self, table: &fltk::table::Table, event: fltk::enums::Event) -> bool {
        event == fltk::enums::Event::MouseWheel
            && self.handle(table.hscrollbar(), table.scrollbar())
    }

    pub fn bind(scroll: &mut fltk::group::Scroll) {
        let mut wheel = Self::default();
        scroll.super_handle_first(false);
        scroll.handle(move |scroll, event| {
            event == fltk::enums::Event::MouseWheel
                && wheel.handle(scroll.hscrollbar(), scroll.scrollbar())
        });
    }

    pub fn handle(
        &mut self,
        mut horizontal: fltk::valuator::Scrollbar,
        mut vertical: fltk::valuator::Scrollbar,
    ) -> bool {
        if app::is_event_ctrl() || app::is_event_command() {
            return false;
        }
        let (dx, dy) = precise_scroll_points().unwrap_or_else(|| {
            (
                f64::from(app::event_dx_value()) * 18.,
                f64::from(app::event_dy_value()) * 25.,
            )
        });
        self.move_by(
            horizontal.visible_r().then_some(&mut horizontal),
            vertical.visible_r().then_some(&mut vertical),
            dx,
            dy,
            app::is_event_shift(),
        )
    }

    // Event routing decides which axes are available. The scroll itself
    // uses logical deltas so it can also run on an offscreen viewport.
    pub fn move_by(
        &mut self,
        horizontal: Option<&mut fltk::valuator::Scrollbar>,
        vertical: Option<&mut fltk::valuator::Scrollbar>,
        dx: f64,
        dy: f64,
        shift: bool,
    ) -> bool {
        if dx == 0. && dy == 0. {
            return true;
        }
        let across = horizontal.is_some_and(|bar| {
            self.x
                .move_bar(bar, if shift && dx == 0. { dy } else { dx })
        });
        let down = !shift && vertical.is_some_and(|bar| self.y.move_bar(bar, dy));
        across || down
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn precise_scroll_points() -> Option<(f64, f64)> {
    use std::ffi::{c_char, c_void};

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    // FLTK splits one Cocoa event into horizontal and vertical callbacks.
    // Inspect both precise deltas, then consume the weaker callback without
    // falling through to FLTK's rounded line scrolling.
    unsafe {
        let object = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void,
        >(objc_msgSend);
        let integer = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize,
        >(objc_msgSend);
        let boolean = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(*mut c_void, *mut c_void) -> u8,
        >(objc_msgSend);
        let delta = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(*mut c_void, *mut c_void) -> f64,
        >(objc_msgSend);
        let application = object(
            objc_getClass(c"NSApplication".as_ptr()),
            sel_registerName(c"sharedApplication".as_ptr()),
        );
        let event = object(application, sel_registerName(c"currentEvent".as_ptr()));
        if event.is_null()
            || integer(event, sel_registerName(c"type".as_ptr())) != 22
            || boolean(
                event,
                sel_registerName(c"hasPreciseScrollingDeltas".as_ptr()),
            ) == 0
        {
            return None;
        }
        let dx = -delta(event, sel_registerName(c"scrollingDeltaX".as_ptr()));
        let dy = -delta(event, sel_registerName(c"scrollingDeltaY".as_ptr()));
        Some(gesture_axis(dx, dy, app::event_dx_value() != 0))
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn precise_scroll_points() -> Option<(f64, f64)> {
    None
}

#[cfg(any(target_os = "macos", test))]
fn gesture_axis(dx: f64, dy: f64, horizontal: bool) -> (f64, f64) {
    if !dx.is_finite() || !dy.is_finite() {
        return (0., 0.);
    }
    match (horizontal, dx.abs() > dy.abs()) {
        (true, true) => (dx, 0.),
        (false, false) => (0., dy),
        _ => (0., 0.),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn font_zoom_uses_detents_or_accumulated_trackpad_points() {
        let mut steps = Steps::default();
        assert_eq!(steps.font_step(-3, None), 1);
        assert_eq!(steps.font_step(120, None), -1);
        assert_eq!(steps.font_step(0, None), 0);
        assert_eq!(steps.font_step(-1, Some((0., -15.))), 0);
        assert_eq!(steps.font_step(0, Some((80., 0.))), 0);
        assert_eq!(steps.font_step(-1, Some((0., -17.))), 1);
        assert_eq!(steps.font_step(1, Some((0., 100.))), -1);
        assert_eq!(steps.font_step(-1, Some((0., -29.))), 0);
    }
    #[test]
    fn precise_scroll_keeps_distance_across_rows_reversals_and_boundaries() {
        let start = View {
            row: 4_000_000,
            inset: 0,
        };
        let shift = |view: View, delta| view.shift(delta, 23, 1, 8_000_000);
        let next = shift(start, 28);
        assert_eq!(
            next,
            View {
                row: start.row + 1,
                inset: 5
            }
        );
        assert_eq!(shift(next, -28), start);
        let previous = shift(start, -1);
        assert_eq!(
            previous,
            View {
                row: start.row - 1,
                inset: 22
            }
        );
        assert_eq!(shift(previous, 1), start);
        assert_eq!(shift(start, -1_000_000_000), View { row: 1, inset: 0 });
        assert_eq!(
            shift(start, 1_000_000_000),
            View {
                row: 8_000_000,
                inset: 0
            }
        );
    }

    #[test]
    fn scrolling_reuses_layout_when_the_scrollbar_or_other_axis_is_pending() {
        let paint = Damage::Child | Damage::Expose;
        for pending in [Damage::empty(), Damage::Child, Damage::Expose, paint] {
            assert_eq!(
                viewport_repaint(pending, pending | Damage::All),
                Some(paint)
            );
        }
        assert_eq!(viewport_repaint(Damage::Child, Damage::Child), None);
        assert_eq!(
            viewport_repaint(Damage::Child, Damage::All | Damage::Scroll),
            Some(paint | Damage::Scroll)
        );
    }
    #[test]
    fn scrolling_preserves_existing_layout_and_edit_requests() {
        for pending in [Damage::All, Damage::Scroll, Damage::Overlay, Damage::User1] {
            assert_eq!(
                viewport_repaint(pending | Damage::Child, pending | Damage::All),
                None
            );
        }
    }
    #[test]
    fn precise_motion_preserves_distance_across_events_and_resets_on_reversal() {
        let mut rows = Steps::default();
        assert_eq!(rows.advance(12.5, 20), 0);
        assert_eq!(rows.advance(7.5, 20), 1);
        assert_eq!(rows.advance(59., 20), 2);
        assert_eq!(rows.advance(-20., 20), -1);
        assert_eq!(rows.advance(-17., 20), 0);
        rows.last = Some(Instant::now() - std::time::Duration::from_secs(1));
        assert_eq!(rows.advance(-3., 20), 0);
    }
    #[test]
    fn changing_line_height_drops_the_previous_partial_row() {
        let mut rows = Steps::default();
        assert_eq!(rows.advance(18., 19), 0);
        assert_eq!(rows.advance(11., 29), 0);
        assert_eq!(rows.advance(18., 29), 1);
        assert_eq!(rows.advance(28., 29), 0);
        assert_eq!(rows.advance(1., 19), 0);
    }

    #[test]
    fn fractional_points_survive_small_gestures_without_carry_on_reversal() {
        let mut x = Steps::default();
        assert_eq!((0..11).map(|_| x.advance(0.25, 1)).sum::<i32>(), 2);
        assert_eq!(x.advance(-0.5, 1), 0);
        assert_eq!(x.advance(-0.5, 1), -1);
        assert_eq!(x.advance(f64::NAN, 1), 0);
        assert_eq!(x.advance(1.75, 1), 1);
        assert_eq!(x.advance(0.25, 1), 1);
    }
    #[test]
    fn diagonal_trackpad_motion_never_counts_twice() {
        for (x, y, expected) in [
            (0.1, 7., (0., 7.)),
            (-8., 1., (-8., 0.)),
            (4., -4., (0., -4.)),
        ] {
            let h = gesture_axis(x, y, true);
            let v = gesture_axis(x, y, false);
            assert_eq!((h.0 + v.0, h.1 + v.1), expected);
        }
    }
}
