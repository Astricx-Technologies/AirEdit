//! Source-order indexes for differences matched by a JSON or table key.
//! Several thousand properties can share a single physical line.
use super::*;

#[derive(Default)]
pub(super) struct Records {
    bytes: Vec<usize>,
    groups: Vec<Group>,
}

#[derive(Clone, Copy)]
pub(super) struct Group {
    pub index: usize,
    pub shared: bool,
}

impl Records {
    pub(super) fn new(items: &[keyed::Change], side: usize, diff: &Alignment) -> Self {
        // Each change compares a disjoint field or a whole record, never
        // both. Empty insertion points at the same byte precede values.
        let mut bytes: Vec<usize> = (0..items.len()).collect();
        bytes.sort_unstable_by_key(|&i| {
            let span = &items[i].spans[side];
            (span.start, span.end, i)
        });
        let groups = bytes
            .chunk_by(|&a, &b| diff.hunks.at(a)[side] == diff.hunks.at(b)[side])
            .map(|g| Group {
                index: g[0],
                shared: g.len() > 1,
            })
            .collect();
        Self { bytes, groups }
    }

    pub(super) fn field(
        &self,
        items: &[keyed::Change],
        side: usize,
        offset: usize,
    ) -> Option<usize> {
        let i = self
            .bytes
            .partition_point(|&idx| items[idx].spans[side].start <= offset)
            .checked_sub(1)?;
        let index = self.bytes[i];
        let value = &items[index].spans[side];
        value.contains(&offset).then_some(index)
    }
}

