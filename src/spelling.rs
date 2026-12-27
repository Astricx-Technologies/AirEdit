//! Explicit spelling review. Offsets refer to the unchanged source text.
use std::{collections::HashSet, ops::Range};
pub struct Issue {
    pub range: Range<usize>,
    pub replacement: Option<String>,
}

pub fn dictionary(text: &str, list: &str) -> Vec<Issue> {
    let words = list
        .lines()
        .take(400_000)
        .map(|s| s.trim().to_lowercase())
        .collect::<HashSet<_>>();
    let mut seen = HashSet::new();
    let re = regex::Regex::new(r"\p{L}[\p{L}\p{M}'’]*").unwrap();
    re.find_iter(text)
        .filter(|m| {
            let word = m.as_str().to_lowercase();
            !words.contains(&word) && seen.insert(word)
        })
        .take(100)
        .map(|m| Issue {
            range: m.range(),
            replacement: None,
        })
        .collect()
}
#[cfg(target_os = "macos")]
pub fn languages() -> Vec<String> {
    let choices = objc2_app_kit::NSSpellChecker::sharedSpellChecker().availableLanguages();
    (0..choices.count().min(128))
        .map(|i| choices.objectAtIndex(i).to_string())
        .collect()
}
#[cfg(target_os = "macos")]
pub fn native(text: &str, language: &str) -> Vec<Issue> {
    use objc2_app_kit::NSSpellChecker;
    use objc2_foundation::NSString;
    let source = NSString::from_str(text);
    let language = NSString::from_str(language);
    let checker = NSSpellChecker::sharedSpellChecker();
    let tag = NSSpellChecker::uniqueSpellDocumentTag();
    // AppKit indexes UTF-16, whereas editor buffers use UTF-8 bytes.
    let mut offsets = Vec::with_capacity(text.len() + 1);
    for (i, ch) in text.char_indices() {
        offsets.extend(std::iter::repeat_n(i, ch.len_utf16()))
    }
    offsets.push(text.len());
    let mut result = vec![];
    let mut start = 0;
    while start + 1 < offsets.len() && result.len() < 32 {
        // The word-count output is optional. No borrowed Rust references escape.
        let span = unsafe {
            checker.checkSpellingOfString_startingAt_language_wrap_inSpellDocumentWithTag_wordCount(
                &source,
                start as isize,
                Some(&language),
                false,
                tag,
                std::ptr::null_mut(),
            )
        };
        let end = span.location.saturating_add(span.length);
        if end >= offsets.len() || span.length == 0 || span.location < start {
            break;
        }
        let range = offsets[span.location]..offsets[end];
        let replacement = checker
            .guessesForWordRange_inString_language_inSpellDocumentWithTag(
                span,
                &source,
                Some(&language),
                tag,
            )
            .filter(|items| items.count() > 0)
            .map(|items| items.objectAtIndex(0).to_string());
        result.push(Issue { range, replacement });
        start = end;
    }
    checker.closeSpellDocumentWithTag(tag);
    result
}
#[test]
fn multilingual_word_lists_use_exact_utf8_ranges() {
    let input = "🌍 हिन्दी écrit مرحبا हिन्दी";
    let issues = dictionary(input, "ÉCRIT\nمرحبا");
    assert_eq!(issues.len(), 1);
    assert_eq!(&input[issues[0].range.clone()], "हिन्दी");
}
