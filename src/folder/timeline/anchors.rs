//! Follow edits only if their contents, neighbors, occurrence counts and
//! relative order match both when journaling and when reopening a batch.
use super::{Digest, Sample, Sha256};
use base64::{Engine as _, engine::general_purpose::STANDARD_NO_PAD};
use std::collections::HashMap;

const MAX_LINES: usize = 250_000;

fn groups(rows: &[Sample]) -> impl Iterator<Item = &[Sample]> {
    rows.chunk_by(|a, b| a.line.checked_add(1) == Some(b.line))
}

pub(super) fn boundary(
    lines: &[&str],
    start: usize,
    end: usize,
    bytes: &mut usize,
) -> Option<String> {
    let mut hash = Sha256::new();
    for neighbor in [
        start.checked_sub(1).and_then(|i| lines.get(i)),
        lines.get(end),
    ] {
        if let Some(line) = neighbor {
            *bytes = bytes.checked_sub(line.len())?;
            hash.update((line.len() as u64).to_le_bytes());
            hash.update(line.as_bytes());
        } else {
            // File boundaries are distinct from blank lines.
            hash.update(u64::MAX.to_le_bytes());
        }
    }
    Some(STANDARD_NO_PAD.encode(hash.finalize()))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Location {
    pub start: usize,
    pub end: usize,
    // Whole blocks can change length. For individual lines the caller
    // checks each line in a group independently for partial restoration.
    pub restored: bool,
}

#[derive(Default)]
struct Occurrences {
    indices: Vec<usize>,
    found: Vec<Location>,
}

type Targets<'a> = HashMap<&'a str, Occurrences>;

struct Scan<'a> {
    lines: &'a [&'a str],
    candidates: HashMap<&'a str, Vec<usize>>,
    starts: usize,
    comparisons: usize,
    bytes: usize,
}

impl<'a> Scan<'a> {
    fn new(lines: &'a [&'a str]) -> Self {
        Self {
            lines,
            candidates: HashMap::new(),
            starts: 100_000,
            comparisons: 1_000_000,
            bytes: 32 << 20,
        }
    }

    fn index(&mut self) -> HashMap<&'a str, Vec<usize>> {
        for (i, line) in self.lines.iter().enumerate() {
            if let Some(hits) = self.candidates.get_mut(line) {
                hits.push(i);
            }
        }
        std::mem::take(&mut self.candidates)
    }

    fn accept(&mut self, targets: &mut Targets<'_>, at: Location) -> Option<()> {
        let key = boundary(self.lines, at.start, at.end, &mut self.bytes)?;
        if let Some(matches) = targets.get_mut(key.as_str()) {
            if matches.found.len() >= matches.indices.len() {
                return None;
            }
            matches.found.push(at);
        }
        Some(())
    }
}

// Repeated edits with the same text and boundary are interchangeable until
// the user picks a particular occurrence. Require a one-to-one mapping in
// file order. An extra copy, a missing neighbor or an overlap rejects the
// entire mapping, including when a different group has moved past it.
fn ordered<'a>(targets: impl Iterator<Item = Targets<'a>>, count: usize) -> Option<Vec<Location>> {
    let mut positions = vec![None; count];
    for group in targets {
        for mut hits in group.into_values() {
            if hits.indices.len() != hits.found.len() {
                return None;
            }
            hits.found.sort_unstable_by_key(|hit| hit.start);
            for (index, hit) in hits.indices.into_iter().zip(hits.found) {
                positions[index] = Some(hit);
            }
        }
    }
    let positions = positions.into_iter().collect::<Option<Vec<_>>>()?;
    positions
        .windows(2)
        .all(|pair| pair[0].end < pair[1].start)
        .then_some(positions)
}

