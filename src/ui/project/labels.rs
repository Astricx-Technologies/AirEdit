//! Measure the widest visible entry at each depth. Live resizing only
//! consults this small table, never the entire project.
use super::*;
use std::collections::HashMap;

pub(super) const DEPTH: usize = 12;
pub(super) const STEP: i32 = 13;
pub(super) const PADDING: i32 = 49;
pub(super) const RAIL: i32 = 13;
const LABEL_SPACE: i32 = 100;

impl Item {
    pub(super) fn level(&self) -> i32 {
        self.depth.min(DEPTH as i32)
    }
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Widths {
    widest: [i32; DEPTH + 1],
    occurrences: [usize; DEPTH + 1],
}

impl Widths {
    pub(super) fn include(&mut self, item: &Item) {
        let level = item.level() as usize;
        let width = item.width - item.level() * STEP;
        if width > self.widest[level] {
            self.widest[level] = width;
            self.occurrences[level] = 1;
        } else if width == self.widest[level] {
            self.occurrences[level] += 1;
        }
    }

    // A rescan is necessary only after removing the last widest label at
    // this depth. Keep a fixed number of counters even for very large trees.
    pub(super) fn remove(&mut self, item: &Item) -> bool {
        let level = item.level() as usize;
        if self.widest[level] != item.width - item.level() * STEP {
            return false;
        }
        self.occurrences[level] -= 1;
        self.occurrences[level] == 0
    }

    fn step(&self, viewport: i32) -> i32 {
        let depth = self.widest.iter().rposition(|&v| v > 0).unwrap_or(0).max(1) as i32;
        ((viewport - LABEL_SPACE - PADDING) / depth).clamp(5, STEP)
    }

    fn widest(&self, step: i32) -> i32 {
        self.widest
            .iter()
            .enumerate()
            .filter(|&(_, w)| *w > 0)
            .map(|(depth, w)| w + depth as i32 * step)
            .max()
            .unwrap_or(0)
    }

    pub(super) fn preferred(&self) -> i32 {
        self.widest(STEP)
    }

    pub(super) fn content(&self, table_width: i32) -> i32 {
        self.widest(self.step(table_width - RAIL))
    }

    pub(super) fn indent(&self, item: &Item, table_width: i32) -> i32 {
        item.level() * self.step(table_width - RAIL)
    }
}

// Files of a folder are contiguous and already sorted by the indexer.
// Compare just the two adjacent names, only on a clipped label cache miss.
fn compact_item(items: &[Item], index: usize, width: i32, measure: impl Fn(&str) -> f64) -> String {
    let item = &items[index];
    let name = &item.label;
    let normal = compact_name(name, f64::from(width), &measure);
    if item.folder || normal == *name {
        return normal;
    }
    let offset = [index.checked_sub(1), Some(index + 1)]
        .into_iter()
        .flatten()
        .filter_map(|i| items.get(i))
        .filter(|other| !other.folder && other.depth == item.depth)
        .map(|other| titles::common_prefix(name, &other.label))
        .filter(|&i| i < name.len())
        .max()
        .unwrap_or_default();
    titles::distinguish(name, offset, &normal, "", width, &measure).unwrap_or(normal)
}

// Only keep labels in a small working set. Scrolling sideways always exposes
// the actual full name, even in the middle of a very long directory listing.
#[derive(Default)]
pub(super) struct Labels(HashMap<usize, (i32, String)>);

impl Labels {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn caption<'a>(
        &'a mut self,
        index: usize,
        items: &'a [Item],
        available: i32,
        scrolling: bool,
    ) -> &'a str {
        let item = &items[index];
        if scrolling || item.width - item.inset() <= available {
            return &item.label;
        }
        if self.0.len() >= 256 && !self.0.contains_key(&index) {
            self.clear();
        }
        let cached = self.0.entry(index).or_insert((-1, String::new()));
        if cached.0 != available {
            *cached = (available, compact_item(items, index, available, d::width));
        }
        &cached.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn files(names: &[&str]) -> Vec<Item> {
        names
            .iter()
            .map(|&label| Item {
                label: label.to_owned(),
                path: label.into(),
                depth: 5,
                folder: false,
                width: PADDING + 5 * STEP + 300,
            })
            .collect()
    }

    #[test]
    fn clipped_siblings_show_the_different_word_and_leave_standalone_labels_alone() {
        let items = files(&[
            "annual-shipment-north-tax-rules.rs",
            "annual-shipment-south-tax-rules.rs",
            "independent-price-reports-template.rs",
        ]);
        let measure = |s: &str| s.chars().count() as f64 * 7.;
        for width in [78, 100, 118, 240] {
            let [a, b, c] = [0, 1, 2].map(|i| compact_item(&items, i, width, measure));
            assert!(a.contains("north") && b.contains("south"), "{a} vs {b}");
            assert!(measure(&a) <= f64::from(width) && measure(&b) <= f64::from(width));
            assert_eq!(c, compact_name(&items[2].label, f64::from(width), measure));
        }
    }

    #[test]
    fn clipped_siblings_preserve_composed_characters_and_literal_prefixes() {
        use unicode_segmentation::UnicodeSegmentation;
        let items = files(&[
            "Compare: stored · demo-👨🏽‍💻-export.json",
            "Compare: stored · demo-👩🏽‍💻-export.json",
        ]);
        let measure = |s: &str| s.graphemes(true).count() as f64 * 8.;
        for (i, symbol) in ["👨🏽‍💻", "👩🏽‍💻"].iter().enumerate() {
            let text = compact_item(&items, i, 96, measure);
            assert!(text.contains(symbol), "{text}");
            assert_eq!(compact_item(&items, i, 500, measure), items[i].label);
        }
    }

    #[test]
    fn deep_file_names_keep_their_distinguishing_suffix() {
        let mut widths = Widths::default();
        let names = [
            "ShipmentDeliveryAddressValidator142.java",
            "ShipmentDeliveryAddressValidator143.java",
        ];
        for name in names {
            widths.include(&Item {
                path: name.into(),
                label: name.into(),
                depth: 7,
                folder: false,
                width: PADDING + 7 * STEP + 260,
            });
        }
        let viewport = 218;
        let room = viewport - PADDING - 7 * widths.step(viewport);
        assert!(room >= LABEL_SPACE);
        let clipped =
            names.map(|n| compact_name(n, f64::from(room), |s| s.chars().count() as f64 * 7.0));
        assert!(clipped[0].ends_with("142.java") && clipped[1].ends_with("143.java"));
        assert!(widths.content(viewport + RAIL) > viewport);
        assert_eq!(widths.content(510), widths.preferred());
        assert_eq!(widths.step(510), STEP);
    }
}