impl PreparedComparison {
    /// One representative per distinct source range. For shared rows the
    /// selected field owns the arrow. Otherwise paint just the change mark.
    pub(super) fn visible_groups(
        &self,
        side: usize,
        top: usize,
        bottom: usize,
        selected: Option<usize>,
    ) -> impl Iterator<Item = Group> + '_ {
        let hunks = &self.alignment.hunks;
        let order = &self.by_line[side].groups;
        let above = |span: &Range<usize>| span.end.max(span.start + 1) <= top;
        let first = if order.is_empty() {
            hunks.partition_point(|h| above(&h[side]))
        } else {
            order.partition_point(|g| above(&hunks.at(g.index)[side]))
        };
        let group = move |index| {
            if order.is_empty() {
                Group {
                    index,
                    shared: false,
                }
            } else {
                order[index]
            }
        };
        let count = if order.is_empty() {
            hunks.len()
        } else {
            order.len()
        };
        let active = selected.and_then(|i| hunks.get(i).map(|h| (i, h)));
        (first..count)
            .map(group)
            .take_while(move |g| hunks.at(g.index)[side].start <= bottom)
            .map(move |mut g| {
                if g.shared
                    && let Some((index, h)) = &active
                    && hunks.at(g.index)[side] == h[side]
                {
                    g.index = *index;
                }
                g
            })
    }

    pub(super) fn visible_changes(
        &self,
        side: usize,
        top: usize,
        bottom: usize,
    ) -> impl Iterator<Item = usize> + '_ {
        self.visible_groups(side, top, bottom, None)
            .filter(|g| !g.shared)
            .map(|g| g.index)
    }

    // When a keyed pane scrolls out of the current record, follow the
    // physical order of this file. Never guess between overlapping fields.
    pub(super) fn visible_record(
        &self,
        side: usize,
        top: usize,
        bottom: usize,
        selected: Option<usize>,
    ) -> Option<usize> {
        if let Some(index) = selected
            && let Some(ranges) = self.alignment.hunks.get(index)
        {
            let r = &ranges[side];
            if r.start <= bottom && r.end > top {
                return selected;
            }
        }
        self.visible_changes(side, top, bottom).next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compare_orders(before: &str, after: &str) -> PreparedComparison {
        Comparison {
            revisions: [0; 2],
            ids: [1, 2],
            page: None,
            original: "one.json".into(),
            modified: "two.json".into(),
            before: before.to_owned().into(),
            after: after.to_owned().into(),
            ignore: false,
            keyed: Some(keyed::Options {
                path: "/orders".into(),
                key: "orderId".into(),
                ignore: String::new(),
                delimiter: None,
            }),
        }
        .prepare_checked()
        .unwrap()
    }

    #[test]
    fn reversed_keyed_selection_uses_both_exact_fields_even_on_one_line() {
        let a = r#"{"orders":[{"orderId":1,"qty":4,"price":98},{"orderId":2,"price":5}]}"#;
        let b = r#"{"orders":[{"orderId":2,"price":0},{"orderId":1,"qty":2,"price":11}]}"#;
        let original = compare_orders(a, b);
        let swapped = compare_orders(b, a);
        let records = original.records.unwrap();
        assert_eq!(records.len(), 3);
        let reversed = swapped.records.as_ref().unwrap();
        for change in records {
            let [left, right] = change.spans;
            let index = swapped
                .swapped_change([right.clone(), left.clone()])
                .unwrap();
            assert_eq!(reversed[index].label, change.label);
            assert_eq!(
                swapped.swapped_change([right, left.start..left.end + 1]),
                None
            );
        }
    }

    #[test]
    fn compact_reordered_json_paints_one_target_for_ten_thousand_changes() {
        let orders = |reverse: bool| {
            let rows = (0..10_000)
                .map(|i| {
                    let id = if reverse { 9_999 - i } else { i };
                    let price = id + if reverse { 20_000 } else { 10_000 };
                    format!(r#"{{"orderId":{id},"price":{price}}}"#)
                })
                .collect::<Vec<_>>();
            format!(r#"{{"orders":[{}]}}"#, rows.join(","))
        };
        let a = orders(false);
        let b = orders(true);
        let diff = compare_orders(&a, &b);
        assert_eq!(diff.alignment.hunks.len(), 10_000);
        let chosen = diff.change_at(0, a.find("14242").unwrap() as i32).unwrap();
        assert_eq!(
            diff.change_at(1, b.find("24242").unwrap() as i32 + 3),
            Some(chosen)
        );
        for side in 0..2 {
            assert_eq!(diff.change_at(side, 0), None);
            assert_eq!(diff.visible_record(side, 0, 0, None), None);
            assert_eq!(diff.visible_record(side, 0, 0, Some(chosen)), Some(chosen));
            let mut groups = diff.visible_groups(side, 0, 0, Some(chosen));
            let one = groups.next().unwrap();
            assert!(one.shared);
            assert_eq!(one.index, chosen);
            assert!(groups.next().is_none());
        }
    }

    #[test]
    fn scrolling_tracks_the_displayed_order_and_does_not_guess_between_fields() {
        let a = r#"{"orders":[
{"orderId":1,"price":101,"count":100},
{"orderId":2,"price":102,"count":100},
{"orderId":3,"price":103,"count":100}
]}"#;
        let b = r#"{"orders":[
{"orderId":3,"price":203,"count":100},
{"orderId":2,"price":202,"count":200},
{"orderId":1,"price":201,"count":100}
]}"#;
        let diff = compare_orders(a, b);
        let at = |v: &str| diff.change_at(0, a.find(v).unwrap() as i32).unwrap();
        let (first, second, third) = (at("101"), at("102"), at("103"));
        assert_eq!(
            diff.change_at(1, b.find("orderId").unwrap() as i32),
            Some(third)
        );
        assert_eq!(diff.visible_record(1, 1, 2, Some(first)), Some(third));
        assert_eq!(diff.visible_record(1, 1, 2, Some(second)), Some(second));
        assert_eq!(diff.visible_record(1, 2, 2, Some(first)), None);
        assert_eq!(diff.visible_record(0, 1, 1, Some(third)), Some(first));
        assert_eq!(diff.visible_record(0, 4, 4, Some(first)), None);
    }
}
