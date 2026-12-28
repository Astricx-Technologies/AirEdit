//! Read-only dialect validation. Keep source positions stable across comments.
use super::Output;
use serde::Deserialize;

fn parse(text: &str) -> Result<(), serde_json::Error> {
    let mut parser = serde_json::Deserializer::from_str(text);
    serde_json::Value::deserialize(&mut parser)?;
    parser.end()
}

fn uncomment(source: &str) -> Result<String, i32> {
    let mut bytes = source.as_bytes().to_owned();
    let (mut i, mut line, mut string) = (0, 1, false);
    while i < bytes.len() {
        match bytes[i] {
            b'"' => string = !string,
            b'\\' if string => i += 1,
            b'\n' => line += 1,
            b'/' if !string && bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && !matches!(bytes[i], b'\r' | b'\n') {
                    bytes[i] = b' ';
                    i += 1;
                }
                continue;
            }
            b'/' if !string && bytes.get(i + 1) == Some(&b'*') => {
                let start = line;
                bytes[i..i + 2].fill(b' ');
                i += 2;
                while bytes.get(i..i + 2) != Some(b"*/") {
                    match bytes.get(i) {
                        None => return Err(start),
                        Some(b'\n') => line += 1,
                        Some(b'\r') => {}
                        _ => bytes[i] = b' ',
                    }
                    i += 1;
                }
                bytes[i..i + 2].fill(b' ');
                i += 2;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    // Only whole comment spans were replaced, one ASCII space per byte.
    Ok(String::from_utf8(bytes).expect("UTF-8 preserved"))
}

pub fn check_json(text: &str, dialect: &str, base: i32) -> Output {
    let mut errors = 0;
    let mut entries = Vec::new();
    let mut record = |line: i32, reason: String| {
        errors += 1;
        if entries.len() < 100 {
            entries.push((base + line - 1, reason));
        }
    };
    if matches!(dialect, "JSONL" | "NDJSON") {
        if text.is_empty() {
            record(1, "Expected a JSON record".into());
        }
        for (index, line) in text.lines().enumerate() {
            if let Err(e) = parse(line) {
                record(
                    index as i32 + 1,
                    e.to_string().replace(" at line 1 column ", " at column "),
                );
            }
        }
    } else {
        let cleaned;
        let data = if dialect == "JSONC" {
            match uncomment(text) {
                Ok(data) => {
                    cleaned = data;
                    cleaned.as_str()
                }
                Err(n) => {
                    return Output::Validation(
                        1,
                        vec![(base + n - 1, "Unclosed block comment".into())],
                    );
                }
            }
        } else {
            text
        };
        if let Err(e) = parse(data) {
            let row = e.line().max(1);
            record(
                row as i32,
                e.to_string()
                    .replace(&format!(" at line {row} column "), " at column "),
            );
        }
    }
    Output::Validation(errors, entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn issues(s: &str, mode: &str) -> (usize, Vec<i32>) {
        let Output::Validation(count, rows) = check_json(s, mode, 5) else {
            panic!()
        };
        (count, rows.iter().map(|r| r.0).collect())
    }
    #[test]
    fn record_errors_keep_source_lines_and_bound_the_picker() {
        assert_eq!(issues("{}\r\n{bad}\n2\n\n[]\n", "NDJSON"), (2, vec![6, 8]));
        let (count, errors) = issues(&"hello\n".repeat(5000), "JSONL");
        assert_eq!((count, errors.len()), (5000, 100));
        assert_eq!(issues("[]\n{}\n", "JSONL").0, 0);
    }
    #[test]
    fn comments_do_not_change_strings_lines_or_the_source() {
        let s = "{\"url\":\"https://example.org/*ok*/\",// café\n/* 😀\n*/\"a\":12}";
        assert_eq!(issues(s, "JSONC").0, 0);
        assert_eq!(uncomment(s).unwrap().len(), s.len());
        assert_eq!(issues(s, "JSON").0, 1);
        assert_eq!(issues("// test\n/* unseen", "JSONC"), (1, vec![6]));
        assert_eq!(issues("{/*ok*/\n\"a\":invalid}", "JSONC"), (1, vec![6]));
    }
}
