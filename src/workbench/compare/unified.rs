//! Pixel-scrolled view of the combined diff. Only the rows intersecting the
//! viewport are decoded. The toolkit table stores and resizes every row,
//! which can block the event loop when a large document changes mode.
use super::*;
use fltk::enums::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
struct ReadingPosition {
    offset: i32,
    focused: Option<usize>,
}

#[derive(Clone)]
pub(super) struct Grid {
    pub body: Frame,
    pub vertical: Scrollbar,
    height: Rc<Cell<i32>>,
    gutter: Rc<Cell<i32>>,
    row: Rc<Cell<Option<usize>>>,
    // Both edges matter. A new change may enter at the bottom before
    // the first partially visible line scrolls out of view.
    observed: Rc<Cell<(usize, usize)>>,
    paired: Rc<Cell<Option<ReadingPosition>>>,
}

fn window(offset: i32, height: i32, viewport: i32, rows: usize) -> Range<usize> {
    let first = (offset / height) as usize;
    let end = (offset.saturating_add(viewport).saturating_add(height - 1) / height) as usize;
    first.min(rows)..end.min(rows)
}

/// Source positions in unified mode are independent on the two sides.
/// Reuse existing style bytes or color only the visible portion of each
/// snapshot. Avoid loading long rows just to compute their syntax.
fn visible_styles(data: &PreparedComparison, rows: Range<usize>) -> [(usize, Vec<u8>); 2] {
    use crate::syntax::viewport::{LIMIT, LOOKBACK, colors};
    let mut limits = [0..0, 0..0];
    for row in rows {
        if let Some((old, new, _)) = data.numbers(row) {
            let side = usize::from(old.is_none());
            if let Some(n) = old.or(new) {
                if limits[side].is_empty() {
                    limits[side].start = n;
                }
                limits[side].end = n + 1;
            }
        }
    }
    std::array::from_fn(|side| {
        let lines = &limits[side];
        if lines.is_empty() || !data.styles[side].is_empty() {
            return (0, vec![]);
        }
        let name = [&data.source.original, &data.source.modified][side];
        let language = crate::languages::detect(name);
        if language.name == "Plain Text" {
            return (0, vec![]);
        }
        let offsets = data.offsets(side);
        let first = offsets.at(lines.start) as usize;
        let end = offsets.at(lines.end) as usize;
        if end - first > LIMIT {
            return (0, vec![]);
        }
        let start = offsets
            .at(offsets.partition_point(|pos| (pos as usize) < first.saturating_sub(LOOKBACK)))
            as usize;
        let content = [&data.source.before, &data.source.after][side];
        (start, colors(&content.slice(start..end), language))
    })
}

impl Grid {
    pub(super) fn new() -> Self {
        let mut body = Frame::new(0, 0, 0, 0, None);
        body.set_frame(FrameType::FlatBox);
        body.hide();
        let mut vertical = Scrollbar::new(0, 0, 0, 0, None);
        vertical.set_step(1., 1);
        vertical.set_tooltip("Scroll comparison vertically");
        vertical.hide();
        let mut canvas = body.clone();
        vertical.set_callback(move |_| canvas.redraw());
        Self {
            body,
            vertical,
            height: Rc::new(Cell::new(20)),
            gutter: Rc::new(Cell::new(72)),
            row: Rc::default(),
            observed: Rc::default(),
            paired: Rc::default(),
        }
    }

    fn visible_rows(&self) -> Range<usize> {
        window(
            self.vertical.value() as i32,
            self.height.get(),
            self.body.h().max(1),
            usize::MAX,
        )
    }

    // Explicit navigation owns its target, even when the three preceding
    // context lines also contain another change.
    fn focus(&self, row: Option<usize>) {
        let visible = self.visible_rows();
        self.observed.set((visible.start, visible.end));
        self.row.set(row);
    }

    fn reading_position(&self) -> ReadingPosition {
        ReadingPosition {
            offset: self.vertical.value() as i32,
            focused: self.row.get(),
        }
    }

