//! Theme-neutral miniature of the syntax layer. Keep only clipped
//! geometry and color indices. The editor owns the document and cursor.
use super::*;

const WIDTH: usize = 76;
const ROWS: usize = 420;
const RUNS: usize = 16;
const GAP: u8 = u8::MAX;

#[derive(Debug)]
struct Run {
    line: u32,
    x: u8,
    width: u8,
    color: u8,
}

#[derive(Default)]
pub(crate) struct Outline {
    runs: Vec<Run>,
    count: usize,
    tab: usize,
}

impl Outline {
    pub(crate) fn tab_width(&self) -> usize {
        self.tab
    }

    pub(crate) fn read(source: &str, colors: &[u8], tab: usize) -> Self {
        let count = source.bytes().filter(|&b| b == b'\n').count() + 1;
        let mut map = Self {
            count,
            tab: tab.max(1),
            runs: Vec::with_capacity(count.min(ROWS) * 4),
        };
        let mut offset = 0;
        let mut sample = 0;
        let mut sampled = 0;
        // Sample both endpoints even for files with hundreds of thousands of lines.
        for (line, text) in source.split('\n').enumerate() {
            if line == sample {
                map.sample(line, text, colors.get(offset..).unwrap_or_default());
                sampled += 1;
                sample = if count <= ROWS {
                    sampled
                } else {
                    sampled * (count - 1) / (ROWS - 1)
                };
            }
            offset += text.len() + 1;
        }
        map
    }

    fn sample(&mut self, line: usize, text: &str, colors: &[u8]) {
        let mut pixels = [GAP; WIDTH];
        let mut column = 0;
        for (byte, c) in text.char_indices() {
            if column >= WIDTH {
                break;
            }
            if c == '\t' {
                column += self.tab - column % self.tab;
                continue;
            }
            if !c.is_whitespace() {
                pixels[column] = colors
                    .get(byte)
                    .copied()
                    .and_then(|v| v.checked_sub(crate::syntax::NORMAL))
                    .filter(|v| *v < 8)
                    .unwrap_or_default();
            }
            column += 1;
        }
        let mut x = 0;
        let limit = self.runs.len() + RUNS;
        while x < column.min(WIDTH) && self.runs.len() < limit {
            let color = pixels[x];
            let left = x;
            x += 1;
            while x < WIDTH && pixels[x] == color {
                x += 1;
            }
            if color != GAP {
                self.runs.push(Run {
                    line: line as u32,
                    x: left as u8,
                    width: (x - left) as u8,
                    color,
                });
            }
        }
    }

    fn step(&self, height: i32) -> f64 {
        (f64::from((height - 10).max(1)) / self.count.max(1) as f64).min(3.)
    }

    fn line_at(&self, y: i32, height: i32) -> i32 {
        let step = self.step(height);
        // Use the nearest painted row, including the bottom pixel on a short file.
        let center = (step.floor() as i32 - 1).max(0) / 2;
        let target = (f64::from((y - 5 - center).max(0)) / step).round() as i32 + 1;
        target.clamp(1, self.count.max(1) as i32)
    }
}

#[derive(Default)]
struct Map {
    outline: Outline,
    cursor: i32,
    source: Option<(u64, u64)>,
}

pub(super) struct Minimap {
    pub enabled: bool,
    frame: Frame,
    data: Rc<RefCell<Map>>,
}

