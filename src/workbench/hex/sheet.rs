use super::{bytes::Block, *};
use std::ops::Range;

// Use full file offsets, even when the scrollbar's precision is lower.
// Mouse hit testing, drawing and keyboard movement share the same layout.
#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub digits: usize,
    pub cols: u64,
    pub rows: u64,
    pub pitch: i32,
    height: i32,
    size: i32,
    advance: i32,
    left: i32,
    ascii: i32,
    ascii_step: i32,
    width: i32,
}

const HEAD: i32 = 28;

impl Layout {
    pub fn measure(width: i32, height: i32, size: i32, len: u64) -> Self {
        let digits = if len <= 1 << 32 {
            8
        } else if len <= 1 << 48 {
            12
        } else {
            16
        };
        let pitch = size + 8;
        let rows = ((height - HEAD) / pitch).max(1) as u64;
        d::set_font(ui::EDITOR_FONT, size);
        let cw = d::width("0").ceil() as i32;
        let left = digits as i32 * cw + 36;
        let mut cols = 16;
        while cols > 1 && left + cols * (4 * cw + 3) + 44 > width {
            cols /= 2
        }
        let advance = ((width - left - 36) / cols - cw - 2).clamp(cw * 3, cw * 3 + 8);
        let ascii = left + advance * cols + if cols == 16 { cw } else { 0 } + 16;
        let ascii_step = cw + 2;
        Self {
            digits,
            cols: cols as u64,
            rows,
            pitch,
            height,
            size,
            advance,
            left,
            ascii,
            ascii_step,
            width,
        }
    }
    pub(super) fn position(&self, col: i32, ascii: bool) -> (i32, i32) {
        if ascii {
            (self.ascii + col * self.ascii_step, self.ascii_step)
        } else {
            (
                self.left + col * self.advance + if col >= 8 { self.ascii_step - 2 } else { 0 },
                self.advance,
            )
        }
    }
    pub fn hit(&self, x: i32, y: i32, height: i32, offset: i32) -> Option<u64> {
        if y < HEAD || y >= height {
            return None;
        }
        let row = ((y - HEAD + offset) / self.pitch) as u64;
        (0..self.cols as i32).find_map(|col| {
            let (left, w) = self.position(col, x >= self.ascii);
            (x >= left && x < left + w).then_some(row * self.cols + col as u64)
        })
    }
}

pub(super) struct Sheet {
    pub block: Option<Block>,
    pub top: u64,
    pub fraction: f64,
    // Retain the last drawable viewport during a cache miss. Hit tests and
    // export always refer to the same rows the user can actually see.
    pub drawn: (u64, f64),
    pub cursor: u64,
    pub anchor: u64,
    pub layout: Layout,
    pub note: String,
}
impl Sheet {
    pub fn new(size: i32) -> Self {
        Self {
            block: None,
            top: 0,
            fraction: 0.,
            drawn: (0, 0.),
            cursor: 0,
            anchor: 0,
            layout: Layout::measure(800, 500, size, 0),
            note: String::new(),
        }
    }
    pub fn len(&self) -> u64 {
        self.block.as_ref().map_or(0, |b| b.stamp.len())
    }
    pub fn selection(&self) -> Range<u64> {
        self.cursor.min(self.anchor)..(self.cursor.max(self.anchor) + 1).min(self.len())
    }
    pub fn max_row(&self) -> u64 {
        self.len()
            .div_ceil(self.layout.cols)
            .saturating_sub(self.layout.rows)
    }
    pub fn first(&mut self, row: u64) {
        self.top = row.min(self.max_row()) * self.layout.cols;
        self.fraction = 0.;
    }
    pub fn scroll(&mut self, delta: f64) {
        let pitch = self.layout.pitch as f64;
        let row = self.top / self.layout.cols;
        let pixels = self.fraction + delta;
        let shift = (pixels / pitch).floor() as i64;
        let target = row.saturating_add_signed(shift);
        self.first(target);
        if target < self.max_row() && !(shift < 0 && row < shift.unsigned_abs()) {
            self.fraction = pixels.rem_euclid(pitch);
        }
    }
    pub fn reveal(&mut self, pos: u64, extend: bool) {
        let pos = pos.min(self.len().saturating_sub(1));
        self.cursor = pos;
        if !extend {
            self.anchor = pos
        }
        let l = self.layout;
        let row = pos / l.cols;
        let top = self.top / l.cols;
        if row < top || row >= top + l.rows {
            self.first(if row + 1 == top {
                row
            } else if row == top + l.rows {
                top + 1
            } else {
                row.saturating_sub(l.rows / 3)
            });
        } else if row == top || row + 1 == top + l.rows {
            self.fraction = 0.;
        }
    }
    pub fn visible(&self) -> Range<u64> {
        self.span(self.top, self.fraction)
    }
    pub fn displayed(&self) -> Range<u64> {
        self.span(self.drawn.0, self.drawn.1)
    }
    fn span(&self, first: u64, fraction: f64) -> Range<u64> {
        let l = self.layout;
        let rows = ((l.height - HEAD).max(1) as u64 + fraction as u64).div_ceil(l.pitch as u64);
        first..first.saturating_add(rows * l.cols).min(self.len())
    }
    pub fn present(&mut self) {
        let Some(b) = &self.block else { return };
        if b.slice(self.visible()).is_some() {
            self.drawn = (self.top, self.fraction);
        } else if b.slice(self.displayed()).is_none() {
            // A resize may add rows before the next disk read completes.
            let end = b.start + b.data.len() as u64;
            let last = end.saturating_sub((self.layout.rows + 1) * self.layout.cols);
            let row = last.max(b.start).min(self.drawn.0.max(b.start)) / self.layout.cols;
            self.drawn = (row * self.layout.cols, 0.);
        }
    }
    pub fn selected_info(&self) -> String {
        if self.len() == 0 {
            return String::new();
        }
        let span = self.selection();
        let count = span.end - span.start;
        let byte = self
            .block
            .as_ref()
            .and_then(|b| b.slice(self.cursor..self.cursor + 1));
        let mut label = format!(
            "0x{:0digits$X}   ·   Byte {}",
            self.cursor,
            self.cursor,
            digits = self.layout.digits
        );
        if count > 1 {
            label.push_str(&format!("   ·   {count} bytes selected"))
        } else if let Some(&[v]) = byte {
            label.push_str(&format!("   ·   0x{v:02X}   ·   {v}   ·   {v:08b}"))
        }
        label
    }

