//! A double click enables occurrence shading for exactly one selection.
//! Only offsets and a revision are retained, never a second copy of a file.
use super::*;
pub(super) const MAX_WORD: i32 = 256;

fn identifier(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    // Include non-Latin letters and combining marks in word boundaries.
    static WORD: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\w").unwrap());
    WORD.is_match(c.encode_utf8(&mut [0; 4]))
}

fn whole(text: &str, span: Range<usize>) -> bool {
    !text[..span.start]
        .chars()
        .next_back()
        .is_some_and(identifier)
        && !text[span.end..].chars().next().is_some_and(identifier)
}

impl Buffer {
    pub(crate) fn pick_word(&self, selection: Option<Range<i32>>) {
        self.picked.set(None);
        let Some(span) = selection.filter(|r| {
            !r.is_empty() && r.len() <= MAX_WORD as usize && r.start >= 0 && r.end <= self.len()
        }) else {
            return;
        };
        let from = self.align((span.start - 1).max(0));
        let context = self.range(from..(span.end + 4).min(self.len()));
        let range = (span.start - from) as usize..(span.end - from) as usize;
        if context
            .get(range.clone())
            .is_some_and(|s| s.chars().all(identifier))
            && whole(&context, range)
        {
            self.picked
                .set(Some((self.revision(), span.start, span.end)));
        }
    }

    pub(crate) fn check_word(&self, selection: Option<Range<i32>>) -> bool {
        if let Some((rev, a, b)) = self.picked.get()
            && (rev != self.revision() || selection != Some(a..b))
        {
            self.picked.set(None);
            return true;
        }
        false
    }

    pub(crate) fn mark_word(&self, styles: &mut [u8]) {
        if self.picked.get().is_some() && styles.len() <= crate::syntax::MAX_STYLED_BYTES {
            self.mark_word_in(0, &self.range(0..styles.len() as i32), styles);
        }
    }

    pub(super) fn mark_word_in(&self, base: i32, text: &str, styles: &mut [u8]) {
        let Some((revision, start, end)) = self.picked.get() else {
            return;
        };
        if self.revision() != revision || styles.len() != text.len() {
            return;
        }
        let needle = self.range(start..end);
        shade(&needle, start, base, text, styles);
    }
}

fn shade(needle: &str, start: i32, base: i32, text: &str, styles: &mut [u8]) {
    if needle.is_empty() {
        return;
    }
    for offset in memchr::memmem::find_iter(text.as_bytes(), needle.as_bytes()) {
        let span = offset..offset + needle.len();
        if base + offset as i32 != start && whole(text, span.clone()) {
            styles[span].fill(crate::syntax::MATCH);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::{MATCH, NORMAL};

    #[test]
    fn highlight_is_exact_and_skips_the_original() {
        let text = "id id2 ID id_id αid id.id\nid";
        let mut styles = vec![NORMAL; text.len()];
        shade("id", 0, 0, text, &mut styles);
        assert!(styles[..text.len() - 8].iter().all(|c| *c == NORMAL));
        assert_eq!(styles.iter().filter(|&&c| c == MATCH).count(), 6);
        assert!(!whole(text, 3..5));
    }

    #[test]
    fn viewport_highlights_without_a_document_sized_index() {
        let term = "हिन्दी";
        let chunk = format!("{term} {term}X {term}");
        let mut styles = vec![NORMAL; chunk.len()];
        shade(term, 0, 1 << 20, &chunk, &mut styles);
        assert_eq!(
            styles.iter().filter(|&&c| c == MATCH).count(),
            2 * term.len()
        );
    }
}