impl Minimap {
    pub fn new(sender: Sender<Message>, colors: &Colors) -> Self {
        let data = Rc::new(RefCell::new(Map::default()));
        let mut frame = Frame::new(0, 0, 0, 0, None);
        let drawing = data.clone();
        let colors = colors.clone();
        frame.draw(move |frame| {
            let p = colors.get();
            let (x, y, w, h) = (frame.x(), frame.y(), frame.w(), frame.h());
            d::set_draw_color(p.paper);
            d::draw_rectf(x, y, w, h);
            d::set_draw_color(p.line);
            d::draw_line(x, y, x, y + h - 1);
            let data = drawing.borrow();
            let map = &data.outline;
            if map.count == 0 || h < 11 {
                return;
            }
            let step = map.step(h);
            let top = |line: usize| y + 5 + (line as f64 * step).round() as i32;
            let current = data.cursor.saturating_sub(1).max(0) as usize;
            d::set_draw_color(p.focus);
            d::draw_rectf(x + 1, top(current.min(map.count - 1)), w - 1, 3);
            let mut shades = p
                .syntax
                .map(|tone| Color::color_average(tone, p.paper, 0.82));
            shades[0] = Color::color_average(p.ink, p.paper, 0.55);
            let mut last = None;
            let thickness = if step >= 3. { 2 } else { 1 };
            for run in &map.runs {
                if last != Some(run.color) {
                    d::set_draw_color(shades[run.color as usize]);
                    last = Some(run.color);
                }
                d::draw_rectf(
                    x + 6 + i32::from(run.x),
                    top(run.line as usize),
                    i32::from(run.width),
                    thickness,
                );
            }
        });
        let hit = data.clone();
        frame.handle(move |frame, event| {
            if !matches!(event, Event::Push | Event::Drag)
                || app::event_mouse_button() != app::MouseButton::Left
            {
                return false;
            }
            let data = hit.borrow();
            if let Some((id, revision)) = data.source {
                let line = data.outline.line_at(app::event_y() - frame.y(), frame.h());
                sender.send(Message::JumpLine(id, revision, line));
            }
            true
        });
        frame.hide();
        Self {
            enabled: false,
            frame,
            data,
        }
    }

    pub fn ready(&self) -> bool {
        self.enabled && self.data.borrow().source.is_some()
    }

    pub fn update(&mut self, next: Option<(u64, u64, Outline)>) {
        let mut data = self.data.borrow_mut();
        match next {
            Some((id, revision, outline)) => {
                data.source = Some((id, revision));
                data.outline = outline;
            }
            None => *data = Map::default(),
        }
        self.frame.redraw();
    }

    pub fn cursor(&mut self, line: i32) {
        let mut data = self.data.borrow_mut();
        if data.cursor != line {
            data.cursor = line;
            self.frame.redraw();
        }
    }

    pub fn place(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.frame.resize(x, y, w, h);
        set_visible(&mut self.frame, w > 0);
    }
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
impl Ui {
    pub(crate) fn qa_map_refresh(&self, doc: &crate::document::Document) -> Result<(), String> {
        if self.minimap.data.borrow().source != Some((doc.id, doc.buffer.revision())) {
            return Err("Minimap did not refresh after typing".into());
        }
        self.qa_map_point(14)?;
        Ok(())
    }

    pub(crate) fn qa_map_point(&self, line: usize) -> Result<(i32, i32), String> {
        let m = &self.minimap;
        let data = m.data.borrow();
        let f = &m.frame;
        if !f.visible()
            || !data.outline.runs.iter().any(|r| r.color > 0)
            || f.x() != self.editor.x() + self.editor.w()
            || f.x() + f.w() != self.document_right()
        {
            return Err("Missing syntax colors or misaligned minimap".into());
        }
        Ok((
            f.x() + 12,
            f.y() + 6 + ((line - 1) as f64 * data.outline.step(f.h())).round() as i32,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_uses_tab_stops_and_styles_follow_utf8_bytes() {
        let text = "x\tαβ c\n";
        let map = Outline::read(text, b"AABBBBAD", 4);
        let runs: Vec<_> = map.runs.iter().map(|r| (r.x, r.width, r.color)).collect();
        assert_eq!(runs, [(0, 1, 0), (4, 2, 1), (7, 1, 3)]);
        assert_eq!(map.count, 2);
    }

    #[test]
    fn dense_sampling_is_bounded_and_includes_the_first_and_last_row() {
        for count in [1, 2, ROWS - 1, ROWS, ROWS + 1, 1250, 50000] {
            let source = "a\n".repeat(count - 1) + "z";
            let map = Outline::read(&source, &[], 4);
            assert_eq!(map.runs.len(), count.min(ROWS));
            assert_eq!(map.runs.first().unwrap().line, 0);
            assert_eq!(map.runs.last().unwrap().line as usize, count - 1);
        }
        let map = Outline::read(&"x ".repeat(20000), &[], 0);
        assert_eq!(map.runs.len(), RUNS);
    }

    #[test]
    fn minimap_hit_testing_clamps_to_visible_rows_and_the_final_empty_line() {
        let map = Outline::read("alpha\nbeta\n", &[], 4);
        assert_eq!(map.line_at(-1, 450), 1);
        assert_eq!(map.line_at(9, 450), 2);
        assert_eq!(map.line_at(11, 450), 3);
        assert_eq!(map.line_at(410, 450), 3);
    }
}
