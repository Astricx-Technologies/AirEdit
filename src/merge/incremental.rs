//! On an ordinary edit only tags crossing a splice or within inserted text
//! can be new. Include a complete marker line on both sides, then expand
//! to whole previously validated conflict blocks. Untouched blocks after
//! the edit only need their byte offsets shifted.
use super::{Block, MARKERS, MAX_CONFLICTS, NO_EOL, blocks};
use std::ops::Range;

const PAD: i32 = 64;
const _: () = {
    let mut i = 0;
    while i < MARKERS.len() {
        assert!(MARKERS[i].len() + NO_EOL.len() + 5 < PAD as usize);
        i += 1;
    }
};

impl Block {
    fn shift(&mut self, delta: i32) {
        for range in [
            &mut self.span,
            &mut self.current,
            &mut self.original,
            &mut self.disk,
        ] {
            range.start += delta;
            range.end += delta;
        }
    }
}

/// The caller has one journalled edit since the last complete parse. The
/// reader rounds to valid UTF-8 offsets and returns the actual start byte.
/// A failed partial parse leaves the caller free to revalidate from scratch.
pub(crate) fn update(
    known: &mut Vec<Block>,
    (at, removed, inserted): (i32, i32, i32),
    len: i32,
    read: impl FnOnce(Range<i32>) -> (i32, String),
) -> bool {
    let delta = inserted - removed;
    let mut start = (at - PAD).max(0);
    let mut stop = (at + inserted + PAD).min(len);
    let first = known.partition_point(|b| b.span.end < start);
    let last = known.partition_point(|b| b.span.start <= stop - delta);
    if first < last {
        // Include the LF before the first tag unless the previous block
        // owns it. In that case it is already validated and unchanged.
        let floor = if first == 0 {
            0
        } else {
            known[first - 1].span.end
        };
        start = start.min(known[first].span.start - 1).max(floor);
        stop = stop.max(known[last - 1].span.end + delta);
    }
    let (origin, text) = read(start..stop);
    let Ok(mut fresh) = blocks(&text) else {
        return false;
    };
    if known.len() - (last - first) + fresh.len() > MAX_CONFLICTS {
        return false;
    }
    for b in &mut fresh {
        b.shift(origin);
    }
    if delta != 0 {
        for b in &mut known[last..] {
            b.shift(delta);
        }
    }
    known.splice(first..last, fresh);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(old: &str, at: usize, removed: usize, add: &str) {
        let mut known = blocks(old).unwrap();
        let mut current = old.to_owned();
        current.replace_range(at..at + removed, add);
        let valid = update(
            &mut known,
            (at as i32, removed as i32, add.len() as i32),
            current.len() as i32,
            |r| {
                let floor = |i: i32| {
                    (0..=i as usize)
                        .rev()
                        .find(|&n| current.is_char_boundary(n))
                        .unwrap()
                };
                let (a, b) = (floor(r.start), floor(r.end));
                (a as i32, current[a..b].to_owned())
            },
        );
        match blocks(&current) {
            Ok(want) => {
                assert!(valid, "missed valid edit at {at}");
                assert_eq!(known, want);
            }
            Err(_) => assert!(!valid, "accepted malformed edit at {at}"),
        }
    }

    #[test]
    fn matches_full_scan_at_every_boundary_including_adjacent_and_broken_markers() {
        let block =
            "<<<<<<< Current\n雪\n||||||| Original\noriginal\n======= Disk\ndisk\n>>>>>>> Disk\n";
        let gap = "βह\n".repeat(24);
        let old = format!("{gap}{block}{block}{gap}{block}{gap}");
        for (i, c) in old.char_indices() {
            apply(&old, i, c.len_utf8(), "");
            apply(&old, i, 0, "Δ\n");
            apply(&old, i, c.len_utf8(), "======= Disk");
        }
        let left = gap.len();
        apply(&old, left, block.len(), "");
        apply(&old, left, 2 * block.len() + gap.len(), block);
        apply(&old, old.len(), 0, block.trim_end());
        apply(&old, 0, old.len(), "plain");
    }

    #[test]
    fn single_keystroke_outside_conflicts_reads_a_small_window() {
        let mut blocks = vec![];
        assert!(update(&mut blocks, (8 << 20, 0, 1), 16 << 20, |r| {
            assert_eq!(r.len(), 129);
            (r.start, "x".repeat(r.len()))
        }));
    }
}
