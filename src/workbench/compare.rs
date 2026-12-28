use super::*;
use crate::actions::{CompareCommand, Transfer, TransferPart, Underline};
use crate::buffer::Buffer;
use fltk::{
    enums::Event,
    text::{PositionType, TextEditor},
};
use std::cell::Ref;
mod aligned;
mod columns;
#[cfg(test)]
mod dense_tests;
mod history;
mod hunks;
mod inline;
mod json;
mod replacement;
mod review;
mod rows;
mod source;
mod stream;
use stream::align_stream;
mod overview;
mod swap;
mod toolbar;
mod transfer;
mod unified;
mod viewport;
pub(crate) use source::Source;
pub(crate) use source::{Reuse as CompareReuse, WINDOW as COMPARE_WINDOW};
use std::{cell::Cell, ops::Range};

/// Reuse the compact line index and verified stream alignment for three-way
/// review. The merge engine only needs UTF-8 ranges, never display rows,
/// syntax styles, normalized text or copies of the matching lines.
pub(crate) fn review_ranges<const N: usize>(
    texts: [&std::sync::Arc<String>; N],
    mut emit: impl FnMut(usize, Range<usize>, Range<usize>),
) -> Result<(), &'static str> {
    let sources = texts.map(|s| Source::shared(s.clone()));
    for text in &sources {
        text.prepare()
            .map_err(|_| "Too many lines for disk review. Use Compare with File.")?;
    }
    for (side, other) in sources.iter().skip(1).enumerate() {
        let pair = [&sources[0], other];
        let offsets = pair.map(Source::offsets);
        let bytes = |which: usize, rows: Range<usize>| {
            let index = offsets[which];
            index.at(rows.start) as usize..index.at(rows.end) as usize
        };
        align_stream(pair, false, &offsets, |old, new| {
            emit(side, bytes(0, old), bytes(1, new))
        });
    }
    Ok(())
}

#[derive(Clone)]
pub struct Comparison {
    pub revisions: [u64; 2],
    pub ignore: bool,
    pub keyed: Option<keyed::Options>,
    pub ids: [u64; 2],
    pub page: Option<u64>,
    pub original: String,
    pub modified: String,
    // Cloning a comparison for new options or a side swap must not copy
    // a pair of potentially 128 MiB strings on the UI thread.
    pub before: Source,
    pub after: Source,
}

pub struct PreparedComparison {
    generation: u64,
    pub source: Comparison,
    pub loaded: Option<Box<crate::files::Loaded>>,
    alignment: Alignment,
    by_line: [rows::Records; 2],
    records: Result<Vec<keyed::Change>, String>,
    overview: overview::Map,
    longest_line: usize,
    styles: [String; 2],
}

impl PreparedComparison {
    fn offsets(&self, side: usize) -> &source::Index {
        [&self.source.before, &self.source.after][side].offsets()
    }

    // Both mouse hit-testing and delayed rediff results use UTF-8 offsets.
    // A final sentinel marks EOF. Only a trailing LF creates a new row there.
    fn source_line(&self, side: usize, offset: i32) -> (usize, usize) {
        let text = [&self.source.before, &self.source.after][side];
        let byte = (offset as usize).min(text.len());
        let offsets = self.offsets(side);
        let mut line = offsets
            .partition_point(|start| start as usize <= byte)
            .saturating_sub(1);
        if byte == text.len() && text.tail() != Some(b'\n') {
            line = line.saturating_sub(1);
        }
        (line, byte)
    }

    // A click in unchanged text clears the selected change. Continue
    // searching from that pane, including when the two line numbers differ.
    fn adjacent(&self, side: usize, offset: i32, forward: bool) -> usize {
        let (line, _) = self.source_line(side, offset);
        let changes = &self.alignment.hunks;
        let next = changes.partition_point(|h| h[side].start < line);
        let count = changes.len();
        (next + if forward { 0 } else { count - 1 }) % count
    }

    // Keyed navigation and JSON tree results share the same visibility rules.
    fn reveal_field(
        &self,
        editor: &mut TextEditor,
        side: usize,
        line: usize,
        span: &Range<usize>,
        row: i32,
    ) {
        let base = self.offsets(side).at(line) as usize;
        let source = [&self.source.before, &self.source.after][side];
        // A minified JSON line can have megabytes before the
        // match. Avoid shaping that entire prefix a second time.
        let (caret, left) = if span.start.saturating_sub(base) <= 32 * 1024 {
            let prefix = source.slice(base..span.start);
            let value = (span.len() <= 4096).then(|| source.slice(span.clone()));
            (
                span.start,
                inline::field_offset(editor, &prefix, value.as_deref()),
            )
        } else if span.len() <= 32 && !source.slice(span.clone()).contains('\n') {
            (span.end, 0)
        } else {
            (span.start, 0)
        };
        if let Some(mut buffer) = editor.buffer() {
            buffer.select(span.start as i32, span.end as i32);
        }
        editor.set_insert_position(caret as i32);
        crate::motion::scroll_to(editor, row, left);
        editor.show_insert_position();
    }

    fn change_at(&self, side: usize, offset: i32) -> Option<usize> {
        let (line, byte) = self.source_line(side, offset);
        let hunks = &self.alignment.hunks;
        if self.source.keyed.is_some() {
            self.by_line[side]
                .field(self.records.as_ref().ok()?, side, byte)
                .or_else(|| {
                    let mut groups = self.visible_groups(side, line, line, None);
                    let group = groups.next()?;
                    (!group.shared && groups.next().is_none()).then_some(group.index)
                })
        } else {
            hunks
                .partition_point(|h| h[side].start <= line)
                .checked_sub(1)
                .filter(|&index| {
                    line < hunks.at(index)[side]
                        .end
                        .max(hunks.at(index)[side].start + 1)
                })
        }
    }

    pub fn modified(&self) -> &str {
        &self.source.modified
    }

    // Zero-based source rows for the visible line. Status updates need
    // only the coordinates, not an allocation for the text or its styles.
    fn numbers(&self, row: usize) -> Option<(Option<usize>, Option<usize>, Mark)> {
        let a = &self.alignment;
        if row >= a.rows {
            return None;
        }
        let index = a.hunks.partition_unified(|start| start <= row);
        let (old, new, mark) = if index == 0 {
            (Some(row), Some(row), Mark::Normal)
        } else {
            let [old, new] = &a.hunks.at(index - 1);
            let delta = row - a.hunks.unified(index - 1);
            if delta < old.len() {
                (Some(old.start + delta), None, Mark::Removed)
            } else if delta < old.len() + new.len() {
                (None, Some(new.start + delta - old.len()), Mark::Added)
            } else {
                let equal = delta - old.len() - new.len();
                (Some(old.end + equal), Some(new.end + equal), Mark::Normal)
            }
        };
        Some((old, new, mark))
    }

    fn line(&self, row: usize) -> Option<Line> {
        let (old, new, mark) = self.numbers(row)?;
        let side = usize::from(old.is_none());
        let n = old.or(new)?;
        let offsets = self.offsets(side);
        let text = [&self.source.before, &self.source.after][side]
            .preview(offsets.get(n)? as usize..offsets.get(n + 1)? as usize);
        Some(Line {
            old: old.map(|n| n + 1),
            new: new.map(|n| n + 1),
            text,
            style: vec![],
            mark,
        })
    }
}

// Preserve all eight foreground syntax classes. The first shaded bank
// is shared with the editor. The extra bank exists only in Compare.
const CHANGED: u8 = 8;
const UNPAIRED: u8 = 23;

fn mark_styles(bytes: &mut [u8], unpaired: bool) {
    let tint = if unpaired { UNPAIRED } else { CHANGED };
    for byte in bytes {
        // A live selection overlay or overlapping visible record can
        // already have a non-syntax style. Never double-offset it.
        if (b'A'..=b'H').contains(byte) {
            *byte += tint;
        }
    }
}

impl PreparedComparison {
    fn anchor_only(&self, index: usize, side: usize) -> bool {
        self.source.keyed.is_some()
            && self
                .records
                .as_ref()
                .is_ok_and(|rows| rows[index].absent(side))
    }

    fn unpaired(&self, index: usize, block: &[Range<usize>; 2], offset: usize) -> bool {
        if self.source.keyed.is_some() {
            return self
                .records
                .as_ref()
                .is_ok_and(|records| records[index].one_sided());
        }
        block.iter().any(|rows| offset >= rows.len())
    }
}

impl Comparison {
    pub fn prepare_checked(mut self) -> Result<PreparedComparison, String> {
        if self.keyed.is_some() {
            self.before.make_structured();
            self.after.make_structured();
        }
        let longest_line = self.before.prepare()?.max(self.after.prepare()?);
        let sources = [&self.before, &self.after];
        let offsets = [self.before.offsets(), self.after.offsets()];
        let mut alignment = Alignment::default();
        let records = if let Some(options) = &self.keyed {
            let records = match sources.map(Source::flat) {
                [Some(a), Some(b)] => keyed::compare([a, b], options),
                _ => Err("Use structured inputs up to 16 MiB per side.".into()),
            };
            if let Ok(changes) = &records {
                for change in changes {
                    let lines = std::array::from_fn(|i| {
                        let span = &change.spans[i];
                        let start = offsets[i]
                            .partition_point(|n| n as usize <= span.start)
                            .saturating_sub(1);
                        let end = offsets[i].partition_point(|n| (n as usize) < span.end);
                        start..end.max(start + 1)
                    });
                    alignment.hunks.push(lines, 0);
                }
            }
            records
        } else {
            alignment = align(sources, self.ignore, &offsets);
            Ok(Vec::new())
        };
        let styles = std::array::from_fn(|i| {
            let file = [&self.original, &self.modified][i];
            let lang = crate::syntax::guess(Some(std::path::Path::new(file)));
            let Some(mut styles) = sources[i].syntax(lang) else {
                return String::new();
            };
            if self.keyed.is_some() {
                for change in records.iter().flatten() {
                    mark_styles(&mut styles[change.spans[i].clone()], change.one_sided());
                }
            } else {
                for hunk in alignment.hunks.iter() {
                    let lines = &hunk[i];
                    let bounds = &offsets[i];
                    let middle = lines.start + lines.len().min(hunk[1 - i].len());
                    let [start, mid, end] =
                        [lines.start, middle, lines.end].map(|n| bounds.at(n) as usize);
                    mark_styles(&mut styles[start..mid], false);
                    mark_styles(&mut styles[mid..end], true);
                }
            }
            String::from_utf8(styles).expect("ASCII styles")
        });
        let by_line = std::array::from_fn(|side| {
            records.as_ref().map_or_else(
                |_| rows::Records::default(),
                |items| rows::Records::new(items, side, &alignment),
            )
        });
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_COMPARISON: AtomicU64 = AtomicU64::new(1);
        let overview = overview::Map::build(
            &alignment,
            offsets.map(|x| x.len().saturating_sub(1)),
            records.as_deref().unwrap_or_default(),
        );
        Ok(PreparedComparison {
            overview,
            generation: NEXT_COMPARISON.fetch_add(1, Ordering::Relaxed),
            by_line,
            styles,
            source: self,
            loaded: None,
            alignment,
            records,
            longest_line,
        })
    }
}

#[derive(Default)]
struct Alignment {
    hunks: hunks::Hunks,
    rows: usize,
    added: usize,
    removed: usize,
    paired: usize,
}

impl Alignment {
    fn unpaired(&self) -> usize {
        self.added + self.removed - 2 * self.paired
    }

    // A unified change occupies both its removed and added rows. Blank
    // context belongs to neither one, so clicks there clear the selection.
    fn unified_hit(&self, row: usize) -> Option<usize> {
        let i = self
            .hunks
            .partition_unified(|start| start <= row)
            .checked_sub(1)?;
        let [a, b] = self.hunks.at(i);
        (row - self.hunks.unified(i) < a.len() + b.len()).then_some(i)
    }

    // A hidden hunk is a navigation destination, never the current change.
    // Search the packed index once, regardless of the size of the gap.
    fn unified_scroll_target(&self, rows: Range<usize>) -> Option<usize> {
        if rows.is_empty() {
            return None;
        }
        let next = self.hunks.partition_unified(|start| start <= rows.start);
        if let Some(previous) = next.checked_sub(1) {
            let [a, b] = self.hunks.at(previous);
            if rows.start - self.hunks.unified(previous) < a.len() + b.len() {
                return Some(previous);
            }
        }
        (next < self.hunks.len() && self.hunks.unified(next) < rows.end).then_some(next)
    }

    // Convert source line numbers back to the combined display without
    // expanding unchanged regions into a second list of all rows.
    fn unified_row(&self, side: usize, line: usize) -> usize {
        let Some(i) = self
            .hunks
            .partition_point(|h| h[side].start <= line)
            .checked_sub(1)
        else {
            return line;
        };
        let h = &self.hunks.at(i);
        let in_hunk = if line < h[side].end {
            (if side == 1 { h[0].len() } else { 0 }) + (line - h[side].start)
        } else {
            h[0].len() + h[1].len() + line - h[side].end
        };
        self.hunks.unified(i) + in_hunk
    }
}