    // Reversing the documents rebuilds the grid and can move the same line
    // to a different pixel. A restored position is not a user scroll.
    pub(super) fn link_panes(&self, linked: bool) {
        self.paired.set(linked.then(|| self.reading_position()));
    }

    pub(super) fn panes_need_sync(&self) -> bool {
        self.paired.get() != Some(self.reading_position())
    }

    pub(super) fn first(&self) -> i32 {
        self.vertical.value() as i32 / self.height.get()
    }

    pub(super) fn set_row_position(&mut self, row: i32) {
        let pixel = row.saturating_mul(self.height.get());
        self.vertical
            .set_value(f64::from(pixel).clamp(0., self.vertical.maximum()));
        self.body.redraw();
    }

    fn align_top(&mut self, alignment: &Alignment, side: usize, pane: &TextEditor) {
        let first = (Model::top(pane) - 1) as usize;
        let row = alignment.unified_row(side, first);
        let inset = crate::motion::offset(pane).min(self.height.get() - 1);
        self.restore(row, -f64::from(inset));
        self.focus(None);
    }

    pub(super) fn restore(&mut self, row: usize, offset: f64) {
        let top = row as f64 * f64::from(self.height.get()) - offset;
        self.vertical
            .set_value(top.clamp(0., self.vertical.maximum().max(0.)));
        self.focus(Some(row));
        self.body.redraw();
    }

    pub(super) fn offset(&self, row: usize) -> f64 {
        row as f64 * f64::from(self.height.get()) - self.vertical.value()
    }

    pub(super) fn reveal(&mut self, row: usize) {
        let context = (self.body.h() / self.height.get() - 1).clamp(0, 3);
        self.set_row_position(row.saturating_sub(context as usize) as i32);
        self.focus(Some(row));
    }

    pub(super) fn current_row(&self, rows: usize) -> Option<usize> {
        let visible = window(
            self.vertical.value() as i32,
            self.height.get(),
            self.body.h().max(1),
            rows,
        );
        if visible.is_empty() {
            return None;
        }
        Some(
            self.row
                .get()
                .filter(|n| visible.contains(n))
                .unwrap_or(visible.start),
        )
    }

    pub(super) fn text_width(&self) -> i32 {
        (self.body.w() - self.gutter.get() - 14).max(1)
    }

    pub(super) fn hide(&mut self) {
        self.body.hide();
        self.vertical.hide();
    }

    pub(super) fn reveal_change(
        &mut self,
        across: &mut Scrollbar,
        data: &PreparedComparison,
        index: usize,
        spans: Option<[inline::Span; 2]>,
        size: i32,
    ) {
        self.reveal(data.alignment.hunks.unified(index));
        let left = spans.map_or(0, |s| {
            inline::unified_offset(&data.prefix(0, s[0]), size, self.text_width())
        });
        across.set_value(f64::from(left).min(across.maximum().max(0.)));
    }

    pub(super) fn fit(
        &mut self,
        across: &mut Scrollbar,
        data: &PreparedComparison,
        size: i32,
        spacing: i32,
    ) {
        let first = self.first();
        let h = size + 7 + spacing;
        let previous = self.height.replace(h);
        let total = (data.alignment.rows as i32).saturating_mul(h);
        let available = self.body.h().max(1);
        let maximum = (total - available).max(0);
        let y = if previous == h {
            self.vertical.value() as i32
        } else {
            first.saturating_mul(h)
        };
        self.vertical.set_bounds(0., f64::from(maximum));
        let minimum = 26. / (available - 18).max(52) as f32;
        self.vertical
            .set_slider_size((available as f32 / total.max(1) as f32).clamp(minimum, 1.));
        self.vertical.set_value(f64::from(y.clamp(0, maximum)));
        if maximum > 0 {
            self.vertical.show();
        } else {
            self.vertical.hide();
        }
        d::set_font(ui::EDITOR_FONT, (size - 2).max(10));
        let lines = data.offsets(0).len().max(data.offsets(1).len());
        let column = (d::width(&"8".repeat(lines.to_string().len())).ceil() as i32 + 10).max(36);
        self.gutter.set(column * 2);
        fit_compare_scrollbar(across, self.text_width(), data.longest_line, size);
        self.body.redraw();
    }

