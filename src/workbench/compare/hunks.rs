//! Changes can alternate with matching lines millions of times. Keep all
//! independent transfers addressable without a per-row display object.
use std::ops::Range;

type Span = [Range<usize>; 2];

// Each coordinate is a line number (at most 8M per input, 16M combined).
// Store the first change in full. Nearby changes use five one-byte deltas,
// even if the first change itself spans millions of lines.
struct Page {
    first: u32,
    base: [u32; 5],
}

#[derive(Default)]
pub(super) struct Hunks {
    pages: Vec<Page>,
    offsets: Vec<[u8; 5]>,
}

fn ranges([a, b, c, d, _]: [u32; 5]) -> Span {
    [a as usize..b as usize, c as usize..d as usize]
}

impl Page {
    fn decode(&self, delta: &[u8; 5]) -> [u32; 5] {
        std::array::from_fn(|i| self.base[i] + delta[i] as u32)
    }
}

impl Hunks {
    pub(super) fn push(&mut self, [left, right]: Span, unified: usize) {
        let coords = [
            left.start as u32,
            left.end as u32,
            right.start as u32,
            right.end as u32,
            unified as u32,
        ];
        if let Some(last) = self.pages.last() {
            // A reversed key order or long jump must start a fresh page.
            let delta: [u32; 5] = std::array::from_fn(|i| coords[i].wrapping_sub(last.base[i]));
            if delta.iter().all(|&n| n <= u8::MAX as u32) {
                self.offsets.push(delta.map(|n| n as u8));
                return;
            }
        }
        self.pages.push(Page {
            first: self.len() as u32,
            base: coords,
        });
        self.offsets.push([0; 5]);
    }

    pub(super) fn len(&self) -> usize {
        self.offsets.len()
    }
    pub(super) fn is_empty(&self) -> bool {
        self.offsets.is_empty()
    }

    fn page(&self, i: usize) -> &Page {
        &self.pages[self.pages.partition_point(|p| p.first as usize <= i) - 1]
    }

    pub(super) fn at(&self, i: usize) -> Span {
        ranges(self.page(i).decode(&self.offsets[i]))
    }

    pub(super) fn get(&self, i: usize) -> Option<Span> {
        (i < self.len()).then(|| self.at(i))
    }

    pub(super) fn unified(&self, i: usize) -> usize {
        self.page(i).base[4] as usize + self.offsets[i][4] as usize
    }

    pub(super) fn iter(&self) -> impl DoubleEndedIterator<Item = Span> + '_ {
        self.pages.iter().enumerate().flat_map(|(i, page)| {
            let end = self
                .pages
                .get(i + 1)
                .map_or(self.len(), |next| next.first as usize);
            self.offsets[page.first as usize..end]
                .iter()
                .map(move |delta| ranges(page.decode(delta)))
        })
    }

    // Non-keyed comparison rows are monotone. Search the first row of each
    // page, then only the small set of offsets on the matching page.
    fn partition(&self, test: impl Fn([u32; 5]) -> bool) -> usize {
        let next = self.pages.partition_point(|p| test(p.base));
        if next == 0 {
            return 0;
        }
        let page = &self.pages[next - 1];
        let start = page.first as usize;
        let end = self
            .pages
            .get(next)
            .map_or(self.len(), |p| p.first as usize);
        start + self.offsets[start..end].partition_point(|delta| test(page.decode(delta)))
    }

    pub(super) fn partition_point(&self, test: impl Fn(Span) -> bool) -> usize {
        self.partition(|row| test(ranges(row)))
    }

    pub(super) fn partition_unified(&self, test: impl Fn(usize) -> bool) -> usize {
        self.partition(|row| test(row[4] as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_changes_keep_page_boundaries_large_gaps_and_unordered_keys() {
        let mut hunks = Hunks::default();
        assert_eq!(hunks.partition_unified(|_| true), 0);
        assert!(hunks.get(0).is_none());
        let ranges = [
            [0..0, 0..2],
            [253..255, 255..256],
            [254..254, 256..500_000],
            [2000..2001, 2_500_000..2_500_001],
            [7_999_999..8_000_000, 8_000_000..8_000_000],
        ];
        let positions = [0, 255, 256, 2_501_742, 15_999_999];
        for (range, row) in ranges.iter().zip(positions) {
            hunks.push(range.clone(), row);
        }
        assert!(hunks.iter().eq(ranges.clone()));
        for (i, row) in positions.into_iter().enumerate() {
            assert_eq!(hunks.at(i), ranges[i]);
            assert_eq!(hunks.unified(i), row);
            assert_eq!(hunks.partition_unified(|n| n < row), i);
            assert_eq!(hunks.partition_unified(|n| n <= row), i + 1);
        }
        for h in ranges.iter().rev() {
            hunks.push(h.clone(), 0);
        }
        assert!(hunks.iter().rev().take(5).eq(ranges));
    }

    #[test]
    fn dense_index_stays_under_eight_bytes_per_change() {
        let mut hunks = Hunks::default();
        for i in 0..262_144 {
            hunks.push([2 * i..2 * i + 1, 2 * i..2 * i + 1], 3 * i);
        }
        let allocated = hunks.pages.capacity() * size_of::<Page>()
            + hunks.offsets.capacity() * size_of::<[u8; 5]>();
        assert!(
            allocated < 8 * hunks.len(),
            "{allocated} bytes for {} changes",
            hunks.len()
        );
    }
}
