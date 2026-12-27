//! Layout is computed once per page. Edges connect only visible, actual
//! parents, so a filter or page boundary never invents a relationship.
use super::*;
use crate::appearance::Palette;
use std::collections::HashMap;

const LANES: usize = 4;

#[derive(Default)]
pub(super) struct Graph {
    rows: Vec<Row>,
    lanes: usize,
}

#[derive(Default, Debug)]
struct Row {
    lane: usize,
    incoming: u8,
    outgoing: u8,
    links: u8,
    joined: Option<usize>,
    merge: bool,
}

fn mask(slots: &[Option<usize>; LANES]) -> u8 {
    slots
        .iter()
        .enumerate()
        .fold(0, |bits, (i, slot)| bits | (u8::from(slot.is_some()) << i))
}

impl Graph {
    pub(super) fn layout(commits: &[git::Commit]) -> Self {
        // Avoid crowding out the subject or drawing false connections
        // when many feature branches overlap in one viewport.
        Self::try_layout(commits).unwrap_or_else(|| Self {
            rows: commits
                .iter()
                .map(|c| Row {
                    merge: c.parents.len() > 1,
                    ..Row::default()
                })
                .collect(),
            lanes: 1,
        })
    }

    fn try_layout(commits: &[git::Commit]) -> Option<Self> {
        let positions: HashMap<_, _> = commits
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.as_str(), i))
            .collect();
        let mut slots = [None; LANES];
        let mut rows = Vec::with_capacity(commits.len());
        let mut lanes = 1;
        for (i, commit) in commits.iter().enumerate() {
            let lane = slots
                .iter()
                .position(|v| *v == Some(i))
                .or_else(|| slots.iter().position(Option::is_none))?;
            let mut row = Row {
                lane,
                incoming: mask(&slots),
                merge: commit.parents.len() > 1,
                ..Row::default()
            };
            slots[lane] = None;
            for parent in &commit.parents {
                let Some(&j) = positions.get(parent.as_str()).filter(|&&j| j > i) else {
                    continue;
                };
                let target = slots
                    .iter()
                    .position(|v| *v == Some(j))
                    .or_else(|| slots[lane].is_none().then_some(lane))
                    .or_else(|| slots.iter().position(Option::is_none))?;
                // A short branch may reach the common ancestor before
                // the main lane does. Bring it back to the left when
                // that lane arrives, keeping the main line straight.
                if !row.merge && target > lane && row.incoming & (1 << lane) != 0 {
                    slots[target] = None;
                    slots[lane] = Some(j);
                    row.joined = Some(target);
                    row.links |= 1 << lane;
                    continue;
                }
                slots[target] = Some(j);
                row.links |= 1 << target;
                lanes = lanes.max(target + 1);
            }
            row.outgoing = mask(&slots);
            lanes = lanes.max(lane + 1);
            rows.push(row);
        }
        Some(Self { rows, lanes })
    }

    pub(super) fn draw(
        &self,
        index: usize,
        (x, y, _, h): (i32, i32, i32, i32),
        selected: bool,
        bg: Color,
        p: Palette,
    ) -> i32 {
        let Some(row) = self.rows.get(index) else {
            return 44;
        };
        let pos = |i: usize| x + 22 + i as i32 * 17;
        // Keep custom accents and secondary lanes visible on either theme.
        let ink = |i: usize| {
            appearance::legible(
                match i {
                    0 => p.accent,
                    1 => Color::from_rgb(152, 79, 225),
                    2 => Color::from_rgb(0, 163, 126),
                    _ => Color::from_rgb(230, 132, 29),
                },
                p.focus,
            )
        };
        let mid = y + h / 2;
        let end = y + h;
        let node = pos(row.lane);
        for i in 0..self.lanes {
            let bit = 1 << i;
            let line = pos(i);
            let incoming = row.incoming & bit != 0;
            let outgoing = row.outgoing & bit != 0;
            d::set_draw_color(ink(i));
            if incoming {
                d::draw_rectf(line - 1, y, 2, mid - y);
            }
            if outgoing && (incoming || row.lane == i) {
                d::draw_rectf(line - 1, mid, 2, end - mid);
            }
            if row.joined == Some(i) {
                curve(line, node, mid, end);
            }
            if i != row.lane && row.links & bit != 0 {
                if incoming {
                    d::set_draw_color(ink(row.lane));
                }
                curve(node, line, mid, end);
            }
        }
        let dot = |r, color| {
            d::set_draw_color(color);
            appearance::fill_rounded(node - r, mid - r, 2 * r, 2 * r, r);
        };
        let color = ink(row.lane);
        if row.merge {
            dot(8, color);
            dot(6, bg);
            dot(4, color);
            if !selected {
                dot(2, bg);
            }
        } else {
            dot(if selected { 6 } else { 5 }, color);
            if !selected {
                dot(3, bg);
            }
        }
        44 + (self.lanes as i32 - 1) * 17
    }
}

fn curve(from: i32, to: i32, y: i32, end: i32) {
    let (a, b) = (f64::from(from), f64::from(to));
    let (top, bottom) = (f64::from(y), f64::from(end));
    let middle = (top + bottom) / 2.;
    d::begin_polygon();
    d::draw_curve(
        d::Coord(a - 1., top),
        d::Coord(a - 1., middle),
        d::Coord(b - 1., middle),
        d::Coord(b - 1., bottom),
    );
    d::draw_curve(
        d::Coord(b + 1., bottom),
        d::Coord(b + 1., middle),
        d::Coord(a + 1., middle),
        d::Coord(a + 1., top),
    );
    d::end_polygon();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn commit(id: &str, parents: &str) -> git::Commit {
        git::Commit {
            id: id.into(),
            parents: parents.split_whitespace().map(str::to_owned).collect(),
            author: String::new(),
            subject: String::new(),
            date: String::new(),
            day: String::new(),
        }
    }

    #[test]
    fn diamond_preserves_first_parent_and_rejoins() {
        let g = Graph::layout(&[
            commit("merge", "main feature"),
            commit("feature", "base"),
            commit("main", "base"),
            commit("base", ""),
        ]);
        assert_eq!(g.lanes, 2);
        let rows = &g.rows;
        assert!(rows[0].merge);
        assert_eq!((rows[0].links, rows[1].lane, rows[2].lane), (3, 1, 0));
        assert_eq!(rows[2].links, 1);
        assert_eq!(rows[2].joined, Some(1));
        assert_eq!(rows[3].lane, 0);
        assert_eq!(rows[3].outgoing, 0);
        for pair in rows.windows(2) {
            assert_eq!(pair[0].outgoing, pair[1].incoming);
        }
    }

    #[test]
    fn file_filters_and_page_boundaries_leave_gaps() {
        let g = Graph::layout(&[
            commit("latest", "omitted"),
            commit("older", "base"),
            commit("base", "offscreen"),
        ]);
        assert_eq!(g.lanes, 1);
        assert_eq!(g.rows[0].outgoing, 0);
        assert_eq!(g.rows[1].incoming, 0);
        assert_eq!(g.rows[1].outgoing, 1);
        assert_eq!(g.rows[2].outgoing, 0);
    }

    #[test]
    fn octopus_fallback_keeps_merge_without_unrelated_links() {
        let g = Graph::layout(&[
            commit("merge", "a b c d e"),
            commit("a", ""),
            commit("b", ""),
            commit("c", ""),
            commit("d", ""),
            commit("e", ""),
        ]);
        assert!(g.rows[0].merge);
        assert!(g.rows.iter().all(|r| r.links == 0));
    }
}
