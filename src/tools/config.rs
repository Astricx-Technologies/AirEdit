//! Local checks and a key-only outline. Never send a source value, raw
//! parser diagnostic or comment to a popup, history entry or status label.
use super::Output;
use std::collections::HashSet;
use yaml_rust2::parser::{Event, Parser};

const MAX_KEYS: usize = 2_000;
const MAX_DEPTH: usize = 100;
type Keys = Vec<(i32, String)>;

fn add_key(keys: &mut Keys, line: usize, key: &str) {
    if keys.len() < MAX_KEYS
        && !key.is_empty()
        && key.len() <= 120
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        keys.push((line as i32, key.into()));
    }
}

// Stream events without expanding aliases. Keep only scalar keys in the
// current mapping, so both duplicate detection and nested lists are bounded.
fn yaml(text: &str, masked: bool) -> Output {
    use Event::*;
    let mut parser = Parser::new_from_str(text);
    let mut stack: Vec<Option<(bool, HashSet<String>)>> = vec![];
    let mut keys = Keys::new();
    for _ in 0..300_000 {
        let (event, mark) = match parser.next_token() {
            Ok(next) => next,
            Err(e) => {
                return Output::ConfigIssue(
                    e.marker().line() as i32,
                    e.marker().col() + 1,
                    "Invalid YAML syntax or indentation",
                );
            }
        };
        let issue = |reason| Output::ConfigIssue(mark.line() as i32, mark.col() + 1, reason);
        if matches!(
            event,
            MappingStart(..) | SequenceStart(..) | Scalar(..) | Alias(..)
        ) && let Some(Some((is_key, seen))) = stack.last_mut()
        {
            if *is_key && let Scalar(ref name, ..) = event {
                if !seen.insert(name.clone()) {
                    return issue("Duplicate YAML key");
                }
                if masked {
                    add_key(&mut keys, mark.line(), name);
                }
            }
            *is_key = !*is_key;
        }
        match event {
            StreamEnd => {
                return if masked {
                    Output::MaskedKeys(keys)
                } else {
                    Output::Notice("Valid YAML syntax")
                };
            }
            MappingStart(..) => stack.push(Some((true, HashSet::new()))),
            SequenceStart(..) => stack.push(None),
            SequenceEnd | MappingEnd => {
                stack.pop();
            }
            _ => (),
        }
        if stack.len() > MAX_DEPTH {
            return issue("YAML nesting limit reached");
        }
    }
    Output::Notice("YAML check stopped at 300,000 events")
}

fn closes(line: &str, quote: &str) -> bool {
    line.match_indices(quote).any(|(offset, _)| {
        let prefix = &line.as_bytes()[..offset];
        prefix.iter().rev().take_while(|c| **c == b'\\').count() % 2 == 0
    })
}
fn assignments(text: &str, format: &str) -> Keys {
    let mut keys = Keys::new();
    let mut quote: Option<&str> = None;
    let mut continued = false;
    for (idx, line) in text.lines().enumerate() {
        if keys.len() == MAX_KEYS {
            break;
        }
        let line = line.trim();
        if let Some(end) = quote {
            if closes(line, end) {
                quote = None;
            }
            continue;
        }
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        let skip = continued;
        continued = line.ends_with('\\');
        if skip {
            continue;
        }
        let pair = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, val)) = pair.split_once('=').or_else(|| {
            (format == "Properties" || format == "Configuration")
                .then(|| pair.split_once(':'))
                .flatten()
        }) else {
            continue;
        };
        add_key(&mut keys, idx + 1, key.trim());
        for delimiter in ["\"\"\"", "'''", "\"", "'"] {
            if let Some(rest) = val.trim_start().strip_prefix(delimiter) {
                if !closes(rest, delimiter) {
                    quote = Some(delimiter);
                }
                break;
            }
        }
    }
    keys
}

