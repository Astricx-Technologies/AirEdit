//! Extended grapheme boundaries over a UTF-8 gap buffer. Cursor offsets are
//! relative to the requested span. Only the current block and any lookbehind
//! requested by the Unicode rules have to be resident.
use super::{
    Buffer, Fl_Text_Buffer, Fl_Text_Buffer_byte_at, Fl_Text_Buffer_length,
    Fl_Text_Buffer_text_range, Fl_Text_Buffer_utf8_align, NonNull, Range, copy_owned_text,
};
use crate::indent::Indent;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

/// Snap a UTF-8 offset inside a joined character to its start or end.
/// Avoid scanning the entire string for a small excerpt of a long line.
pub(crate) fn cluster_edge(text: &str, at: usize, forward: bool) -> usize {
    if at == 0 || at == text.len() {
        return at;
    }
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    if cursor.is_boundary(text, 0) == Ok(true) {
        return at;
    }
    if forward {
        cursor
            .next_boundary(text, 0)
            .ok()
            .flatten()
            .unwrap_or(text.len())
    } else {
        cursor.prev_boundary(text, 0).ok().flatten().unwrap_or(0)
    }
}

const BLOCK: usize = 4096;

struct Scan<F> {
    read: F,
    len: usize,
    start: usize,
    text: String,
}

impl<F: Fn(Range<usize>) -> (usize, String)> Scan<F> {
    fn new(len: usize, at: usize, read: F) -> Self {
        // Keep the first request small for individual keystrokes. Both ends
        // of every read are aligned down to a UTF-8 scalar boundary.
        let (start, text) = read(at.saturating_sub(128)..len.min(at + 128));
        Self {
            read,
            len,
            start,
            text,
        }
    }

    fn step(&mut self, cursor: &mut GraphemeCursor, backwards: bool) -> Option<usize> {
        use GraphemeIncomplete::*;
        loop {
            let result = if backwards {
                cursor.prev_boundary(&self.text, self.start)
            } else {
                cursor.next_boundary(&self.text, self.start)
            };
            let at = cursor.cur_cursor();
            let span = match result {
                Ok(pos) => return pos,
                Err(PreContext(end)) => {
                    let (from, prior) = (self.read)(end.saturating_sub(BLOCK)..end);
                    if prior.is_empty() || from + prior.len() != end {
                        return None;
                    }
                    cursor.provide_context(&prior, from);
                    continue;
                }
                Err(PrevChunk) => at.saturating_sub(BLOCK)..at,
                Err(NextChunk) => at..self.len.min(at + BLOCK),
                Err(InvalidOffset) => return None,
            };
            (self.start, self.text) = (self.read)(span);
            if self.text.is_empty() {
                return None;
            }
        }
    }

    fn cluster(&mut self, target: usize) -> Option<Range<usize>> {
        if target >= self.len {
            return None;
        }
        let mut scalar = target.checked_sub(self.start)?;
        while !self.text.is_char_boundary(scalar) {
            scalar = scalar.checked_sub(1)?;
        }
        let mut next = GraphemeCursor::new(self.start + scalar, self.len, true);
        let end = self.step(&mut next, false)?;
        let start = self.step(&mut GraphemeCursor::new(end, self.len, true), true)?;
        (start <= target && target < end).then_some(start..end)
    }

