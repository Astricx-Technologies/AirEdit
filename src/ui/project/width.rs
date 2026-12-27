//! Keep the divider out of the tree's scroll tracks and the text canvas.
//! Preferred width survives a narrow window. Only a user drag changes it.
use super::*;

pub(super) const DIVIDER: i32 = 6;
const MIN_WIDTH: i32 = 178;
const MAX_WIDTH: i32 = 560;
// Allow room for the two Find targets and the scoped Replace controls.
const MIN_CONTENT: i32 = 596;

fn constrained(requested: i32, window: i32) -> i32 {
    requested.clamp(
        MIN_WIDTH,
        (window - MIN_CONTENT).clamp(MIN_WIDTH, MAX_WIDTH),
    )
}

fn effective(preferred: Option<i32>, window: i32) -> i32 {
    constrained(
        preferred.unwrap_or_else(|| (window / 5).clamp(190, 248) + 1),
        window,
    )
}

#[derive(Default)]
pub(super) struct Width {
    preferred: Option<i32>,
    // Only the latest mouse position needs layout. An entire drag can
    // arrive before the next repaint, especially on high-polling mice.
    pending: Rc<Cell<Option<(i32, bool)>>>,
}

impl Width {
    pub(super) fn limit(&self, window_width: i32) -> i32 {
        effective(self.preferred, window_width)
    }