pub(crate) fn inspect(text: &str, format: &str, masked: bool) -> Output {
    if format == "YAML" {
        return yaml(text, masked);
    }
    if format == "TOML" {
        let parsed = text.parse::<toml::Table>();
        let table = match parsed {
            Ok(table) => table,
            Err(error) => {
                let offset = error.span().map_or(0, |s| s.start).min(text.len());
                let prefix = text.get(..offset).unwrap_or_default();
                let line = memchr::memchr_iter(b'\n', prefix.as_bytes()).count() + 1;
                let col = prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1;
                return Output::ConfigIssue(
                    line as i32,
                    col,
                    "Invalid TOML syntax or duplicate key",
                );
            }
        };
        if !masked {
            return Output::Notice("Valid TOML");
        }
        // A line inside a multiline array can look like a key assignment.
        // Only show names that actually occur in the parsed structure.
        let mut names = HashSet::new();
        let mut pending = vec![toml::Value::Table(table)];
        while let Some(value) = pending.pop() {
            match value {
                toml::Value::Array(items) => pending.extend(items),
                toml::Value::Table(fields) => {
                    for (name, value) in fields {
                        names.insert(name);
                        pending.push(value);
                    }
                }
                _ => {}
            }
        }
        let mut keys = assignments(text, format);
        keys.retain(|(_, key)| {
            key.split('.').all(|part| names.contains(part)) || names.contains(key)
        });
        return Output::MaskedKeys(keys);
    }
    Output::MaskedKeys(assignments(text, format))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_config_reports_position_without_showing_secrets() {
        for (lang, text) in [
            ("TOML", "a = 1\nb = [hello"),
            ("YAML", "a: 1\na: secret"),
            ("YAML", "a: 1\nb: *unknown"),
        ] {
            let Output::ConfigIssue(2, col, reason) = inspect(text, lang, false) else {
                panic!("{lang}")
            };
            assert!(col > 0 && !reason.contains("secret"));
        }
        assert!(matches!(
            inspect("a: &x [1,2]\nb: *x\n---\na: true", "YAML", false),
            Output::Notice("Valid YAML syntax")
        ));
        assert!(matches!(
            inspect("[data]\nx=1", "TOML", false),
            Output::Notice("Valid TOML")
        ));
    }
    #[test]
    fn masked_view_keeps_only_names_and_source_locations() {
        for (lang, text) in [
            (
                "Environment",
                "export TOKEN=\"secret\nHIDDEN=2\n\"\nPORT=8443",
            ),
            ("Properties", "TOKEN=secret\\\nHIDDEN=2\n\nPORT: 8443"),
            ("TOML", "TOKEN='''secret\nHIDDEN=2\n'''\nPORT=8443"),
            ("YAML", "TOKEN: |\n  secret\n  HIDDEN: 2\nPORT: 8443"),
        ] {
            let Output::MaskedKeys(keys) = inspect(text, lang, true) else {
                panic!("{lang}")
            };
            assert_eq!(keys, [(1, "TOKEN".into()), (4, "PORT".into())]);
        }
    }
    #[test]
    fn quoted_equals_in_multiline_values_do_not_become_labels() {
        for (lang, text) in [
            ("TOML", "list = [\n\"\"\"\nHIDDEN=123\n\"\"\"]"),
            ("Environment", "TOKEN=\"one\\\"\nHIDDEN=123\n\""),
        ] {
            let Output::MaskedKeys(keys) = inspect(text, lang, true) else {
                panic!("{lang}")
            };
            assert_eq!(keys.len(), 1);
            assert_eq!(keys[0].0, 1);
        }
    }
    #[test]
    fn selected_sql_dialect_follows_a_recorded_format_command() {
        use super::super::{SqlDialect, Tool, transform};
        for (mode, input, identifier) in [
            (
                SqlDialect::PostgreSql,
                "select tags[2] from catalog;",
                "tags[2]",
            ),
            (
                SqlDialect::SqlServer,
                "select [a b] from [my table];",
                "[my table]",
            ),
        ] {
            let tool = mode.apply(Tool::SqlFormat);
            let saved = serde_json::to_string(&tool).unwrap();
            let Output::Replace(text) =
                transform(serde_json::from_str(&saved).unwrap(), input).unwrap()
            else {
                panic!()
            };
            assert!(text.contains(identifier), "{text}");
        }
    }
}
