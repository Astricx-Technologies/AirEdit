use super::*;
use crate::buffer::Change;
use fltk::text::PositionType;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Region {
    header: i32,
    body: Range<i32>,
    lines: i32,
}

#[derive(Default)]
pub(crate) struct State {
    regions: Vec<Region>,
    closed: HashSet<i32>,
}

#[derive(Clone, Debug)]
struct Gap {
    region: Region,
    view: i32,
    bytes_before: i32,
    lines_before: i32,
}

#[derive(Clone, Default)]
pub(crate) struct Display {
    gaps: Vec<Gap>,
    pub markers: Vec<Marker>,
    pub enabled: bool,
}

#[derive(Clone)]
pub(crate) struct Marker {
    pub view: i32,
    pub header: i32,
    pub hidden_lines: i32,
}

impl Display {
    pub(crate) fn collapsed(&self) -> bool {
        !self.gaps.is_empty()
    }

    fn source_range(&self, visible: Range<i32>, visible_len: i32, source_len: i32) -> Range<i32> {
        // Python and Markdown can fold right through EOF. Only a full
        // selection owns that trailing body. A partial selection ending
        // at the next hidden line must stop before it.
        if visible == (0..visible_len) {
            0..source_len
        } else {
            self.selection(visible)
        }
    }

    fn from_state(state: &State, enabled: bool) -> Self {
        let mut display = Self {
            enabled,
            ..Self::default()
        };
        let (mut end, mut bytes, mut lines) = (0, 0, 0);
        for region in state
            .regions
            .iter()
            .filter(|region| state.closed.contains(&region.header))
        {
            if region.body.start >= end {
                display.gaps.push(Gap {
                    region: region.clone(),
                    view: region.body.start - bytes,
                    bytes_before: bytes,
                    lines_before: lines,
                });
                end = region.body.end;
                bytes += region.body.len() as i32;
                lines += region.lines;
            }
        }
        for region in &state.regions {
            if !display.hidden(region.header) {
                display.markers.push(Marker {
                    view: display.to_view(region.header),
                    header: region.header,
                    hidden_lines: if state.closed.contains(&region.header) {
                        region.lines
                    } else {
                        0
                    },
                });
            }
        }
        display
    }

    pub fn to_source(&self, view: i32) -> i32 {
        let index = self.gaps.partition_point(|gap| gap.view <= view);
        self.gaps.get(index.wrapping_sub(1)).map_or(view, |gap| {
            view + gap.bytes_before + gap.region.body.len() as i32
        })
    }

    pub fn line_number(&self, view: i32, number: i32) -> i32 {
        let index = self.gaps.partition_point(|gap| gap.view <= view);
        self.gaps
            .get(index.wrapping_sub(1))
            .map_or(number, |gap| number + gap.lines_before + gap.region.lines)
    }

    fn source_gap(&self, position: i32) -> Option<&Gap> {
        let index = self
            .gaps
            .partition_point(|gap| gap.region.body.start <= position);
        self.gaps.get(index.wrapping_sub(1))
    }

    fn hidden(&self, position: i32) -> bool {
        self.source_gap(position)
            .is_some_and(|gap| gap.region.body.contains(&position))
    }

    fn to_view(&self, position: i32) -> i32 {
        self.source_gap(position).map_or(position, |gap| {
            position.min(gap.region.body.start) - gap.bytes_before
                + (position - gap.region.body.end).max(0)
        })
    }

    fn gap_at(&self, view: i32) -> Option<&Gap> {
        let index = self.gaps.binary_search_by_key(&view, |gap| gap.view).ok()?;
        self.gaps.get(index)
    }

    pub(crate) fn fold_at(&self, view: i32) -> bool {
        self.gap_at(view).is_some()
    }

    fn selection(&self, range: Range<i32>) -> Range<i32> {
        let end = self
            .gap_at(range.end)
            .map_or_else(|| self.to_source(range.end), |gap| gap.region.body.start);
        self.to_source(range.start)..end
    }

    fn project(&self, source: &[u8]) -> Vec<u8> {
        let mut visible = Vec::with_capacity(source.len());
        let mut start = 0;
        for gap in &self.gaps {
            visible.extend_from_slice(&source[start..gap.region.body.start as usize]);
            start = gap.region.body.end as usize;
        }
        visible.extend_from_slice(&source[start..]);
        visible
    }