    pub(super) fn divider(&self, sender: Sender<Message>, colors: &Colors) -> Frame {
        let mut divider = Frame::new(0, 0, 0, 0, None);
        let palette = colors.clone();
        let hover = Rc::new(Cell::new(false));
        let highlight = hover.clone();
        divider.set_tooltip("Drag to resize Files · Double-click to fit");
        divider.draw(move |handle| {
            let (x, y, w, h) = (handle.x(), handle.y(), handle.w(), handle.h());
            let p = palette.get();
            let over = highlight.get()
                && app::event_inside_widget(handle)
                && app::belowmouse::<Frame>()
                    .is_some_and(|w| w.as_widget_ptr() == handle.as_widget_ptr());
            d::set_draw_color(if over {
                Color::color_average(p.accent, p.chrome, 0.14)
            } else {
                p.chrome
            });
            d::draw_rectf(x, y, w, h);
            d::set_draw_color(if over { p.accent } else { p.line });
            d::draw_rectf(x + w - 1, y, 1, h);
            d::set_draw_color(if over { p.accent } else { p.muted });
            for offset in [-4, 0, 4] {
                appearance::fill_rounded(x + 2, y + h / 2 + offset - 1, 2, 2, 1);
            }
        });
        let pending = self.pending.clone();
        let mut origin = None;
        divider.handle(move |frame, event| {
            // FLTK delivers captured drag/release events directly to the handle.
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if matches!(event, Event::Drag | Event::Released) {
                crate::editor::visual_qa::native::use_test_point();
            }
            let indicate = |frame: &mut Frame, over| {
                if hover.replace(over) != over {
                    if let Some(mut window) = frame.window() {
                        window.set_cursor(if over {
                            fltk::enums::Cursor::WE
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
                        sender.send(Message::FitProject);
                    } else {
                        origin = Some((app::event_x(), frame.x() + frame.w(), false));
                    }
                    true
                }
                Event::Drag | Event::Released => {
                    let finish = event == Event::Released;
                    if finish {
                        indicate(frame, app::event_inside_widget(frame));
                    }
                    if let Some((x, width, moved)) = origin.take() {
                        let dx = app::event_x() - x;
                        let moved = moved || dx.abs() >= 2;
                        if !finish {
                            origin = Some((x, width, moved));
                        }
                        if moved && pending.replace(Some((width + dx, finish))).is_none() {
                            sender.send(Message::ResizeProject);
                        }
                    }
                    true
                }
                Event::Enter | Event::Leave => {
                    indicate(frame, event == Event::Enter || origin.is_some());
                    true
                }
                Event::Hide | Event::Deactivate => {
                    origin = None;
                    indicate(frame, false);
                    false
                }
                _ => false,
            }
        });
        divider.hide();
        divider
    }
}

impl Ui {
    pub(crate) fn restore_project_preferences(&mut self, width: Option<i32>, follow: Option<bool>) {
        self.project.width.preferred = width.map(|w| w.clamp(MIN_WIDTH, MAX_WIDTH));
        let mut data = self.project.entries.borrow_mut();
        data.follow = follow.unwrap_or(true);
        update_hint(&mut self.project.actions[1], 1, &data);
    }

    pub(crate) fn project_preferences(&self) -> (Option<i32>, bool) {
        (
            self.project.width.preferred,
            self.project.entries.borrow().follow,
        )
    }

    pub(crate) fn take_project_drag(&self) -> Option<(i32, bool)> {
        self.project.width.pending.take()
    }

    pub(crate) fn project_fit_width(&self) -> i32 {
        // Include text padding and the possible vertical scrollbar. The widest
        // currently expanded row is cached when the visible set changes.
        self.project.entries.borrow().widths.preferred() + labels::RAIL + DIVIDER + 8
    }

    pub(crate) fn resize_project(&mut self, requested: Option<i32>) {
        let width = self.window.w();
        let before = self.project.width.limit(width);
        self.project.width.preferred = requested.map(|w| constrained(w, width));
        if self.project.visible && self.project.width.limit(width) != before {
            self.layout();
            self.window.redraw();
        }
    }
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
impl Ui {
    pub(crate) fn qa_project_fully_open(&self) -> bool {
        self.project.visible
            && self.project.inset(self.window.w()) == self.project.width.limit(self.window.w())
    }

    pub(crate) fn qa_project_action(&self, index: usize) -> (i32, i32) {
        let button = &self.project.actions[index];
        (button.x() + button.w() / 2, button.y() + button.h() / 2)
    }

    pub(crate) fn qa_project_rails(&self) -> Result<[(Frame, f64, f64); 2], String> {
        let p = &self.project;
        let bars = [p.table.hscrollbar(), p.table.scrollbar()];
        if !p.rails.iter().all(|r| r.visible())
            || !bars.iter().all(|b| b.visible() && b.maximum() > 0.)
        {
            return Err(format!(
                "Missing scroll track: {:?}",
                bars.each_ref().map(|b| (b.visible(), b.maximum()))
            ));
        }
        Ok(std::array::from_fn(|i| {
            (p.rails[i].clone(), bars[i].value(), bars[i].maximum())
        }))
    }

    pub(crate) fn qa_project_row(&self, path: &Path) -> Result<(i32, i32), String> {
        let data = self.project.entries.borrow();
        let row = data
            .row_for(path)
            .ok_or_else(|| format!("Not visible: {}", path.display()))?;
        let table = &self.project.table;
        Ok((
            table.x() + 95,
            table.y() + row as i32 * 25 + 12 - table.scrollbar().value() as i32,
        ))
    }
    pub(crate) fn qa_check_sidebar(&self) -> Result<(), String> {
        let panel = &self.project;
        let grip = &panel.divider;
        if !grip.visible()
            || grip.x() + grip.w() != self.editor.x()
            || panel.table.x() + panel.table.w() != grip.x()
            || panel
                .actions
                .iter()
                .any(|b| b.x() < 0 || b.x() + b.w() > grip.x() || !b.visible())
            || panel
                .rails
                .iter()
                .any(|b| b.visible() && b.x() + b.w() > grip.x())
        {
            return Err("Files toolbar, divider, scroll tracks or editor overlap".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preference_follows_the_drag_and_survives_a_narrow_window() {
        assert_eq!(effective(None, 1180), 237);
        assert_eq!(effective(None, 790), 191);
        assert_eq!(effective(Some(-1), 1180), MIN_WIDTH);
        assert_eq!(effective(Some(2000), 1600), MAX_WIDTH);
        let saved = Some(480);
        assert_eq!(effective(saved, 790), 790 - MIN_CONTENT);
        assert_eq!(effective(saved, 1180), 480);
        assert_eq!(effective(None, 1180), 237);
    }
}
