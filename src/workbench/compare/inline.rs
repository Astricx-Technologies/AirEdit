//! Locate changed words on corresponding rows of a replacement. Keep byte
//! positions, never a second per-character style buffer or a copy per hunk.
use super::*;
use unicode_segmentation::UnicodeSegmentation;

// Byte positions fit in u16 even when one character spans several bytes.
const MAX_MARKS: usize = 8;
const _: () = assert!(source::PREVIEW_BYTES <= u16::MAX as usize);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Span {
    pub line: usize,
    parts: [(u16, u16); MAX_MARKS],
    count: usize,
}

impl Span {
    fn push(&mut self, range: Range<usize>) {
        self.parts[self.count] = (range.start as u16, range.end as u16);
        self.count += 1;
    }

    pub(super) fn from(&self) -> usize {
        self.parts[0].0 as usize
    }

    pub(super) fn marks(&self) -> impl Iterator<Item = Range<usize>> {
        self.parts[..self.count]
            .iter()
            .map(|&(a, b)| a as usize..b as usize)
    }
}

// The UI owns these slots. The generation invalidates all offsets after a
// rediff or swap. Both editors and Unified reuse the same row comparison.
// Keep a small power-of-two window even for millions of changed records.
const SLOTS: usize = 128;
struct Entry {
    generation: u64,
    left: usize,
    pair: Option<[Span; 2]>,
}

#[derive(Default)]
pub(super) struct Cache {
    rows: RefCell<Vec<Option<Entry>>>,
}

impl PreparedComparison {
    pub(super) fn inline(&self, index: usize, cache: &Cache) -> Option<[Span; 2]> {
        self.pair(&self.alignment.hunks.get(index)?, 0, cache)
    }

    pub(super) fn pair(
        &self,
        block: &[Range<usize>; 2],
        offset: usize,
        cache: &Cache,
    ) -> Option<[Span; 2]> {
        // Never invent a partner for inserted rows or reordered keyed records.
        if self.source.keyed.is_some()
            || block[0].len() != block[1].len()
            || offset >= block[0].len()
        {
            return None;
        }
        let lines = block.each_ref().map(|side| side.start + offset);
        let left = lines[0];
        let mut rows = cache.rows.borrow_mut();
        let slot = left % SLOTS;
        if let Some(Some(entry)) = rows.get(slot)
            && entry.generation == self.generation
            && entry.left == left
        {
            return entry.pair;
        }
        let pair = self.row_changes(lines);
        if rows.len() <= slot {
            rows.resize_with((slot + 1).next_power_of_two(), || None);
        }
        rows[slot] = Some(Entry {
            generation: self.generation,
            left,
            pair,
        });
        pair
    }

    fn row_changes(&self, lines: [usize; 2]) -> Option<[Span; 2]> {
        let ranges = [0, 1].map(|side| {
            let n = self.offsets(side);
            n.at(lines[side]) as usize..n.at(lines[side] + 1) as usize
        });
        // Bound synchronous navigation to the same length as Unified's preview.
        if ranges.iter().any(|r| r.len() > source::PREVIEW_BYTES) {
            return None;
        }
        let [a, b] = ranges;
        let left = self.source.before.slice(a);
        let right = self.source.after.slice(b);
        let pair = [&*left, &*right].map(|s| s.trim_end_matches(['\n', '\r']));
        highlights(pair, lines, self.source.ignore)
    }

    pub(super) fn prefix(&self, side: usize, span: Span) -> std::borrow::Cow<'_, str> {
        let start = self.offsets(side).at(span.line) as usize;
        [&self.source.before, &self.source.after][side].slice(start..start + span.from())
    }
}

impl Model {
    pub(super) fn underline_at(
        &self,
        side: usize,
        position: i32,
        point: Option<(i32, i32)>,
    ) -> Option<Underline> {
        if !self.inputs_current() {
            return None;
        }
        let data = self.data.borrow();
        let block = data.alignment.hunks.get(self.cursor.get()?)?;
        let (line, byte) = data.source_line(side, position);
        let row = line.checked_sub(block[side].start)?;
        let pair = data.pair(&block, row, &self.words)?;
        let begin = data.offsets(side).at(line) as usize;
        let editor = &self.editors[side];
        let part = pair[side].marks().position(|range| {
            if let Some((x, y)) = point {
                // FLTK clamps clicks in the gutter and trailing blank area to
                // the nearest byte. Require a hit on the actual underlined run.
                let (left, top) = editor.position_to_xy((begin + range.start) as i32);
                let (right, _) = editor.position_to_xy((begin + range.end) as i32);
                let height = appearance::row_geometry(editor, self.spacing.get()).0;
                x >= editor.x() + editor.linenumber_width() + 3
                    && (left..right.max(left + 3)).contains(&x)
                    && (top..top + height).contains(&y)
            } else {
                let col = byte.saturating_sub(begin);
                range.contains(&col) || (range.is_empty() && range.start == col)
            }
        })?;
        Some(Underline { row, part })
    }
}