fn align(sources: [&Source; 2], ignore: bool, offsets: &[&source::Index; 2]) -> Alignment {
    use similar::{Algorithm, DiffTag};
    // Keep only byte offsets and changed spans. Equal lines require no display objects.
    let mut result = Alignment::default();
    let mut append = |old: Range<usize>, new: Range<usize>| {
        if old.is_empty() && new.is_empty() {
            return;
        }
        let unified = old.start + result.added;
        result.paired += old.len().min(new.len());
        result.added += new.len();
        result.removed += old.len();
        result.hunks.push([old, new], unified);
    };
    // Materializing all affected rows for Myers could expand both packed
    // files at once, even when wide records keep the row count low.
    if offsets[0].len() + offsets[1].len() > 250_000
        || sources.iter().any(|source| source.packed())
        || (ignore
            && sources
                .iter()
                .any(|s| matches!(s.tail(), Some(b' ' | b'\t' | b'\r'))))
    {
        align_stream(sources, ignore, offsets, &mut append);
        result.rows = offsets[0].len() - 1 + result.added;
        return result;
    }
    // Preserve Myers matching for files with fewer, very long lines. Keep
    // interior lines borrowed, allocating only for boundaries and normalization.
    let span =
        |side: usize, i: usize| offsets[side].at(i) as usize..offsets[side].at(i + 1) as usize;
    let counts = offsets.each_ref().map(|side| side.len() - 1);
    let same = |a, b| sources[0].matches(span(0, a), sources[1], span(1, b), ignore);
    let shortest = counts[0].min(counts[1]);
    let prefix = (0..shortest).take_while(|&i| same(i, i)).count();
    let suffix = (0..shortest - prefix)
        .take_while(|&i| same(counts[0] - 1 - i, counts[1] - 1 - i))
        .count();
    let spans = counts.map(|n| prefix..n - suffix);
    // Both equal ends were removed, so a single replacement needs no
    // temporary line allocation, even for a minified megabyte-long row.
    if spans.iter().any(Range::is_empty) || spans.iter().all(|s| s.len() == 1) {
        let [left, right] = spans;
        append(left, right);
    } else {
        let [a, b] = std::array::from_fn(|side| {
            spans[side]
                .clone()
                .map(|i| {
                    let mut line = sources[side].slice(span(side, i));
                    if ignore {
                        line.to_mut().retain(|ch| !ch.is_whitespace() || ch == '\n');
                    }
                    line
                })
                .collect::<Vec<_>>()
        });
        if sources[0].len() + sources[1].len() <= 16 << 20
            && aligned::replacements(&a, &b, prefix, &mut append)
        {
            result.rows = counts[0] + result.added;
            return result;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(90);
        let operations =
            similar::capture_diff_slices_deadline(Algorithm::Myers, &a, &b, Some(deadline));
        // Myers can report the unresolved middle as one replacement on
        // timeout. Realign that input before exposing any transfer arrows.
        if std::time::Instant::now() >= deadline {
            drop((a, b, operations));
            align_stream(sources, ignore, offsets, &mut append);
            result.rows = counts[0] + result.added;
            return result;
        }
        for op in operations {
            if op.tag() != DiffTag::Equal {
                let (l, r) = (op.old_range(), op.new_range());
                append(
                    prefix + l.start..prefix + l.end,
                    prefix + r.start..prefix + r.end,
                );
            }
        }
    }
    result.rows = offsets[0].len() - 1 + result.added;
    result
}

fn update_change_controls(
    alignment: &Alignment,
    count: &mut Frame,
    previous: &mut Button,
    next: &mut Button,
) {
    if alignment.hunks.is_empty() {
        count.set_label("No changes");
        previous.deactivate();
        next.deactivate();
    } else {
        count.set_label(&format!(
            "{} changed pairs, {} one-sided lines",
            alignment.paired,
            alignment.unpaired()
        ));
        previous.activate();
        next.activate();
    }
}

fn change_position(current: Option<usize>, count: usize) -> String {
    if count == 0 {
        String::new()
    } else if let Some(index) = current {
        format!("{} of {count}", index + 1)
    } else if count == 1 {
        "1 change".into()
    } else {
        format!("{count} changes")
    }
}

fn diff_count_badges(frame: &Frame, alignment: &Alignment, p: crate::appearance::Palette) {
    if alignment.hunks.is_empty() {
        text(
            "No changes",
            (frame.x(), frame.y(), frame.w(), frame.h()),
            Font::Helvetica,
            13,
            p.muted,
        );
        return;
    }
    let mut x = frame.x();
    let y = frame.y() + (frame.h() - 22) / 2;
    let full = toolbar::full_badges(alignment);
    let labels = if full[0].1 + full[1].1 + 6 <= frame.w() {
        full
    } else {
        toolbar::badges(alignment)
    };
    for (kind, (label, width)) in labels.into_iter().enumerate() {
        let (color, surface) = change_colors(p, kind == 1);
        d::set_draw_color(surface);
        appearance::fill_rounded(x, y, width, 22, 5);
        d::set_draw_color(color);
        d::draw_text2(&label, x, y, width, 22, Align::Center);
        x += width + 6;
    }
}

// In Compare, green is one-sided and red is a changed pair. Git selects
// the same palette by patch direction instead.
pub(super) fn change_colors(p: crate::appearance::Palette, added: bool) -> (Color, Color) {
    let ink = if added { addition_color(p) } else { p.removed };
    let surface = if p.paper == Color::from_hex(0xffffff)
        && (added || p.removed == Color::from_hex(0xa13945))
    {
        Color::from_hex(if added { 0xdef8ee } else { 0xffe9ed })
    } else {
        Color::color_average(p.paper, ink, 0.86)
    };
    (appearance::legible(ink, surface), surface)
}

fn addition_color(p: crate::appearance::Palette) -> Color {
    let (r, g, b) = p.paper.to_rgb();
    if u16::from(r) + u16::from(g) + u16::from(b) < 384 {
        Color::from_hex(0x71d49a)
    } else {
        Color::from_hex(0x227242)
    }
}

pub(super) const MODES: &[(&str, Control)] = &[
    ("Side by side", Control::Split),
    ("Unified", Control::Text),
    ("JSON by key", Control::Tree),
    ("CSV by key", Control::Table),
    ("TSV by key", Control::Table),
    ("Suggest matching keys…", Control::Search),
];
const SUGGEST_KEYS: i32 = MODES.len() as i32 - 1;

#[derive(Default)]
struct HeaderInfo {
    hint: Cell<usize>,
    directory: RefCell<String>,
    position: RefCell<String>,
    measured: Cell<Option<(u64, i32)>>,
}

fn comparison_header(
    side: usize,
    colors: &Colors,
    pane: &PaneSource,
    model: &Model,
    info: Rc<HeaderInfo>,
) -> Frame {
    let data = model.data.borrow();
    let source = data.source.ids[side];
    let mut header = ui::label([&data.source.original, &data.source.modified][side]);
    let colors = colors.clone();
    let selected = model.side.clone();
    let status = pane.state.clone();
    let icon = pane.icon.clone();
    header.super_draw(false);
    header.draw(move |bar| {
        let name = bar.label();
        let position = info.position.borrow();
        ui::PaneTitle {
            difference: info.hint.get(),
            name: &name,
            icon: PaletteIcon::File(icon.get()),
            directory: &info.directory.borrow(),
            position: if status.get() == "Read-only" {
                "Read-only"
            } else {
                &position
            },
            edited: status.get() == "Edited",
            active: selected.get() == side,
            right: side == 1,
        }
        .draw(bar, colors.get());
    });
    let selected = model.side.clone();
    let sender = model.sender;
    header.handle(move |_, event| {
        if ui::popup::is_context(event) {
            sender.send(Message::TabMenu(source));
            return true;
        }
        if event == Event::Push && app::event_mouse_button() == app::MouseButton::Left {
            selected.set(side);
            sender.send(Message::FocusContent);
            return true;
        }
        false
    });
    header
}

pub struct PaneSource {
    pub icon: Rc<Cell<FileIcon>>,
    pub input: Rc<RefCell<crate::editor::InputTarget>>,
    pub options: Rc<Cell<(bool, bool)>>,
    pub buffer: Rc<Buffer>,
    pub state: Rc<Cell<&'static str>>,
    pub readonly: Rc<Cell<bool>>,
}

#[derive(Clone)]
struct Model {
    page: u64,
    sender: app::Sender<Message>,
    readonly: [Rc<Cell<bool>>; 2],
    data: Rc<RefCell<PreparedComparison>>,
    cursor: Rc<Cell<Option<usize>>>,
    gap: Rc<Cell<Option<usize>>>,
    inputs: [Rc<RefCell<crate::editor::InputTarget>>; 2],
    inline: Rc<Cell<Option<[inline::Span; 2]>>>,
    words: Rc<inline::Cache>,
    json: Rc<Cell<Option<json::Selection>>>,
    horizontal: Scrollbar,
    whitespace: Button,
    side: Rc<Cell<usize>>,
    carets: Rc<Cell<[i32; 2]>>,
    scroll: Rc<Cell<[i32; 2]>>,
    columns: Rc<Cell<Option<[i32; 2]>>>,
    insets: Rc<Cell<[i32; 2]>>,
    confirmation: Rc<Cell<Option<overview::Confirmation>>>,
    transfer: Frame,
    position: Frame,
    detail: Frame,
    editors: [TextEditor; 2],
    spacing: Rc<Cell<i32>>,
    grid: unified::Grid,
}

impl Model {
    fn inputs_current(&self) -> bool {
        let revisions = self.data.borrow().source.revisions;
        (0..2).all(|i| {
            self.inputs[i]
                .try_borrow()
                .is_ok_and(|input| input.matches_revision(&self.editors[i], revisions[i]))
        })
    }

    fn navigate(&mut self, forward: bool) {
        // A pending rediff may have stale byte offsets, even when the edited
        // line has the same byte length. Never move into the middle of UTF-8.
        if !self.inputs_current() {
            return;
        }
        let count = self.data.borrow().alignment.hunks.len();
        if count == 0 {
            return;
        }
        let index = if let Some(i) = self.cursor.get() {
            (i + if forward { 1 } else { count - 1 }) % count
        } else if self.grid.body.visible() {
            // From an unchanged line continue at the nearest change in the
            // requested direction, wrapping only at the ends of the file.
            let data = self.data.borrow();
            let row = self.grid.current_row(data.alignment.rows).unwrap_or(0);
            let next = data.alignment.hunks.partition_unified(|start| start < row);
            if forward {
                next % count
            } else {
                (next + count - 1) % count
            }
        } else if let Some(next) = self.gap.get() {
            (next + if forward { 0 } else { count - 1 }) % count
        } else if self.data.borrow().source.keyed.is_none() {
            let side = self.side.get();
            self.data
                .borrow()
                .adjacent(side, self.editors[side].insert_position(), forward)
        } else if forward {
            0
        } else {
            count - 1
        };
        self.select(Some(index), true);
    }

    fn navigation_key(&mut self, event: Event) -> bool {
        event == Event::KeyDown
            && CompareCommand::resolve(app::event_key(), app::event_state())
                .is_some_and(|command| self.command(command))
    }

    fn focused(&self) -> bool {
        let focused =
            |pane: &TextEditor| pane.has_focus() && crate::editor::focus::in_focus_order(pane);
        self.editors.iter().any(focused)
            || (self.grid.body.has_focus() && crate::editor::focus::in_focus_order(&self.grid.body))
    }

    #[cfg(target_os = "macos")]
    fn menu_event(&mut self, event: Event, side: usize) -> bool {
        match crate::actions::menu::action(event) {
            Some(Action::Compare(command)) => self.command(command),
            Some(action @ (Action::Undo | Action::Redo)) if self.focused() => {
                let source = self.data.borrow().source.ids[side];
                self.sender
                    .send(Message::CompareAction(self.page, source, action));
                true
            }
            _ => false,
        }
    }

    fn command(&mut self, command: CompareCommand) -> bool {
        use CompareCommand::*;
        // A key typed in a Find, Settings or comparison-rule field must
        // never move a caret or queue a transfer into an unrelated pane.
        if !self.focused() {
            return false;
        }
        match command {
            Previous | Next => self.navigate(command == Next),
            CopyLeft | CopyRight => {
                self.sender
                    .send(self.copy_request(usize::from(command == CopyRight)));
            }
            Rescan => self.sender.send(Message::Rescan(self.page)),
            Swap => self.sender.send(Message::SwapSides(self.page)),
            IgnoreWhitespace => {
                if self.whitespace.visible_r() {
                    self.whitespace.set_value(!self.whitespace.value());
                    self.whitespace.do_callback();
                    self.whitespace.redraw();
                } else {
                    self.sender.send(Message::InputNotice(
                        "Choose a text comparison to ignore whitespace.",
                    ));
                }
            }
        }
        true
    }

    fn copy_request(&self, side: usize) -> Message {
        if self.grid.body.visible() {
            return Message::InputNotice("Switch to Side by side to transfer differences.");
        }
        if self.readonly[side].get() {
            return Message::InputNotice("The destination is read-only.");
        }
        match self.cursor.get() {
            Some(index) if self.visible_target(index) => Message::Transfer(Transfer::block(
                self.page,
                side,
                index,
                self.data.borrow().generation,
            )),
            _ if self.data.borrow().alignment.hunks.is_empty() => {
                Message::InputNotice("No changes to copy.")
            }
            _ => Message::InputNotice(ui::TRANSFER_HINT),
        }
    }

    fn copy_menu(&self, mark: Option<TransferPart>) -> Vec<(ui::popup::Item, Message)> {
        let mut rows = Vec::new();
        let branch = matches!(mark, Some(TransferPart::JsonValue(_)))
            && self.json.get().is_some_and(|s| s.branch);
        if let Some(mark) = mark {
            let titles = match mark {
                TransferPart::JsonValue(_) if branch => {
                    ["Copy JSON Branch to Left", "Copy JSON Branch to Right"]
                }
                TransferPart::JsonValue(_) => {
                    ["Copy JSON Value to Left", "Copy JSON Value to Right"]
                }
                TransferPart::HistoryLine(_) | TransferPart::Text(_) => [
                    "Copy Underlined Text to Left",
                    "Copy Underlined Text to Right",
                ],
            };
            for (side, title) in titles.into_iter().enumerate() {
                let icon = [Control::Back, Control::Forward][side];
                if let TransferPart::JsonValue(token) = mark {
                    if !self.grid.body.visible()
                        && !self.readonly[side].get()
                        && self.json_ranges(token).is_ok()
                    {
                        rows.push((
                            ui::popup::Item::command(title, icon),
                            Message::Transfer(Transfer {
                                page: self.page,
                                side,
                                index: self.cursor.get(),
                                generation: self.data.borrow().generation,
                                mark: Some(mark),
                            }),
                        ));
                    }
                } else if let Message::Transfer(mut request) = self.copy_request(side) {
                    request.mark = Some(mark);
                    rows.push((
                        ui::popup::Item::command(title, icon),
                        Message::Transfer(request),
                    ));
                }
            }
        }
        // A whole object may include several text changes. Never attach
        // an unrelated single-block command to that selection.
        if branch {
            return rows;
        }
        let block_start = rows.len();
        for (side, (title, icon)) in [
            ("Copy to Left", Control::Back),
            ("Copy to Right", Control::Forward),
        ]
        .into_iter()
        .enumerate()
        {
            if let request @ Message::Transfer(..) = self.copy_request(side) {
                let label = if mark.is_some() {
                    ["Copy Block to Left", "Copy Block to Right"][side]
                } else {
                    title
                };
                let mut item = ui::popup::Item::command(label, icon)
                    .with_shortcut(CompareCommand::COPY[side].hint());
                if block_start > 0 && rows.len() == block_start {
                    item = item.section();
                }
                rows.push((item, request));
            }
        }
        rows
    }

    fn select(&mut self, index: Option<usize>, reveal: bool) {
        let snapshot = self.data.borrow();
        let diff = &snapshot.alignment;
        self.gap.set(None);
        self.cursor.set(index);
        let spans = index.and_then(|i| snapshot.inline(i, &self.words));
        self.inline.set(spans);
        self.position
            .set_label(&change_position(index, diff.hunks.len()));
        if snapshot.source.keyed.is_some() {
            let label = match &snapshot.records {
                Err(error) => error.clone(),
                Ok(items) if items.is_empty() => "No differences by key".into(),
                Ok(_) => index.map_or_else(
                    || "Select a changed value or use Previous and Next".into(),
                    |i| transfer::selection_summary(&snapshot, i),
                ),
            };
            self.detail.set_label(&label);
            self.detail.set_tooltip(&label);
            self.detail.redraw();
        }
        if reveal && let Some(i) = index {
            if self.grid.body.visible() {
                self.grid.reveal_change(
                    &mut self.horizontal,
                    &snapshot,
                    i,
                    spans,
                    self.editors[0].text_size(),
                );
                self.grid.link_panes(true);
            }
            let mut tops = self.scroll.get();
            for (side, editor) in self.editors.iter_mut().enumerate() {
                let line = diff.hunks.at(i)[side].start;
                let row = line.saturating_sub(3) as i32 + 1;
                if snapshot.source.keyed.is_some() {
                    let span = &snapshot.records.as_ref().unwrap()[i].spans[side];
                    snapshot.reveal_field(editor, side, line, span, row);
                } else {
                    // If one pane is already at its scroll limit, only the
                    // other moves. Record both destinations before paint so
                    // the three context rows cannot reselect an earlier hunk.
                    if let Some([_, mut vertical]) = appearance::text_scrollbars(editor)
                        && vertical.visible()
                    {
                        tops[side] = row.min((vertical.maximum() as i32).max(1));
                        vertical.set_value(f64::from(tops[side]));
                    } else {
                        tops[side] = 1;
                    }
                    let base = snapshot.offsets(side).at(line) as usize;
                    let (caret, left) = spans.map_or((base, 0), |s| {
                        let prefix = snapshot.prefix(side, s[side]);
                        (base + s[side].from(), inline::pane_offset(editor, &prefix))
                    });
                    editor.set_insert_position(caret as i32);
                    crate::motion::scroll_to(editor, row, left);
                }
            }
            self.scroll.set(tops);
            self.columns.set(None);
            self.insets.set([0, 0]);
        }
        self.transfer.redraw();
        // Explicit navigation can position the caret on a gap, including
        // EOF. Do not reinterpret that jump as a manual move on the next tick.
        if reveal {
            self.carets
                .set(self.editors.each_ref().map(|pane| pane.insert_position()));
        }
        if self.grid.body.visible() {
            self.grid.body.redraw();
        } else {
            // Selection changes the gutter and underline emphasis, never
            // the text geometry. Preserve any pending resize or font damage
            // and the single layout pass requested by scroll_to.
            for editor in &mut self.editors {
                editor.set_damage_type(fltk::enums::Damage::Expose);
            }
        }
    }

    fn select_line(&mut self, side: usize, offset: i32) {
        self.gap.set(None);
        let index = self.data.borrow().change_at(side, offset);
        if self.cursor.get() != index {
            self.select(index, false);
        }
    }
}

pub struct CompareView {
    timeline: Option<history::Timeline>,
    model: Model,
    swap: Option<swap::Position>,
    first_layout: bool,
    panes: [PaneSource; 2],
    styles: [Rc<Buffer>; 2],
    pub whitespace: Button,
    mode: Choice,
    fields: [fltk::input::Input; 3],
    pub selected: Rc<Cell<usize>>,
    toolbar: toolbar::Toolbar,
    sizing: Rc<ui::pane_size::Sizing>,
    grip: Frame,
    transfer: Frame,
    headers: [Frame; 2],
    header_info: [Rc<HeaderInfo>; 2],
    combined: Frame,
    shown_side: usize,
    saves: [Button; 2],
    rejected: Option<[u64; 2]>,
    last_edit: Option<std::time::Instant>,
    observed: [u64; 2],
    timer: bool,
    pub pending: bool,
    pub(crate) rescanning: bool,
    copied_value: Cell<Option<([u64; 2], usize, i32)>>,
    search_hit: Rc<Cell<Option<(usize, usize, usize)>>>,
}

impl CompareView {
    pub(crate) fn offers(&self, command: CompareCommand) -> bool {
        use CompareCommand::*;
        match command {
            CopyLeft | CopyRight => {
                !self.unified() && !self.panes[usize::from(command == CopyRight)].readonly.get()
            }
            IgnoreWhitespace => self.mode.value() < 2,
            Previous | Next | Swap | Rescan => true,
        }
    }

    pub(crate) fn command(&mut self, command: CompareCommand) -> bool {
        self.model.command(command)
    }

    pub(crate) fn focused(&self) -> bool {
        self.model.focused()
    }

    pub(crate) fn update_shortcuts(&mut self) {
        use CompareCommand::*;
        for (button, command) in [
            (&mut self.toolbar.previous, Previous),
            (&mut self.toolbar.next, Next),
            (&mut self.toolbar.swap, Swap),
            (&mut self.toolbar.rescan, Rescan),
            (&mut self.toolbar.whitespace, IgnoreWhitespace),
        ] {
            button.set_tooltip(
                &Action::Compare(command).tooltip(&button.label(), crate::session::Profile::Native),
            );
        }
        if self.toolbar.history.get() {
            ui::name_action_button(&mut self.toolbar.close, "Done", Action::Close);
        } else {
            ui::name_action_button(&mut self.toolbar.close, "Close comparison", Action::Close);
        }
        for (side, button) in self.saves.iter_mut().enumerate() {
            ui::name_action_button(
                button,
                ["Save left file", "Save right file"][side],
                Action::Save,
            );
        }
    }

    // The real pane size is available only at first placement. Bring a
    // distant first change into view once, without re-centering on resize.
    pub(super) fn place_initial_view(&mut self, bottom: i32) {
        self.place_columns(bottom);
        if std::mem::take(&mut self.first_layout)
            && self.is_current()
            && self.model.cursor.get() == Some(0)
            && (!self.model.visible_target(0)
                || self.model.inline.get().is_some_and(|spans| {
                    (0..2).any(|side| {
                        inline::pane_offset(
                            &self.model.editors[side],
                            &self.model.data.borrow().prefix(side, spans[side]),
                        ) > 0
                    })
                }))
        {
            self.model.select(Some(0), true);
        }
        self.restore_swap();
    }

    pub fn unified(&self) -> bool {
        self.mode.value() == 1
    }

    pub fn unified_target(&self) -> fltk::widget::Widget {
        self.model.grid.body.as_base_widget()
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_unified_match(&self) -> Option<(usize, usize, usize)> {
        self.search_hit.get()
    }

    pub fn clear_unified_match(&mut self) {
        if self.search_hit.take().is_some() {
            self.model.grid.body.redraw();
        }
    }

    pub fn reveal_unified_match(&mut self, side: usize, position: i32) {
        if !self.is_current() || !self.unified() {
            return;
        }
        let data = self.model.data.borrow();
        let offsets = data.offsets(side);
        if offsets.len() < 2 {
            return;
        }
        let line = offsets
            .partition_point(|a| a <= position as u32)
            .saturating_sub(1)
            .min(offsets.len() - 2);
        let row = data.alignment.unified_row(side, line);
        let base = offsets.at(line) as usize;
        let start = (position as usize).saturating_sub(base);
        let end = self.panes[side]
            .buffer
            .selection()
            .map_or(start + 1, |range| (range.end as usize).saturating_sub(base));
        self.search_hit.set(Some((row, start, end)));
        let grid = &mut self.model.grid;
        grid.reveal(row);
        if let Some(line) = data.line(row) {
            d::set_font(ui::EDITOR_FONT, self.model.editors[side].text_size());
            let prefix = line.text.get(..start).unwrap_or(&line.text);
            let left = d::width(&prefix.replace('\t', "    "));
            let view = grid.text_width() as f64;
            if left < self.model.horizontal.value()
                || left + 48. > self.model.horizontal.value() + view
            {
                self.model.horizontal.set_value(
                    (left - view / 3.).clamp(0., self.model.horizontal.maximum().max(0.)),
                );
            }
        }
        grid.body.redraw();
    }

    pub fn source(&self) -> Ref<'_, Comparison> {
        Ref::map(self.model.data.borrow(), |d| &d.source)
    }
    pub fn editor(&self, side: usize) -> TextEditor {
        self.model.editors[side].clone()
    }
    pub fn current(&self) -> [u64; 2] {
        self.panes.each_ref().map(|p| p.buffer.revision())
    }
    pub(crate) fn options(&self) -> Option<keyed::Options> {
        (self.mode.value() >= 2).then(|| keyed::Options {
            delimiter: match self.mode.value() {
                3 => Some(b','),
                4 => Some(b'\t'),
                _ => None,
            },
            path: self.fields[0].value(),
            key: self.fields[1].value(),
            ignore: self.fields[2].value(),
        })
    }
    pub fn is_current(&self) -> bool {
        let source = self.source();
        self.current() == source.revisions
            && self.whitespace.value() == source.ignore
            && source.keyed == self.options()
    }
    pub fn detach(&mut self) {
        for editor in &self.model.editors {
            Buffer::attach(editor, None);
        }
    }
    pub fn matches(&self, side: usize, buffer: &Rc<Buffer>) -> bool {
        Rc::ptr_eq(&self.panes[side].buffer, buffer)
    }
    pub(crate) fn rebind_after_reload(&mut self, doc: &crate::document::Document) {
        let Some(side) = self.source().ids.iter().position(|id| *id == doc.id) else {
            return;
        };
        let mut editor = self.editor(side);
        let pos = editor.insert_position();
        let (line, column) = self.panes[side].buffer.line_and_column(pos);
        let scroll = (editor.scroll_row(), editor.scroll_col());
        // Keep the previous buffer alive until FLTK detaches its callbacks.
        Buffer::attach(&editor, None);
        self.styles[side].set_text("");
        self.panes[side].buffer = doc.buffer.clone();
        self.bind_language(side, doc.language());
        Buffer::attach(&editor, Some(&doc.buffer));
        editor.set_insert_position(doc.buffer.position_at(line, column));
        editor.scroll(scroll.0, scroll.1);
        // Cached offsets cannot authorize a transfer while rediff is pending.
        self.transfer.deactivate();
        self.transfer.redraw();
        self.rejected = None;
        editor.redraw();
    }

    pub fn bind_language(&self, side: usize, language: &str) {
        let pane = &self.panes[side];
        pane.input
            .replace(crate::editor::InputTarget::new(&pane.buffer, language));
    }

    pub(crate) fn set_title(&mut self, side: usize, tab: &ui::TabInfo, folder: String) {
        let header = &mut self.headers[side];
        if let PaletteIcon::File(icon) = tab.icon
            && self.panes[side].icon.replace(icon) != icon
        {
            ui::PaneTitle::redraw(header, &mut self.saves[side]);
        }
        let info = &self.header_info[side];
        if *info.directory.borrow() != folder {
            info.directory.replace(folder);
            ui::PaneTitle::redraw(header, &mut self.saves[side]);
        }
        let hint_changed = info.hint.replace(tab.difference) != tab.difference;
        if header.label() != tab.label || hint_changed {
            header.set_label(&tab.label);
            ui::PaneTitle::redraw(header, &mut self.saves[side]);
        }
        if header.tooltip().as_deref() != Some(&tab.tooltip) {
            header.set_tooltip(&tab.tooltip);
        }
        let [left, right] = self.headers.each_ref().map(|h| h.label());
        let title = format!("{left}  →  {right}");
        if self.combined.label() != title || hint_changed {
            self.combined.set_label(&title);
            self.combined.set_tooltip(&title);
            self.combined.redraw();
        }
    }

    pub fn describe(&mut self, side: usize, readonly: bool, dirty: bool) {
        let label = if readonly {
            "Read-only"
        } else if dirty {
            "Edited"
        } else {
            ""
        };
        if self.panes[side].state.replace(label) != label {
            ui::PaneTitle::redraw(&mut self.headers[side], &mut self.saves[side]);
        }

        if self.panes[side].readonly.get() != readonly {
            self.panes[side].readonly.set(readonly);
            if readonly {
                self.saves[side].deactivate();
            } else {
                self.saves[side].activate();
            }
            self.transfer.redraw();
        }
    }

    pub fn set_code_size(&mut self, size: i32) {
        for editor in &mut self.model.editors {
            editor.set_text_font(ui::EDITOR_FONT);
            editor.set_linenumber_font(ui::EDITOR_FONT);
            editor.set_text_size(size);
            editor.set_linenumber_size((size - 2).max(10));
            editor.redraw();
        }
        if self.model.grid.body.visible() {
            self.model.grid.fit(
                &mut self.model.horizontal,
                &self.model.data.borrow(),
                size,
                self.model.spacing.get(),
            );
        }
        self.transfer.redraw();
    }

    pub fn update(&mut self, id: u64, sender: app::Sender<Message>) -> bool {
        if self.shown_side != self.selected.get() {
            self.shown_side = self.selected.get();
            for (header, action) in self.headers.iter_mut().zip(&mut self.saves) {
                ui::PaneTitle::redraw(header, action);
            }
        }
        let rev = self.current();
        let edited = self.observed != rev;
        let current = self.is_current();
        let positions = self.model.editors.each_ref().map(|p| p.insert_position());
        // Explicit navigation can move both carets and pre-update model.carets.
        // Cache each header independently so scrolling never scans either line.
        for (side, info) in self.header_info.iter().enumerate() {
            let point = (rev[side], positions[side]);
            let header = &mut self.headers[side];
            if header.visible()
                && header.w() >= ui::PANE_POSITION_WIDTH
                && !self.panes[side].readonly.get()
                && info.measured.replace(Some(point)) != Some(point)
            {
                let (line, column) = self.panes[side].buffer.line_and_column(positions[side]);
                let value = format!("Ln {line}, Col {column}");
                if *info.position.borrow() != value {
                    info.position.replace(value);
                    ui::PaneTitle::redraw(header, &mut self.saves[side]);
                }
            }
        }
        let previous = self.model.carets.replace(positions);
        if self.timeline.is_some() {
            self.refresh_history_hint();
        }
        let actionable = current && !self.model.data.borrow().alignment.hunks.is_empty();
        if self.transfer.active() != actionable {
            if actionable {
                self.transfer.activate();
            } else {
                self.transfer.deactivate();
            }
            self.transfer.redraw();
        }
        if edited {
            for (side, pane) in self.panes.iter().enumerate() {
                pane.buffer.align_styles(
                    self.observed[side],
                    &self.styles[side],
                    crate::syntax::MAX_STYLED_BYTES,
                );
            }
            self.last_edit = Some(std::time::Instant::now());
            self.observed = rev;
            self.model.position.set_label("Updating…");
        }
        if !self.timer
            && !self.pending
            && (!current || self.rescanning)
            && self.rejected != Some(rev)
        {
            self.timer = true;
            let delay = if self.panes.iter().any(|p| p.buffer.len() > 1024 * 1024) {
                0.25
            } else {
                0.06
            };
            app::add_timeout3(delay, move |_| sender.send(Message::Rediff(id)));
        }
        if current && self.model.grid.body.visible() {
            self.model.follow_unified(false);
            return edited;
        }
        if self.model.editors[0].visible() {
            self.model.sync_columns();
        }
        if self.model.editors[0].visible() && current {
            let active = self.selected.get();
            let moved = positions[active] != previous[active] && !edited;
            if moved {
                self.model.select_line(active, positions[active]);
            }
            self.sync_scroll(moved);
        }
        edited
    }

    // A navigation request already picked the exact change. Sync its
    // peer without treating the scroll as a new user selection.
    fn sync_scroll(&mut self, moved: bool) {
        // Wheel and drag callbacks update the scrollbar immediately.
        // Fl_Text_Display only advances its reported top line at paint.
        // Read the requested positions so both sides paint in one frame.
        let mut tops = self.model.editors.each_ref().map(Model::top);
        let previous_tops = self.model.scroll.get();
        let mut insets = self.model.editors.each_ref().map(crate::motion::offset);
        let previous_insets = self.model.insets.get();
        if tops != previous_tops || insets != previous_insets {
            let changed = |side: usize| {
                tops[side] != previous_tops[side] || insets[side] != previous_insets[side]
            };
            if changed(0) && changed(1) {
                // Navigation can explicitly reveal a change in both panes.
                self.model.scroll.set(tops);
                self.model.insets.set(insets);
                self.transfer.redraw();
                return;
            }
            let side = usize::from(changed(1));
            let line = (tops[side] - 1) as usize;
            let snapshot = self.model.data.borrow();
            if snapshot.source.keyed.is_some() {
                // Reordered records have independent viewports. Update
                // controls on the scrolled side without dragging its peer.
                let rows = self.model.viewport(side, line, insets[side]);
                let visible = if rows.is_empty() {
                    None
                } else {
                    snapshot.visible_record(side, rows.start, rows.end - 1, self.model.cursor.get())
                };
                drop(snapshot);
                if !moved && visible != self.model.cursor.get() {
                    self.model.select(visible, false);
                }
                self.model.scroll.set(tops);
                self.model.insets.set(insets);
                self.transfer.redraw();
                return;
            }
            let changes = &snapshot.alignment.hunks;
            let index = changes.partition_point(|h| h[side].start <= line);
            let target = if index == 0 {
                line
            } else {
                let h = &changes.at(index - 1);
                if line < h[side].end {
                    h[1 - side].start + (line - h[side].start).min(h[1 - side].len())
                } else {
                    h[1 - side].end + line - h[side].end
                }
            };
            // Record the follower's clamped destination before the deferred
            // layout. Mapping a point inside an insertion to the other file
            // and back otherwise skips the entire inserted block.
            let follower = 1 - side;
            let other = &mut self.model.editors[follower];
            if let Some([horizontal, mut vertical]) = appearance::text_scrollbars(other)
                && vertical.visible()
            {
                let last = (vertical.maximum() as i32).max(1);
                let row = (target as i32 + 1).min(last);
                // The peer stays still over an insertion. Only carry
                // the partial row across when the two lines correspond.
                let gap = index > 0 && {
                    let h = changes.at(index - 1);
                    line < h[side].end && line - h[side].start >= h[follower].len()
                };
                let inset = if row == last || gap { 0 } else { insets[side] };
                if tops[follower] != row {
                    vertical.set_value(f64::from(row));
                    crate::motion::scroll_at(other, row, horizontal.value() as i32, inset);
                    tops[follower] = row;
                } else if insets[follower] != inset {
                    crate::motion::request_offset(other, row, inset);
                }
                insets[follower] = inset;
            }
            if !moved {
                let rows = self.model.viewport(side, line, insets[side]);
                // A one-point gesture can bring an arrow across the
                // lower edge without changing the first visible line.
                // Keep an explicit selection if it is still in view.
                let pinned = tops[side] == previous_tops[side]
                    && self
                        .model
                        .cursor
                        .get()
                        .and_then(|i| changes.get(i))
                        .is_some_and(|h| viewport::intersects(&h[side], &rows));
                if !pinned {
                    let (next, visible) = changes.review_index(side, rows, index);
                    drop(snapshot);
                    if !visible {
                        self.model.between_changes(next);
                    } else if Some(next) != self.model.cursor.get() {
                        self.model.select(Some(next), false);
                    }
                }
            }
            self.transfer.redraw();
            self.model.scroll.set(tops);
            self.model.insets.set(insets);
        }
    }

    pub fn key_bar_needs_layout(&self) -> bool {
        self.fields[0].visible() != (self.mode.value() == 2)
            || self.fields[1].visible() != (self.mode.value() >= 2)
    }

    pub(crate) fn over_limit(&self) -> bool {
        self.rejected == Some(self.current())
    }
    pub(crate) fn scan_result(&self) -> String {
        let data = self.model.data.borrow();
        if let Err(error) = &data.records {
            return error.clone();
        }
        let count = data.alignment.hunks.len();
        match count {
            0 => "Rescan complete · No differences with the current rules".into(),
            1 => "Rescan complete · 1 difference".into(),
            n => format!("Rescan complete · {n} differences"),
        }
    }
    pub fn failed(&mut self, revisions: [u64; 2]) {
        self.pending = false;
        self.rescanning = false;
        if revisions == self.current() {
            self.rejected = Some(revisions);
            self.model.position.set_label("Over limit");
        }
    }
    pub fn snapshot(&mut self, id: u64) -> Option<Comparison> {
        self.timer = false;
        if self.pending
            || (!self.rescanning && (self.is_current() || self.rejected == Some(self.current())))
        {
            return None;
        }
        // Defer expensive snapshots until a pause in large-document typing.
        if !self.rescanning
            && self
                .last_edit
                .is_some_and(|t| t.elapsed().as_millis() < 230)
            && self
                .panes
                .iter()
                .any(|pane| pane.buffer.len() > 1024 * 1024)
        {
            return None;
        }
        if self
            .panes
            .iter()
            .any(|p| p.buffer.len() as usize > crate::tools::DIFF_BYTES)
        {
            self.failed(self.current());
            return None;
        }
        self.pending = true;
        self.rejected = None;
        let mut source = self.source().clone();
        source.page = Some(id);
        let revisions = self.current();
        if source.revisions[0] != revisions[0] {
            source.before = Source::default();
        }
        if source.revisions[1] != revisions[1] {
            source.after = Source::default();
        }
        source.revisions = revisions;
        source.ignore = self.whitespace.value();
        source.keyed = self.options();
        Some(source)
    }

    pub fn install(&mut self, data: PreparedComparison) {
        self.pending = false;
        if self.current() != data.source.revisions
            || self.whitespace.value() != data.source.ignore
            || self.options() != data.source.keyed
        {
            return;
        }
        self.rescanning = false;
        let side = self.selected.get();
        let moved = self.source().revisions[side] != data.source.revisions[side];
        // An edit can introduce a new difference anywhere in the document.
        // Reuse the old ordinal only when the caret isn't on the changed text
        // (for example after the last transfer removed a difference).
        let at_edit = if moved && data.source.keyed.is_none() && !self.model.grid.body.visible() {
            data.change_at(side, self.model.editors[side].insert_position())
        } else {
            None
        };
        let cursor = at_edit.or(self.model.cursor.get()).unwrap_or(0);
        // A rediff after typing must leave the caret, selection and viewport
        // alone. Only selecting a new key rule should reveal the first match.
        let reveal = self.source().keyed != data.source.keyed;
        let copied = self.copied_value.take()
            == Some((
                data.source.revisions,
                side,
                self.model.editors[side].insert_position(),
            ));
        self.model.json.set(None);
        self.model.data.replace(data);
        self.observed = self.current();
        self.present(if reveal { 0 } else { cursor }, reveal);
        if copied && !reveal && !self.unified() {
            // Resolving a price can split one long run into two blocks.
            // Require an explicit choice before copying either block.
            self.model.select(None, false);
            self.model
                .carets
                .set(self.model.editors.each_ref().map(|e| e.insert_position()));
        } else {
            self.model.check_after_refresh();
        }
    }

    fn present(&mut self, selected: usize, reveal: bool) {
        let count = {
            let data = self.model.data.borrow();
            let diff = &data.alignment;
            for (index, style) in self.styles.iter().enumerate() {
                style.set_text(&data.styles[index]);
                fit_gutter(&mut self.model.editors[index], data.offsets(index).len());
            }
            update_change_controls(
                diff,
                &mut self.toolbar.total,
                &mut self.toolbar.previous,
                &mut self.toolbar.next,
            );
            self.toolbar.place(&data);
            self.toolbar.bar.redraw();
            self.toolbar.total.redraw();
            self.transfer.redraw();
            if self.model.grid.body.visible() {
                self.model.grid.fit(
                    &mut self.model.horizontal,
                    &data,
                    self.model.editors[0].text_size(),
                    self.model.spacing.get(),
                );
            }
            diff.hunks.len()
        };
        self.model.select(
            (count > 0).then_some(selected.min(count.saturating_sub(1))),
            reveal && self.mode.value() >= 2,
        );
    }

    pub(crate) fn use_rule(&mut self, rule: &keyed::Options) {
        self.fields[0].set_value(&rule.path);
        self.fields[1].set_value(&rule.key);
        self.fields[2].set_value(&rule.ignore);
        self.mode.set_value(match rule.delimiter {
            Some(b',') => 3,
            Some(_) => 4,
            None => 2,
        });
        self.mode.do_callback();
    }

    pub(crate) fn qa_input(
        &self,
        side: usize,
        input: crate::editor::SmartInput,
    ) -> Result<(), String> {
        if self.panes[side].readonly.get()
            || !self.panes[side]
                .input
                .borrow()
                .apply(&mut self.editor(side), &input)?
        {
            return Err("Compare input did not match its editable pane".into());
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_step_change(&mut self, forward: bool) -> Result<(), String> {
        if forward {
            self.toolbar.next.do_callback()
        } else {
            self.toolbar.previous.do_callback()
        }
        self.update(self.model.page, self.model.sender);
        let expected = usize::from(forward);
        if self.selected_change() != Some(expected)
            || self.model.position.label() != change_position(Some(expected), 2)
        {
            return Err(format!(
                "Unexpected toolbar position {}",
                self.model.position.label()
            ));
        }
        Ok(())
    }

    pub(crate) fn qa_show_unified(&mut self) {
        self.mode.set_value(1);
        self.mode.do_callback();
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_wide_unified(&mut self) -> Result<(), String> {
        self.qa_show_unified();
        for step in 0..3 {
            let wide = step != 1;
            if step > 0 {
                self.qa_step_change(!wide)?;
            }
            let x = self.model.horizontal.value();
            let width = f64::from(self.model.grid.text_width());
            d::set_font(ui::EDITOR_FONT, self.model.editors[0].text_size());
            let line = self
                .model
                .data
                .borrow()
                .line(self.model.data.borrow().alignment.hunks.unified(0))
                .ok_or("Missing price line")?;
            let price = d::width(line.text.split_once("124.95").ok_or("Wrong price")?.0);
            if (wide && !(x..x + width - 60.).contains(&price)) || (!wide && x != 0.) {
                return Err(format!(
                    "Unified price at {price}, viewport {x} + {width}, wide={wide}"
                ));
            }
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_toolbar_keys(&self) -> Result<(), String> {
        use CompareCommand::*;
        for (button, command) in [
            (&self.toolbar.next, Next),
            (&self.toolbar.previous, Previous),
            (&self.toolbar.swap, Swap),
            (&self.toolbar.rescan, Rescan),
            (&self.toolbar.whitespace, IgnoreWhitespace),
        ] {
            let hint = command.hint();
            let tip = button.tooltip().unwrap_or_default();
            if !tip.starts_with(&button.label())
                || !tip.contains(hint)
                || hint.is_empty() && tip != button.label()
            {
                return Err(format!(
                    "Button hint {tip} disagrees with {command:?} {hint}"
                ));
            }
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_copy_binding(&mut self, hint: &str) -> Result<(), String> {
        use crate::actions::shortcuts::transfer_hint;
        let menu = self.model.copy_menu(None);
        if !menu.iter().any(|(item, request)| {
            matches!(request, Message::Transfer(t) if t.side == 1) && item.qa_shortcut() == hint
        }) || !transfer_hint(1).to_string_lossy().contains(hint)
        {
            return Err(format!("Compare arrow or menu missing {hint}"));
        }
        self.fields[1].take_focus().map_err(|e| e.to_string())?;
        if self.command(CompareCommand::CopyRight) || !self.fields[1].has_focus() {
            return Err("Copy shortcut escaped the key field".into());
        }
        self.editor(0).take_focus().map_err(|e| e.to_string())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_compact_fields(&self) -> Result<(), String> {
        let detail = &self.model.detail;
        let edge = self.toolbar.bar.x() + self.toolbar.bar.w();
        if !detail.visible()
            || !detail.label().contains("price")
            || detail.w() < 174
            || detail.x() + detail.w() > edge
            || detail.y() + detail.h() > self.headers[0].y()
            || self.fields.iter().any(|input| {
                !input.visible() || input.w() < 60 || input.y() + input.h() > detail.y()
            })
        {
            return Err("Compact fields or price detail clipped".into());
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_headers(&self) -> Result<(), String> {
        for (side, info) in self.header_info.iter().enumerate() {
            let pane = &self.panes[side];
            let pos = self.editor(side).insert_position();
            let (row, col) = pane.buffer.line_and_column(pos);
            let expected = format!("Ln {row}, Col {col}");
            if !self.headers[side].visible()
                || self.headers[side].w() < ui::PANE_POSITION_WIDTH
                || *info.position.borrow() != expected
            {
                return Err(format!(
                    "Header {side} shows {:?}, expected {expected}",
                    info.position.borrow()
                ));
            }
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_swap_titles(&self) -> [String; 2] {
        self.headers.each_ref().map(|h| h.label())
    }

    pub(crate) fn qa_by_key(&mut self, csv: bool) {
        self.use_rule(&keyed::Options {
            path: "/orders".into(),
            key: "orderId".into(),
            ignore: "timestamp".into(),
            delimiter: csv.then_some(b','),
        });
    }

    pub(crate) fn qa_shift_scroll(&self) -> bool {
        let mut wheel = crate::motion::PixelWheel::default();
        let mut h = self.model.horizontal.clone();
        let mut v = self.model.grid.vertical.clone();
        let top = v.value();
        if !h.visible() || !self.model.grid.body.visible() {
            return false;
        }
        for _ in 0..40 {
            if !wheel.move_by(Some(&mut h), Some(&mut v), 0., 0.25, true) {
                return false;
            }
        }
        h.value() == 10. && v.value() == top
    }

    pub(crate) fn qa_styles_current(&self) -> bool {
        self.is_current()
            && self
                .styles
                .iter()
                .enumerate()
                .all(|(i, b)| b.text() == self.model.data.borrow().styles[i])
    }
    pub(crate) fn qa_can_copy(&self, side: usize) -> bool {
        self.is_current()
            && !self.panes[side].readonly.get()
            && self
                .model
                .cursor
                .get()
                .is_some_and(|i| self.model.visible_target(i))
    }

    pub(crate) fn qa_copy(&self, side: usize) -> Result<Message, String> {
        use fltk::enums::{Key, Shortcut};
        let key = [Key::F7, Key::F8][side];
        if CompareCommand::resolve(key, Shortcut::Shift) != Some(CompareCommand::COPY[side]) {
            return Err("Missing Compare shortcut".into());
        }
        let request = self.model.copy_request(side);
        let menu = self.model.copy_menu(None);
        let mut directions = [false; 2];
        for (_, item) in &menu {
            let Message::Transfer(Transfer {
                page,
                side: dir,
                index,
                generation,
                mark: None,
            }) = item
            else {
                return Err("Unexpected Compare menu item".into());
            };
            if *page != self.model.page
                || *index != self.selected_change()
                || *generation != self.generation()
                || directions[*dir]
            {
                return Err("Outdated or duplicate transfer menu item".into());
            }
            directions[*dir] = true;
        }
        if directions != [self.qa_can_copy(0), self.qa_can_copy(1)]
            || directions[side]
                != matches!(request,Message::Transfer(t) if t.side==side && t.mark.is_none())
        {
            return Err("Copy shortcut and menu disagree with the pane permissions".into());
        }
        Ok(request)
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_arrow(&self, side: usize) -> Result<(i32, i32), String> {
        transfer::first(&self.model, side).ok_or_else(|| "Missing first arrow".into())
    }

    pub(crate) fn qa_visible_transfers(&self) -> usize {
        transfer::visible(&self.model)
    }

    pub(crate) fn qa_select_dense(&mut self, index: usize) -> Result<(), String> {
        let data = self.model.data.borrow();
        for side in 0..2 {
            let line = 2 * index;
            let unified = data.alignment.unified_row(side, line);
            let record = data.line(unified).ok_or("Missing unified price")?;
            if unified != index * 3 + side
                || [record.old, record.new][side] != Some(line + 1)
                || data.change_at(side, (line * 32 + 5) as i32) != Some(index)
            {
                return Err("Wrong unified row or caret target near last price".into());
            }
        }
        drop(data);
        let sender = self.model.sender;
        let id = self.model.page;
        self.model.select(Some(index), true);
        let started = std::time::Instant::now();
        self.mode.set_value(1);
        self.mode.do_callback();
        self.update(id, sender);
        eprintln!(
            "Dense Unified switch {:.3} ms",
            started.elapsed().as_secs_f64() * 1000.
        );
        if self.selected_change() != Some(index) {
            return Err("Switching to Unified selected a context row".into());
        }
        for (forward, expected) in [(false, index - 1), (true, index)] {
            self.model.navigate(forward);
            self.update(id, sender);
            if self.selected_change() != Some(expected) {
                return Err("Unified navigation selected a nearby change".into());
            }
        }
        let middle = index / 2;
        self.model.grid.set_row_position((3 * middle + 1) as i32);
        self.update(id, sender);
        if self.selected_change() != Some(middle) {
            return Err(format!(
                "Unified changed position too early: {:?}, expected {middle}",
                self.selected_change()
            ));
        }
        self.mode.set_value(0);
        self.mode.do_callback();
        self.model.select(Some(index), true);
        eprintln!("PASS Unified keeps the selected change during navigation and scroll");
        Ok(())
    }

    pub(crate) fn qa_dense_unified(&mut self) -> Result<(), String> {
        let count = self.qa_count();
        if count != 262_145 || self.model.data.borrow().alignment.rows != 786_434 {
            return Err("Unexpected dense unified row count".into());
        }
        self.mode.set_value(1);
        self.mode.do_callback();
        let mut down = self.model.grid.vertical.clone();
        let bottom = down.maximum();
        if !down.visible() || bottom <= 1_000_000. || down.value() != bottom {
            return Err(format!(
                "Unified last change not visible: {} / {bottom}",
                down.value()
            ));
        }
        let mut wheel = crate::motion::PixelWheel::default();
        for dy in [-0.25, 0.25] {
            for _ in 0..400 {
                wheel.move_by(None, Some(&mut down), 0., dy, false);
            }
            let expected = if dy < 0. { bottom - 100. } else { bottom };
            if down.value() != expected {
                return Err("Lost a fractional vertical wheel step".into());
            }
        }
        self.model.navigate(true);
        if self.model.grid.first() != 0 || self.selected_change() != Some(0) {
            return Err("Next did not wrap to the first price".into());
        }
        self.model.navigate(false);
        if down.value() != bottom || self.selected_change() != Some(count - 1) {
            return Err("Previous did not wrap to the last edit".into());
        }
        eprintln!("PASS 786434 unified rows, fractional wheel and first/last navigation");
        Ok(())
    }

    pub(crate) fn qa_check_sparse(&self, last: Option<usize>) -> Result<(), String> {
        let data = self.model.data.borrow();
        let expected = [1, 2_000_000, 4_000_000]
            .into_iter()
            .chain(last)
            .map(|row| [row..row + 1, row..row + 1]);
        if !data.alignment.hunks.iter().eq(expected) {
            return Err("Repeated records shifted a transfer onto a neighboring line".into());
        }
        if last.is_some() {
            eprintln!("PASS all four transfer ranges cover exactly their edited rows");
        }
        Ok(())
    }

    pub(crate) fn qa_check_records(&self) -> Result<(), String> {
        let data = self.model.data.borrow();
        let expected = [
            [8191..8191, 8191..8192],
            [1_100_000..1_100_001, 1_100_001..1_100_001],
            [1_800_000..1_800_001, 1_800_000..1_800_001],
        ];
        if !data.alignment.hunks.iter().eq(expected) {
            return Err("Expected an inserted record, its removal and one price change".into());
        }
        for (side, row, expected) in [
            (1, 8191, "record,01100000,price,000123.45"),
            (0, 1_800_000, "record,01800000,price,000123.45"),
            (1, 1_800_000, "record,01800000,price,000999.99"),
        ] {
            let unified = data.alignment.unified_row(side, row);
            if data.line(unified).is_none_or(|line| line.text != expected) {
                return Err("Wrong record in the unified comparison".into());
            }
        }
        eprintln!("PASS moved record and changed price at exact rows in both views");
        Ok(())
    }

    pub(crate) fn qa_saved_last_change(&self) -> Result<(), String> {
        let count = self.qa_count();
        let last = count.checked_sub(1);
        if last.is_none()
            || self.selected_change() != last
            || self.model.position.label() != change_position(last, count)
        {
            return Err(format!(
                "Expected the last of {count} changes, got {}",
                self.model.position.label()
            ));
        }
        if count > 100_000 {
            let bar = &self.toolbar;
            d::set_font(Font::Helvetica, 13);
            if d::width(&bar.position.label()) > bar.position.w() as f64
                || bar.position.x() + bar.position.w() > bar.next.x()
                || bar.position.x() < bar.previous.x() + bar.previous.w()
            {
                return Err("Clipped large change counter".into());
            }
            let [(_, left), (_, right)] = toolbar::badges(&self.model.data.borrow().alignment);
            if !bar.total.visible() || bar.total.x() + left + right + 6 >= bar.previous.x() {
                return Err("Clipped insertion and removal totals".into());
            }
            eprintln!("PASS all large counter labels fit their controls");
        }
        if self.panes.iter().any(|p| !p.state.get().is_empty()) {
            return Err("Saved Compare pane still marked as edited".into());
        }
        Ok(())
    }

    pub(crate) fn qa_count(&self) -> usize {
        self.model.data.borrow().alignment.hunks.len()
    }
    pub(crate) fn qa_location(&self, side: usize, change: usize) -> Result<(i32, i32), String> {
        let editor = &self.model.editors[side];
        let offset = {
            let data = self.model.data.borrow();
            let h = data.alignment.hunks.get(change).ok_or("Missing hunk")?;
            data.offsets(side).at(h[side].start) as i32
        };
        let (x, y) = editor.position_to_xy(offset);
        Ok((x + 2, y + 3))
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_import_copy(&mut self, side: usize) -> Result<Message, String> {
        self.model.select(Some(0), true);
        self.qa_copy(side)
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_import_jump(&mut self, rewrite: bool) -> Result<(), String> {
        let data = self.model.data.borrow();
        let (first, second, unified) = if rewrite {
            ([0..1711, 0..23770], [1712..1713, 23771..23772], 25_482)
        } else {
            (
                [270..270, 270..25_570],
                [98_125..98_126, 123_425..123_426],
                123_425,
            )
        };
        if data.alignment.hunks.get(0) != Some(first)
            || data.alignment.hunks.get(1) != Some(second)
            || data.line(unified).is_none_or(|row| row.text != "111")
            || data.line(unified + 1).is_none_or(|row| row.text != "222")
        {
            return Err("Imported rows and price are not independent in both views".into());
        }
        drop(data);
        self.model.select(Some(0), true);
        self.toolbar.next.do_callback();
        self.update(self.model.page, self.model.sender);
        if self.selected_change() != Some(1)
            || self.model.position.label() != change_position(Some(1), 2)
        {
            return Err("Next did not show the second of two changes".into());
        }
        if rewrite {
            eprintln!(
                "PASS single shared row kept the price separate in Unified and Next reached it"
            );
        } else {
            eprintln!(
                "PASS 25300 imported rows, aligned price in Unified and Next reached the second change"
            );
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_tail_jump(&mut self, index: usize) -> Result<(), String> {
        if self.qa_count() != 5 {
            return Err(format!("Unexpected insertion count: {}", self.qa_count()));
        }
        match self.selected_change() {
            Some(3) => self.toolbar.next.do_callback(),
            Some(4) => self.toolbar.previous.do_callback(),
            _ => self.model.select(Some(index), true),
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_navigation(&mut self) -> Result<(), String> {
        let count = self.qa_count();
        for side in 0..2 {
            let (line, offset) = {
                let data = self.model.data.borrow();
                let span = data.alignment.hunks.at(2)[side].clone();
                let line = span.end.max(span.start + 1);
                (line, data.offsets(side).at(line) as i32)
            };
            self.selected.set(side);
            for forward in [true, false] {
                self.model.editors[side].set_insert_position(offset);
                self.update(self.model.page, self.model.sender);
                if self.selected_change().is_some() || self.qa_can_copy(0) || self.qa_can_copy(1) {
                    return Err(format!(
                        "Unchanged row {line} on side {side} still targets a change"
                    ));
                }
                let expected = if forward {
                    self.toolbar.next.do_callback();
                    Some(3)
                } else {
                    self.toolbar.previous.do_callback();
                    Some(2)
                };
                self.update(self.model.page, self.model.sender);
                if self.selected_change() != expected
                    || self.model.position.label() != change_position(expected, count)
                {
                    return Err(format!(
                        "Navigation from side {side} expected {expected:?}, got {}",
                        self.model.position.label()
                    ));
                }
            }
        }
        self.model.select(Some(3), true);
        let bar = &mut self.toolbar;
        let (x, y, w, h) = (bar.bar.x(), bar.bar.y(), bar.bar.w(), bar.bar.h());
        for width in [1440, 1180, 930, 790, 596, 450, w] {
            bar.bar.resize(x, y, width, h);
            bar.place(&self.model.data.borrow());
            let left_end = if bar.whitespace.visible() {
                bar.whitespace.x() + bar.whitespace.w()
            } else {
                bar.mode.x() + bar.mode.w()
            };
            if !bar.whitespace.visible() || (width >= 596 && bar.whitespace.w() <= 32) {
                return Err(format!(
                    "Ignore whitespace caption missing at width {width}"
                ));
            }
            if left_end > bar.rescan.x()
                || bar.rescan.x() + bar.rescan.w() > bar.swap.x()
                || bar.swap.x() + bar.swap.w() >= bar.close.x()
                || bar.close.x() + bar.close.w() > x + width
                || (width == 1440 && bar.close.w() <= 32)
                || (width >= 1180 && bar.rescan.w() <= 32)
                || (width == 450 && bar.close.w() > 32)
                || bar.total.visible() && bar.total.x() + bar.total.w() >= bar.previous.x()
                || bar.previous.x() + bar.previous.w() > bar.position.x()
                || bar.position.x() + bar.position.w() > bar.next.x()
                || bar.next.x() + bar.next.w() >= bar.mode.x()
                || bar.mode.x() + bar.mode.w() >= bar.whitespace.x()
                || (width == 1180 && bar.next.w() <= 32)
                || (width == 450 && bar.previous.w() > 32)
            {
                return Err(format!("Compare toolbar layout failed at width {width}"));
            }
        }
        eprintln!("PASS Compare navigation from unchanged rows and adaptive toolbar");
        Ok(())
    }

    pub(crate) fn qa_hit(&mut self, side: usize, change: usize) -> Result<(), String> {
        let (x, y) = self.qa_location(side, change)?;
        let editor = &self.model.editors[side];
        let pos = editor.xy_to_position(x, y, PositionType::Cursor);
        self.model.select_line(side, pos);
        if self.selected_change() != Some(change) {
            return Err(format!(
                "Hit {x}/{y} in pane {side} selected {:?}, expected {change}",
                self.selected_change()
            ));
        }
        Ok(())
    }
    pub(crate) fn generation(&self) -> u64 {
        self.model.data.borrow().generation
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_ordinal(&self) -> String {
        self.model.position.label()
    }

    pub(crate) fn transfer_in_view(&self) -> bool {
        !self.unified()
            && self
                .selected_change()
                .is_some_and(|i| self.model.visible_target(i))
    }

    pub(crate) fn selected_change(&self) -> Option<usize> {
        self.model.cursor.get()
    }

    pub(crate) fn rule_targets(&self) -> impl Iterator<Item = fltk::widget::Widget> {
        self.fields.iter().map(|input| input.as_base_widget())
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn focused_field(&self) -> Option<(&fltk::input::Input, String)> {
        let labels = ["JSON array path", "Unique record key", "Ignored fields"];
        self.fields.iter().zip(labels).find_map(|(field, label)| {
            (field.has_focus() && crate::editor::focus::in_focus_order(field))
                .then(|| (field, label.to_owned()))
        })
    }

    // Scrolling can select a different hunk without moving either caret.
    // Resolve only that hunk, never the full report or the text of a record.
    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn accessible_change(&self, side: usize) -> String {
        if self.over_limit() {
            return "Comparison over limit".into();
        }
        if !self.is_current() {
            return "Updating comparison".into();
        }
        let data = self.model.data.borrow();
        let Ok(records) = &data.records else {
            return "Cannot compare records".into();
        };
        let hunks = &data.alignment.hunks;
        let count = hunks.len();
        if count == 0 {
            return "No changes".into();
        }
        let Some(index) = self.selected_change().filter(|&i| i < count) else {
            return change_position(None, count);
        };
        let span = &hunks.at(index)[side];
        let position = change_position(Some(index), count);
        if span.is_empty()
            || records
                .get(index)
                .is_some_and(|record| record.spans[side].is_empty())
        {
            format!("selected change {position}, no text on this side")
        } else if span.len() == 1 {
            format!("selected change {position}, line {}", span.start + 1)
        } else {
            format!(
                "selected change {position}, lines {} to {}",
                span.start + 1,
                span.end
            )
        }
    }

    pub fn selected_report(&self) -> Option<String> {
        if !self.is_current() {
            return None;
        }
        let snapshot = self.model.data.borrow();
        let index = self.model.cursor.get()?;
        let hunk = snapshot.alignment.hunks.get(index)?;
        let mut report = String::new();
        let spans = if let Some(options) = &snapshot.source.keyed {
            let change = snapshot.records.as_ref().ok()?.get(index)?;
            report.push_str(&change.label);
            if !options.ignore.trim().is_empty() {
                report.push_str(&format!(
                    "\nIgnored on matched records · {}",
                    options.ignore
                ));
            }
            report.push_str("\n\n");
            change.spans.clone()
        } else {
            std::array::from_fn(|i| {
                snapshot.offsets(i).at(hunk[i].start) as usize
                    ..snapshot.offsets(i).at(hunk[i].end) as usize
            })
        };
        for (side, (label, text)) in [
            ("Before", &snapshot.source.before),
            ("After", &snapshot.source.after),
        ]
        .into_iter()
        .enumerate()
        {
            let span = &spans[side];
            if span.len() > 512 * 1024 {
                return None;
            }
            let value = text.slice(span.clone());
            report.push_str(&format!(
                "{label}   ·   Line {}   ·   {} bytes\n{}\n\n",
                hunk[side].start + 1,
                value.len(),
                if value.is_empty() { "[empty]" } else { &value }
            ));
        }
        Some(report)
    }

    // Preview used by the interactive desktop checks.
    pub fn edit(&self, side: usize) -> Option<(Range<i32>, String)> {
        let edit = self.replacement(side, None).ok()?;
        let target = edit.target.clone();
        Some((target, edit.prepare().ok()?.into_string().ok()?))
    }
}

fn pane(source: &PaneSource, size: i32, colors: &Colors) -> TextEditor {
    let mut editor = crate::motion::editor();
    editor.set_frame(FrameType::FlatBox);
    editor.set_text_font(ui::EDITOR_FONT);
    editor.set_text_size(size);
    editor.set_linenumber_font(ui::EDITOR_FONT);
    editor.set_linenumber_size((size - 2).max(10));
    editor.set_linenumber_width(78);
    // Reserve FLTK's gutter for scrolling and hit testing. Its own text
    // would be immediately covered by the change marks and line numbers.
    editor.set_linenumber_format("");
    editor.set_linenumber_align(Align::Right);
    editor.set_scrollbar_size(9);

    editor.maintain_absolute_top_line_number(true);
    Buffer::attach(&editor, Some(&source.buffer));
    apply_pane(&mut editor, colors.get());
    editor
}

fn apply_pane(editor: &mut TextEditor, p: crate::appearance::Palette) {
    editor.set_color(p.paper);
    editor.set_text_color(p.ink);
    editor.set_linenumber_fgcolor(p.muted);
    editor.set_linenumber_bgcolor(p.paper);
    editor.set_selection_color(p.selection);
    editor.set_cursor_color(p.accent);
    appearance::editor_scrollbars(editor, p.paper, p);
}

fn fit_gutter(editor: &mut TextEditor, lines: usize) {
    let digits = lines.max(100).ilog10() as usize + 1;
    d::set_font(editor.text_font(), editor.linenumber_size());
    let width = 36 + d::width(&"8".repeat(digits)).ceil() as i32;
    let width = width.min(editor.w() / 2).clamp(38, 192);
    if width != editor.linenumber_width() {
        editor.set_linenumber_width(width);
    }
}

// Paint the actual attached document, including edits newer than the diff.
// The native gutter can be blank on a first draw or during a style rebind.
fn draw_line_numbers(
    editor: &TextEditor,
    colors: crate::appearance::Palette,
    height: i32,
    text_top: i32,
) {
    let (x, y, w, h) = (
        editor.x(),
        editor.y(),
        editor.linenumber_width(),
        editor.h(),
    );
    let (first, rows) = Buffer::display_lines(editor);
    let Some(head) = rows.first() else {
        return;
    };
    // Compare does not soft-wrap. All rows use the same measured style
    // height. Anchor once to FLTK so styling can't move the gutter baseline.
    let (_, origin) = editor.position_to_xy(head.start);
    let caret = editor.insert_position();
    let focused = editor.has_focus();
    d::set_font(editor.text_font(), editor.linenumber_size());
    let baseline = (height + text_top + d::height()) / 2 - d::descent();
    for (index, row) in rows.iter().enumerate() {
        let top = origin + index as i32 * height;
        if top + height <= y || top >= y + h {
            continue;
        }
        let active = focused && (row.start..=row.end).contains(&caret);
        d::set_draw_color(if active { colors.ink } else { colors.muted });
        let number = (first + index as i32).to_string();
        let edge = x + w - 10 - d::width(&number).ceil() as i32;
        d::draw_text(&number, edge.max(x + 18), top + baseline);
    }
}

fn decorate(
    model: &Model,
    sender: app::Sender<Message>,
    side: usize,
    colors: &Colors,
    pane: &PaneSource,
    selected: Rc<Cell<usize>>,
    page: u64,
) {
    let source = model.data.borrow().source.ids[side];
    let readonly = pane.readonly.clone();
    let input = pane.input.clone();
    let options = pane.options.clone();
    let mut editor = model.editors[side].clone();
    editor.super_handle_first(false);
    let theme = colors.clone();
    let mut click = model.clone();
    let mut wheel = crate::motion::Wheel::default();
    let mut peer_wheel = crate::motion::Wheel::default();
    editor.handle(move |editor, event| {
        if event == Event::MouseWheel && (app::event_dx_value() != 0 || app::is_event_shift()) {
            // A horizontal gesture over the short file can still pan its
            // wider peer. Consume a precise trackpad delta only once.
            let driver = click.horizontal_driver(side);
            let pan = if driver == side {
                &mut wheel
            } else {
                &mut peer_wheel
            };
            if pan.handle(&click.editors[driver], event, click.spacing.get()) {
                click.follow_column(driver);
                return true;
            }
        } else if wheel.handle(editor, event, click.spacing.get()) {
            return true;
        }
        if matches!(event, Event::Focus | Event::Push | Event::KeyDown) {
            selected.set(side);
        }
        if let Some((anchor, keyboard)) = ui::popup::code_context(editor, event) {
            let (x, y) = app::event_coords();
            let pos = if keyboard {
                editor.insert_position()
            } else {
                Buffer::hit(editor, x, y, PositionType::Character)
            };
            // A keyboard menu after scrolling can have a hidden caret.
            // Preserve the viewport's navigation boundary in that case.
            let (caret, top) = editor.position_to_xy(pos);
            let over_text = !keyboard
                || ((editor.y()..editor.y() + editor.h() - 9).contains(&top)
                    && (editor.x() + editor.linenumber_width()..editor.x() + editor.w() - 9)
                        .contains(&caret));
            let mark = if over_text {
                // A secondary click within a parser selection can land on
                // any of its lines, including context between two changes.
                let point = (!keyboard).then_some((x, y));
                click.json_at(side, pos, point).or_else(|| {
                    click.select_line(side, pos);
                    click.underline_at(side, pos, point).map(TransferPart::Text)
                })
            } else {
                None
            };
            // Place the transfer commands below or above the row so that
            // both source and destination stay visible while deciding.
            let anchor = if mark.is_some()
                && let Some(window) = editor.window()
            {
                let height = appearance::row_geometry(editor, click.spacing.get()).0;
                let left = if keyboard { caret } else { x };
                let (top, height) = match mark {
                    Some(TransferPart::JsonValue(token)) => {
                        click.branch_bounds(token, height).unwrap_or((top, height))
                    }
                    _ => (top, height),
                };
                ui::popup::Anchor::Control(
                    window.x_root() + left,
                    window.y_root() + top,
                    196,
                    height,
                )
            } else {
                anchor
            };
            let (items, mut messages): (Vec<_>, Vec<_>) = click.copy_menu(mark).into_iter().unzip();
            ui::popup::code_menu(
                editor,
                (anchor, keyboard),
                &theme,
                readonly.get(),
                items,
                move |index| {
                    if index < messages.len() {
                        sender.send(messages.swap_remove(index));
                    }
                },
                |_, _| false,
            );
            return true;
        }
        #[cfg(target_os = "macos")]
        if click.menu_event(event, side) {
            return true;
        }
        if click.navigation_key(event) {
            return true;
        }
        if event == Event::KeyDown
            && let Some(action) = crate::actions::shortcuts::workbench_shortcut(true)
        {
            sender.send(match action {
                Action::Save | Action::SaveAs | Action::Undo | Action::Redo => {
                    Message::CompareAction(page, source, action)
                }
                _ => Message::Do(action),
            });
            return true;
        }
        if readonly.get() {
            if event == Event::Paste {
                return true;
            }
            if event == Event::KeyDown {
                use fltk::enums::Key;
                let key = app::event_key();
                if matches!(key, Key::Left | Key::Right)
                    && crate::buffer::Buffer::handle_cluster_key(editor, true)
                {
                    return true;
                }
                let primary = if cfg!(target_os = "macos") {
                    app::is_event_command()
                } else {
                    app::is_event_ctrl()
                };
                return !(matches!(
                    key,
                    Key::Left
                        | Key::Right
                        | Key::Up
                        | Key::Down
                        | Key::Home
                        | Key::End
                        | Key::PageUp
                        | Key::PageDown
                ) || primary
                    && [Key::from_char('a'), Key::from_char('c')].contains(&key));
            }
        }
        #[cfg(target_os = "macos")]
        if !readonly.get() && crate::ui::composition::handle(editor, event, None) {
            return true;
        }
        if event == Event::KeyDown
            && !readonly.get()
            && let Some(key) = crate::editor::SmartInput::from_key(options.get())
        {
            if let Err(error) = input.borrow().apply(editor, &key) {
                sender.send(Message::InputNotice(error));
            }
            return true;
        }
        if event == Event::KeyDown && crate::buffer::Buffer::handle_cluster_key(editor, false) {
            return true;
        }
        if let Some(pos) = Buffer::wide_pointer(editor, event) {
            if event == Event::Push {
                click.select_line(side, pos);
            }
            return true;
        }
        if event == Event::Push && app::event_mouse_button() == app::MouseButton::Left {
            let (x, y) = app::event_coords();
            let pos = Buffer::hit(editor, x, y, PositionType::Cursor);
            click.select_line(side, pos);
        }
        false
    });
    let colors = colors.clone();
    let data = model.data.clone();
    let active = model.cursor.clone();
    let words = model.words.clone();
    let spacing = model.spacing.clone();
    let target = pane.input.clone();
    let scroll = model.scroll.clone();
    let confirmation = model.confirmation.clone();
    let mut first_paint = true;
    editor.draw(move |editor| {
        if !editor.has_buffer() {
            return;
        }
        let p = colors.get();
        let content_height = appearance::clean_editor_rails(editor, p.paper);
        let snapshot = data.borrow();
        let hunks = &snapshot.alignment.hunks;
        let first = (editor.get_absolute_top_line_number() - 1).max(0) as usize;
        // FLTK can defer the initial reveal until it has laid out the
        // scrollbars. Record that first painted row before any wheel event.
        // Later paints must leave the previous rows for the link observer.
        if std::mem::take(&mut first_paint) {
            let mut tops = scroll.get();
            tops[side] = first as i32 + 1;
            scroll.set(tops);
        }
        let offset = snapshot.offsets(side);
        let (h, text_top) = appearance::row_geometry(editor, spacing.get());
        let limit = first
            + ((editor.h().max(1) + crate::motion::offset(editor)) as usize)
                .div_ceil(h.max(1) as usize);
        let shades = [change_colors(p, false), change_colors(p, true)];
        // Never use old offsets after an edit or a disk reload, including
        // during the debounce period before the worker starts.
        let current = target
            .try_borrow()
            .is_ok_and(|input| input.matches_revision(editor, snapshot.source.revisions[side]));
        let visible = || {
            snapshot
                .visible_groups(side, first, limit, active.get())
                .map(|g| g.index)
                .take_while(|_| current)
        };
        #[cfg(indexed_binding)]
        Buffer::paint_wide(editor);
        #[cfg(indexed_binding)]
        if snapshot.styles[side].is_empty() {
            for i in visible() {
                if snapshot.anchor_only(i, side) {
                    continue;
                }
                let block = hunks.at(i);
                let range = &block[side];
                for line in range.start.max(first)..range.end.min(limit) {
                    let missing = snapshot.unpaired(i, &block, line - range.start);
                    Buffer::shade_line(editor, line, shades[usize::from(missing)].1);
                }
            }
            if let Ok(input) = target.try_borrow() {
                input.paint_viewport(editor, |base, _, styles| {
                    let length = styles.len();
                    let relative =
                        |line| (offset.at(line) as usize).saturating_sub(base).min(length);
                    for i in visible() {
                        if snapshot.anchor_only(i, side) {
                            continue;
                        }
                        let block = hunks.at(i);
                        let range = &block[side];
                        let start = relative(range.start);
                        let end = relative(range.end);
                        let mid = if snapshot.source.keyed.is_some() {
                            if snapshot.unpaired(i, &block, 0) {
                                start
                            } else {
                                end
                            }
                        } else {
                            relative(range.start + range.len().min(block[1 - side].len()))
                        };
                        mark_styles(&mut styles[start..mid], false);
                        mark_styles(&mut styles[mid..end], true);
                    }
                });
            }
        }
        // Include the margin between FLTK's number column and the text.
        let gutter = editor.linenumber_width() + 3;
        d::push_clip(editor.x(), editor.y(), gutter, content_height);
        d::set_draw_color(p.paper);
        d::draw_rectf(editor.x(), editor.y(), gutter, editor.h());
        let origin = if current && !hunks.is_empty() {
            offset
                .get(first)
                .map(|at| editor.position_to_xy(at as i32).1)
        } else {
            None
        };
        d::set_font(ui::EDITOR_FONT, 14);
        let baseline = (h + text_top + d::height()) / 2 - d::descent();
        for i in visible() {
            let block = hunks.at(i);
            let range = &block[side];
            let anchor = range.is_empty() || snapshot.anchor_only(i, side);
            for line in range.start.max(first)..range.end.max(range.start + 1).min(limit) {
                let missing = snapshot.unpaired(i, &block, line - range.start);
                let (color, paper) = shades[usize::from(missing)];
                let Some(top) = origin else {
                    break;
                };
                let y = top + (line - first) as i32 * h;
                if y + h <= editor.y() || y >= editor.y() + editor.h() {
                    continue;
                }
                if !anchor {
                    d::set_draw_color(paper);
                    d::draw_rectf(editor.x(), y, gutter, h);
                }
                d::set_draw_color(if active.get() == Some(i) {
                    p.accent
                } else {
                    color
                });
                d::draw_rectf(editor.x() + 2, y, 3, h);
                let marker = if anchor {
                    "·"
                } else if !missing {
                    "≠"
                } else if side == 0 {
                    "−"
                } else {
                    "+"
                };
                d::set_draw_color(color);
                d::draw_text(marker, editor.x() + 8, y + baseline);
            }
        }
        draw_line_numbers(editor, p, h, text_top);
        d::pop_clip();
        if current && snapshot.source.keyed.is_none() {
            d::push_clip(
                editor.x() + gutter,
                editor.y(),
                (editor.w() - gutter - 9).max(1),
                content_height,
            );
            for i in visible() {
                let block = hunks.at(i);
                let range = &block[side];
                for line in range.start.max(first)..range.end.min(limit) {
                    let Some(pair) = snapshot.pair(&block, line - range.start, &words) else {
                        continue;
                    };
                    let base = offset.at(line) as usize;
                    for mark in pair[side].marks() {
                        let (x, y) = editor.position_to_xy((base + mark.start) as i32);
                        if y + h <= editor.y() || y >= editor.y() + editor.h() {
                            continue;
                        }
                        let (end, _) = editor.position_to_xy((base + mark.end) as i32);
                        inline::underline(x, end, y + h, shades[0].0, active.get() == Some(i));
                    }
                }
            }
            d::pop_clip();
        }
        if current && !hunks.is_empty() {
            snapshot.overview.draw(
                editor,
                side,
                content_height.min(
                    (offset.len().saturating_sub(1) as i32)
                        .saturating_mul(h)
                        .saturating_add(h / 2),
                ),
                shades.map(|pair| pair.0),
            );
        }
        if let Some((dest, at, began, revision)) = confirmation.get()
            && dest == side
            && target
                .try_borrow()
                .is_ok_and(|input| input.matches_revision(editor, revision))
        {
            overview::receipt(editor, at, began, h, p);
        }
        #[cfg(target_os = "macos")]
        crate::ui::composition::draw(editor, p, text_top);
    });
}

impl Page {
    pub fn comparison(
        id: u64,
        window: &Window,
        colors: &Colors,
        sender: app::Sender<Message>,
        data: PreparedComparison,
        panes: [PaneSource; 2],
        preferences: &SettingsState,
    ) -> Self {
        let size = preferences.size.get();
        let (mut group, mut paper) = start(window);
        surface(&mut paper, colors);
        let mut bar = ui::panel(colors, false, false);
        let mut total = ui::label("");
        total.set_tooltip("≠ Changed pairs · ± Lines present on only one side");
        let mut previous = button(
            "Previous change",
            Some(Control::Up),
            ButtonLook::Quiet,
            colors,
        );
        let mut next = button(
            "Next change",
            Some(Control::Down),
            ButtonLook::Quiet,
            colors,
        );
        let position = toolbar::live_label(colors, false);
        let mut mode = picker(MODES.iter().map(|&(label, _)| label), MODES, colors);
        let mut key_bar = ui::panel(colors, true, false);
        let mut borders = std::array::from_fn::<_, 3, _>(|_| Frame::new(0, 0, 0, 0, None));
        let mut fields = std::array::from_fn::<_, 3, _>(|i| {
            let mut input = ui::input();
            ui::input_border(&mut borders[i], &input, colors);
            ui::input_hint(
                &mut input,
                ["Root", "e.g. id", "e.g. date"][i],
                false,
                colors,
            );
            input.set_tooltip(
                [
                    "Path to an array, e.g. /data/orders. Leave blank for a root array.",
                    "Unique string or number in each record",
                    "Comma-separated fields ignored in matched records",
                ][i],
            );
            input.set_trigger(fltk::enums::CallbackTrigger::Changed);

            input
        });
        let mut captions = ["Array", "Key", "Ignore"].map(|name| themed_label(name, colors));
        let mut rules = action(
            "Rules",
            Some(Control::Commands),
            ButtonLook::Quiet,
            colors,
            sender,
            Action::Rules,
        );
        rules.set_tooltip("Save or apply comparison rules");
        let mut detail = toolbar::live_label(colors, true);
        detail.set_align(Align::Left | Align::Inside | Align::Clip);
        detail.set_tooltip("Selected record and field");
        if let Some(options) = &data.source.keyed {
            mode.set_value(match options.delimiter {
                Some(b',') => 3,
                Some(_) => 4,
                None => 2,
            });
            fields[0].set_value(&options.path);
            fields[1].set_value(&options.key);
            fields[2].set_value(&options.ignore);
        } else {
            fields[1].set_value("id");
        }

        let mut whitespace = appearance::adaptive_button(
            "Ignore whitespace",
            Some(Control::Checkbox),
            Some(Control::Whitespace),
            ButtonLook::Quiet,
            colors,
        );
        whitespace.set_type(fltk::button::ButtonType::Toggle);
        whitespace.set_value(data.source.ignore);
        let close = action(
            "Close comparison",
            Some(Control::Close),
            ButtonLook::Quiet,
            colors,
            sender,
            Action::Close,
        );
        let mut grid = unified::Grid::new();
        let mut horizontal = Scrollbar::new(0, 0, 0, 0, None);
        horizontal.set_type(ScrollbarType::Horizontal);
        horizontal.set_step(1., 1);
        horizontal.set_tooltip("Scroll comparison horizontally");
        horizontal.hide();
        let mut scroll_grid = grid.clone();
        horizontal.set_callback(move |_| scroll_grid.body.redraw());
        let revisions = data.source.revisions;
        let selection = Rc::new(Cell::new(1));
        let model = Model {
            page: id,
            sender,
            readonly: panes.each_ref().map(|pane| pane.readonly.clone()),
            data: Rc::new(RefCell::new(data)),
            cursor: Rc::new(Cell::new(None)),
            gap: Rc::default(),
            inputs: panes.each_ref().map(|pane| pane.input.clone()),
            inline: Rc::default(),
            words: Rc::default(),
            json: Rc::default(),
            horizontal: horizontal.clone(),
            whitespace: whitespace.clone(),
            side: selection.clone(),
            carets: Rc::default(),
            scroll: Rc::new(Cell::new([1, 1])),
            columns: Rc::default(),
            insets: Rc::default(),
            position: position.clone(),
            detail: detail.clone(),
            editors: panes.each_ref().map(|source| pane(source, size, colors)),
            // FLTK paints siblings in creation order. The arrow strip reads
            // the newly painted scroll offset and row positions of the panes.
            confirmation: Rc::default(),
            transfer: Frame::new(0, 0, 0, 0, None),
            spacing: preferences.spacing.clone(),
            grid: grid.clone(),
        };
        let header_info: [Rc<HeaderInfo>; 2] = Default::default();
        let left = comparison_header(0, colors, &panes[0], &model, header_info[0].clone());
        let right = comparison_header(1, colors, &panes[1], &model, header_info[1].clone());
        for (side, pane) in panes.iter().enumerate() {
            decorate(&model, sender, side, colors, pane, selection.clone(), id);
        }
        let mut save_buttons = [Control::Save, Control::Save]
            .map(|icon| button("", Some(icon), ButtonLook::Quiet, colors));
        for (side, save) in save_buttons.iter_mut().enumerate() {
            let selection = selection.clone();
            let source = model.data.borrow().source.ids[side];
            save.set_callback(move |_| {
                selection.set(side);
                sender.send(Message::CompareAction(id, source, Action::Save));
            });
            if panes[side].readonly.get() {
                save.deactivate();
            }
        }
        let transfer = transfer::hunk_controls(&model, colors);
        let sizing = ui::pane_size::Sizing::new(sender, Some(id), transfer::WIDTH);
        let grip = sizing.grip(colors);
        let mut combined = ui::label("Combined changes");
        let theme = colors.clone();
        let names = [left.clone(), right.clone()];
        let differences = header_info.clone();
        combined.super_draw(false);
        combined.draw(move |bar| {
            let p = theme.get();
            let (x, y, w, h) = (bar.x(), bar.y(), bar.w(), bar.h());
            d::push_clip(x, y, w, h);
            d::set_draw_color(p.chrome);
            d::draw_rectf(x, y, w, h);
            d::set_draw_color(p.line);
            d::draw_rectf(x, y + h - 1, w, 1);
            Control::Compare.draw(
                (x + 18, y + h / 2),
                crate::icons::Size::Compact,
                p.theme,
                p.muted,
                false,
            );
            d::set_font(Font::HelveticaBold, 13);
            let display = ui::titles::combined(
                [&names[0].label(), &names[1].label()],
                differences.each_ref().map(|v| v.hint.get()),
                (w - 122).max(1),
                d::width,
            );
            text(
                &display,
                (x + 32, y, (w - 122).max(1), h),
                Font::HelveticaBold,
                13,
                p.ink,
            );
            text(
                "Read-only",
                (x + w - 78, y, 74, h),
                Font::Helvetica,
                12,
                p.muted,
            );
            d::pop_clip();
        });
        combined.hide();
        let mut rescan = button("Rescan", Some(Control::Reload), ButtonLook::Quiet, colors);
        rescan.set_callback(move |_| sender.send(Message::Rescan(id)));
        let mut swap = button(
            "Swap sides",
            Some(Control::Compare),
            ButtonLook::Quiet,
            colors,
        );
        swap.set_callback(move |_| sender.send(Message::SwapSides(id)));
        let styles = std::array::from_fn(|_| Rc::new(Buffer::new("", false)));
        let style_buffers = styles.clone();
        let mut toolbar = toolbar::Toolbar {
            history: Rc::default(),
            bar: bar.clone(),
            total: total.clone(),
            dividers: std::array::from_fn(|_| toolbar::divider(colors)),
            position: position.clone(),
            mode: mode.clone(),
            whitespace: whitespace.clone(),
            previous: previous.clone(),
            next: next.clone(),
            swap,
            rescan,
            close,
        };
        let swapping = model.data.borrow().source.page.is_some();
        let mut view = CompareView {
            timeline: None,
            swap: None,
            first_layout: !swapping,
            styles,
            model: model.clone(),
            headers: [left.clone(), right.clone()],
            header_info,
            combined: combined.clone(),
            shown_side: selection.get(),
            saves: save_buttons.clone(),
            panes,
            selected: selection,
            whitespace: whitespace.clone(),
            mode: mode.clone(),
            fields: fields.clone(),
            toolbar: toolbar.clone(),
            sizing,
            grip: grip.clone(),
            transfer: transfer.clone(),
            observed: revisions,
            rejected: None,
            last_edit: None,
            timer: false,
            pending: false,
            rescanning: false,
            copied_value: Cell::default(),
            search_hit: Rc::default(),
        };
        view.update_shortcuts();
        view.present(0, !swapping);
        let counts = model.data.clone();
        let theme = colors.clone();
        total.super_draw(false);
        total.draw(move |frame| {
            let data = counts.borrow();
            if data.source.keyed.is_some() && data.records.is_err() {
                let label = "Check key";
                text(
                    label,
                    (frame.x(), frame.y(), frame.w(), frame.h()),
                    Font::Helvetica,
                    13,
                    theme.get().ink,
                );
            } else {
                diff_count_badges(frame, &data.alignment, theme.get());
            }
        });
        grid.bind(&model, &horizontal, view.search_hit.clone(), colors);
        let mut navigation = model.clone();
        group.super_handle_first(false);
        group.handle(move |_, event| navigation.navigation_key(event));
        for (control, forward) in [(&mut previous, false), (&mut next, true)] {
            let mut navigation = model.clone();
            control.set_callback(move |_| navigation.navigate(forward));
        }
        whitespace.set_callback(move |_| sender.send(Message::Rediff(id)));
        let mut dual_widgets = [left, right, transfer, grip];
        let mut layout = model.clone();
        let mut unified = combined.clone();
        let mut parent = group.clone();
        let mut mode_saves = save_buttons.clone();
        let mut selected_layout = mode.value();
        mode.set_callback(move |choice| {
            // This last menu entry opens a picker without changing the
            // layout, selection, scroll position or active comparison.
            if choice.value() == SUGGEST_KEYS {
                choice.set_value(selected_layout);
                sender.send(Message::SuggestKeys(id));
                return;
            }
            // Hiding the old layout clears FLTK focus. Follow the active
            // document only if the user was working inside the layout.
            let follow = (choice.value() == 1) != (selected_layout == 1)
                && (choice.has_focus()
                    || layout.grid.body.has_focus()
                    || layout.editors.iter().any(|editor| editor.has_focus()));
            // FLTK may focus the other pane briefly while its sibling is
            // hidden. Keep the document identity from before that transition.
            let returning_to = layout.side.get();
            let leaving_unified = selected_layout == 1 && choice.value() == 0;
            selected_layout = choice.value();
            let dual = choice.value() != 1;
            sender.send(Message::Rediff(id));
            for save in &mut mode_saves {
                if dual {
                    save.show();
                } else {
                    save.hide();
                }
            }
            for widget in &mut dual_widgets {
                if dual {
                    widget.show();
                } else {
                    widget.hide();
                }
            }
            for editor in &mut layout.editors {
                if dual {
                    editor.show();
                } else {
                    editor.hide();
                }
            }
            if dual {
                if leaving_unified && layout.grid.panes_need_sync() {
                    layout.restore_source_rows();
                }
                layout.grid.hide();
                layout.horizontal.hide();
                layout.horizontal.set_value(0.);
                unified.hide();
            } else {
                unified.show();
                layout.open_unified(returning_to);
                layout.grid.link_panes(true);
            }
            layout.side.set(returning_to);
            if follow {
                if dual {
                    let _ = layout.editors[returning_to].take_focus();
                } else {
                    let _ = layout.grid.body.take_focus();
                }
            }
            parent.redraw();
        });
        let has_styles = [Cell::new(false), Cell::new(false)];
        let mut editors = model.editors;
        let layout_colors = colors.clone();
        end(window, &mut group);
        Self {
            group,
            icon: PaletteIcon::Control(Control::Compare),
            git: None,
            json_pad: None,
            utility: None,
            comparison: Some(view),
            hex: None,
            visual_choice: Some(mode.clone()),
            layout: Box::new(move |x, y, w, h| {
                paper.resize(x, y, w, h);
                bar.resize(x, y, w, 40);
                toolbar.place(&model.data.borrow());
                let by_key = mode.value() >= 2;
                let mut extra = 0;
                if by_key {
                    let row = toolbar::KeyRow::fit(w, mode.value() == 2);
                    extra = row.height;
                    key_bar.show();
                    key_bar.resize(x, y + 40, w, row.height);
                    let mut start = x + 12;
                    let span = row.field;
                    for i in 0..3 {
                        if i == 0 && mode.value() > 2 {
                            captions[i].hide();
                            borders[i].hide();
                            fields[i].hide();
                            continue;
                        }
                        let label_width = toolbar::KeyRow::CAPTIONS[i];
                        captions[i].show();
                        captions[i].resize(start, y + 47, label_width, 28);
                        start += label_width;
                        borders[i].show();
                        borders[i].resize(start, y + 47, span, 28);
                        fields[i].show();
                        fields[i].resize(start + 7, y + 50, span - 14, 22);
                        ui::apply_input_theme(&mut fields[i], layout_colors.get());
                        start += span + 14;
                    }
                    rules.show();
                    rules.resize(start, y + 47, row.rules, 28);
                    start += row.rules + 8;
                    detail.show();
                    if row.detail_below {
                        detail.resize(x + 12, y + 78, w - 24, 24);
                    } else {
                        detail.resize(start, y + 46, (x + w - start - 12).max(1), 30);
                    }
                } else {
                    rules.hide();
                    key_bar.hide();
                    detail.hide();
                    for i in 0..3 {
                        captions[i].hide();
                        fields[i].hide();
                        borders[i].hide();
                    }
                }
                let p = layout_colors.get();
                let y = y + extra;
                let h = h - extra;
                for side in 0..2 {
                    let editor = &mut editors[side];
                    apply_pane(editor, p);
                    let spacing = model.spacing.get();
                    if cfg!(indexed_binding)
                        || style_buffers[side].len() > 0
                        || has_styles[side].get()
                        || spacing > 0
                    {
                        has_styles[side].set(true);
                        let mut entries =
                            p.spaced_editor_styles(ui::EDITOR_FONT, editor.text_size(), spacing);
                        let (changed, missing) =
                            (change_colors(p, false).1, change_colors(p, true).1);
                        for idx in 0..8 {
                            let mut extra = entries[CHANGED as usize + idx];
                            entries[CHANGED as usize + idx].bgcolor = changed;
                            extra.bgcolor = missing;
                            entries.insert(UNPAIRED as usize + idx, extra);
                        }
                        style_buffers[side].attach_styles(editor, &entries);
                    }
                }
                combined.resize(x, y + 40, w, 32);
                grid.body.set_color(p.paper);
                grid.body.resize(x, y + 72, w - 9, h - 82);
                grid.vertical.resize(x + w - 9, y + 72, 9, h - 82);
                horizontal.resize(x + 5, y + h - 10, (w - 10).max(1), 9);
                appearance::scrollbars([horizontal.clone(), grid.vertical.clone()], p.paper, p);
                if mode.value() == 1 {
                    grid.fit(
                        &mut horizontal,
                        &model.data.borrow(),
                        editors[0].text_size(),
                        model.spacing.get(),
                    );
                }
            }),
        }
    }
}

#[cfg(test)]
fn hunk_edit(
    sources: [&str; 2],
    hunk: &[std::ops::Range<usize>; 2],
    side: usize,
) -> Option<(std::ops::Range<i32>, String)> {
    let ranges = std::array::from_fn::<_, 2, _>(|i| {
        let lines = &hunk[i];
        let mut offsets = sources[i].split_inclusive('\n').scan(0, |sum, line| {
            *sum += line.len();
            Some(*sum)
        });
        let start = if lines.start == 0 {
            0
        } else {
            offsets.nth(lines.start - 1)?
        };
        let end = if lines.is_empty() {
            start
        } else {
            offsets.nth(lines.len() - 1)?
        };
        Some(start..end)
    });
    let dest = ranges[side].clone()?;
    Some((
        dest.start as i32..dest.end as i32,
        sources[1 - side][ranges[1 - side].clone()?].to_owned(),
    ))
}

#[cfg(test)]
mod comparison_tests {
    use super::{align, align_stream, hunk_edit};

    #[test]
    fn changed_pairs_and_one_sided_lines_follow_content_in_both_directions() {
        for reverse in [false, true] {
            let mut pair = ["one\nold\nend\n", "one\nnew\nextra\nend\n"];
            if reverse {
                pair.swap(0, 1);
            }
            let diff = super::Comparison {
                revisions: [1, 1],
                ids: [1, 2],
                ignore: false,
                page: None,
                keyed: None,
                original: "a.txt".into(),
                modified: "b.txt".into(),
                before: pair[0].to_owned().into(),
                after: pair[1].to_owned().into(),
            }
            .prepare_checked()
            .unwrap();
            assert_eq!((diff.alignment.paired, diff.alignment.unpaired()), (1, 1));
            let block = diff.alignment.hunks.at(0);
            assert!(!diff.unpaired(0, &block, 0));
            assert!(diff.unpaired(0, &block, 1));
            for (text, colors) in pair.iter().zip(diff.styles) {
                let expected = text.lines().flat_map(|line| {
                    let offset = match line {
                        "old" | "new" => super::CHANGED,
                        "extra" => super::UNPAIRED,
                        _ => 0,
                    };
                    std::iter::repeat_n(crate::syntax::NORMAL + offset, line.len() + 1)
                });
                assert!(colors.bytes().eq(expected));
            }
        }
    }

    #[test]
    fn refreshing_reuses_plain_colors_without_carrying_old_changes_into_new_rows() {
        let text = "fn price() {\n    let fee = 1;\n}\n";
        let mut source = super::Comparison {
            revisions: [1, 1],
            ids: [1, 2],
            ignore: false,
            page: None,
            keyed: None,
            original: "left.rs".into(),
            modified: "right.rs".into(),
            before: text.to_owned().into(),
            after: text.replace("1;", "2;").into(),
        };
        let diff = source.clone().prepare_checked().unwrap();
        let plain = crate::syntax::Highlighter::default().compute(0, "Rust", text.to_owned());
        assert_ne!(diff.styles[0].as_bytes(), &plain);
        source.after = text.to_owned().into();
        source.revisions[1] += 1;
        let same = source.clone().prepare_checked().unwrap();
        assert_eq!(same.styles[0].as_bytes(), &plain);
        assert_eq!(same.styles[0], same.styles[1]);
        source.original = "left.txt".into();
        let renamed = source.prepare_checked().unwrap();
        assert_eq!(
            renamed.styles[0].as_bytes(),
            vec![crate::syntax::NORMAL; text.len()]
        );
        assert_eq!(renamed.styles[1].as_bytes(), &plain);
    }

    #[test]
    fn unified_search_maps_insertions_deletions_and_replacements_to_their_actual_rows() {
        let diff = super::Comparison {
            revisions: [1, 1],
            ids: [1, 2],
            ignore: false,
            page: None,
            keyed: None,
            original: "original".into(),
            modified: "edited".into(),
            before: String::from("A\nB\n東京\nC\nold\nD\nE\nF").into(),
            after: String::from("new\nA\nB\nC\nनमस्ते\nchanged\nD\nE\nF\nend").into(),
        }
        .prepare_checked()
        .unwrap();
        for (side, text) in [&diff.source.before, &diff.source.after]
            .into_iter()
            .enumerate()
        {
            for (i, expected) in text.flat().unwrap().lines().enumerate() {
                let idx = diff.alignment.unified_row(side, i);
                let row = diff.line(idx).expect("valid unified row");
                assert_eq!([row.old, row.new][side], Some(i + 1));
                assert_eq!(row.text, expected);
            }
        }
    }

    #[test]
    fn last_change_tracks_the_caret_and_respects_final_line_breaks() {
        for tail in ["", "\n"] {
            let snapshot = super::Comparison {
                revisions: [1, 1],
                ids: [1, 2],
                ignore: false,
                page: None,
                keyed: None,
                original: "left.txt".into(),
                modified: "right.txt".into(),
                before: format!("a\nkeep\n東京{tail}").into(),
                after: format!("b\nkeep\nदिल्ली{tail}").into(),
            }
            .prepare_checked()
            .unwrap();
            for (side, text) in [&snapshot.source.before, &snapshot.source.after]
                .into_iter()
                .enumerate()
            {
                assert_eq!(snapshot.change_at(side, 0), Some(0));
                assert_eq!(snapshot.change_at(side, 3), None);
                assert_eq!(snapshot.change_at(side, 7), Some(1));
                assert_eq!(
                    snapshot.change_at(side, text.len() as i32),
                    tail.is_empty().then_some(1)
                );
            }
        }
    }

    #[test]
    fn navigation_uses_the_caret_side_and_clipped_changes_do_not_steal_the_top_row() {
        let left = "start\nold\nkeep\nunchanged\nold two\ntail\n";
        let right = "start\nnew\nmore\nmore again\nkeep\nunchanged\nnew two\ntail\n";
        let snapshot = super::Comparison {
            revisions: [1, 1],
            ids: [1, 2],
            ignore: false,
            page: None,
            keyed: None,
            original: "a.txt".into(),
            modified: "b.txt".into(),
            before: left.to_owned().into(),
            after: right.to_owned().into(),
        }
        .prepare_checked()
        .unwrap();
        for (side, text) in [left, right].iter().enumerate() {
            let keep = text.find("keep").unwrap() as i32;
            assert_eq!(snapshot.change_at(side, keep), None);
            assert_eq!(snapshot.adjacent(side, keep, false), 0);
            assert_eq!(snapshot.adjacent(side, keep, true), 1);
            assert_eq!(snapshot.adjacent(side, 0, false), 1);
            assert_eq!(snapshot.adjacent(side, text.len() as i32, true), 0);
            let top = snapshot.source_line(side, keep).0;
            assert_eq!(
                snapshot
                    .visible_changes(side, top, top + 6)
                    .collect::<Vec<_>>(),
                [1]
            );
            assert_eq!(
                snapshot
                    .visible_changes(side, top - 1, top)
                    .collect::<Vec<_>>(),
                [0]
            );
        }
    }

    #[test]
    fn visible_keyed_changes_follow_each_file_order_after_reordering() {
        let mut before = String::from("id,value\n");
        let mut after = before.clone();
        for index in 0..10_000 {
            before.push_str(&format!("{index},red\n"));
            after.push_str(&format!("{},blue\n", 9_999 - index));
        }
        let snapshot = super::Comparison {
            revisions: [0, 0],
            ids: [1, 2],
            ignore: false,
            page: None,
            original: "first.csv".into(),
            modified: "second.csv".into(),
            before: before.into(),
            after: after.into(),
            keyed: Some(super::keyed::Options {
                path: String::new(),
                key: "id".into(),
                ignore: String::new(),
                delimiter: Some(b','),
            }),
        }
        .prepare_checked()
        .unwrap();
        assert_eq!(snapshot.alignment.hunks.len(), 10_000);
        for side in 0..2 {
            let visible: Vec<_> = snapshot
                .visible_changes(side, 3_900, 3_924)
                .map(|index| {
                    let range = &snapshot.alignment.hunks.at(index);
                    (range[side].start, range[1 - side].start)
                })
                .collect();
            assert!(visible.len() <= 26);
            for line in 3_900..=3_924 {
                assert!(visible.contains(&(line, 10_001 - line)));
            }
        }
    }

    #[test]
    fn sparse_million_line_changes_are_separately_transferable() {
        let row = "record,unchanged\n";
        let segment = row.repeat(520_000);
        let a = format!("old\n{segment}baseline\n{segment}tail\n");
        let b = format!("new\n{segment}extra\nbaseline\n{segment}end\n");
        let offsets: [Vec<u32>; 2] = [&a, &b].map(|text| {
            std::iter::once(0u32)
                .chain(memchr::memchr_iter(b'\n', text.as_bytes()).map(|i| i as u32 + 1))
                .collect()
        });
        let pair = [
            super::Source::from(a.clone()),
            super::Source::from(b.clone()),
        ];
        for side in &pair {
            side.prepare().unwrap();
        }
        let changes = align(
            [&pair[0], &pair[1]],
            false,
            &pair.each_ref().map(super::Source::offsets),
        );
        assert_eq!(changes.hunks.len(), 3);
        assert_eq!(changes.hunks.at(1), [520001..520001, 520001..520002]);
        let mut result = a.clone();
        for diff in changes.hunks.iter().rev() {
            let [left, right] = std::array::from_fn(|side| {
                let region = &diff[side];
                offsets[side][region.start] as usize..offsets[side][region.end] as usize
            });
            result.replace_range(left, &b[right]);
        }
        assert_eq!(result, b);
    }
    #[test]
    fn large_alignment_can_reconstruct_either_side() {
        for (a, b) in [
            ("a\nb\n", "c\nb\n"),
            ("", "x"),
            ("a\n1\na\n", "a\n1\n1\na\n"),
            ("a\n", "a"),
            ("x\na\n", "x\nb\na\n"),
            ("x\nspace here\n", "y\nspacehere\n"),
        ] {
            let offsets: [Vec<u32>; 2] = [a, b].map(|s| {
                std::iter::once(0)
                    .chain(s.split_inclusive('\n').scan(0u32, |total, line| {
                        *total += line.len() as u32;
                        Some(*total)
                    }))
                    .collect()
            });
            let mut copy = a.to_string();
            let mut patches = Vec::new();
            let pair = [a, b].map(|s| super::Source::from(s.to_owned()));
            for side in &pair {
                side.prepare().unwrap();
            }
            align_stream(
                [&pair[0], &pair[1]],
                false,
                &pair.each_ref().map(super::Source::offsets),
                |x, y| patches.push((x, y)),
            );
            for (x, y) in patches.into_iter().rev() {
                copy.replace_range(
                    offsets[0][x.start] as usize..offsets[0][x.end] as usize,
                    &b[offsets[1][y.start] as usize..offsets[1][y.end] as usize],
                );
            }
            assert_eq!(copy, b)
        }
    }

    #[test]
    fn large_alignment_resynchronizes_across_block_boundaries() {
        let text = (0..4096)
            .map(|i| format!("東京\t{i}\n"))
            .collect::<String>();
        let changed = text
            .replacen("東京\t512\n", "追加\n東京\t512\n", 1)
            .replacen("東京\t2047\n", "", 1)
            .replacen("東京\t3072\n", "東 京 3072\n", 1);
        for (a, b) in [(&text, &changed), (&changed, &text)] {
            let sources = [a, b].map(|s| super::Source::from(s.clone()));
            for side in &sources {
                side.prepare().unwrap();
            }
            let offsets = sources.each_ref().map(super::Source::offsets);
            for ignore in [false, true] {
                let mut patches = Vec::new();
                align_stream([&sources[0], &sources[1]], ignore, &offsets, |x, y| {
                    patches.push((x, y))
                });
                assert_eq!(patches.len(), if ignore { 2 } else { 3 });
                let mut copy = a.clone();
                for (x, y) in patches.into_iter().rev() {
                    copy.replace_range(
                        offsets[0].at(x.start) as usize..offsets[0].at(x.end) as usize,
                        &b[offsets[1].at(y.start) as usize..offsets[1].at(y.end) as usize],
                    );
                }
                if ignore {
                    let canonical = |s: &str| s.replace([' ', '\t'], "");
                    assert_eq!(canonical(&copy), canonical(b));
                } else {
                    assert_eq!(&copy, b);
                }
            }
        }
    }

    #[test]
    fn copy_insert_delete_and_replace_preserve_surrounding_text() {
        for (a, b, change) in [
            ("", "雪", [0..0, 0..1]),
            ("héllo\nworld\n", "héllo\n", [1..2, 1..1]),
            ("a\nb", "a\nc\nd", [1..2, 1..3]),
            ("a\nb\nc", "a\nβ\nc", [1..2, 1..2]),
            ("a\n", "a", [0..1, 0..1]),
        ] {
            for side in 0..2 {
                let (range, text) = hunk_edit([a, b], &change, side).unwrap();
                let mut target = [a, b][side].to_owned();
                target.replace_range(range.start as usize..range.end as usize, &text);
                assert_eq!(target, [a, b][1 - side]);
            }
        }
    }
}
