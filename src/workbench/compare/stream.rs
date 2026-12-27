//! Compare large inputs in order. Keep equal groups and simple one-row
//! edits off the indexing path. Search farther only when a gap requires it.
use super::source::{Index, Reader, Source};
use std::ops::Range;

const GROUP: usize = 512;

pub(super) fn align_stream(
    text: [&Source; 2],
    ignore: bool,
    offsets: &[&Index; 2],
    mut emit: impl FnMut(Range<usize>, Range<usize>),
) {
    let [n, m] = offsets.each_ref().map(|starts| starts.len() - 1);
    let readers = [
        Reader::new(text[0], offsets[0]),
        Reader::new(text[1], offsets[1]),
    ];
    let same = |i, j| readers[0].same(i, &readers[1], j, ignore);
    let equal_group = |i, j| {
        text[0].matches(
            readers[0].span(i, GROUP),
            text[1],
            readers[1].span(j, GROUP),
            false,
        )
    };
    let (mut end_l, mut end_r) = (n, m);
    while end_l >= GROUP && end_r >= GROUP && equal_group(end_l - GROUP, end_r - GROUP) {
        end_l -= GROUP;
        end_r -= GROUP;
    }
    while end_l > 0 && end_r > 0 && same(end_l - 1, end_r - 1) {
        end_l -= 1;
        end_r -= 1;
    }
    let (mut l, mut r) = (0, 0);
    let mut rows = [Rows::default(), Rows::default()];
    while l < end_l && r < end_r {
        if l.is_multiple_of(GROUP) && end_l - l >= GROUP && end_r - r >= GROUP && equal_group(l, r)
        {
            l += GROUP;
            r += GROUP;
            continue;
        }
        if same(l, r) {
            l += 1;
            r += 1;
            continue;
        }
        let (old, new) = (l, r);
        // Repeated rows can make a substitution look like an insertion.
        // When both sides have the same number of rows left, keep the
        // following matching pair aligned. Otherwise a copy at EOF may
        // overwrite unrelated rows to compensate for the earlier shift.
        let balanced = end_l - l == end_r - r;
        let next_pair = || l + 1 < end_l && r + 1 < end_r && same(l + 1, r + 1);
        if balanced && next_pair() {
            l += 1;
            r += 1;
        } else if l + 1 < end_l && same(l + 1, r) {
            l += 1;
        } else if r + 1 < end_r && same(l, r + 1) {
            r += 1;
        } else if !balanced && next_pair() {
            l += 1;
            r += 1;
        } else if let Some([i, j]) = anchor(&readers, [l, r], [end_l, end_r], ignore, &mut rows) {
            l = i;
            r = j;
        } else {
            emit(old..end_l, new..end_r);
            return;
        }
        emit(old..l, new..r);
        // The pair at l,r has already been verified.
        l += 1;
        r += 1;
    }
    if l != end_l || r != end_r {
        emit(l..end_l, r..end_r);
    }
}