    pub(crate) fn crosses_fold(&self, selection: &Range<i32>) -> bool {
        self.first_crossing(selection).is_some()
    }

    fn first_crossing(&self, range: &Range<i32>) -> Option<&Gap> {
        let index = self.gaps.partition_point(|gap| gap.view <= range.start);
        self.gaps.get(index).filter(|gap| gap.view <= range.end)
    }

    fn guarded(&self, edit: &Change, visible_len: i32) -> Option<i32> {
        self.first_crossing(&(edit.start..edit.start + edit.deleted))
            .or_else(|| {
                self.gaps
                    .last()
                    .filter(|gap| edit.start == visible_len && gap.view == visible_len)
            })
            .map(|gap| gap.region.header)
    }
}

impl State {
    // Each header is unique and regions are ordered by header. Look up
    // the last disjoint selection starting before the end of its body.
    // Evaluate nested blocks against source offsets before rebuilding.
    fn reveal(&mut self, ranges: &[Range<i32>]) -> bool {
        let before = self.closed.len();
        self.closed.retain(|header| {
            let Ok(index) = self.regions.binary_search_by_key(header, |r| r.header) else {
                return true;
            };
            let body = &self.regions[index].body;
            let stop = ranges.partition_point(|r| r.start < body.end);
            stop == 0 || (ranges[stop - 1].start < body.start && ranges[stop - 1].end <= body.start)
        });
        before != self.closed.len()
    }

    fn update(&mut self, position: i32, deleted: i32, inserted: i32) {
        let end = position + deleted;
        let shift = inserted - deleted;
        let mut valid = HashSet::with_capacity(self.closed.len());
        self.regions.retain_mut(|region| {
            let closed = self.closed.contains(&region.header);
            if (deleted > 0 && position < region.body.end && end >= region.body.start)
                || (deleted == 0 && region.body.start <= position && position < region.body.end)
            {
                return false;
            }
            if end <= region.header && position < region.header {
                region.header += shift;
            }
            if position < region.body.start {
                region.body.start += shift;
                region.body.end += shift;
            }
            if closed {
                valid.insert(region.header);
            }
            true
        });
        self.closed = valid;
    }
}

pub(super) struct View {
    buffer: Option<Buffer>,
    display: Display,
}
impl View {
    pub(super) fn source_selection(&self, source: &Buffer) -> Option<Range<i32>> {
        let Some(view) = &self.buffer else {
            return source.selection();
        };
        Some(
            self.display
                .source_range(view.selection()?, view.len(), source.len()),
        )
    }

    pub(super) fn project_styles(&self, source: &[u8]) -> Vec<u8> {
        if self.buffer.is_some() {
            self.display.project(source)
        } else {
            source.to_vec()
        }
    }

    pub(super) fn refresh_open_regions(
        &mut self,
        state: &mut State,
        regions: Vec<Region>,
    ) -> Option<Display> {
        if !state.closed.is_empty() || self.buffer.is_some() || state.regions == regions {
            return None;
        }
        state.regions = regions;
        self.display = Display::from_state(state, true);
        Some(self.display.clone())
    }

    pub(super) fn display(&self) -> &Display {
        &self.display
    }
    pub(super) fn new() -> Self {
        Self {
            buffer: None,
            display: Display::default(),
        }
    }
}

impl Editor {
    fn foldable(&self) -> bool {
        self.document().large.is_none()
            && self.document().buffer.len() as usize <= syntax::MAX_STYLED_BYTES
    }

    pub(super) fn editor_buffer(&self) -> &Buffer {
        self.folding
            .buffer
            .as_ref()
            .unwrap_or(&self.document().buffer)
    }

    pub(super) fn cursor_position(&self) -> i32 {
        self.source_position(self.ui.editor.insert_position())
    }

    pub(super) fn source_position(&self, position: i32) -> i32 {
        self.folding.display.to_source(position)
    }

    pub(super) fn selection(&self) -> Option<Range<i32>> {
        self.folding.source_selection(&self.document().buffer)
    }