    pub fn draw(&self, frame: &Frame, p: appearance::Palette) {
        let (x, y, w, h) = (frame.x(), frame.y(), frame.w(), frame.h());
        let l = self.layout;
        let bottom = y + h;
        d::push_clip(x, y, w, h);
        d::set_draw_color(p.paper);
        d::draw_rectf(x, y, w, h);
        d::set_draw_color(p.chrome);
        d::draw_rectf(x, y, w, HEAD);
        d::set_draw_color(p.line);
        d::draw_line(x, y + HEAD - 1, x + w, y + HEAD - 1);
        let label = |value: &str, rect| text(value, rect, Font::Helvetica, 12, p.muted);
        label("Offset", (x + 14, y, l.left - 18, HEAD));
        label("ASCII", (x + l.ascii, y, w - l.ascii, HEAD));
        let center = |value: &str, x, y, width, height, size, color| {
            d::set_font(ui::EDITOR_FONT, size);
            d::set_draw_color(color);
            d::draw_text2(
                value,
                x,
                y,
                width,
                height,
                Align::Inside | Align::Center | Align::Clip,
            );
        };
        for i in 0..l.cols as i32 {
            let (a, b) = l.position(i, false);
            center(&format!("{i:02X}"), x + a, y, b, HEAD, 12, p.muted);
        }
        let height = bottom - y - HEAD;
        if height > 0 {
            d::push_clip(x, y + HEAD, w, height);
            if self.len() == 0 {
                let message = if self.block.is_some() {
                    "Empty file"
                } else if self.note.is_empty() {
                    "Opening file…"
                } else {
                    "No data to display"
                };
                label(message, (x + 14, y + HEAD + 6, w - 18, l.pitch));
            } else {
                self.rows(frame, p, center);
            }
            d::pop_clip();
        }
        d::pop_clip();
    }
    fn rows(
        &self,
        frame: &Frame,
        p: appearance::Palette,
        center: impl Fn(&str, i32, i32, i32, i32, i32, Color),
    ) {
        let l = self.layout;
        let (x, y) = (frame.x(), frame.y());
        let span = self.displayed();
        let Some(data) = self.block.as_ref().and_then(|b| b.slice(span)) else {
            text(
                "Loading bytes…",
                (x + 14, y + HEAD + 6, l.width - 18, l.pitch),
                Font::Helvetica,
                12,
                p.muted,
            );
            return;
        };
        let selected = self.selection();
        let highlight = appearance::legible(p.ink, p.selection);
        let baseline = y + HEAD - self.drawn.1.floor() as i32;
        for (row, bytes) in data.chunks(l.cols as usize).enumerate() {
            let at = self.drawn.0 + row as u64 * l.cols;
            let top = baseline + row as i32 * l.pitch;
            if at <= self.cursor && self.cursor - at < l.cols {
                d::set_draw_color(Color::color_average(p.paper, p.focus, 0.45));
                d::draw_rectf(x, top, l.width, l.pitch);
            }
            text(
                &format!("{at:0digits$X}", digits = l.digits),
                (x + 14, top, l.left - 16, l.pitch),
                ui::EDITOR_FONT,
                l.size,
                p.muted,
            );
            for (i, &v) in bytes.iter().enumerate() {
                let pos = at + i as u64;
                let digits = b"0123456789ABCDEF";
                let pair = [digits[(v >> 4) as usize], digits[(v & 15) as usize]];
                let glyph = [if v.is_ascii_graphic() || v == 32 {
                    v
                } else {
                    b'.'
                }];
                for (ascii, value) in [(false, &pair[..]), (true, &glyph[..])] {
                    let (left, width) = l.position(i as i32, ascii);
                    let color = if selected.contains(&pos) {
                        d::set_draw_color(p.selection);
                        d::draw_rectf(x + left, top, width, l.pitch);
                        if self.cursor == pos && frame.has_focus() {
                            d::set_draw_color(p.accent);
                            d::draw_rectf(x + left, top + l.pitch - 2, width, 2);
                        }
                        highlight
                    } else if (ascii && !v.is_ascii_graphic()) || v == 0 {
                        p.muted
                    } else {
                        p.ink
                    };
                    center(
                        std::str::from_utf8(value).unwrap(),
                        x + left,
                        top,
                        width,
                        l.pitch,
                        l.size,
                        color,
                    );
                }
            }
        }
        d::set_draw_color(p.line);
        for x in [x + l.left - 9, x + l.ascii - 10] {
            d::draw_line(x, y + HEAD, x, y + frame.h())
        }
    }
}