    pub(super) fn bind(
        &mut self,
        model: &Model,
        horizontal: &Scrollbar,
        search_hit: Rc<Cell<Option<(usize, usize, usize)>>>,
        colors: &Colors,
    ) {
        let drawing = model.data.clone();
        let active = model.cursor.clone();
        let words = model.words.clone();
        let draw_scroll = horizontal.clone();
        let draw_editor = model.editors[0].clone();
        let theme = colors.clone();
        let metrics = self.clone();
        self.body.super_draw(false);
        self.body.draw(move |body| {
            let p = theme.get();
            let (x, y, w, h) = (body.x(), body.y(), body.w(), body.h());
            d::push_clip(x, y, w, h);
            d::set_draw_color(p.paper);
            d::draw_rectf(x, y, w, h);
            let data = drawing.borrow();
            let offset = metrics.vertical.value() as i32;
            let height = metrics.height.get();
            let selected = active.get().and_then(|i| {
                let [a, b] = data.alignment.hunks.get(i)?;
                let start = data.alignment.hunks.unified(i);
                Some(start..start + a.len() + b.len())
            });
            let reading = if appearance::focused(body) {
                metrics.current_row(data.alignment.rows)
            } else {
                None
            };
            let rows = window(offset, height, h, data.alignment.rows);
            let visible = visible_styles(&data, rows.clone());
            for row in rows {
                let mut line = data.line(row);
                if let Some(l) = line.as_mut()
                    && let Some(n) = l.old.or(l.new)
                {
                    let side = usize::from(l.old.is_none());
                    let (base, local) = &visible[side];
                    let bytes = if local.is_empty() {
                        data.styles[side].as_bytes()
                    } else {
                        local.as_slice()
                    };
                    let start = (data.offsets(side).at(n - 1) as usize).saturating_sub(*base);
                    if let Some(part) = bytes.get(start..start + l.text.len()) {
                        // draw_diff_line supplies the row background itself.
                        l.style.extend(part.iter().map(|&s| match s {
                            b'I'..=b'P' => s - CHANGED,
                            b'X'..=b'_' => s - UNPAIRED,
                            _ => s,
                        }));
                    }
                }
                if let Some((found, from, to)) = search_hit.get()
                    && found == row
                    && let Some(l) = line.as_mut()
                {
                    l.style.resize(l.text.len(), crate::syntax::NORMAL);
                    let end = to.min(l.text.len());
                    if let Some(styles) = l.style.get_mut(from..end) {
                        styles.fill(crate::syntax::CURRENT_MATCH);
                    }
                }
                let top = y + (row as i32 * height - offset);
                let change = line.as_ref().and_then(|l| {
                    if !matches!(l.mark, Mark::Added | Mark::Removed) {
                        return None;
                    }
                    let i = data.alignment.unified_hit(row)?;
                    let block = data.alignment.hunks.at(i);
                    let side = usize::from(l.old.is_none());
                    let relative = l.old.or(l.new)? - 1 - block[side].start;
                    Some((i, data.unpaired(i, &block, relative)))
                });
                draw_diff_line(
                    line.as_ref(),
                    (x, top, w, height),
                    p,
                    Some(metrics.gutter.get()),
                    change.map(|(_, missing)| missing),
                    draw_scroll.value() as i32,
                    draw_editor.text_size(),
                );
                if reading == Some(row) {
                    d::set_draw_color(appearance::legible(p.accent, p.paper));
                    d::draw_rect(x + 3, top, metrics.gutter.get() + 10, height);
                }
                let highlighted = selected.as_ref().is_some_and(|range| range.contains(&row));
                if let Some(line) = line.as_ref()
                    && let Some((i, missing)) = change
                {
                    // Removed rows all precede added rows. Map by source line,
                    // never use the unified row number as an array index.
                    let block = data.alignment.hunks.at(i);
                    let side = usize::from(line.old.is_none());
                    if let Some(line_no) = line.old.or(line.new)
                        && let Some(pair) =
                            data.pair(&block, line_no - 1 - block[side].start, &words)
                    {
                        let start = x + metrics.gutter.get() + 14;
                        let at = start - draw_scroll.value() as i32;
                        d::set_font(ui::EDITOR_FONT, draw_editor.text_size());
                        let edge = |i| {
                            let prefix = &line.text[..i];
                            let width = if prefix.contains('\t') {
                                d::width(&prefix.replace('\t', "    "))
                            } else {
                                d::width(prefix)
                            };
                            at + width.ceil() as i32
                        };
                        d::push_clip(start, top, (x + w - start).max(1), height);
                        for mark in pair[side].marks() {
                            inline::underline(
                                edge(mark.start),
                                edge(mark.end),
                                top + height,
                                change_colors(p, missing).0,
                                highlighted,
                            );
                        }
                        d::pop_clip();
                    }
                }
                if highlighted {
                    d::set_draw_color(p.accent);
                    d::draw_rectf(x, top, 3, height);
                }
            }
            d::pop_clip();
        });

        let mut click = model.clone();
        let mut wheel = crate::motion::PixelWheel::default();
        let mut across = horizontal.clone();
        let down = self.vertical.clone();
        let height = self.height.clone();
        self.body.handle(move |body, event| match event {
            #[cfg(target_os = "macos")]
            _ if click.menu_event(event, click.side.get()) => true,
            Event::Focus | Event::Unfocus => {
                body.redraw();
                true
            }
            Event::MouseWheel => wheel.handle(across.clone(), down.clone()),
            Event::Push => {
                let _ = body.take_focus();
                let row = (app::event_y() - body.y() + down.value() as i32).max(0) / height.get();
                click.focus_row(row as usize, false);
                true
            }
            Event::KeyDown if !app::is_event_ctrl() && !app::is_event_command() => {
                let key = app::event_key();
                if matches!(key, Key::Left | Key::Right) {
                    let delta = if key == Key::Left { -24. } else { 24. };
                    across.set_value((across.value() + delta).clamp(0., across.maximum()));
                    body.redraw();
                    return true;
                }
                click.step_row(key)
            }
            _ => false,
        });
    }
}