fn highlights(text: [&str; 2], lines: [usize; 2], ignore: bool) -> Option<[Span; 2]> {
    let outer = changed(text, ignore);
    if outer.iter().all(Range::is_empty) {
        return None;
    }
    let mut spans = lines.map(|line| Span {
        line,
        ..Default::default()
    });
    // A line can contain several changed values. Match just the middle,
    // then trim each replacement down to its own changed characters.
    if let Some(parts) = word_changes(text, &outer, ignore, spans) {
        return Some(parts);
    }
    if (0..2).all(|i| outer[i].len() == text[i].len()) {
        return None;
    }
    for (span, range) in spans.iter_mut().zip(outer) {
        span.push(range);
    }
    Some(spans)
}

fn word_changes(
    text: [&str; 2],
    outer: &[Range<usize>; 2],
    ignore: bool,
    mut spans: [Span; 2],
) -> Option<[Span; 2]> {
    use similar::{Algorithm, DiffTag};
    // This only runs on a cache miss for a visible row. Bound the
    // synchronous diff even on long minified files and dense change sets.
    const TOKENS: usize = 64;
    if outer.iter().any(|r| r.is_empty() || r.len() > 2048) {
        return None;
    }
    let words = [0, 1].map(|i| {
        text[i][outer[i].clone()]
            .split_word_bounds()
            .take(TOKENS + 1)
            .collect::<Vec<_>>()
    });
    if words.iter().any(|s| s.len() > TOKENS || s.len() < 2) {
        return None;
    }
    let mut offset = outer.each_ref().map(|r| r.start);
    let mut shared = false;
    for op in similar::capture_diff_slices(Algorithm::Myers, &words[0], &words[1]) {
        let portions = [&words[0][op.old_range()], &words[1][op.new_range()]];
        let start = offset;
        for i in 0..2 {
            offset[i] += portions[i].iter().map(|s| s.len()).sum::<usize>();
        }
        if op.tag() == DiffTag::Equal {
            // A tab or a run of spaces can be the only common separator
            // between changed numeric columns in a fixed-width file.
            shared |= portions[0].iter().any(|s| *s != " ");
            continue;
        }
        let pair = [0, 1].map(|i| &text[i][start[i]..offset[i]]);
        let ranges = changed(pair, ignore);
        if ranges.iter().all(Range::is_empty) {
            continue;
        }
        if spans[0].count == MAX_MARKS {
            return None;
        }
        for i in 0..2 {
            spans[i].push(start[i] + ranges[i].start..start[i] + ranges[i].end);
        }
    }
    if !shared || spans[0].count < 2 {
        return None;
    }
    // Token boundaries from a word diff must also be valid boundaries
    // in the original run of graphemes, including joined emoji.
    for i in 0..2 {
        let middle = &text[i][outer[i].clone()];
        if middle.is_ascii() {
            continue;
        }
        let mut boundaries = middle
            .grapheme_indices(true)
            .map(|(at, _)| outer[i].start + at)
            .chain(std::iter::once(outer[i].end))
            .peekable();
        for edge in spans[i].marks().flat_map(|r| [r.start, r.end]) {
            while boundaries.next_if(|&at| at < edge).is_some() {}
            if boundaries.peek() != Some(&edge) {
                return None;
            }
        }
    }
    Some(spans)
}

