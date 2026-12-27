use regex::{Captures, Regex, RegexBuilder};
use std::{io, ops::Range};

use crate::buffer::{MAX_RUNS, SKIP_GAP};
use crate::files::{MAX_EDIT_BYTES, invalid};

mod index;
pub use index::Matches;

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Options {
    pub case_sensitive: bool,
    pub regex: bool,
}

pub fn pattern(query: &str, options: Options) -> Result<Regex, regex::Error> {
    let pattern = if options.regex {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    RegexBuilder::new(&pattern)
        .case_insensitive(!options.case_sensitive)
        .multi_line(true)
        .size_limit(2 * 1024 * 1024)
        .build()
}

pub fn matches(regex: &Regex, source: &str) -> Matches {
    index_hits(
        regex.find_iter(source).map(|m| m.range()),
        source.len(),
        || true,
        None,
    )
}

// Deliver one bounded prefix for interactive navigation. Continue the same
// iterator so anchors, word boundaries and empty matches keep their context.
pub const PREVIEW: usize = 4096;
pub fn matches_while(
    regex: &Regex,
    query: &str,
    options: Options,
    source: &str,
    keep_going: impl Fn() -> bool,
    preview: Option<&mut dyn FnMut(Matches)>,
) -> Matches {
    if !options.regex && !query.is_empty() {
        let bytes = source.as_bytes();
        let needle = query.as_bytes();
        if options.case_sensitive {
            let hits = memchr::memmem::find_iter(bytes, needle).map(|i| i..i + needle.len());
            return index_hits(hits, bytes.len(), keep_going, preview);
        }
        // Short ASCII literals are common in logs. Bound the cost per candidate
        // and preserve Unicode case folding (including K and ſ) on all other inputs.
        if needle.len() <= 32 && needle.is_ascii() && bytes.is_ascii() {
            let candidates = memchr::memchr2_iter(
                needle[0].to_ascii_lowercase(),
                needle[0].to_ascii_uppercase(),
                bytes,
            );
            let mut next = 0;
            let hits = candidates.take_while(|_| keep_going()).filter_map(|i| {
                let end = i + needle.len();
                if i < next || !bytes.get(i..end)?.eq_ignore_ascii_case(needle) {
                    return None;
                }
                next = end;
                Some(i..end)
            });
            return index_hits(hits, bytes.len(), &keep_going, preview);
        }
    }
    index_hits(
        regex.find_iter(source).map(|hit| hit.range()),
        source.len(),
        keep_going,
        preview,
    )
}

fn index_hits(
    hits: impl Iterator<Item = Range<usize>>,
    size: usize,
    keep_going: impl Fn() -> bool,
    preview: Option<&mut dyn FnMut(Matches)>,
) -> Matches {
    let mut hits = hits.take_while(|_| keep_going());
    let Some(publish) = preview else {
        return Matches::collect(hits, size);
    };
    let prefix = hits.by_ref().take(PREVIEW + 1).collect::<Vec<_>>();
    if prefix.len() > PREVIEW && keep_going() {
        publish(Matches::collect(prefix[..PREVIEW].iter().cloned(), size));
    }
    Matches::collect(prefix.into_iter().chain(hits), size)
}

pub fn replacement(
    regex: &Regex,
    source: &str,
    range: &Range<usize>,
    template: &str,
    expand_captures: bool,
) -> Option<String> {
    let captures = regex.captures_at(source, range.start)?;
    if captures.get(0)?.range() != *range {
        return None;
    }
    if expand_captures {
        let mut replacement = String::new();
        expand(&captures, template, &mut replacement).ok()?;
        Some(replacement)
    } else {
        Some(template.to_owned())
    }
}

pub fn expand(captures: &Captures<'_>, template: &str, output: &mut String) -> io::Result<()> {
    let length = captures.get(0).map_or(0, |found| found.len());
    let references = memchr::memchr_iter(b'$', template.as_bytes()).count();
    if template
        .len()
        .saturating_add(references.saturating_mul(length)) as u64
        > MAX_EDIT_BYTES
    {
        return Err(invalid(
            "A capture replacement may exceed the 128 MiB editor limit.",
        ));
    }
    output.clear();
    captures.expand(template, output);
    Ok(())
}

pub fn replace_all(
    regex: &Regex,
    source: &str,
    template: &str,
    use_captures: bool,
) -> io::Result<(String, usize)> {
    let (mut patches, count, _) =
        replacements(regex, source, template, use_captures, || true, None)?;
    Ok((patches.pop().unwrap().1, count))
}

/// Limit both the amount of unchanged text copied into native undo records
/// and the number of callbacks for one command. Small gaps are cheaper to
/// rewrite together. The bound covers every qualifying gap in an editable file.
type Patches = Vec<(Range<usize>, String)>;

/// Whole-file clients need one string. In an editor, map the original
/// caret against individual changes before they are grouped for FLTK.
pub fn replacements(
    regex: &Regex,
    source: &str,
    template: &str,
    use_captures: bool,
    keep_going: impl Fn() -> bool,
    caret: Option<usize>,
) -> io::Result<(Patches, usize, usize)> {
    let whole = caret.is_none();
    let mut mapped = caret.unwrap_or_default();
    let mut patches = Vec::new();
    let mut start = whole.then_some(0);
    let mut result = if whole {
        String::with_capacity(source.len())
    } else {
        String::new()
    };
    let mut written = 0;
    let mut replacement = String::new();
    let mut offset = 0;
    let mut count = 0;

    let mut apply = |hit: regex::Match<'_>, value: &str| -> io::Result<()> {
        if !keep_going() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Search cancelled.",
            ));
        }
        if !whole && value == hit.as_str() {
            return Ok(());
        }
        let gap = hit.start() - offset;
        if let Some(pos) = caret
            && pos >= hit.start()
        {
            mapped = if pos >= hit.end() {
                written + gap + value.len() + (pos - hit.end())
            } else {
                // Retain the byte offset within a match, aligned to UTF-8.
                let mut within = (pos - hit.start()).min(value.len());
                while !value.is_char_boundary(within) {
                    within -= 1;
                }
                written + gap + within
            };
        }
        written += gap + value.len();
        if written as u64 > MAX_EDIT_BYTES {
            return Err(invalid(
                "The replacements would exceed the 128 MiB editor limit.",
            ));
        }
        if !whole
            && gap >= SKIP_GAP
            && patches.len() + 1 < MAX_RUNS
            && let Some(base) = start.take()
        {
            patches.push((base..offset, std::mem::take(&mut result)));
        }
        if start.is_some() {
            result.push_str(&source[offset..hit.start()]);
        } else {
            start = Some(hit.start());
        }
        result.push_str(value);
        offset = hit.end();
        count += 1;
        Ok(())
    };
    // Capture extraction can allocate per hit. A literal replacement needs
    // only byte boundaries, even when the search itself is a regex.
    if use_captures && template.contains('$') {
        for captures in regex.captures_iter(source) {
            expand(&captures, template, &mut replacement)?;
            apply(
                captures.get(0).expect("the whole match is always captured"),
                &replacement,
            )?;
        }
    } else {
        for hit in regex.find_iter(source) {
            apply(hit, template)?;
        }
    }
    if (written + source.len() - offset) as u64 > MAX_EDIT_BYTES {
        return Err(invalid(
            "The replacements would exceed the 128 MiB editor limit.",
        ));
    }
    if whole {
        result.push_str(&source[offset..]);
        offset = source.len();
    }
    if let Some(base) = start {
        patches.push((base..offset, result));
    }
    Ok((patches, count, mapped))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replacement_patch(
        regex: &Regex,
        source: &str,
        template: &str,
        captures: bool,
        keep_going: impl Fn() -> bool,
    ) -> io::Result<(Patches, usize)> {
        let (runs, count, _) =
            replacements(regex, source, template, captures, keep_going, Some(0))?;
        Ok((runs, count))
    }

    #[test]
    fn caret_follows_the_text_across_coalesced_and_distant_hits() {
        let source = format!("open open {}open 東京", " ".repeat(SKIP_GAP));
        let regex = Regex::new("open").unwrap();
        let last = source.rfind("open").unwrap();
        for (start, expected) in [
            (0, 0),
            (5, 7),
            (6, 7),
            (9, 13),
            (last, last + 4),
            (source.len(), source.len() + 6),
        ] {
            let (patches, count, end) =
                replacements(&regex, &source, "完了", false, || true, Some(start)).unwrap();
            assert_eq!((patches.len(), count, end), (2, 3, expected));
        }
        let (_, _, end) = replacements(&regex, &source, "", false, || true, Some(7)).unwrap();
        assert_eq!(end, 1);
        let re = Regex::new("(?m)^").unwrap();
        let (_, _, end) = replacements(&re, "a\nb", ">>", true, || true, Some(2)).unwrap();
        assert_eq!(end, 6);
    }

    #[test]
    fn literal_and_regex_replacements_have_distinct_dollar_semantics() {
        let options = Options {
            case_sensitive: true,
            regex: false,
        };
        let literal = pattern("a.b", options).unwrap();
        assert_eq!(
            replace_all(&literal, "a.b acb", "$1", false).unwrap(),
            ("$1 acb".into(), 1)
        );
        let regex = pattern(
            "(a)(b)",
            Options {
                regex: true,
                ..options
            },
        )
        .unwrap();
        assert_eq!(
            replace_all(&regex, "ab ab", "$2$1", true).unwrap(),
            ("ba ba".into(), 2)
        );
    }

    #[test]
    fn navigation_and_replacement_reach_the_same_last_match() {
        let pattern = pattern("a", Options::default()).unwrap();
        let source = "a".repeat(20_002);
        let hits = matches(&pattern, &source);
        assert_eq!(hits.len(), source.len());
        assert_eq!(hits.get(20_001), Some(20_001..20_002));
        assert_eq!(hits.at_caret(19_999, 1), Some(20_000));
        assert_eq!(hits.at_caret(source.len(), 0), Some(0));
        let (value, n) = replace_all(&pattern, &source, "東京", false).unwrap();
        assert_eq!(n, source.len());
        assert_eq!(value, "東京".repeat(source.len()));
    }

    #[test]
    fn small_patches_preserve_unicode_edges_unchanged_hits_and_empty_insertions() {
        let source = "a\nabc東京abc\nABC\nabc";
        let pattern = Regex::new("(?i)abc").unwrap();
        let (mut patches, count) =
            replacement_patch(&pattern, source, "abc", false, || true).unwrap();
        let (range, patch) = patches.pop().unwrap();
        assert_eq!(&source[range], "ABC");
        assert_eq!(patch, "abc");
        assert_eq!(count, 1);
        let anchors = Regex::new("(?m)^").unwrap();
        let (mut patches, count) = replacement_patch(&anchors, source, "◆", true, || true).unwrap();
        let (range, patch) = patches.pop().unwrap();
        let mut edited = source.to_owned();
        edited.replace_range(range, &patch);
        assert_eq!(count, 4);
        assert_eq!(edited, replace_all(&anchors, source, "◆", true).unwrap().0);
        let (patches, _) = replacement_patch(&pattern, source, "$0", true, || true).unwrap();
        assert!(patches.is_empty());
    }

    #[test]
    fn sparse_patch_skips_identical_hits_and_preserves_distant_gaps() {
        let gap = " ".repeat(SKIP_GAP);
        let source = format!("ABC{gap}abc{gap}ABC");
        let pattern = Regex::new("(?i)abc").unwrap();
        let (patches, count) = replacement_patch(&pattern, &source, "abc", false, || true).unwrap();
        assert_eq!(count, 2);
        assert_eq!(patches.len(), 2);
        assert!(
            patches
                .iter()
                .all(|(span, value)| &source[span.clone()] == "ABC" && value == "abc")
        );
        let anchors = Regex::new("(?m)^").unwrap();
        let source = format!("雪{gap}\n").repeat(40);
        let (patches, count) = replacement_patch(&anchors, &source, "◆", true, || true).unwrap();
        assert_eq!(patches.len(), 41);
        assert_eq!(count, 41);
        assert!(
            patches
                .iter()
                .all(|(span, text)| span.is_empty() && text == "◆")
        );
        let mut edited = source.clone();
        for (span, text) in patches.into_iter().rev() {
            edited.replace_range(span, &text);
        }
        assert!(edited == replace_all(&anchors, &source, "◆", true).unwrap().0);
    }

    #[test]
    fn cancelled_replace_never_returns_partial_output() {
        let pattern = pattern("a", Options::default()).unwrap();
        let calls = std::cell::Cell::new(0);
        let err = replacement_patch(&pattern, "a a a", "x", false, || {
            calls.set(calls.get() + 1);
            calls.get() < 2
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn finds_unicode_byte_ranges() {
        let regex = pattern("芝", Options::default()).unwrap();
        let source = "朝の芝生";
        let hits = matches(&regex, source);
        assert_eq!(hits.len(), 1);
        assert_eq!(&source[hits.get(0).unwrap()], "芝");
    }
}
