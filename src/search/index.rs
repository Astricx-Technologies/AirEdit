//! Non-overlapping regex matches have strictly increasing starts and ends,
//! including empty matches at UTF-8 boundaries. Index the two sequences
//! independently, so even a match spanning many pages needs only two offsets.
//! The native editable buffer has signed 32-bit byte positions.
use std::ops::Range;

const PAGE: usize = 4096;
const WORDS: usize = PAGE / 64;

enum Encoding {
    Stride(u16),
    List(Box<[u16]>),
    Bits(Box<[u64; WORDS]>),
}

struct Page {
    base: u32,
    first: u32,
    offsets: Encoding,
}

impl Page {
    fn encode(base: u32, first: u32, values: &[u16]) -> Self {
        let step = values.get(1).copied().unwrap_or(0);
        let offsets = if values.windows(2).all(|pair| pair[1] - pair[0] == step) {
            Encoding::Stride(step)
        } else if values.len() <= PAGE / 16 {
            Encoding::List(values.into())
        } else {
            let mut bits = Box::new([0u64; WORDS]);
            for &value in values {
                bits[value as usize / 64] |= 1 << (value % 64);
            }
            Encoding::Bits(bits)
        };
        Self {
            base,
            first,
            offsets,
        }
    }

    fn get(&self, ordinal: usize) -> usize {
        let local = ordinal - self.first as usize;
        let offset = match &self.offsets {
            Encoding::Stride(step) => local * *step as usize,
            Encoding::List(items) => items[local] as usize,
            Encoding::Bits(bits) => {
                let mut remaining = local;
                for (word, &mask) in bits.iter().enumerate() {
                    let count = mask.count_ones() as usize;
                    if remaining < count {
                        let mut tail = mask;
                        for _ in 0..remaining {
                            tail &= tail - 1;
                        }
                        return self.base as usize + word * 64 + tail.trailing_zeros() as usize;
                    }
                    remaining -= count;
                }
                unreachable!("ordinal outside page")
            }
        };
        self.base as usize + offset
    }
}

#[derive(Default)]
struct Builder {
    pages: Vec<Page>,
    base: u32,
    first: u32,
    pending: Vec<u16>,
}

impl Builder {
    fn push(&mut self, offset: u32) {
        if offset - self.base >= PAGE as u32 {
            self.flush();
        }
        if self.pending.is_empty() {
            self.base = offset;
        }
        let offset = (offset - self.base) as u16;
        debug_assert!(self.pending.last().is_none_or(|prev| *prev < offset));
        self.pending.push(offset);
    }

    fn flush(&mut self) {
        if !self.pending.is_empty() {
            self.pages
                .push(Page::encode(self.base, self.first, &self.pending));
            self.first += self.pending.len() as u32;
            self.pending.clear();
        }
    }

    fn finish(mut self) -> Vec<Page> {
        self.flush();
        self.pages
    }
}

#[derive(Default)]
pub struct Matches {
    starts: Vec<Page>,
    ends: Vec<Page>,
    count: usize,
    // Only styled documents need paint runs. Coalesce adjacent marks on
    // the worker so the UI never enumerates millions of hits while drawing.
    marks: Vec<Range<u32>>,
}