    pub(super) fn review_fold_boundary(
        &mut self,
        origin: crate::multicursor::Origin,
        caret: i32,
        boundary: i32,
    ) {
        self.sync_folds();
        if !self.accepts_cursor_input(origin)
            || self.ui.editor.insert_position() != caret
            || self.editor_buffer().selection().is_some()
        {
            return;
        }
        let Some(gap) = self.folding.display.gap_at(boundary) else {
            return;
        };
        // Backspace on the next line and Delete on the heading straddle
        // the same fold, but must resume at opposite ends of its body.
        let position = self.source_position(caret);
        self.documents[self.active]
            .folds
            .closed
            .remove(&gap.region.header);
        self.rebuild_folds(None);
        self.move_cursor(position);
        self.ui.review_fold(self.document().buffer.revision());
    }

    pub(super) fn review_fold_edit(
        &mut self,
        origin: crate::multicursor::Origin,
        selection: Range<i32>,
    ) {
        self.sync_folds();
        if self.accepts_cursor_input(origin)
            && self.folding.display.crosses_fold(&selection)
            && self.editor_buffer().selection().as_ref() == Some(&selection)
            && let Some(range) = self.selection()
        {
            self.review_replacement(range);
        }
    }

    pub(super) fn review_replacement(&mut self, range: Range<i32>) -> bool {
        if !self.reveal_cursor_deletions(std::slice::from_ref(&range)) {
            return false;
        }
        self.select(range);
        self.ui.review_fold(self.document().buffer.revision());
        true
    }

    pub(super) fn fold_clipboard(
        &mut self,
        origin: crate::multicursor::Origin,
        selection: Range<i32>,
        cut: bool,
    ) {
        self.sync_folds();
        let doc = self.document();
        if origin != crate::multicursor::Origin::new(&self.ui.editor, self.ui.active_on_right())
            || self.pages.contains_key(&doc.id)
            || doc.large.is_some()
            || (cut && doc.read_only)
            || self.folding.buffer.is_none()
            || self.editor_buffer().selection().as_ref() != Some(&selection)
        {
            return;
        }
        let Some(range) = self.selection() else {
            return;
        };
        if cut && self.review_replacement(range.clone()) {
            return;
        }
        let text = self.document().buffer.range(range);
        if cut {
            // Only visible bytes remain in this selection. Preserve the
            // toolkit's usual Cut and the existing folded edit mapping.
            self.ui.editor.cut();
        } else {
            app::copy(&text);
        }
        if !self.document().private {
            self.ui.clips.capture(text.len(), || text);
        }
    }

    pub(super) fn unselect(&self) {
        self.editor_buffer().unselect();
    }

    pub(super) fn select(&mut self, range: Range<i32>) {
        self.sync_folds();
        self.reveal_folds(range.clone());
        let display = &self.folding.display;
        self.editor_buffer()
            .select(display.to_view(range.start)..display.to_view(range.end));
    }

    pub(super) fn reset_fold_view(&mut self) {
        self.folding.buffer = None;
        self.folding.display = Display::default();
        self.rebuild_folds(Some(self.document().cursor));
    }

    pub(super) fn update_regions(&mut self, regions: Vec<Region>) {
        let state = &mut self.documents[self.active].folds;
        if state.regions == regions {
            return;
        }
        if state.closed.is_empty() {
            state.regions = regions;
            self.publish_folds();
            return;
        }
        let old_closed = state.closed.len();
        let previous: HashSet<_> = state
            .regions
            .iter()
            .filter(|old| state.closed.contains(&old.header))
            .map(|old| old.body.clone())
            .collect();
        state.closed = regions
            .iter()
            .filter(|region| previous.contains(&region.body))
            .map(|region| region.header)
            .collect();
        state.regions = regions;
        if old_closed != state.closed.len() {
            self.rebuild_folds(None);
        } else {
            self.publish_folds();
        }
    }

    fn publish_folds(&mut self) {
        self.folding.display = Display::from_state(&self.document().folds, self.foldable());
        self.ui.set_folds(self.folding.display.clone());
    }

    pub(super) fn fold_styles(&self, styles: Vec<u8>) -> Vec<u8> {
        if self.folding.buffer.is_some() {
            self.folding.display.project(&styles)
        } else {
            styles
        }
    }

    pub(super) fn view_position(&self, source: i32) -> i32 {
        self.folding.display.to_view(source)
    }

    pub(super) fn reveal_folds(&mut self, range: Range<i32>) {
        if self.documents[self.active].folds.reveal(&[range]) {
            self.rebuild_folds(None);
        }
    }

