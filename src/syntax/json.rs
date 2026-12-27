//! JSON colors for bounded viewports and documents where a tree for every
//! comma and value would outweigh the source. This is a highlighter only.
//! Validation, formatting and structural navigation still use the JSON parser.
use super::NORMAL;

/// Bound the number of nodes a dense array can keep alive between edits.
pub(super) const TREE_BYTES: usize = 32 * 1024;

pub(crate) fn colors(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut styles = vec![NORMAL; bytes.len()];
    let mut i = 0;
    let mut possible_key: Option<std::ops::Range<usize>> = None;
    while i < bytes.len() {
        let start = i;
        let first = bytes[i];
        i += 1;
        // Leave the last string eligible as a key across whitespace and
        // comments, including a colon on the next line.
        match first {
            b' ' | b'\n' | b'\t' | b'\r' => continue,
            b'/' if bytes.get(i) == Some(&b'/') => {
                i += memchr::memchr(b'\n', &bytes[i..]).unwrap_or(bytes.len() - i);
                styles[start..i].fill(b'D');
                continue;
            }
            b'/' if bytes.get(i) == Some(&b'*') => {
                i += 1;
                i += memchr::memmem::find(&bytes[i..], b"*/").map_or(bytes.len() - i, |j| j + 2);
                styles[start..i].fill(b'D');
                continue;
            }
            _ => {}
        }
        let key = possible_key.take();
        match first {
            b':' => {
                if let Some(range) = key {
                    styles[range].fill(b'C');
                }
            }
            b'"' => {
                while i < bytes.len() {
                    match bytes[i] {
                        b'"' => {
                            i += 1;
                            possible_key = Some(start..i);
                            break;
                        }
                        // A partially typed string must not swallow later rows.
                        b'\n' | b'\r' => break,
                        b'\\' if matches!(bytes.get(i + 1), Some(b'"' | b'\\')) => i += 2,
                        _ => i += 1,
                    }
                }
                styles[start..i].fill(b'H');
            }
            b'-' | b'0'..=b'9' => {
                while matches!(
                    bytes.get(i),
                    Some(b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
                ) {
                    i += 1;
                }
                styles[start..i].fill(b'F');
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                while matches!(
                    bytes.get(i),
                    Some(b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_')
                ) {
                    i += 1;
                }
                if matches!(&bytes[start..i], b"true" | b"false" | b"null") {
                    styles[start..i].fill(b'F');
                }
            }
            _ => {}
        }
    }
    styles
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::Highlighter;

    #[test]
    fn both_paths_agree_on_keys_values_numbers_and_escapes() {
        for text in [
            r#"{"a\"b": "🌲हिंदी\\", "値": [0, -0.375E+15, -4.90e-002, null]}"#,
            r#"{"\/":{"\u003a":"\"quoted\" // [] {} /*:", "": true}, "rtl": "عربي"}"#,
            "{\n\"array\"\r\n\t:\n[false, {}, {\"x\": [1, -2]}] }",
            r#""abc:123""#,
            "[\"a\", \"b:c\", \"[\", \"null\", -0, true, null, false]",
            "{/* { */ \"name\" /* : */ : \"Joe\", // [\n \"items\": 42 }",
        ] {
            let mut worker = Highlighter::default();
            let reference = worker.compute(1, "JSON", text);
            assert!(worker.previous.is_some());
            assert_eq!(colors(text), reference, "{text}");
            let padded = format!("{text}{}", " ".repeat(TREE_BYTES));
            let large = worker.compute(1, "JSON", padded.as_str());
            assert_eq!(&large[..text.len()], reference);
            assert!(large[text.len()..].iter().all(|&style| style == NORMAL));
            assert!(worker.previous.is_none());
            assert_eq!(worker.compute(1, "JSON", text), reference);
        }
    }

    #[test]
    fn signed_exponents_keep_their_color_across_edits_and_views() {
        let mut worker = Highlighter::default();
        for number in ["1e-7", "1e+7", "-0.25E+14", "-0.25E14"] {
            let source = format!(r#"{{"value":{number}}}"#);
            crate::tools::validate_json(&source).unwrap();
            let doc = worker.compute(1, "JSON", source.as_str());
            let visible =
                crate::syntax::viewport::colors(&source, crate::languages::named("JSON").unwrap());
            let preview = crate::syntax::highlight(&source, "JSON");
            assert_eq!(doc, visible);
            assert_eq!(doc, preview);
            assert!(doc[9..source.len() - 1].iter().all(|&tone| tone == b'F'));
        }
    }

    #[test]
    fn partial_edits_stay_in_bounds_and_resume_after_a_broken_string() {
        let text = "{\n\"👩‍💻\": \"unfinished\\\n\"next\": [true, -2.5e+1], /*未完";
        for (end, _) in text.char_indices().chain([(text.len(), '\0')]) {
            let styles = colors(&text[..end]);
            assert_eq!(styles.len(), end);
            for (i, pair) in styles.windows(2).enumerate() {
                assert!(pair[0] == pair[1] || text.is_char_boundary(i + 1));
            }
        }
        let styles = colors(text);
        for (token, expected) in [
            ("unfinished", b'H'),
            ("next", b'C'),
            ("true", b'F'),
            ("-2.5e+1", b'F'),
            ("未完", b'D'),
        ] {
            let start = text.find(token).unwrap();
            assert!(
                styles[start..start + token.len()]
                    .iter()
                    .all(|&tone| tone == expected)
            );
        }
    }
}
