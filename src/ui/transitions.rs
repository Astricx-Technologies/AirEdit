use super::*;
use std::time::Instant;

pub(super) struct Transitions {
    sender: Sender<Message>,
    pub chrome: Colors,
    tint: Option<(Instant, Color, Color)>,
    scheduled: bool,
}
impl Transitions {
    pub fn new(sender: Sender<Message>, palette: Palette) -> Self {
        Self {
            sender,
            chrome: Rc::new(Cell::new(palette)),
            tint: None,
            scheduled: false,
        }
    }
    fn request(&mut self) {
        if self.scheduled || self.tint.is_none() {
            return;
        }
        self.scheduled = true;
        let sender = self.sender;
        app::add_timeout3(crate::motion::FRAME, move |_| {
            sender.send(Message::ChromeFrame)
        });
    }
}

// Interpolate only the window chrome. Text, document background, icons and
// syntax colors change atomically so they never fade into each other.
fn tint(origin: Color, destination: Color, progress: f32) -> Color {
    if progress >= 1. {
        return destination;
    }
    let (r, g, b) = origin.to_rgb();
    let (dr, dg, db) = destination.to_rgb();
    let channel = |a: u8, b: u8| {
        let from = (i32::from(a) - i32::from(b)).clamp(-27, 27);
        (f32::from(b) + from as f32 * (1. - progress)).round() as u8
    };
    Color::from_rgb(channel(r, dr), channel(g, dg), channel(b, db))
}

impl Ui {
    pub(super) fn transition_theme(&mut self, p: Palette) {
        let state = &mut self.transitions;
        let old = state.chrome.get();
        state.tint = None;
        let mut initial = p;
        if self.window.shown()
            && old.chrome != p.chrome
            && !crate::motion::reduced()
            && !matches!(p.theme, Theme::HighContrast | Theme::Custom)
            && !matches!(old.theme, Theme::HighContrast | Theme::Custom)
        {
            initial.chrome = tint(old.chrome, p.chrome, 0.);
            state.tint = Some((Instant::now(), initial.chrome, p.chrome));
        }
        state.chrome.set(initial);
        state.request();
    }

    pub fn chrome_frame(&mut self) {
        let state = &mut self.transitions;
        state.scheduled = false;
        let progress = |start: Instant, duration: f32| {
            if crate::motion::reduced() {
                1.
            } else {
                crate::motion::spring(start.elapsed().as_secs_f32() / duration)
            }
        };
        if let Some((start, from, to)) = state.tint {
            let t = progress(start, 0.16);
            let mut p = state.chrome.get();
            let color = tint(from, to, t);
            if p.chrome != color {
                p.chrome = color;
                state.chrome.set(p);
                self.status.set_color(p.chrome);
                appearance::redraw_region(&self.tabs_background, 0);
                appearance::redraw_region(&self.footer, 0);
            }
            if t >= 1. || color == to {
                state.tint = None
            }
        }
        state.request();
    }

    pub fn adjust_split(&self, action: Action) {
        self.split_sizing.adjust(
            action,
            self.right_pane,
            self.document_right() - self.left_inset(),
        );
    }

    fn left_inset(&self) -> i32 {
        if self.right_pane {
            self.other_editor.x()
        } else {
            self.editor.x()
        }
    }
    pub fn resize_split(&mut self) {
        let left = self.left_inset();
        let width = self.document_right();
        let middle = self.split_sizing.advance(left, width - left);
        if !self.split || self.workbench_active {
            return;
        }
        let top = self.editor.y();
        let height = self.editor.h();
        if self.split_divider.x() + self.split_divider.w() / 2 == middle {
            return;
        }
        self.place_panes(left, width, self.tab_height, top, height);
        self.window.set_damage_area(
            fltk::enums::Damage::All,
            left,
            self.tab_height,
            width - left,
            top + height - self.tab_height,
        );
    }
    pub(super) fn place_panes(
        &mut self,
        inset: i32,
        width: i32,
        tabs_end: i32,
        top: i32,
        height: i32,
    ) {
        let show_split_labels = self.split && !self.workbench_active;
        for (index, header) in self.pane_headers.iter_mut().enumerate() {
            if show_split_labels {
                let left_width = self.split_sizing.middle(width - inset);
                let (start, pane_w) = if index == 0 {
                    (inset, left_width)
                } else {
                    (inset + left_width, width - inset - left_width)
                };
                header.place(start, tabs_end, pane_w);
            } else {
                header.hide();
            }
        }
        if self.split {
            let middle = inset + self.split_sizing.middle(width - inset);
            let (left, right) = if self.right_pane {
                (&mut self.other_editor, &mut self.editor)
            } else {
                (&mut self.editor, &mut self.other_editor)
            };
            // Give the grip its own hit area, clear of both scrollbars.
            let start = middle - SPLIT_RAIL / 2;
            let end = start + SPLIT_RAIL;
            left.resize(inset, top, start - inset, height);
            right.resize(end, top, width - end, height);
            self.split_divider.resize(start, top, SPLIT_RAIL, height);
            self.minimap.place(0, top, 0, height);
        } else {
            let map = if !self.writing.get()
                && self.minimap.ready()
                && !self.large_mode
                && !self.workbench_active
            {
                88
            } else {
                0
            };
            self.editor.resize(inset, top, width - inset - map, height);
            self.minimap.place(width - map, top, map, height);
        }
    }
    pub fn qa_split_drag(&mut self, percent: i32) -> Result<(), String> {
        let start = self.left_inset();
        let w = self.document_right() - start;
        self.split_sizing.drag(start + w * percent / 100);
        self.resize_split();
        let left = self.editor_at(false);
        if left.x() + left.w() != self.split_divider.x()
            || self.editor_at(true).x() != self.split_divider.x() + self.split_divider.w()
            || self.split_divider.w() != SPLIT_RAIL
        {
            return Err("Divider hit area overlaps an editor or its scrollbar".into());
        }
        if (self.split_divider.x() + self.split_divider.w() / 2
            - start
            - w * percent.clamp(25, 75) / 100)
            .abs()
            > 1
        {
            return Err("Pane drag missed its target".into());
        }
        Ok(())
    }

    pub fn qa_balanced(&self) -> bool {
        let p = self.transitions.chrome.get();
        let width = self.document_right() - self.left_inset();
        self.split_sizing.preferred() == 0.5
            && self.transitions.tint.is_none()
            && p.chrome == self.colors.get().chrome
            && p.theme == self.colors.get().theme
            && (self.split_divider.x() + self.split_divider.w() / 2 - self.left_inset() - width / 2)
                .abs()
                <= 1
            && (self.editor.w() - self.other_editor.w()).abs() <= 2
    }
}

#[cfg(test)]
#[test]
fn chrome_stays_close_to_the_target_and_retargets_from_the_visible_color() {
    let light = Color::from_hex(0xf1f3f6);
    let dark = Color::from_hex(0x161a20);
    let mid = tint(light, dark, 0.5);
    let (r, g, b) = mid.to_rgb();
    assert!(r < 40 && g < 50 && b < 50);
    assert_eq!(tint(light, dark, 1.), dark);
    assert_eq!(tint(mid, dark, 0.).to_rgb(), mid.to_rgb());
}