    /// A deletion that joins a visible line to a hidden one needs the
    /// same reveal-and-retry behavior as the single-caret widget. Include
    /// the byte after the deletion to catch the heading's own newline.
    pub(super) fn reveal_cursor_deletions(&mut self, ranges: &[Range<i32>]) -> bool {
        if self.folding.buffer.is_none() {
            return false;
        }
        let targets: Vec<_> = ranges
            .iter()
            .filter(|r| !r.is_empty())
            .map(|r| r.start..r.end + 1)
            .collect();
        if !self.documents[self.active].folds.reveal(&targets) {
            return false;
        }
        self.rebuild_folds(None);
        true
    }

    pub(super) fn reveal_cursor_folds(&mut self, primary: Range<i32>) {
        if self.document().folds.closed.is_empty() {
            return;
        }
        if self.multi_state.secondary().is_empty() {
            self.reveal_folds(primary);
            return;
        }
        // A point at the start of a hidden body also needs that block.
        // Give points a one-byte extent for this intersection test only.
        let targets = self
            .multi_state
            .secondary()
            .iter()
            .map(|caret| caret.range())
            .chain(std::iter::once(primary))
            .map(|r| r.start..r.end.max(r.start + 1))
            .collect();
        let ranges = crate::multicursor::normalize(targets);
        if self.documents[self.active].folds.reveal(&ranges) {
            self.rebuild_folds(None);
        }
    }

    pub(super) fn fold_action(&mut self, action: Action) {
        if !self.foldable() {
            self.ui
                .notice("Code folding is available in files up to 256 KiB.");
            return;
        }
        if self.document().folds.regions.is_empty() && action != Action::UnfoldAll {
            let document = self.document();
            let source = document.buffer.text();
            let styles = syntax::Highlighter::default().compute(
                document.id,
                document.language(),
                source.as_str(),
            );
            self.update_regions(parse(&source, document.language(), Some(&styles)));
        }
        let cursor = self.cursor_position();
        let state = &mut self.documents[self.active].folds;
        match action {
            Action::UnfoldAll => state.closed.clear(),
            Action::FoldAll => state
                .closed
                .extend(state.regions.iter().map(|region| region.header)),
            Action::CodeFolds => {
                if let Some(header) = state
                    .regions
                    .iter()
                    .rev()
                    .find(|region| region.header <= cursor && cursor < region.body.end)
                    .map(|region| region.header)
                {
                    self.toggle_gutter(header);
                } else {
                    self.ui.notice("No foldable block at the cursor.");
                }
                return;
            }
            _ => return,
        }
        self.clear_multicursor();
        self.rebuild_folds(None);
    }

    pub(super) fn toggle_gutter(&mut self, header: i32) {
        let state = &mut self.documents[self.active].folds;
        if state
            .regions
            .binary_search_by_key(&header, |region| region.header)
            .is_err()
        {
            return;
        }
        if !state.closed.remove(&header) {
            state.closed.insert(header);
        }
        self.clear_multicursor();
        self.rebuild_folds(None);
        let _ = self.ui.editor.take_focus();
    }

    fn rebuild_folds(&mut self, at: Option<i32>) {
        let top = if at.is_some() || !self.ui.editor.visible_r() || self.ui.editor.h() < 4 {
            0
        } else {
            let widget = &self.ui.editor;
            let gutter = widget.linenumber_width();
            let offset = widget.xy_to_position(
                widget.x() + gutter + 4 - widget.scroll_col(),
                widget.y() + 4,
                PositionType::Cursor,
            );
            self.folding.display.to_source(offset)
        };
        let at = at.unwrap_or_else(|| self.cursor_position());
        let selection = self.selection();
        self.publish_folds();
        let display = &self.folding.display;
        let at = display
            .source_gap(at)
            .filter(|gap| gap.region.body.contains(&at))
            .map_or(at, |gap| {
                self.document().buffer.line_range(gap.region.header).end
            });
        let native = display.gaps.is_empty();
        self.document()
            .buffer
            .track_changes((!native).then_some(false));
        if native {
            self.ui.bind_buffer(Some(&self.document().buffer));
            self.folding.buffer = None;
        } else {
            let full = self.document().buffer.text();
            let projected =
                String::from_utf8(display.project(full.as_bytes())).expect("whole lines");
            if let Some(buffer) = &self.folding.buffer {
                buffer.track_changes(None);
                buffer.set_text(projected);
                buffer.track_changes(Some(true));
            } else {
                let buffer = Buffer::with_indent(projected, false, self.document().buffer.indent());
                buffer.track_changes(Some(true));
                self.ui.bind_buffer(Some(&buffer));
                self.folding.buffer = Some(buffer);
            }
        }
        let display = &self.folding.display;
        if let Some(range) =
            selection.filter(|range| !display.hidden(range.start) && !display.hidden(range.end))
        {
            self.editor_buffer()
                .select(display.to_view(range.start)..display.to_view(range.end));
        } else {
            self.editor_buffer().unselect();
        }
        let at = self.editor_buffer().align(display.to_view(at));
        let top = self.editor_buffer().line_and_column(display.to_view(top)).0;
        self.ui.editor.set_insert_position(at);
        self.ui.editor.scroll(top, 0);
        self.last_position = None;
        self.paint_editor();
    }

