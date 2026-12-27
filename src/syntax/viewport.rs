//! Bounded lexical hints for large, editable documents. Never run a full
//! parser, allocate token strings or keep text from a private tab on draw.
use super::NORMAL;
pub(crate) const LIMIT: usize = 64 * 1024;
pub(crate) const LOOKBACK: usize = 2048;
use crate::languages::Language;

fn identifier(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 128
}

fn token(word: &str) -> u8 {
    if word.as_bytes()[0].is_ascii_digit() {
        return b'F';
    }
    match word {
        "true" | "false" | "True" | "False" | "null" | "nil" | "None" | "undefined" => b'F',
        "if" | "else" | "elif" | "switch" | "match" | "case" | "default" | "for" | "in"
        | "while" | "do" | "break" | "continue" | "return" | "throw" | "throws" | "try"
        | "catch" | "finally" | "except" | "yield" | "async" | "await" | "as" | "from"
        | "package" | "using" | "namespace" | "mod" | "use" | "import" | "export" | "pub"
        | "fn" | "mut" | "impl" | "trait" | "def" | "fun" | "func" | "function" | "let" | "var"
        | "val" | "const" | "new" | "class" | "static" | "type" | "struct" | "enum" | "public"
        | "private" | "protected" | "abstract" | "final" | "interface" | "extends"
        | "implements" | "this" | "self" | "void" | "int" | "long" | "double" | "float"
        | "string" | "boolean" | "bool" | "char" => b'B',
        _ if word.as_bytes()[0].is_ascii_uppercase() => b'E',
        _ => NORMAL,
    }
}

fn quoted(line: &[u8], mut i: usize) -> usize {
    let quote = line[i];
    i += 1;
    while i < line.len() {
        let b = line[i];
        i += 1;
        if b == quote {
            break;
        }
        if b == b'\\' && i < line.len() {
            i += 1;
        }
    }
    i
}

pub(crate) fn colors(text: &str, language: &Language) -> Vec<u8> {
    let name = language.name;
    if name == "JSON" {
        return super::json::colors(text);
    }
    let mut result = vec![NORMAL; text.len()];
    if name == "Log" {
        super::paint_log(text, &mut result);
        return result;
    }
    if name == "Plain Text" {
        return result;
    }
    if matches!(name, "SQL" | "PL/SQL") {
        super::sql::paint(text, &mut result);
        return result;
    }
    let markup = matches!(name, "XML" | "HTML" | "JSP");
    let comment = language.comment.map(str::as_bytes);
    let blocks = comment == Some(&b"//"[..]) || name == "CSS";
    let mut closing: Option<&str> = None;
    let mut offset = 0;
    for record in text.split_inclusive('\n') {
        let line = record.trim_end_matches('\n');
        let bytes = line.as_bytes();
        let marks = &mut result[offset..offset + line.len()];
        offset += record.len();
        let mut i = 0;
        while i < line.len() {
            let start = i;
            let b = bytes[i];
            if closing.is_none() {
                if blocks && bytes[i..].starts_with(b"/*") {
                    closing = Some("*/");
                    i += 2;
                } else if markup && bytes[i..].starts_with(b"<!--") {
                    closing = Some("-->");
                    i += 4;
                }
            }
            let style = if let Some(end) = closing {
                if let Some(n) = line[i..].find(end) {
                    i += n + end.len();
                    closing = None;
                } else {
                    i = line.len();
                }
                b'D'
            } else if comment.is_some_and(|marker| bytes[i..].starts_with(marker)) {
                i = line.len();
                b'D'
            } else if matches!(b, b'\'' | b'"' | 96) {
                i = quoted(bytes, i);
                b'C'
            } else if b == b'@' && bytes.get(i + 1).is_some_and(|&c| identifier(c)) {
                i += 1;
                while i < line.len() && identifier(bytes[i]) {
                    i += 1;
                }
                b'G'
            } else if identifier(b) {
                i += 1;
                while i < line.len() && identifier(bytes[i]) {
                    i += 1;
                }
                if markup && matches!(&bytes[..start], [.., b'<'] | [.., b'<', b'/']) {
                    b'B'
                } else {
                    token(&line[start..i])
                }
            } else {
                i += 1;
                continue;
            };
            if style != NORMAL {
                marks[start..i].fill(style);
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::languages::{ALL, named};
    fn verify(text: &str, lang: &str, tokens: &[(&str, u8)]) {
        let styles = colors(text, named(lang).unwrap());
        for &(needle, style) in tokens {
            let start = text.find(needle).unwrap();
            assert!(
                styles[start..start + needle.len()]
                    .iter()
                    .all(|&s| s == style),
                "{needle}"
            );
        }
    }
    #[test]
    fn code_data_and_multiline_comments() {
        verify(
            "/* public\n東京 */ @Override public Receipt get() { return \"//\\\"city\"; } // 12",
            "Java",
            &[
                ("/* public", b'D'),
                ("東京 */", b'D'),
                ("@Override", b'G'),
                ("Receipt", b'E'),
                ("return", b'B'),
                ("//\\\"city", b'C'),
                ("// 12", b'D'),
            ],
        );
        verify(
            r#"{"name": "Joe", "ok":true, "age":43}"#,
            "JSON",
            &[("name", b'C'), ("Joe", b'H'), ("true", b'F'), ("43", b'F')],
        );
        verify(
            "select id fRoM sales -- select\nwhere price > 42",
            "SQL",
            &[
                ("select", b'B'),
                ("id", NORMAL),
                ("fRoM", b'B'),
                ("-- select", b'D'),
                ("42", b'F'),
            ],
        );
    }
    #[test]
    fn styles_never_split_utf8() {
        let text = "مرحبا // दिल्ली\n@例子 '😀\\क' 東京 \"🌏\" /* 🌲 */\n<!--\nслово--> x\n";
        for lang in ALL {
            let bytes = colors(text, lang);
            assert_eq!(bytes.len(), text.len());
            assert!(bytes.iter().all(|s| (b'A'..=b'H').contains(s)));
            for i in 1..text.len() {
                if bytes[i - 1] != bytes[i] {
                    assert!(text.is_char_boundary(i), "{}", lang.name);
                }
            }
        }
    }
}
