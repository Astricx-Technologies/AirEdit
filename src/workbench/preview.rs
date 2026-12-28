use super::*;
use fltk::enums::{Event, Key};
use fltk::{enums::ColorDepth, image::RgbImage};
use std::cell::Cell;

#[derive(Clone, Copy, Default)]
struct View {
    scale: Option<f64>,
    pan: (i32, i32),
}
impl View {
    fn fit(frame: (i32, i32), size: (i32, i32)) -> f64 {
        (frame.0.max(1) as f64 / size.0 as f64)
            .min(frame.1.max(1) as f64 / size.1 as f64)
            .min(1.)
    }
    fn place(&mut self, frame: (i32, i32), size: (i32, i32)) -> (i32, i32, i32, i32) {
        let scale = self.scale.unwrap_or_else(|| Self::fit(frame, size));
        let edge = |n: i32, extent: i32, pan: &mut i32| {
            let target = ((n as f64 * scale).round() as i32).max(1);
            let extra = (target - extent).max(0);
            *pan = (*pan).clamp(-(extra + 1) / 2, extra / 2);
            ((extent - target) / 2 + *pan, target)
        };
        let (x, w) = edge(size.0, frame.0, &mut self.pan.0);
        let (y, h) = edge(size.1, frame.1, &mut self.pan.1);
        (x, y, w, h)
    }
    fn zoom(&mut self, mode: i32, frame: (i32, i32), size: (i32, i32)) {
        let fit = Self::fit(frame, size);
        if mode == 0 || mode == 2 {
            *self = Self {
                scale: (mode == 2).then_some(1.),
                pan: (0, 0),
            };
            return;
        }
        let old = self.scale.unwrap_or(fit);
        let max = (4096.0 / size.0.max(size.1) as f64).clamp(1., 16.);
        let scale = (old * 1.25f64.powi(mode)).clamp(fit.min(0.125), max);
        self.scale = Some(scale);
        let grow = |v: i32| (v as f64 * scale / old).round() as i32;
        self.pan = (grow(self.pan.0), grow(self.pan.1));
        self.place(frame, size);
    }
}
impl Page {
    pub fn preview(
        window: &Window,
        colors: &Colors,
        p: crate::media::Preview,
    ) -> Result<Page, String> {
        let (w, h) = (p.width as i32, p.height as i32);
        let mut image =
            RgbImage::new(&p.pixels, w, h, ColorDepth::Rgba8).map_err(|e| e.to_string())?;
        let (mut group, mut paper) = start(window);
        surface(&mut paper, colors);
        let mut header = Frame::default();
        caption(
            &mut header,
            &format!("Read only    ·    {}", p.caption),
            colors,
            false,
        );
        let mut canvas = Frame::default();
        let state = Rc::new(Cell::new(View::default()));
        let mut controls = [
            ("Fit", None, 0, "Fit preview to window"),
            ("1:1", None, 2, "Actual preview pixels"),
            ("", Some(Control::Minus), -1, "Zoom out"),
            ("", Some(Control::Plus), 1, "Zoom in"),
        ]
        .map(|(label, icon, mode, hint)| {
            let mut control = button(label, icon, ButtonLook::Quiet, colors);
            ui::name_icon_button(&mut control, hint, hint);
            if icon.is_none() {
                control.set_label(label);
            }
            let mut target = canvas.clone();
            let state = state.clone();
            control.set_callback(move |_| {
                let mut view = state.get();
                view.zoom(mode, (target.w(), target.h()), (w, h));
                state.set(view);
                target.redraw();
            });
            control
        });
        let input = state.clone();
        let mut start = None;
        canvas.super_handle_first(false);
        canvas.handle(move |frame, event| {
            let mut v = input.get();
            let size = (frame.w(), frame.h());
            match event {
                Event::Focus | Event::Unfocus => return true,
                Event::Push if app::event_mouse_button() == app::MouseButton::Left => {
                    let _ = frame.take_focus();
                    if app::event_clicks() {
                        v.zoom(if v.scale.is_some() { 0 } else { 2 }, size, (w, h));
                    }
                    start = Some((app::event_coords(), v.pan));
                }
                Event::Drag if start.is_some() => {
                    if let Some(((x, y), (a, b))) = start {
                        v.pan = (a + app::event_x() - x, b + app::event_y() - y);
                    }
                }
                Event::Released => return start.take().is_some(),
                Event::MouseWheel if app::is_event_ctrl() || app::is_event_command() => {
                    v.zoom(-app::event_dy_value().signum(), size, (w, h));
                }
                Event::MouseWheel => {
                    v.pan.0 -= app::event_dx_value().clamp(-50, 50) * 24;
                    v.pan.1 -= app::event_dy_value().clamp(-50, 50) * 24;
                }
                Event::KeyDown if !app::is_event_ctrl() && !app::is_event_command() => {
                    let k = app::event_key();
                    if k == Key::from_char('0') {
                        v.zoom(0, size, (w, h));
                    } else if k == Key::from_char('1') {
                        v.zoom(2, size, (w, h));
                    } else if k == Key::from_char('=') || k == Key::from_char('+') {
                        v.zoom(1, size, (w, h));
                    } else if k == Key::from_char('-') {
                        v.zoom(-1, size, (w, h));
                    } else if k == Key::Left {
                        v.pan.0 += 32;
                    } else if k == Key::Right {
                        v.pan.0 -= 32;
                    } else if k == Key::Up {
                        v.pan.1 += 32;
                    } else if k == Key::Down {
                        v.pan.1 -= 32;
                    } else {
                        return false;
                    }
                }
                _ => return false,
            }
            v.place(size, (w, h));
            input.set(v);
            frame.redraw();
            true
        });
        let palette = colors.clone();
        canvas.draw(move |frame| {
            if frame.w() <= 0 || frame.h() <= 0 {
                return;
            }
            let mut view = state.get();
            let (dx, dy, tw, th) = view.place((frame.w(), frame.h()), (w, h));
            state.set(view);
            let (x, y) = (frame.x() + dx, frame.y() + dy);
            d::push_clip(frame.x(), frame.y(), frame.w(), frame.h());
            let colors = palette.get();
            d::set_draw_color(colors.paper);
            d::draw_rectf(frame.x(), frame.y(), frame.w(), frame.h());
            d::set_draw_color(colors.line);
            for i in (((-dy).max(0) / 12) * 12..th.min(frame.h() - dy)).step_by(12) {
                for j in (((-dx).max(0) / 24) * 24 + (i / 12 % 2) * 12..tw.min(frame.w() - dx))
                    .step_by(24)
                {
                    d::draw_rectf(x + j, y + i, 12.min(tw - j), 12.min(th - i));
                }
            }
            image.scale(tw, th, false, true);
            image.draw(x, y, tw, th);
            d::pop_clip();
        });
        end(window, &mut group);
        Ok(Page {
            group,
            icon: PaletteIcon::File(FileIcon::Image),
            git: None,
            hex: None,
            json_pad: None,
            utility: None,
            comparison: None,
            visual_choice: None,
            layout: Box::new(move |x, y, w, h| {
                paper.resize(x, y, w, h);
                header.resize(x, y, (w - 175).max(1), 34);
                for (i, control) in controls.iter_mut().enumerate() {
                    control.resize(x + w - 168 + i as i32 * 40, y + 3, 38, 28);
                }
                canvas.resize(x + 18, y + 52, (w - 36).max(1), (h - 70).max(1));
            }),
        })
    }
}

#[test]
fn zoom_is_bounded_and_fit_clears_pan() {
    let mut view = View::default();
    let f = (600, 400);
    let size = (2048, 1024);
    assert_eq!(view.place(f, size), (0, 50, 600, 300));
    for _ in 0..20 {
        view.zoom(1, f, size);
    }
    view.pan = (9999, -9999);
    assert_eq!(view.place(f, size), (0, -1648, 4096, 2048));
    view.zoom(0, f, size);
    assert_eq!(view.place(f, size), (0, 50, 600, 300));
}