    pub(super) fn sync_folds(&mut self) {
        let Some(projected) = &self.folding.buffer else {
            return;
        };
        let edits = projected.take_changes();
        if !edits.is_empty() {
            let mut state = State {
                closed: self.document().folds.closed.clone(),
                regions: self.document().folds.regions.clone(),
            };
            let mut display = self.folding.display.clone();
            let mut length = projected.len()
                + edits
                    .iter()
                    .map(|edit| edit.deleted - edit.inserted)
                    .sum::<i32>();
            let mut replacements = Vec::with_capacity(edits.len());
            for edit in &edits {
                if let Some(header) = display.guarded(edit, length) {
                    let original = self
                        .folding
                        .display
                        .gaps
                        .iter()
                        .find(|gap| gap.region.header == header)
                        .or_else(|| {
                            let header = display.to_view(header);
                            self.folding
                                .display
                                .gaps
                                .iter()
                                .find(|gap| gap.view >= header)
                        })
                        .map(|gap| gap.region.header);
                    if let Some(header) = original {
                        self.documents[self.active].folds.closed.remove(&header);
                    } else {
                        self.documents[self.active].folds.closed.clear();
                    }
                    self.rebuild_folds(original);
                    self.ui.review_fold(self.document().buffer.revision());
                    return;
                }
                let position = display.to_source(edit.start);
                replacements.push((position, edit));
                state.update(position, edit.deleted, edit.inserted);
                length += edit.inserted - edit.deleted;
                // Keep the displayed gaps stable until the whole native edit has been mapped.
                for gap in &mut display.gaps {
                    if position < gap.region.body.start {
                        let shift = edit.inserted - edit.deleted;
                        gap.region.body.start += shift;
                        gap.region.body.end += shift;
                        gap.view += shift;
                    }
                }
            }
            for (position, edit) in replacements {
                self.document()
                    .buffer
                    .replace(position..position + edit.deleted, &edit.text);
            }
            self.document().buffer.take_changes();
            self.documents[self.active].folds = state;
            let cursor = display.to_source(self.ui.editor.insert_position());
            let updated = Display::from_state(&self.document().folds, self.foldable());
            if !self.foldable()
                || display
                    .gaps
                    .iter()
                    .map(|gap| &gap.region.body)
                    .ne(updated.gaps.iter().map(|gap| &gap.region.body))
            {
                if !self.foldable() {
                    self.documents[self.active].folds = State::default();
                }
                self.rebuild_folds(Some(cursor));
            } else {
                self.publish_folds();
            }
        }
        let changes = self.document().buffer.take_changes();
        if !changes.is_empty() {
            let state = &mut self.documents[self.active].folds;
            for edit in changes {
                state.update(edit.start, edit.deleted, edit.inserted);
            }
            self.rebuild_folds(None);
        }
    }
}

pub(super) fn parse(source: &str, language: &str, styles: Option<&[u8]>) -> Vec<Region> {
    let mut regions = match language {
        "Python" | "YAML" => indent_folds(source),
        "Markdown" => heading_folds(source),
        _ => brace_folds(source, styles),
    };
    regions.sort_unstable_by_key(|region| (region.header, std::cmp::Reverse(region.body.end)));
    regions.dedup_by_key(|region| region.header);
    regions
}

fn make_region(header: (usize, usize, usize), end: usize, line: usize) -> Region {
    Region {
        header: header.1 as i32,
        body: header.2 as i32..end as i32,
        lines: (line - header.0 - 1) as i32,
    }
}