fn changed(lines: [&str; 2], ignore: bool) -> [Range<usize>; 2] {
    if !ignore && lines.iter().all(|s| s.is_ascii()) {
        let (head, tail) = crate::syntax::unchanged_edges(lines[0].as_bytes(), lines[1].as_bytes());
        return lines.map(|s| head..s.len() - tail);
    }
    // A common byte prefix can stop in the middle of a composed character.
    // Keep both endpoints in the original strings, even with spaces ignored.
    let significant = |(_, s): &(usize, &str)| !ignore || !s.trim().is_empty();
    let [a, b] = lines.map(|s| s.grapheme_indices(true).filter(significant));
    let mut from = [0; 2];
    for ((i, x), (j, y)) in a.zip(b) {
        if x != y {
            break;
        }
        from = [i + x.len(), j + y.len()];
    }
    let [a, b] = [0, 1].map(|i| {
        lines[i][from[i]..]
            .grapheme_indices(true)
            .rev()
            .filter(significant)
    });
    let mut to = lines.map(str::len);
    for ((i, x), (j, y)) in a.zip(b) {
        if x != y {
            break;
        }
        to = [from[0] + i, from[1] + j];
    }
    [0, 1].map(|i| {
        let middle = &lines[i][from[i]..to[i]];
        if !ignore {
            return from[i]..to[i];
        }
        let mut visible = middle.grapheme_indices(true).filter(significant);
        let Some(first) = visible.next() else {
            return to[i]..to[i];
        };
        let last = visible.next_back().unwrap_or(first);
        from[i] + first.0..from[i] + last.0 + last.1.len()
    })
}

// Prefer the beginning of a nearby field over cutting through a word. The
// short ASCII tail has fixed cell widths even if earlier fields contain tabs.
fn offset(prefix: &str, x: f64, width: i32, cell: f64) -> i32 {
    context_offset(prefix, x, width, cell, 2)
}

// In text mode keep context before and after the edit. For records
// reserve a little more space on the left for preceding key names.
fn context_offset(prefix: &str, x: f64, width: i32, cell: f64, fifths: usize) -> i32 {
    let width = width.max(1) as f64;
    if x + 48. <= width {
        return 0;
    }
    let cell = cell.max(1.);
    let context = (width / cell).min(512.) as usize;
    let preferred = context * fifths / 5;
    let mut columns = preferred;
    let mut distance = usize::MAX;
    let mut previous = None;
    for (n, b) in prefix.bytes().rev().take(context * 2 / 3 + 1).enumerate() {
        if !b.is_ascii() || b == b'\t' {
            break;
        }
        let delimiter = matches!(b, b' ' | b',' | b';' | b'|');
        if delimiter && previous == Some(false) && n >= context / 4 {
            // A column of breathing room before the first complete field.
            let score = n.abs_diff(preferred);
            if score < distance {
                distance = score;
                columns = n + 1;
            }
        }
        previous = Some(delimiter);
    }
    (x - cell * columns as f64).max(0.).floor() as i32
}

pub(super) fn pane_offset(editor: &TextEditor, prefix: &str) -> i32 {
    let width = editor.w() - editor.linenumber_width() - 16;
    let x = ui::line_advance(editor, prefix);
    offset(prefix, x, width, d::width("M"))
}

// A key match selects the entire raw field. FLTK's reveal places only
// the insertion point on screen, so reserve room for the value as well.
pub(super) fn field_offset(editor: &TextEditor, prefix: &str, value: Option<&str>) -> i32 {
    let width = (editor.w() - editor.linenumber_width() - 18).max(1);
    let x = ui::line_advance(editor, prefix);
    let cell = d::width("M").max(1.);
    // Large whole-record edits reveal their start. For a quoted TSV
    // cell, measure tab stops from their actual column on this line.
    let size = match value.and_then(|v| v.split('\n').next()) {
        None => f64::from(width),
        Some(first) if first.contains('\t') => {
            ui::line_advance(editor, &[prefix, first].concat()) - x
        }
        Some(first) => d::width(first),
    };
    let room = f64::from(width);
    if x + size + cell <= room {
        return 0;
    }
    let context = context_offset(prefix, x, width, cell, 3);
    let needed = (x + size + cell - room).ceil().min(x.floor()) as i32;
    context.max(needed).max(0)
}

pub(super) fn unified_offset(prefix: &str, size: i32, width: i32) -> i32 {
    d::set_font(ui::EDITOR_FONT, size);
    offset(
        prefix,
        d::width(&prefix.replace('\t', "    ")),
        width,
        d::width("M"),
    )
}