fn destination(key: Key, row: usize, rows: usize, page: usize) -> Option<usize> {
    let last = rows.checked_sub(1)?;
    let target = match key {
        Key::Up => row.saturating_sub(1),
        Key::Down => row + 1,
        Key::PageUp => row.saturating_sub(page.max(1)),
        Key::PageDown => row + page.max(1),
        Key::Home => 0,
        Key::End => last,
        _ => return None,
    };
    Some(target.min(last))
}

impl Model {
    pub(super) fn open_unified(&mut self, side: usize) {
        let data = self.data.borrow();
        let pane = &self.editors[side];
        let size = pane.text_size();
        self.grid.body.show();
        self.grid
            .fit(&mut self.horizontal, &data, size, self.spacing.get());
        if data.source.keyed.is_some() || !self.inputs_current() {
            return;
        }
        if let Some(i) = self
            .cursor
            .get()
            .filter(|&i| i < data.alignment.hunks.len())
        {
            // A long insertion may contain the top of the *other* pane
            // while the focused file is parked on its empty anchor.
            let block = data.alignment.hunks.at(i);
            if let Some(source) = [side, 1 - side].into_iter().find(|&s| {
                let first = (Self::top(&self.editors[s]) - 1) as usize;
                block[s].contains(&first) && first > block[s].start
            }) {
                self.grid
                    .align_top(&data.alignment, source, &self.editors[source]);
            } else {
                self.grid
                    .reveal_change(&mut self.horizontal, &data, i, self.inline.get(), size);
            }
        } else {
            self.grid.align_top(&data.alignment, side, pane);
        }
    }