fn anchor(
    readers: &[Reader<'_>; 2],
    start: [usize; 2],
    end: [usize; 2],
    ignore: bool,
    rows: &mut [Rows; 2],
) -> Option<[usize; 2]> {
    for index in rows.iter_mut() {
        index.reset();
    }
    let mut initial = [0; 2];
    let width = (end[0] - start[0]).max(end[1] - start[1]);
    for distance in 0..width {
        let pair = start.map(|n| n + distance);
        let mut keys = [0; 2];
        for side in 0..2 {
            let other = 1 - side;
            if pair[side] >= end[side] {
                continue;
            }
            keys[side] = readers[side].key(pair[side], ignore);
            // A pure insertion before repeated rows also matches on the
            // diagonal. Prefer the original boundary over replacing a
            // large run of rows that did not change at all.
            if distance == 0 {
                initial[side] = keys[side];
            } else if distance > 1
                && keys[side] == initial[other]
                && readers[side].same(pair[side], &readers[other], start[other], ignore)
            {
                let mut edge = start;
                edge[side] = pair[side];
                return Some(edge);
            }
        }
        if distance > 1
            && pair[0] < end[0]
            && pair[1] < end[1]
            && keys[0] == keys[1]
            && readers[0].same(pair[0], &readers[1], pair[1], ignore)
        {
            return Some(pair);
        }
        for side in 0..2 {
            let row = pair[side];
            if row >= end[side] {
                continue;
            }
            let key = keys[side];
            let other = 1 - side;
            if distance > 1
                && let Some(candidate) = rows[other].find(key, |at| {
                    readers[side].same(row, &readers[other], at, ignore)
                })
            {
                let mut matched = pair;
                matched[other] = candidate;
                return Some(matched);
            }
            rows[side].insert(key, row, end[side], |at| {
                readers[side].same(row, &readers[side], at, ignore)
            });
        }
    }
    None
}

// Most gaps resolve within a few lines. Allocate the larger directory only
// after a long mismatch, and reuse it without clearing untouched buckets.
#[derive(Default)]
struct Rows {
    near: Positions,
    far: Positions,
}

impl Rows {
    fn reset(&mut self) {
        self.near.reset();
        self.far.reset();
    }

    fn find(&self, key: u64, same: impl Fn(usize) -> bool) -> Option<usize> {
        self.far
            .find(key, &same)
            .or_else(|| self.near.find(key, same))
    }

    fn insert(&mut self, key: u64, row: usize, end: usize, same: impl Fn(usize) -> bool) {
        if self.near.links.len() < GROUP {
            self.near.insert(key, row, GROUP, same);
        } else {
            self.far.insert(key, row, end - row, same);
        }
    }
}

// The row number is implicit in the link's position. A bucket or link holds
// a one-based offset and nine filter bits. Only an actual line comparison
// can accept a candidate. At eight million lines this uses one u32 per row
// plus at most 2^20 bucket heads and their reset list, all local to align().
const ROW_BITS: u32 = 23;
const ROW_MASK: u32 = (1 << ROW_BITS) - 1;
const _: () = assert!(super::source::MAX_ROWS <= ROW_MASK as usize);

#[derive(Default)]
struct Positions {
    first: usize,
    heads: Vec<u32>,
    touched: Vec<u32>,
    links: Vec<u32>,
}

impl Positions {
    fn reset(&mut self) {
        for slot in self.touched.drain(..) {
            self.heads[slot as usize] = 0;
        }
        self.links.clear();
    }

    fn slot(&self, key: u64) -> usize {
        key as usize & (self.heads.len() - 1)
    }

    fn tag(key: u64) -> u32 {
        (key >> 32) as u32 & !ROW_MASK
    }

    fn find(&self, key: u64, same: impl Fn(usize) -> bool) -> Option<usize> {
        if self.links.is_empty() {
            return None;
        }
        let mut entry = self.heads[self.slot(key)];
        let tag = Self::tag(key);
        while entry != 0 {
            let index = (entry & ROW_MASK) as usize - 1;
            let row = self.first + index;
            if entry & !ROW_MASK == tag && same(row) {
                return Some(row);
            }
            entry = self.links[index];
        }
        None
    }

    fn insert(&mut self, key: u64, row: usize, remaining: usize, same: impl Fn(usize) -> bool) {
        if self.links.is_empty() {
            self.first = row;
            if self.heads.is_empty() {
                self.heads
                    .resize(remaining.div_ceil(8).next_power_of_two(), 0);
            }
        }
        debug_assert_eq!(row, self.first + self.links.len());
        // Repeated blank lines or identical log records must not build a
        // chain proportional to the run length. Keep the first occurrence.
        if self.find(key, same).is_some() {
            self.links.push(0);
            return;
        }
        let slot = self.slot(key);
        let old = self.heads[slot];
        if old == 0 {
            self.touched.push(slot as u32);
        }
        self.links.push(old);
        self.heads[slot] = Self::tag(key) | self.links.len() as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_every_colliding_candidate_and_clear_reused_buckets() {
        let mut rows = Rows::default();
        let key = u64::MAX;
        for base in [0, 500_000, 9] {
            rows.reset();
            assert_eq!(rows.find(key, |_| true), None);
            let end = base + 2 * GROUP + 7;
            for row in base..end {
                rows.insert(key, row, end, |_| false);
            }
            for expected in [
                base,
                base + GROUP - 1,
                base + GROUP,
                base + GROUP + 1,
                end - 1,
            ] {
                assert_eq!(rows.find(key, |row| row == expected), Some(expected));
            }
            assert_eq!(rows.find(key, |row| row == end), None);
        }
    }

    #[test]
    fn repeated_rows_leave_short_candidate_chains() {
        use std::cell::Cell;
        let mut rows = Rows::default();
        for row in 0..25_000 {
            rows.insert(42, row, 25_000, |_| true);
        }
        let visits = Cell::new(0);
        assert!(
            rows.find(42, |_| {
                visits.set(visits.get() + 1);
                false
            })
            .is_none()
        );
        assert_eq!(visits.get(), 2);
        assert_eq!(rows.find(42, |row| row == 0), Some(0));
        assert_eq!(rows.find(42, |row| row >= GROUP), Some(GROUP));
    }
}
