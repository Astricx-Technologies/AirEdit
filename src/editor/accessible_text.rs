//! Convert native editor graphemes to UI Automation's bounded byte and word
//! lengths. Keep offsets in the same coordinate space as the input buffer.
use unicode_segmentation::UnicodeSegmentation;

pub(super) struct Run {
    pub offsets: Vec<usize>,
    pub lengths: Vec<u8>,
    pub words: Vec<u8>,
}

pub(super) fn run(line: &str) -> Run {
    let mut offsets = vec![0];
    let mut lengths = Vec::new();
    for (start, cluster) in line.grapheme_indices(true) {
        let mut at = start;
        let end = start + cluster.len();
        // AccessKit uses one byte per length. Only pathological clusters
        // need splitting. Never split a UTF-8 sequence, even in that case.
        while at < end {
            let mut next = (at + u8::MAX as usize).min(end);
            while !line.is_char_boundary(next) {
                next -= 1;
            }
            lengths.push((next - at) as u8);
            offsets.push(next);
            at = next;
        }
    }
    let mut words = Vec::new();
    let mut index = 0;
    for (start, word) in line.split_word_bound_indices() {
        let end = start + word.len();
        let mut count = 0;
        while index < lengths.len() && offsets[index] < end {
            index += 1;
            count += 1;
            if count == 255 {
                words.push(255);
                count = 0;
            }
        }
        if count > 0 {
            words.push(count);
        }
    }
    if words.is_empty() {
        words.push(0);
    }
    Run {
        offsets,
        lengths,
        words,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assistive_selection_agrees_with_grapheme_navigation() {
        for unit in ["e\u{301}", "👩🏽‍💻", "🇮🇳", "क्ष", "കു", "نَ", "\r\n"]
        {
            let text = format!("x{unit}y");
            let r = run(&text);
            assert_eq!(r.offsets, [0, 1, 1 + unit.len(), text.len()]);
            assert_eq!(r.lengths, [1, unit.len() as u8, 1]);
            assert_eq!(r.words.iter().map(|&v| v as usize).sum::<usize>(), 3);
        }
    }

    #[test]
    fn long_words_and_clusters_keep_valid_byte_lengths() {
        for text in [
            String::new(),
            "界".repeat(1000),
            "a".repeat(1024),
            format!("e{} סוף\n", "\u{301}".repeat(300)),
        ] {
            let r = run(&text);
            assert_eq!(r.offsets.last(), Some(&text.len()));
            assert!(r.offsets.iter().all(|&i| text.is_char_boundary(i)));
            assert_eq!(
                r.lengths.iter().map(|&n| n as usize).sum::<usize>(),
                text.len()
            );
            assert_eq!(
                r.words.iter().map(|&n| n as usize).sum::<usize>(),
                r.lengths.len()
            );
        }
    }
}