    pub(super) fn follow_unified(&mut self, refreshed: bool) {
        let rows = self.grid.visible_rows();
        let edges = (rows.start, rows.end);
        let previous = self.grid.observed.replace(edges);
        if !refreshed && previous == edges {
            return;
        }
        // Keep keyboard focus when only the bottom edge changes.
        let index = {
            let data = self.data.borrow();
            let alignment = &data.alignment;
            if let Some(row) = self.grid.row.get().filter(|row| {
                previous.0 == rows.start && rows.contains(row) && *row < alignment.rows
            }) {
                alignment.unified_hit(row)
            } else {
                self.grid.row.set(None);
                alignment.unified_scroll_target(rows)
            }
        };
        if self.cursor.get() != index {
            self.select(index, false);
        }
    }

    // A row is distinct from a change. Context lines can have focus even
    // when there is no selected change and the whole file fits on screen.
    fn focus_row(&mut self, row: usize, reveal: bool) {
        let hit = {
            let data = self.data.borrow();
            if row >= data.alignment.rows {
                return;
            }
            data.alignment.unified_hit(row)
        };
        if reveal {
            let grid = &mut self.grid;
            let step = grid.height.get();
            let y = (row as i32).saturating_mul(step);
            let h = grid.body.h().max(step);
            let top = (grid.vertical.value() as i32)
                .clamp(y.saturating_sub(h - step).max(0), y)
                .min(grid.vertical.maximum() as i32);
            grid.vertical.set_value(f64::from(top));
        }
        // Do not let the scroll observer overwrite a keyboard or click target.
        self.grid.focus(Some(row));
        self.select(hit, false);
    }

    fn step_row(&mut self, key: Key) -> bool {
        let rows = self.data.borrow().alignment.rows;
        let Some(current) = self.grid.current_row(rows) else {
            return false;
        };
        let page = (self.grid.body.h() / self.grid.height.get() - 1).max(1) as usize;
        let Some(next) = destination(key, current, rows, page) else {
            return false;
        };
        appearance::reveal_focus();
        self.focus_row(next, true);
        true
    }
}

impl CompareView {
    pub(crate) fn unified_position(&self) -> (u64, i32) {
        let data = self.model.data.borrow();
        let row = self.model.grid.current_row(data.alignment.rows);
        (data.generation, row.map_or(-1, |n| n as i32))
    }

    pub(crate) fn unified_status(&self) -> (usize, String) {
        let data = self.model.data.borrow();
        let numbers = self
            .model
            .grid
            .current_row(data.alignment.rows)
            .and_then(|row| data.numbers(row));
        match numbers {
            Some((Some(old), None, _)) => (0, format!("Removed · Ln {}", old + 1)),
            Some((None, Some(new), _)) => (1, format!("Added · Ln {}", new + 1)),
            Some((Some(old), Some(new), _)) => (1, format!("L {} · R {}", old + 1, new + 1)),
            _ => (1, "Unified".into()),
        }
    }