    // Scan once to both edges of a rectangular selection. A line may have
    // millions of bytes even when the first few columns are all we need.
    fn columns(&mut self, wanted: Range<usize>, indent: Indent) -> (Range<usize>, usize) {
        let mut cursor = GraphemeCursor::new(0, self.len, true);
        let mut column = 0;
        let mut offset = 0;
        let mut checked = None;
        let mut ascii_end = 0;
        let mut seek = |goal| {
            while column < goal && offset < self.len {
                // A tab or a control can finish exactly at a block boundary.
                if offset == self.start + self.text.len() {
                    (self.start, self.text) = (self.read)(offset..self.len.min(offset + BLOCK));
                    if self.text.is_empty() {
                        break;
                    }
                }
                let local = offset - self.start;
                if self.text.as_bytes()[local] == b'\t' {
                    let stop = indent.next_tab_stop(column);
                    // A caret cannot split a tab. Snap to the closer edge,
                    // choosing the following stop on an exact tie.
                    if goal - column < stop.saturating_sub(goal) {
                        break;
                    }
                    offset += 1;
                    column = stop;
                    cursor.set_cursor(offset);
                    continue;
                }
                if checked != Some(self.start) {
                    checked = Some(self.start);
                    // The last ASCII byte may have a combining mark in the
                    // next block. Leave that boundary to the Unicode cursor.
                    ascii_end = if self.text.is_ascii() && !self.text.contains("\r\n") {
                        let end = self.start + self.text.len();
                        end - usize::from(end < self.len)
                    } else {
                        0
                    };
                }
                if offset < ascii_end {
                    let count = (ascii_end - offset).min(goal - column);
                    let bytes = &self.text.as_bytes()[local..local + count];
                    let advance = memchr::memchr(b'\t', bytes).unwrap_or(count);
                    offset += advance;
                    column += advance;
                    cursor.set_cursor(offset);
                    continue;
                }
                let Some(end) = self.step(&mut cursor, false) else {
                    break;
                };
                offset = end;
                column += 1;
            }
            offset
        };
        (seek(wanted.start)..seek(wanted.end), column)
    }
}

fn scan(
    native: NonNull<Fl_Text_Buffer>,
    span: Range<i32>,
    at: usize,
) -> Scan<impl Fn(Range<usize>) -> (usize, String)> {
    let ptr = native.as_ptr();
    // Each caller keeps this buffer alive and unchanged until the scan ends.
    Scan::new(span.len(), at, move |window| unsafe {
        let from = Fl_Text_Buffer_utf8_align(ptr, span.start + window.start as i32);
        let to = Fl_Text_Buffer_utf8_align(ptr, span.start + window.end as i32);
        let text = copy_owned_text(Fl_Text_Buffer_text_range(ptr, from, to));
        ((from - span.start) as usize, text)
    })
}

impl Buffer {
    pub(crate) fn grapheme_column(&self, prefix: Range<i32>) -> usize {
        scan(self.native, prefix, 0)
            .columns(0..usize::MAX, self.indent())
            .1
    }

    pub(crate) fn grapheme_span(&self, line: Range<i32>, columns: Range<usize>) -> Range<i32> {
        let start = line.start;
        let (bytes, _) = scan(self.native, line, 0).columns(columns, self.indent());
        start + bytes.start as i32..start + bytes.end as i32
    }
}

