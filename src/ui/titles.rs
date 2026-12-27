//! Keep the text that distinguishes similar files visible when space runs out.
//! Full labels, tooltips and accessibility strings remain unchanged.
use super::tab_label;
use crate::buffer::cluster_edge;
use unicode_segmentation::UnicodeSegmentation;

/// Byte offset of the first different grapheme from the closest sorted
/// neighbour. Compute once per tab list, never during scrolling or painting.
pub(crate) fn differences(labels: &[String]) -> Vec<usize> {
    let mut offsets = vec![0; labels.len()];
    let mut order: Vec<_> = (0..labels.len()).collect();
    order.sort_unstable_by_key(|&i| labels[i].as_str());
    for pair in order.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let (left, right) = (&labels[a], &labels[b]);
        let prefix = common_prefix(left, right);
        for i in [a, b] {
            if prefix < labels[i].len() {
                offsets[i] = offsets[i].max(prefix);
            }
        }
    }
    offsets
}

pub(super) fn common_prefix(left: &str, right: &str) -> usize {
    if left == right || left.as_bytes().first() != right.as_bytes().first() {
        return 0;
    }
    left.graphemes(true)
        .zip(right.graphemes(true))
        .take_while(|(l, r)| l == r)
        .map(|(g, _)| g.len())
        .sum()
}

pub(crate) fn fit(
    name: &str,
    difference: usize,
    width: i32,
    measure: impl Fn(&str) -> f64,
) -> String {
    // The compare icon already identifies the operation. Spend the available
    // space on the filename when the full caption would become just "Compare".
    // Differences were computed on the original string, including the prefix.
    const PREFIX: &str = "Compare: ";
    let (name, difference) = match name.strip_prefix(PREFIX) {
        Some(file) if !file.is_empty() && measure(name) > f64::from(width) => {
            (file, difference.saturating_sub(PREFIX.len()))
        }
        _ => (name, difference),
    };
    let normal = tab_label(name, width, &measure);
    if difference == 0
        || normal == name
        || name.starts_with("Private · ")
        || !name.is_char_boundary(difference)
    {
        return normal;
    }
    let mut value = name;
    let mut offset = difference;
    let mut visible = normal.as_str();
    let mut base = "";
    if let Some((file, dir)) = name.split_once(" · ") {
        let start = name.len() - dir.len();
        if difference >= start {
            offset -= start;
            value = dir;
            base = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
            visible = normal.split_once(" · ").map_or("", |(_, s)| s);
            if visible != dir && !base.is_empty() {
                // A chopped prefix like "shipment-pr" wastes the few pixels
                // that tell a user which file will receive an edit. Keep the
                // whole distinguishing component before shortening the stem.
                let separator = |c: char| matches!(c, '-' | '/' | '_' | '.' | ' ');
                let before = dir[..offset].rsplit(separator).next().unwrap_or("");
                let after = dir[offset..].split(separator).next().unwrap_or("");
                if !after.is_empty() {
                    let component = &dir[offset - before.len()..offset + after.len()];
                    let room = f64::from(width);
                    if measure(component) <= room {
                        let suffix = format!(" · {component}");
                        let mut stem = "";
                        for (i, g) in base.grapheme_indices(true).take(64) {
                            let part = &base[..i + g.len()];
                            let end = if part == base { "" } else { "…" };
                            if measure(&format!("{part}{end}{suffix}")) > room {
                                break;
                            }
                            stem = part;
                        }
                        if stem.graphemes(true).take(3).count() < 3 && stem != base {
                            return component.to_owned();
                        }
                        let end = if stem == base { "" } else { "…" };
                        return format!("{stem}{end}{suffix}");
                    }
                }
            }
        }
    }
    distinguish(value, offset, visible, base, width, measure).unwrap_or(normal)
}

// File rows can use the same clipping strategy as tab titles without
// interpreting literal filename text as an operation or a folder suffix.
pub(super) fn distinguish(
    value: &str,
    offset: usize,
    visible: &str,
    base: &str,
    width: i32,
    measure: impl Fn(&str) -> f64,
) -> Option<String> {
    let different = value.get(offset..)?.graphemes(true).next()?;
    if visible.starts_with(&value[..offset + different.len()])
        || visible.ends_with(&value[offset..])
    {
        return None;
    }

    // Include a little context before a differing digit or letter. Prefer
    // a word boundary in names like shipment-staging and ShipmentStaging.
    let mut start = offset;
    for (i, cluster) in value[..offset].grapheme_indices(true).rev().take(3) {
        if !cluster.starts_with(char::is_alphanumeric)
            || value[start..].starts_with(char::is_uppercase)
        {
            break;
        }
        start = i;
    }
    let width = f64::from(width);
    let mut prefix = String::new();
    if !base.is_empty() && measure(base) + measure(" · ") <= width * 0.5 {
        prefix = format!("{base} · ");
    }
    let mut out = String::new();
    for (i, cluster) in value[offset..].grapheme_indices(true).take(64) {
        let end = offset + i + cluster.len();
        let left = if start > 0 { "…" } else { "" };
        let right = if end < value.len() { "…" } else { "" };
        let candidate = format!("{prefix}{left}{}{right}", &value[start..end]);
        if measure(&candidate) > width {
            break;
        }
        out = candidate;
    }
    if out.is_empty() {
        let middle = format!("…{different}…");
        if measure(&middle) <= width {
            return Some(middle);
        }
        return None;
    }
    Some(out)
}