    #[cfg(any(target_os = "macos", windows))]
    pub(crate) fn focused_unified(&self) -> Option<(usize, String)> {
        let body = &self.model.grid.body;
        if !self.unified() || !body.has_focus() || !crate::editor::focus::in_focus_order(body) {
            return None;
        }
        let id = body.as_widget_ptr() as usize;
        if !self.is_current() {
            return Some((id, "Unified Compare, updating".to_owned()));
        }
        let data = self.model.data.borrow();
        let Some((row, line)) = self
            .model
            .grid
            .current_row(data.alignment.rows)
            .and_then(|row| data.line(row).map(|line| (row, line)))
        else {
            return Some((id, "Unified Compare, empty".to_owned()));
        };
        let origin = match (line.old, line.new) {
            (Some(left), None) => format!("removed, left line {left}"),
            (None, Some(right)) => format!("added, right line {right}"),
            (Some(left), Some(right)) => format!("unchanged, left line {left}, right line {right}"),
            _ => return None,
        };
        let change = data
            .alignment
            .unified_hit(row)
            .map_or_else(String::new, |i| {
                format!(", change {} of {}", i + 1, data.alignment.hunks.len())
            });
        let text = super::super::spoken_excerpt(&line.text);
        Some((
            id,
            format!("Unified Compare, read only, {origin}{change}, {text}"),
        ))
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_unified_motion(&self) -> (Scrollbar, i32, i32, String) {
        let grid = &self.model.grid;
        (
            grid.vertical.clone(),
            grid.height.get(),
            grid.body.h(),
            self.model.position.label(),
        )
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_step_row(&mut self, key: Key) -> bool {
        if !self.unified() || !self.model.grid.body.has_focus() {
            return false;
        }
        match CompareCommand::resolve(key, fltk::enums::Shortcut::empty()) {
            Some(command) => self.model.command(command),
            _ => self.model.step_row(key),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn large_sources_bound_each_side_and_preserve_comment_context_at_eof() {
        use crate::syntax::{
            MAX_STYLED_BYTES,
            viewport::{LIMIT, LOOKBACK},
        };
        let prefix = format!("{}\n/* 東京\n", "字".repeat(MAX_STYLED_BYTES / 3 + 1));
        let diff = Comparison {
            revisions: [1, 1],
            ids: [1, 2],
            ignore: false,
            keyed: None,
            page: None,
            original: "old.java".into(),
            modified: "new.java".into(),
            before: format!("{prefix}prior */ public").into(),
            after: format!("{prefix}next */ private").into(),
        }
        .prepare_checked()
        .unwrap();
        assert!(diff.styles.iter().all(String::is_empty));
        assert!(
            visible_styles(&diff, 0..1)
                .iter()
                .all(|(_, bytes)| bytes.is_empty())
        );
        let start = diff.alignment.hunks.unified(0);
        let visible = visible_styles(&diff, start..diff.alignment.rows);
        for (side, (base, bytes)) in visible.iter().enumerate() {
            let at = prefix.len() - base;
            assert!(at <= LOOKBACK && bytes.len() <= LIMIT + LOOKBACK);
            assert_eq!(bytes[at], b'D');
            assert_eq!(bytes.last(), Some(&b'B'));
            assert_eq!(
                base + bytes.len(),
                [diff.source.before.len(), diff.source.after.len()][side]
            );
        }
    }

    #[test]
    fn keyboard_steps_use_rows_even_when_there_is_no_scroll_range() {
        assert_eq!(destination(Key::End, 0, 0, 40), None);
        assert_eq!(destination(Key::Up, 0, 8, 40), Some(0));
        assert_eq!(destination(Key::Down, 0, 8, 40), Some(1));
        assert_eq!(destination(Key::PageDown, 2, 8, 40), Some(7));
        assert_eq!(destination(Key::PageUp, 2, 8, 40), Some(0));
        assert_eq!(destination(Key::PageDown, 200, 1000, 32), Some(232));
        assert_eq!(destination(Key::Down, 7, 8, 40), Some(7));
        assert_eq!(destination(Key::Enter, 4, 8, 40), None);
    }

    #[test]
    fn partial_rows_and_the_last_page_do_not_expand_the_grid() {
        assert_eq!(window(0, 20, 40, 0), 0..0);
        assert_eq!(window(0, 20, 40, 1), 0..1);
        let rows = 16_000_000;
        assert_eq!(window(0, 20, 40, rows), 0..2);
        assert_eq!(window(1, 20, 40, rows), 0..3);
        assert_eq!(window(319_999_950, 20, 50, rows), 15_999_997..16_000_000);
        assert_eq!(window(320_000_000, 20, 40, rows), rows..rows);
    }
}