fn source_lines(source: &str) -> impl Iterator<Item = (usize, usize, &str)> {
    let mut offset = 0;
    source
        .split_inclusive('\n')
        .enumerate()
        .map(move |(line, text)| {
            let start = offset;
            offset += text.len();
            (line, start, text)
        })
}

fn brace_folds(source: &str, styles: Option<&[u8]>) -> Vec<Region> {
    let mut stack = Vec::new();
    let mut regions = Vec::new();
    for (line, start, text) in source_lines(source) {
        for (index, byte) in text.bytes().enumerate() {
            if !b"{}[]".contains(&byte)
                || styles
                    .and_then(|styles| styles.get(start + index))
                    .is_some_and(|style| matches!(style, b'C' | b'D' | b'H'))
            {
                continue;
            }
            if matches!(byte, b'{' | b'[') {
                stack.push((byte, (line, start, start + text.len())));
            } else if let Some((open, header)) = stack.pop()
                && matches!((open, byte), (b'{', b'}') | (b'[', b']'))
                && line > header.0 + 1
            {
                regions.push(make_region(header, start, line));
            }
        }
    }
    regions
}

fn outline_folds(
    source: &str,
    mut level: impl FnMut(&str) -> Option<usize>,
    heading: bool,
) -> Vec<Region> {
    let mut regions = Vec::new();
    let mut stack = Vec::new();
    let mut previous = None;
    let mut count = 0;
    for (line, start, text) in source_lines(source) {
        count = line + 1;
        let Some(depth) = level(text) else { continue };
        while stack.last().is_some_and(|&(open, _)| depth <= open) {
            let (_, header) = stack.pop().expect("open block");
            regions.push(make_region(header, start, line));
        }
        let header = (line, start, start + text.len());
        if heading {
            stack.push((depth, header));
        } else if let Some((last, header)) = previous
            && depth > last
        {
            stack.push((last, header));
        }
        previous = Some((depth, header));
    }
    for (_, header) in stack {
        regions.push(make_region(header, source.len(), count));
    }
    regions.retain(|region| region.lines > 0);
    regions
}

fn indent_folds(source: &str) -> Vec<Region> {
    outline_folds(
        source,
        |line| {
            (!line.trim().is_empty() && !line.trim_start().starts_with('#')).then(|| {
                line.bytes()
                    .take_while(|ch| matches!(ch, b' ' | b'\t'))
                    .fold(0, |column, ch| {
                        if ch == b'\t' {
                            (column / 4 + 1) * 4
                        } else {
                            column + 1
                        }
                    })
            })
        },
        false,
    )
}