/// Unified mode must show both names. A short side yields its spare room.
pub(crate) fn combined(
    names: [&str; 2],
    differences: [usize; 2],
    width: i32,
    measure: impl Fn(&str) -> f64,
) -> String {
    let sep = "  →  ";
    let room = (width - measure(sep).ceil() as i32).max(0);
    let [a, b] = names.map(|s| measure(s).ceil() as i32);
    let left = a.min(room / 2 + (room / 2 - b).max(0));
    let one = fit(names[0], differences[0], left, &measure);
    let two = fit(names[1], differences[1], room - left, &measure);
    format!("{one}{sep}{two}")
}

/// When both sides of the match follow left-to-right reading order, the
/// native widths of the two prefixes locate it without splitting the text
/// into separate shaping runs. For mixed direction or unknown scripts only
/// a whole-title highlight can be positioned reliably from those widths.
pub(super) fn mark_range(
    text: &str,
    span: std::ops::Range<usize>,
) -> Option<std::ops::Range<usize>> {
    if span.is_empty() || text.get(span.clone()).is_none() {
        return None;
    }
    let start = cluster_edge(text, span.start, false);
    let end = cluster_edge(text, span.end, true);
    if (start == 0 && end == text.len())
        || text.chars().all(|c| {
            matches!(c,
                '\0'..='\u{058f}' // Latin, combining marks, Greek, Cyrillic, Armenian
                | '\u{0900}'..='\u{1fff}' // Indic, Southeast Asian and extended Latin
                | '\u{2000}'..='\u{200e}' | '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205f}'
                | '\u{2100}'..='\u{2bff}' // symbols and punctuation, without bidi controls
                | '\u{2e80}'..='\u{d7ff}' | '\u{f900}'..='\u{faff}' // CJK, Kana, Hangul
                | '\u{fe00}'..='\u{fe0f}' | '\u{ff01}'..='\u{ffef}'
                | '\u{1f000}'..='\u{1faff}' | '\u{20000}'..='\u{323af}'
            )
        })
    {
        Some(start..end)
    } else {
        None
    }
}

pub(super) fn elide(
    text: &str,
    width: i32,
    tail: bool,
    measure: impl Fn(&str) -> f64,
) -> std::borrow::Cow<'_, str> {
    if measure(text) <= f64::from(width) {
        return text.into();
    }
    let room = f64::from(width) - measure("…");
    let mut low = 0;
    let mut high = text.len();
    // Search in bytes, rounding each probe to a scalar boundary. Adjust
    // only the final cut for the complete shaped cluster.
    while low < high {
        let mut mid = (low + high).div_ceil(2);
        let boundary = |n| text.is_char_boundary(if tail { text.len() - n } else { n });
        while !boundary(mid) {
            mid += 1;
        }
        let probe = if tail {
            &text[text.len() - mid..]
        } else {
            &text[..mid]
        };
        if measure(probe) <= room {
            low = mid;
        } else {
            high = mid - 1;
            while !boundary(high) {
                high -= 1;
            }
        }
    }
    if tail {
        let cut = cluster_edge(text, text.len() - low, true);
        format!("…{}", &text[cut..]).into()
    } else {
        let cut = cluster_edge(text, low, false);
        format!("{}…", &text[..cut]).into()
    }
}

#[test]
fn palette_highlights_whole_graphemes_and_leaves_mixed_direction_runs_intact() {
    for (text, needle, cluster) in [
        ("guide 東京.rs", "東京", "東京"),
        ("Cafe\u{301} guide", "e", "e\u{301}"),
        ("name 👩🏽‍💻 order", "💻", "👩🏽‍💻"),
        ("list हिन्दी", "ह", "हि"),
        ("🇮🇳 file", "🇮", "🇮🇳"),
        ("עברית", "עברית", "עברית"),
    ] {
        let i = text.find(needle).unwrap();
        let marked = mark_range(text, i..i + needle.len()).unwrap();
        assert_eq!(&text[marked], cluster);
    }
    assert!(mark_range("abc العربية", 0..3).is_none());
    assert!(mark_range("abc\u{202e}xyz", 0..3).is_none());
}

#[test]
fn menu_truncation_never_orphans_a_combining_mark_or_a_joined_emoji() {
    let measure = |s: &str| s.chars().count() as f64;
    for joined in ["e\u{301}", "हि", "क्ष", "🇮🇳", "👩🏽‍💻"] {
        let text = format!("A{joined}B");
        for w in 2..text.chars().count() as i32 {
            assert_eq!(elide(&text, w, false, measure), "A…");
            assert_eq!(elide(&text, w, true, measure), "…B");
        }
        assert_eq!(elide(&text, 99, false, measure), text);
    }
}