impl Matches {
    pub(super) fn collect(ranges: impl Iterator<Item = Range<usize>>, size: usize) -> Self {
        let (mut starts, mut ends) = (Builder::default(), Builder::default());
        let mut marks: Vec<Range<u32>> = Vec::new();
        let mut count = 0;
        for range in ranges {
            let (start, end) = (range.start as u32, range.end as u32);
            starts.push(start);
            ends.push(end);
            count += 1;
            if size <= crate::syntax::MAX_STYLED_BYTES && start != end {
                if let Some(last) = marks.last_mut()
                    && last.end == start
                {
                    last.end = end;
                } else {
                    marks.push(start..end);
                }
            }
        }
        Self {
            starts: starts.finish(),
            ends: ends.finish(),
            count,
            marks,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn get(&self, index: usize) -> Option<Range<usize>> {
        if index >= self.count {
            return None;
        }
        let position = |pages: &[Page]| {
            let end = pages.partition_point(|p| p.first as usize <= index);
            pages[end - 1].get(index)
        };
        Some(position(&self.starts)..position(&self.ends))
    }

    /// First match starting at or after the caret. Wrap only at the real end.
    pub fn at_caret(&self, caret: usize, movement: i32) -> Option<usize> {
        if self.count == 0 {
            return None;
        }
        let end = self
            .starts
            .partition_point(|page| (page.base as usize) < caret);
        let mut first = 0;
        if end > 0 {
            let page = &self.starts[end - 1];
            first = page.first as usize;
            let mut last = self
                .starts
                .get(end)
                .map_or(self.count, |next| next.first as usize);
            while first < last {
                let mid = first + (last - first) / 2;
                if page.get(mid) < caret {
                    first = mid + 1;
                } else {
                    last = mid;
                }
            }
        }
        Some((first as i64 + i64::from(movement)).rem_euclid(self.count as i64) as usize)
    }

    pub fn highlight(&self, styles: &mut [u8], selected: Option<usize>) {
        for hit in &self.marks {
            styles[hit.start as usize..hit.end as usize].fill(crate::syntax::MATCH);
        }
        if let Some(current) = selected.and_then(|i| self.get(i)) {
            styles[current].fill(crate::syntax::CURRENT_MATCH);
        }
    }

    #[cfg(any(test, all(feature = "desktop-qa", target_os = "macos")))]
    pub fn allocated_bytes(&self) -> usize {
        let bytes = |pages: &Vec<Page>| {
            pages.capacity() * size_of::<Page>()
                + pages
                    .iter()
                    .map(|p| match &p.offsets {
                        Encoding::Stride(_) => 0,
                        Encoding::List(items) => size_of_val(&**items),
                        Encoding::Bits(_) => PAGE / 8,
                    })
                    .sum::<usize>()
        };
        bytes(&self.starts) + bytes(&self.ends) + self.marks.capacity() * size_of::<Range<u32>>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{Options, PREVIEW, matches_while, pattern};

    fn verify(hits: &Matches, expected: &[Range<usize>]) {
        assert_eq!(hits.len(), expected.len());
        assert_eq!(hits.get(expected.len()), None);
        for (i, span) in expected.iter().enumerate() {
            assert_eq!(hits.get(i).as_ref(), Some(span));
        }
        for caret in [
            0,
            1,
            PAGE - 1,
            PAGE,
            PAGE + 1,
            2 * PAGE,
            100_001,
            usize::MAX,
        ] {
            let first = expected.partition_point(|r| r.start < caret);
            for movement in [-5, -1, 0, 1, 27] {
                let index = (!expected.is_empty()).then(|| {
                    (first as i64 + i64::from(movement)).rem_euclid(expected.len() as i64) as usize
                });
                assert_eq!(hits.at_caret(caret, movement), index);
            }
        }
    }

    #[test]
    fn independent_pages_handle_dense_sparse_and_long_matches() {
        let mut ranges: Vec<_> = (0..PAGE).filter(|i| i % 3 != 1).map(|i| i..i + 1).collect();
        ranges.extend([
            PAGE..PAGE + 1,
            PAGE + 3..PAGE + 5,
            PAGE + 9..100_000,
            100_001..100_001,
        ]);
        let hits = Matches::collect(ranges.iter().cloned(), 100_001);
        assert!(matches!(hits.starts[0].offsets, Encoding::Bits(_)));
        assert!(matches!(hits.starts[1].offsets, Encoding::List(_)));
        assert!(matches!(hits.starts[2].offsets, Encoding::Stride(_)));
        verify(&hits, &ranges);
        verify(&Matches::default(), &[]);
    }

    #[test]
    fn regular_million_row_log_keeps_a_compact_index() {
        let rows = 1 << 20;
        let hits = Matches::collect((0..rows).map(|i| i * 64 + 6..i * 64 + 10), rows * 64);
        assert!(hits.marks.is_empty());
        assert!(hits.allocated_bytes() <= 2 << 20);
        for i in [0, 63, 64, 65, rows - 1] {
            assert_eq!(hits.at_caret(i * 64 + 6, 0), Some(i));
            assert_eq!(hits.get(i), Some(i * 64 + 6..i * 64 + 10));
        }
    }

    #[test]
    fn contiguous_highlights_preserve_the_selected_hit_beyond_twenty_thousand() {
        let hits = Matches::collect((0..25_001).map(|i| i..i + 1), 25_002);
        assert_eq!(hits.marks.len(), 1);
        let mut styles = vec![0; 25_002];
        hits.highlight(&mut styles, Some(24_000));
        assert_eq!(styles[23_999], crate::syntax::MATCH);
        assert_eq!(styles[24_000], crate::syntax::CURRENT_MATCH);
        assert_eq!(styles[25_000], crate::syntax::MATCH);
        assert_eq!(styles[25_001], 0);
    }

    fn check_query(query: &str, source: &str, options: Options) {
        let regex = pattern(query, options).unwrap();
        let expected: Vec<_> = regex.find_iter(source).map(|m| m.range()).collect();
        let mut published = false;
        let hits = matches_while(
            &regex,
            query,
            options,
            source,
            || true,
            Some(&mut |prefix| {
                assert!(!published);
                published = true;
                verify(&prefix, &expected[..PREVIEW]);
            }),
        );
        assert_eq!(published, expected.len() > PREVIEW);
        verify(&hits, &expected);
    }

    #[test]
    fn anchors_and_empty_utf8_matches_keep_context_at_the_preview_boundary() {
        let text = "aab🙂 94\n漢字-देव\n".repeat(2200);
        for re in [r"\b|[a-z]+", r"^|[0-9]+|$", r"", r"a+|b|漢|🙂", r"a*"] {
            check_query(
                re,
                &text,
                Options {
                    regex: true,
                    case_sensitive: true,
                },
            );
        }
    }

    #[test]
    fn fast_literal_search_agrees_with_the_regex_used_to_replace() {
        let ascii = "aAAaAAAa+a. (S) K k \n".repeat(2100);
        for case_sensitive in [false, true] {
            let options = Options {
                regex: false,
                case_sensitive,
            };
            for query in [
                "",
                "a",
                "Aa",
                "aaa",
                "A+",
                ".",
                "(s)",
                "A.a",
                " ",
                "a\n",
                "XXX",
                "1234567890123456789012345678901234",
            ] {
                check_query(query, &ascii, options);
            }
            for query in ["K", "s", "🙂", "ह", "Ä", "SS"] {
                check_query(query, "K ſ k s 🙂 है ä Ä ß SS", options);
            }
            for size in [PREVIEW - 1, PREVIEW, PREVIEW + 1] {
                check_query("q", &"q".repeat(size), options);
            }
        }
    }

    #[test]
    fn replacing_query_cancels_work_after_preview() {
        let running = std::cell::Cell::new(true);
        let options = Options::default();
        let regex = pattern("a", options).unwrap();
        let hits = matches_while(
            &regex,
            "a",
            options,
            &"a".repeat(100_000),
            || running.get(),
            Some(&mut |_| running.set(false)),
        );
        assert!(!running.get());
        assert!(hits.len() <= PREVIEW + 1);
    }
}