pub(super) fn underline(x: i32, end: i32, bottom: i32, color: Color, selected: bool) {
    let weight = if selected { 2 } else { 1 };
    d::set_draw_color(color);
    d::draw_rectf(x, bottom - weight, (end - x).max(3), weight);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differing_ranges_are_in_original_grapheme_coordinates() {
        for (lines, ignore, expected) in [
            (["USD 124.95", "USD 187.95"], false, ["24", "87"]),
            (["a👩‍💻b", "a👩‍🔬b"], false, ["👩‍💻", "👩‍🔬"]),
            (
                ["Ae\u{301}B", "Ae\u{302}B"],
                false,
                ["e\u{301}", "e\u{302}"],
            ),
            (["品\t 番: 340  円", "品番:  395 円"], true, ["40", "95"]),
            (["total\t 5", "total  25"], true, ["", "2"]),
            (["abcd", "abXd"], false, ["c", "X"]),
            (["abc", "abc!"], false, ["", "!"]),
            (["size", "s e"], true, ["iz", ""]),
        ] {
            let ranges = changed(lines, ignore);
            assert_eq!([0, 1].map(|i| &lines[i][ranges[i].clone()]), expected);
        }
    }

    #[test]
    fn separate_edits_leave_the_intervening_text_unmarked() {
        for (text, ignore, expected) in [
            (
                ["102.95      12", "158.95      55"],
                false,
                [["02", "12"], ["58", "55"]],
            ),
            (
                ["102.95\t12", "158.95\t55"],
                true,
                [["02", "12"], ["58", "55"]],
            ),
            (
                ["124.95 USD   quantity: 44", "187.95 USD   quantity: 96"],
                false,
                [["24", "44"], ["87", "96"]],
            ),
            (
                ["qty 12    USD fee 8", "qty 19 USD fee 5"],
                true,
                [["2", "8"], ["9", "5"]],
            ),
            (
                [
                    "item 👩‍💻, city e\u{301} / end",
                    "item 👩‍🔬, city e\u{302} / end",
                ],
                false,
                [["👩‍💻", "e\u{301}"], ["👩‍🔬", "e\u{302}"]],
            ),
            (
                ["add one or two", "add three or "],
                false,
                [["on", "two"], ["thre", ""]],
            ),
        ] {
            let spans = highlights(text, [1, 2], ignore).unwrap();
            for (i, span) in spans.iter().enumerate() {
                assert_eq!(span.line, i + 1);
                assert_eq!(
                    span.marks().map(|r| &text[i][r]).collect::<Vec<_>>(),
                    expected[i],
                    "{text:?}"
                );
            }
        }
    }

    #[test]
    fn dense_and_long_edits_fall_back_to_one_bounded_mark() {
        for gap in [" ".repeat(2049), " X ".repeat(40), " X ".into()] {
            let count = if gap.len() == 3 { MAX_MARKS + 1 } else { 2 };
            let lines =
                ["1", "2"].map(|digit| format!("row {} end", vec![digit; count].join(&gap)));
            let spans = highlights([&lines[0], &lines[1]], [0, 1], false).unwrap();
            for (span, text) in spans.iter().zip(&lines) {
                assert!(span.marks().eq(std::iter::once(4..text.len() - 4)));
            }
        }
    }

    #[test]
    fn horizontal_context_fits_short_and_wide_panes() {
        assert_eq!(offset("", 0., 5, 10.), 0);
        assert_eq!(offset("short", 311., 360, 10.), 0);
        assert_eq!(offset("0123456789abcdefghij", 1820., 360, 10.), 1680);
        // Include the space just before the 17 visible columns of context.
        assert_eq!(offset("prefix 123456789 price: ", 520., 360, 10.), 340);
    }

    #[test]
    fn replacements_need_corresponding_text_within_the_preview_limit() {
        let spans = |a: &str, b: &str| {
            Comparison {
                ignore: false,
                ids: [1, 2],
                revisions: [1, 1],
                keyed: None,
                page: None,
                original: "before.txt".into(),
                modified: "after.txt".into(),
                before: a.to_owned().into(),
                after: b.to_owned().into(),
            }
            .prepare_checked()
            .unwrap()
            .inline(0, &Cache::default())
        };
        let [a, b] = spans("A\n値1\n", "A\n値2\n").unwrap();
        assert_eq!(a, b);
        assert_eq!(a.line, 1);
        assert!(a.marks().eq(std::iter::once(3..4)));
        assert!(spans("a\n", "a\nb\n").is_none());
        assert!(spans("a\nb\n", "c\nd\n").is_none());
        assert!(spans("a\n", "a").is_none());
        assert!(spans(&"x".repeat(source::PREVIEW_BYTES + 1), "x").is_none());
    }
}