pub(super) fn cluster_range(
    native: NonNull<Fl_Text_Buffer>,
    position: i32,
    backwards: bool,
) -> Range<i32> {
    let ptr = native.as_ptr();
    let len = unsafe { Fl_Text_Buffer_length(ptr) };
    let pos = unsafe { Fl_Text_Buffer_utf8_align(ptr, position.clamp(0, len)) };
    let target = pos - i32::from(backwards);
    if target < 0 || target >= len {
        return pos..pos;
    }
    // Fast path for standalone ASCII. A CRLF pair is a single editing step.
    let ascii = |i| i < 0 || i >= len || unsafe { Fl_Text_Buffer_byte_at(ptr, i) }.is_ascii();
    if ascii(target)
        && ascii(target + 1)
        && ascii(target - 1)
        && !matches!(
            unsafe { Fl_Text_Buffer_byte_at(ptr, target) },
            b'\r' | b'\n'
        )
    {
        return target..target + 1;
    }
    scan(native, 0..len, target as usize)
        .cluster(target as usize)
        .map_or(pos..pos, |range| range.start as i32..range.end as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_segmentation::UnicodeSegmentation;

    fn fixture(text: &str, at: usize) -> Scan<impl Fn(Range<usize>) -> (usize, String) + '_> {
        Scan::new(text.len(), at, move |window| {
            assert!(window.len() <= BLOCK);
            let align = |mut i| {
                while !text.is_char_boundary(i) {
                    i -= 1;
                }
                i
            };
            let start = align(window.start);
            (start, text[start..align(window.end)].to_owned())
        })
    }

    #[test]
    fn unicode_motion_preserves_whole_clusters() {
        for grapheme in ["e\u{301}", "👩🏽‍💻", "🇮🇳", "क्ष", "କି", "نَ", "கி", "\r\n"]
        {
            let text = format!("a{grapheme}b");
            let end = 1 + grapheme.len();
            for target in 1..end {
                assert_eq!(
                    fixture(&text, target).cluster(target),
                    Some(1..end),
                    "{text}"
                );
            }
            assert_eq!(fixture(&text, end).cluster(end), Some(end..end + 1));
            assert_eq!(fixture(&text, text.len()).cluster(text.len()), None);
        }
    }

    #[test]
    fn context_across_blocks_matches_whole_text() {
        for run in [
            "🇮🇳".repeat(1200),
            "क्".repeat(1400) + "ष",
            "👩".to_string() + &"\u{301}".repeat(4200) + "‍💻",
            "👩‍".repeat(1200) + "💻",
            "\u{600}".repeat(4400) + "a",
        ] {
            let text = format!("अ{run}b");
            let mut offset = 0;
            for cluster in text.graphemes(true) {
                let range = offset..offset + cluster.len();
                for target in [offset, offset + cluster.len() / 2, range.end - 1] {
                    if cluster.len() > 32 || offset % 521 < 8 || range.end >= text.len() - 32 {
                        assert_eq!(
                            fixture(&text, target).cluster(target),
                            Some(range.clone()),
                            "offset {target} in {} bytes",
                            text.len()
                        );
                    }
                }
                offset = range.end;
            }
        }
    }

    #[test]
    fn tab_columns_land_on_whole_characters_and_match_the_indent_stops() {
        for width in [1, 2, 3, 4, 8, 16] {
            let indent = Indent::new(crate::indent::Style::Spaces, 2, width);
            for pad in [0, 124, 127, 128, 4222, 4223, 4224, 8319] {
                let text = format!("{}\t\tअ\t👩🏽‍💻e\u{301}\t🇮🇳क्ष\r\n\tend", "x".repeat(pad));
                let mut boundaries = vec![(0usize, 0)];
                let mut col = 0;
                for (at, cluster) in text.grapheme_indices(true) {
                    col = if cluster == "\t" {
                        (col / width + 1) * width
                    } else {
                        col + 1
                    };
                    boundaries.push((col, at + cluster.len()));
                }
                let nearest = |c: usize| {
                    let n = boundaries.partition_point(|&(v, _)| v < c);
                    if n == boundaries.len() {
                        text.len()
                    } else if n > 0 && c - boundaries[n - 1].0 < boundaries[n].0 - c {
                        boundaries[n - 1].1
                    } else {
                        boundaries[n].1
                    }
                };
                assert_eq!(
                    fixture(&text, 0).columns(0..usize::MAX, indent).1,
                    indent.columns(&text)
                );
                for left in pad..=col + 1 {
                    for right in [left, left + 1, left + width] {
                        assert_eq!(
                            fixture(&text, 0).columns(left..right, indent).0,
                            nearest(left)..nearest(right),
                            "width {width}, pad {pad}, {left}..{right}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn searching_early_tab_columns_reads_one_window_of_a_long_line() {
        let indent = Indent::default();
        let mut input = Scan::new(128 << 20, 0, |range| {
            assert_eq!(range, 0..128);
            (0, "\tx".repeat(64))
        });
        assert_eq!(input.columns(4..9, indent).0, 1..4);
    }

    #[test]
    fn columns_ignore_block_edges_and_clamp_to_end() {
        for pad in [0, 1, 126, 127, 128, 129, 4223, 4224, 8192] {
            for run in ["e\u{301}👩🏽‍💻🇮🇳क्ष", "🇮🇳🇮🇳क्ष", "🌏\r\n"]
            {
                let text = format!("{}{run}{}மி", "a".repeat(pad), "x".repeat(5000));
                let edges: Vec<_> = text
                    .grapheme_indices(true)
                    .map(|(i, _)| i)
                    .chain([text.len()])
                    .collect();
                let count = edges.len() - 1;
                for left in [
                    0,
                    pad.saturating_sub(1),
                    pad,
                    pad + 1,
                    pad + 3,
                    count - 1,
                    count + 1,
                ] {
                    for right in [left, left + 2, usize::MAX] {
                        let end = right.min(count);
                        assert_eq!(
                            fixture(&text, 0).columns(left..right, Indent::default()),
                            (edges[left.min(count)]..edges[end], end),
                            "{pad} {run} {left} {right}"
                        );
                    }
                }
            }
        }
    }
}
