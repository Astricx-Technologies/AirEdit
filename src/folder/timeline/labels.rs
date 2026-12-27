//! Preview hints come from the current, checked disk snapshot. Never
//! serialize neighboring text to the timeline or use these hints for edits.
use super::Sample;
use std::collections::HashMap;
use unicode_segmentation::UnicodeSegmentation;

impl Sample {
    pub(super) fn position_for_review(&mut self, line: usize) -> bool {
        if self.line == line {
            return false;
        }
        self.review_hint = Some(format!("From line {}", self.line).into_boxed_str());
        self.line = line;
        true
    }
}

// The same replacement may appear in several records. If the previous
// line repeats too, include the row above it, such as the order number.
pub(super) fn describe(text: &str, samples: &mut [Sample]) {
    if samples.len() < 2 {
        return;
    }
    let mut counts = HashMap::new();
    for row in samples.iter() {
        *counts.entry((&row.before, &row.after)).or_insert(0usize) += 1;
    }
    let repeated: Vec<_> = samples
        .iter()
        .map(|row| counts[&(&row.before, &row.after)] > 1)
        .collect();
    if !repeated.contains(&true) {
        return;
    }

    let mut lines = text.split('\n').enumerate().peekable();
    let (mut earlier, mut previous) = ("", "");
    let mut hints = Vec::with_capacity(samples.len());
    let mut shared = HashMap::new();
    for (row, repeat) in samples.iter().zip(&repeated) {
        while let Some((_, line)) = lines.next_if(|(n, _)| n + 1 < row.line) {
            let line = line.trim();
            // Keep the context bounded even for a very wide source row
            // followed by many empty edited lines.
            let mut end = line.len().min(256);
            while !line.is_char_boundary(end) {
                end -= 1;
            }
            let line = &line[..end];
            if !line.is_empty() {
                (earlier, previous) = (previous, line);
            }
        }
        if *repeat && !previous.is_empty() {
            *shared.entry(previous).or_insert(0usize) += 1;
        }
        hints.push((earlier, previous));
    }
    for ((sample, repeat), (earlier, previous)) in samples.iter_mut().zip(repeated).zip(hints) {
        if !repeat || previous.is_empty() {
            continue;
        }
        let mut label = String::new();
        if let Some(from) = &sample.review_hint {
            label.push_str(from);
            label.push_str("  ·  ");
        }
        let nearby = if shared[previous] > 1 && !earlier.is_empty() {
            earlier
        } else {
            previous
        };
        label.push_str("Near “");
        for (index, (at, cluster)) in nearby.grapheme_indices(true).enumerate() {
            if index >= 42 || at + cluster.len() > 140 {
                label.push('…');
                break;
            }
            label.extend(
                cluster
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c }),
            );
        }
        label.push('”');
        sample.review_hint = Some(label.into_boxed_str());
    }
}