fn positions(text: &str, rows: &[Sample], anchors: &[String]) -> Option<Vec<usize>> {
    let lines = text.split('\n').take(MAX_LINES + 1).collect::<Vec<_>>();
    if lines.len() > MAX_LINES || anchors.len() != groups(rows).count() {
        return None;
    }
    let mut scan = Scan::new(&lines);
    let mut queries = HashMap::<Vec<(&str, &str)>, Targets>::new();
    for (i, (group, anchor)) in groups(rows).zip(anchors).enumerate() {
        scan.candidates.entry(&group[0].before).or_default();
        scan.candidates.entry(&group[0].after).or_default();
        let key = group
            .iter()
            .map(|r| (r.before.as_str(), r.after.as_str()))
            .collect();
        queries
            .entry(key)
            .or_default()
            .entry(anchor)
            .or_default()
            .indices
            .push(i);
    }
    let candidates = scan.index();
    for (group, targets) in &mut queries {
        for first in [group[0].0, group[0].1] {
            'candidate: for &start in &candidates[first] {
                scan.starts = scan.starts.checked_sub(1)?;
                let end = start + group.len();
                let Some(slice) = lines.get(start..end) else {
                    continue;
                };
                for (line, &(before, after)) in slice.iter().zip(group) {
                    scan.comparisons = scan.comparisons.checked_sub(1)?;
                    scan.bytes = scan.bytes.checked_sub(line.len())?;
                    if *line != before && *line != after {
                        continue 'candidate;
                    }
                }
                scan.accept(
                    targets,
                    Location {
                        start,
                        end,
                        restored: false,
                    },
                )?;
            }
        }
    }
    let positions = ordered(queries.into_values(), anchors.len())?;
    Some(
        positions
            .into_iter()
            .flat_map(|at| at.start + 1..=at.end)
            .collect(),
    )
}

// Block text includes line terminators. Match the exact byte span on
// whole line boundaries. An empty side denotes a gap, including at EOF.
pub(super) fn block_positions(
    text: &str,
    lines: &[&str],
    offsets: &[usize],
    rows: &[Sample],
    anchors: &[String],
) -> Option<Vec<Location>> {
    if rows.len() != anchors.len() {
        return None;
    }
    let mut scan = Scan::new(lines);
    let mut queries = HashMap::<(&str, &str), Targets>::new();
    for (i, (row, anchor)) in rows.iter().zip(anchors).enumerate() {
        for value in [&row.before, &row.after] {
            if let Some(first) = value.split_inclusive('\n').next() {
                scan.candidates.entry(first).or_default();
            }
        }
        queries
            .entry((&row.before, &row.after))
            .or_default()
            .entry(anchor)
            .or_default()
            .indices
            .push(i);
    }
    let candidates = scan.index();
    for (&(before, after), targets) in &mut queries {
        for (value, restored) in [(before, false), (after, true)] {
            let starts = value
                .split_inclusive('\n')
                .next()
                .map(|line| &candidates[line]);
            let count = value.split_inclusive('\n').count();
            let n = starts.map_or(offsets.len(), Vec::len);
            scan.starts = scan.starts.checked_sub(n)?;
            for i in 0..n {
                let start = starts.map_or(i, |hits| hits[i]);
                let end = start + count;
                let Some(&right) = offsets.get(end) else {
                    continue;
                };
                if right - offsets[start] != value.len() {
                    continue;
                }
                scan.bytes = scan.bytes.checked_sub(value.len())?;
                if &text[offsets[start]..right] == value {
                    scan.accept(
                        targets,
                        Location {
                            start,
                            end,
                            restored,
                        },
                    )?;
                }
            }
        }
    }
    ordered(queries.into_values(), rows.len())
}

pub(super) fn record(text: &str, rows: &[Sample]) -> Vec<String> {
    let mut bytes = 32usize << 20;
    let anchors = {
        let lines = text.split('\n').take(MAX_LINES + 1).collect::<Vec<_>>();
        if lines.len() > MAX_LINES {
            return vec![];
        }
        groups(rows)
            .map(|g| {
                let start = g[0].line.checked_sub(1)?;
                boundary(&lines, start, start + g.len(), &mut bytes)
            })
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default()
    };
    if positions(text, rows, &anchors)
        .is_some_and(|p| p.into_iter().eq(rows.iter().map(|r| r.line)))
    {
        anchors
    } else {
        vec![]
    }
}

pub(super) fn align(text: &str, rows: &mut [Sample], anchors: &[String]) -> Option<bool> {
    let mut moved = false;
    let positions = positions(text, rows, anchors)?;
    for (row, position) in rows.iter_mut().zip(positions) {
        moved |= row.position_for_review(position);
    }
    Some(moved)
}