fn heading_folds(source: &str) -> Vec<Region> {
    let mut fence = None;
    outline_folds(
        source,
        |line| {
            let text = line.trim_start();
            if let Some(active) = fence {
                if text.starts_with(active) {
                    fence = None;
                }
                return None;
            }
            if let Some(delimiter) = ["```", "~~~"]
                .into_iter()
                .find(|delimiter| text.starts_with(delimiter))
            {
                fence = Some(delimiter);
                return None;
            }
            let level = text.bytes().take_while(|&byte| byte == b'#').count();
            (level > 0 && level <= 6 && text[level..].starts_with(' ')).then_some(level)
        },
        true,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_json_edits_keep_every_color_and_fold() {
        let mut worker = syntax::Highlighter::default();
        let mut source = format!("[\n{}[]\n]", "[0,1,2,3,4,5,6,7,8,9],\n".repeat(10_000));
        let at = source.rfind('8').unwrap();
        for digit in ["8", "4", "6", "2", "3", "1"] {
            source.replace_range(at..at + 1, digit);
            let start = std::time::Instant::now();
            let styles = worker.compute(1, "JSON", source.as_str());
            let highlighted = start.elapsed();
            let folds = parse(&source, "JSON", Some(&styles));
            eprintln!(
                "Dense JSON, highlight {:.3} ms, with folds {:.3} ms",
                highlighted.as_secs_f64() * 1000.,
                start.elapsed().as_secs_f64() * 1000.
            );
            assert_eq!(styles.len(), source.len());
            assert!(source.bytes().zip(styles).all(|(b, s)| s
                == if b.is_ascii_digit() {
                    b'F'
                } else {
                    syntax::NORMAL
                }));
            assert_eq!(
                folds,
                [Region {
                    header: 0,
                    body: 2..source.len() as i32 - 1,
                    lines: 10_001
                }]
            );
        }
    }

    #[test]
    fn folded_selection_includes_trailing_body_only_for_select_all() {
        for (lang, text) in [
            ("Python", "import math\ndef total():\n    return '東京'"),
            ("Markdown", "intro\n# Notes\nDetails\n"),
        ] {
            let regions = parse(text, lang, None);
            assert_eq!(regions.len(), 1);
            let state = State {
                closed: HashSet::from([regions[0].header]),
                regions,
            };
            let display = Display::from_state(&state, true);
            let end = display.project(text.as_bytes()).len() as i32;
            let len = text.len() as i32;
            assert!(end < len);
            assert_eq!(display.source_range(0..end, end, len), 0..len);
            assert_eq!(display.source_range(1..end, end, len), 1..end);
        }
    }

    #[test]
    fn nested_folds_keep_source_positions_and_gutter_numbers() {
        let source = "fn test() {\n    if true {\n        café();\n    }\n}\nlet x = 1;\n";
        let regions = parse(source, "Rust", None);
        assert_eq!(regions.len(), 2);
        let mut state = State {
            closed: regions.iter().map(|r| r.header).collect(),
            regions,
        };
        let display = Display::from_state(&state, true);
        assert_eq!(
            display.project(source.as_bytes()),
            b"fn test() {\n}\nlet x = 1;\n"
        );
        let suffix = source.find('}').unwrap() as i32 + 2;
        let view = display.to_view(suffix);
        assert_eq!(display.to_source(view), suffix);
        assert_eq!(display.line_number(view, 2), 5);
        state.closed.remove(&0);
        let display = Display::from_state(&state, true);
        assert_eq!(
            display.project(source.as_bytes()),
            b"fn test() {\n    if true {\n    }\n}\nlet x = 1;\n"
        );
    }

    #[test]
    fn one_reveal_opens_nested_targets_but_preserves_unrelated_blocks() {
        let source = "fn a() {\n    if x {\n        run();\n    }\n}\nfn b() {\n    wait();\n}\nfn c() {\n    run();\n}\n";
        let regions = parse(source, "Rust", None);
        assert_eq!(regions.len(), 4);
        let mut state = State {
            closed: regions.iter().map(|r| r.header).collect(),
            regions,
        };
        let first = state.regions[0].body.clone();
        let last = state.regions[3].body.clone();
        assert!(!state.reveal(&[0..first.start, first.end..first.end, last.end..last.end]));
        let inside = state.regions[1].body.start;
        assert!(state.reveal(&[inside..inside, last.start - 1..last.start + 2]));
        assert_eq!(state.closed, HashSet::from([state.regions[2].header]));
        assert!(!state.reveal(&[0..first.end, last]));
    }

    #[test]
    fn native_edits_before_after_and_at_a_fold_boundary() {
        let source = "fn test() {\n    keep();\n}\n";
        let mut state = State {
            regions: parse(source, "Rust", None),
            closed: HashSet::from([0]),
        };
        let start = source.find('\n').unwrap() as i32 + 1;
        let display = Display::from_state(&state, true);
        let delete = Change {
            start: start - 1,
            inserted: 0,
            deleted: 1,
            text: String::new(),
        };
        assert_eq!(display.guarded(&delete, 14), Some(0));
        state.update(0, 0, 3);
        assert!(state.closed.contains(&0));
        assert_eq!(state.regions[0].body.start, start + 3);
        let closing = state.regions[0].body.end;
        state.update(closing, 0, 2);
        assert_eq!(state.regions[0].body.end, closing);
    }

    #[test]
    fn indentation_and_heading_blocks_fold_at_eof() {
        let python = "def f():\n    if True:\n        return 'α'\n    return ''";
        assert_eq!(
            parse(python, "Python", None)
                .iter()
                .map(|r| r.lines)
                .collect::<Vec<_>>(),
            [3, 1]
        );
        let markdown = "# One\n```text\n# Inside a fence\n```\n## Two\nnotes\n";
        assert_eq!(
            parse(markdown, "Markdown", None)
                .iter()
                .map(|r| r.lines)
                .collect::<Vec<_>>(),
            [5, 1]
        );
    }
}
