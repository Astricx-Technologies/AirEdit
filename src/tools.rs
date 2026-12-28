use base64::{Engine, engine::general_purpose::STANDARD};
use quick_xml::{Reader, Writer, events::Event};
use sha2::Digest;
use std::{collections::HashSet, fmt::Write};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub const MAX_BYTES: usize = 2 * 1024 * 1024;
pub const DIFF_BYTES: usize = crate::files::MAX_EDIT_BYTES as usize;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tool {
    JsonFormat,
    JsonValidate,
    XmlFormat,
    SqlFormat,
    SqlWith(SqlDialect),
    Base64Encode,
    Base64Decode,
    UrlEncode,
    UrlDecode,
    Uppercase,
    Lowercase,
    SortLines,
    UniqueLines,
    TrimLines,
    Timestamp,
    Sha256,
}

pub enum Target {
    Document(std::ops::Range<i32>),
    Paste(std::ops::Range<i32>),
}

pub mod config;

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SqlDialect {
    #[default]
    Generic,
    PostgreSql,
    SqlServer,
}
impl SqlDialect {
    pub const ALL: [Self; 3] = [Self::Generic, Self::PostgreSql, Self::SqlServer];
    pub fn name(self) -> &'static str {
        match self {
            Self::Generic => "Generic SQL",
            Self::PostgreSql => "PostgreSQL",
            Self::SqlServer => "SQL Server",
        }
    }
    pub fn apply(self, tool: Tool) -> Tool {
        if tool == Tool::SqlFormat && self != Self::Generic {
            Tool::SqlWith(self)
        } else {
            tool
        }
    }
}
mod json_check;
pub use json_check::check_json;

pub enum Output {
    Image(String, crate::media::Preview),
    Validation(usize, Vec<(i32, String)>),
    ConfigIssue(i32, usize, &'static str),
    MaskedKeys(Vec<(i32, String)>),
    Formatted(String),
    Outline(Vec<(i32, String)>),
    Summary(String),
    StackTrace(String),
    Preview(String),
    Replace(String),
    Notice(&'static str),
    Copy(String),
}

pub fn transform(tool: Tool, text: &str) -> Result<Output, String> {
    use Tool::*;
    let changed = match tool {
        JsonFormat | JsonValidate => {
            if tool == JsonValidate {
                validate_json(text)?;
                return Ok(Output::Notice("Valid JSON"));
            }
            json_output(text, 2, false)?
        }
        XmlFormat => format_xml(text)?,
        SqlFormat | SqlWith(_) => sqlformat::format(
            text,
            &sqlformat::QueryParams::None,
            &sqlformat::FormatOptions {
                dialect: match tool {
                    SqlWith(SqlDialect::PostgreSql) => sqlformat::Dialect::PostgreSql,
                    SqlWith(SqlDialect::SqlServer) => sqlformat::Dialect::SQLServer,
                    _ => sqlformat::Dialect::Generic,
                },
                ..Default::default()
            },
        ),
        Base64Encode => STANDARD.encode(text),
        Base64Decode => {
            String::from_utf8(STANDARD.decode(text.trim()).map_err(error)?).map_err(error)?
        }
        UrlEncode => url_encode(text),
        UrlDecode => url_decode(text)?,
        Uppercase => text.to_uppercase(),
        Lowercase => text.to_lowercase(),
        SortLines | UniqueLines | TrimLines => edit_lines(tool, text),
        Timestamp => convert_timestamp(text.trim())?,
        Sha256 => {
            return Ok(Output::Copy(format!(
                "{:x}",
                sha2::Sha256::digest(text.as_bytes())
            )));
        }
    };
    if matches!(tool, JsonFormat | XmlFormat | SqlFormat | SqlWith(_)) {
        return formatted_range(text, &changed).map(Output::Replace);
    }
    Ok(Output::Replace(changed))
}

// Keep formatters from joining the selection to its neighbours or forcing
// text after it onto another line. This also preserves the file's final LF.
pub(crate) fn formatted_range(input: &str, output: &str) -> Result<String, String> {
    let body = input.trim_ascii();
    if body.is_empty() {
        return Ok(input.to_owned());
    }
    let head = input.len() - input.trim_ascii_start().len();
    let tail = &input[head + body.len()..];
    let content = output.trim_ascii();
    if content.is_empty() {
        return Err("Formatter returned no content.".into());
    }
    if head + content.len() + tail.len() > MAX_BYTES {
        return Err("Formatted output exceeds 2 MiB.".into());
    }
    Ok(format!("{}{content}{tail}", &input[..head]))
}

use serde::Deserialize;

fn error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

pub fn validate_json(source: &str) -> Result<(), String> {
    if source.len() > MAX_BYTES {
        return Err("JSON Tools supports up to 2 MiB of text.".into());
    }
    let mut parser = serde_json::Deserializer::from_str(source);
    // Validate escapes, numbers and nesting without rewriting the original tokens.
    serde_json::Value::deserialize(&mut parser).map_err(error)?;
    parser.end().map_err(error)
}

pub fn json_output(source: &str, width: usize, compact: bool) -> Result<String, String> {
    validate_json(source)?;
    format_valid_json(source, width, compact)
}

pub(crate) fn format_valid_json(
    source: &str,
    width: usize,
    compact: bool,
) -> Result<String, String> {
    let result = format_json(source, width.min(8), compact);
    if result.len() > MAX_BYTES {
        return Err("Formatted JSON exceeds 2 MiB. Use fewer spaces or Minify.".into());
    }
    Ok(result)
}

fn format_json(source: &str, width: usize, compact: bool) -> String {
    let mut result = String::with_capacity(source.len());
    let mut depth = 0;
    let mut string = false;
    let mut escaped = false;
    let mut previous = ' ';
    let mut characters = source.chars().peekable();
    while let Some(ch) = characters.next() {
        if result.len() > MAX_BYTES {
            break;
        }
        if string {
            result.push(ch);
            if ch == '"' && !escaped {
                string = false;
            }
            escaped = ch == '\\' && !escaped;
            continue;
        }
        match ch {
            '"' => {
                result.push(ch);
                string = true;
                escaped = false;
            }
            '[' | '{' => {
                result.push(ch);
                depth += 1;
                while characters.peek().is_some_and(|c| c.is_ascii_whitespace()) {
                    characters.next();
                }
                if !compact && !matches!(characters.peek(), Some(']' | '}')) {
                    indent(&mut result, depth, width);
                }
            }
            ']' | '}' => {
                depth -= 1;
                if !compact && !matches!(previous, '[' | '{') {
                    indent(&mut result, depth, width);
                }
                result.push(ch);
            }
            ',' => {
                result.push(',');
                if !compact {
                    indent(&mut result, depth, width);
                }
            }
            ':' => result.push_str(if compact { ":" } else { ": " }),
            ch if ch.is_ascii_whitespace() => continue,
            _ => result.push(ch),
        }
        previous = ch;
    }
    if !compact {
        result.push('\n');
    }
    result
}

fn indent(result: &mut String, depth: usize, width: usize) {
    result.push('\n');
    let (character, count) = if width == 0 {
        ('\t', depth)
    } else {
        (' ', depth * width)
    };
    result.extend(std::iter::repeat_n(character, count));
}

/// Index element names, never text or attribute values. No DTD expansion,
/// network access, stylesheet execution or SVG rendering.
pub fn xml_outline(source: &str) -> Result<Output, String> {
    if source.len() > MAX_BYTES {
        return Err("XML outline supports up to 2 MiB.".into());
    }
    let mut reader = Reader::from_str(source);
    let mut positions = Vec::new();
    let (mut depth, mut roots, mut line, mut last) = (0usize, 0, 1i32, 0);
    loop {
        let offset = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(error)?;
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                if depth == 0 {
                    roots += 1;
                }
                if depth >= 128 {
                    return Err("XML nesting exceeds 128 levels.".into());
                }
                if positions.len() == 2000 {
                    return Err(
                        "Outline supports up to 2,000 elements. Use Find for larger documents."
                            .into(),
                    );
                }
                line += memchr::memchr_iter(b'\n', &source.as_bytes()[last..offset]).count() as i32;
                last = offset;
                let name: String = tag.name().as_ref().chars().take(80).collect();
                positions.push((line, format!("{}<{name}>", "  ".repeat(depth.min(12)))));
                if matches!(event, Event::Start(_)) {
                    depth += 1;
                }
            }
            Event::End(_) => depth = depth.checked_sub(1).ok_or("Unexpected closing tag.")?,
            Event::DocType(_) => return Err("DTD documents require a DTD-aware viewer.".into()),
            Event::Eof => break,
            _ => {}
        }
    }
    if depth != 0 || roots != 1 {
        return Err("Expected one complete XML root.".into());
    }
    Ok(Output::Outline(positions))
}

#[test]
fn xml_navigation_is_bounded_and_does_not_expose_attributes() {
    let Output::Outline(lines) =
        xml_outline("<?xml version=\"1.0\"?>\n<a>\n <b key=\"secret\"/>text\n</a>").unwrap()
    else {
        panic!()
    };
    assert_eq!(lines, [(2, "<a>".to_string()), (3, "  <b>".to_string())]);
    assert!(xml_outline("<!DOCTYPE a><a/>").is_err());
    assert!(xml_outline("<a><b></a>").is_err());
    assert!(xml_outline(&format!("<root>{}</root>", "<x/>".repeat(2000))).is_err());
}
fn format_xml(source: &str) -> Result<String, String> {
    const MAX_DEPTH: usize = 128;
    if source.len() > MAX_BYTES {
        return Err("XML Tools supports up to 2 MiB of text.".into());
    }

    struct Output(Vec<u8>);
    impl std::io::Write for Output {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > (MAX_BYTES - 1).saturating_sub(self.0.len()) {
                return Err(crate::files::invalid("Formatted XML exceeds 2 MiB."));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let mut reader = Reader::from_str(source);
    let mut levels: Vec<(bool, bool)> = Vec::new();
    let mut parents: Vec<usize> = Vec::new();
    let mut events = Vec::new();
    let mut roots = 0;
    loop {
        let event = reader.read_event().map_err(error)?;
        let parent = parents.last().copied();
        match &event {
            Event::Start(_) | Event::Empty(_) => {
                if let Some(index) = parent {
                    levels[index].1 = true;
                } else {
                    roots += 1;
                }
                if matches!(event, Event::Start(_)) {
                    if parents.len() >= MAX_DEPTH {
                        return Err(format!("XML nesting exceeds {MAX_DEPTH} levels."));
                    }
                    parents.push(levels.len());
                    levels.push((false, false));
                }
            }
            Event::End(_) => {
                parents.pop();
            }
            Event::Text(text) if text.trim().is_empty() => {}
            Event::Text(_) | Event::CData(_) | Event::GeneralRef(_) => {
                let Some(index) = parent else {
                    return Err("Text outside the XML root.".into());
                };
                levels[index].0 = true;
            }
            Event::Comment(_) | Event::PI(_) => {
                if let Some(index) = parent {
                    levels[index].1 = true;
                }
            }
            Event::DocType(_) => {
                return Err("XML with a DTD must be formatted by a DTD-aware tool.".into());
            }
            Event::Eof => break,
            _ => {}
        }
        if let Event::Start(tag) | Event::Empty(tag) = &event {
            for attribute in tag.attributes() {
                if attribute.map_err(error)?.key.as_ref() == "xml:space" {
                    return Err(
                        "XML with explicit whitespace rules must keep its original whitespace."
                            .into(),
                    );
                }
            }
        }
        events.push((event, parent));
    }
    if roots != 1 || !parents.is_empty() {
        return Err("XML requires one complete root element.".into());
    }
    if levels.iter().any(|&(text, child)| text && child) {
        return Err(
            "XML with mixed text and child elements must keep its original whitespace.".into(),
        );
    }
    let mut writer = Writer::new_with_indent(Output(Vec::with_capacity(source.len())), b' ', 2);
    for (event, parent) in events {
        if matches!(&event, Event::Text(text) if text.trim().is_empty())
            && parent.is_none_or(|index| levels[index].1)
        {
            continue;
        }
        writer.write_event(event).map_err(error)?;
    }
    let mut result = String::from_utf8(writer.into_inner().0).map_err(error)?;
    result.push('\n');
    Ok(result)
}

fn edit_lines(tool: Tool, source: &str) -> String {
    let trailing = source.ends_with('\n');
    let mut lines: Vec<_> = source.lines().collect();
    match tool {
        Tool::SortLines => lines.sort_unstable(),
        Tool::UniqueLines => {
            let mut seen = HashSet::new();
            lines.retain(|line| seen.insert(*line));
        }
        Tool::TrimLines => lines.iter_mut().for_each(|line| *line = line.trim_end()),
        _ => unreachable!(),
    }
    let mut output = lines.join("\n");
    if trailing {
        output.push('\n');
    }
    output
}

fn url_encode(source: &str) -> String {
    let mut output = String::new();
    for byte in source.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            output.push(byte as char);
        } else {
            write!(output, "%{byte:02X}").expect("writing into a String");
        }
    }
    output
}

pub(crate) fn url_decode(source: &str) -> Result<String, String> {
    let mut bytes = source.bytes();
    let mut output = Vec::with_capacity(source.len());
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let first = bytes.next().and_then(|byte| (byte as char).to_digit(16));
            let second = bytes.next().and_then(|byte| (byte as char).to_digit(16));
            match (first, second) {
                (Some(first), Some(second)) => output.push((first * 16 + second) as u8),
                _ => return Err("Invalid percent escape.".into()),
            }
        } else {
            output.push(byte);
        }
    }
    String::from_utf8(output).map_err(error)
}

pub fn timestamp_zone(value: &str, local: bool) -> Result<String, String> {
    let utc = if let Ok(unix) = value.parse::<i64>() {
        OffsetDateTime::from_unix_timestamp(unix).map_err(error)?
    } else {
        OffsetDateTime::parse(value, &Rfc3339)
            .map_err(error)?
            .to_offset(time::UtcOffset::UTC)
    };
    if !local {
        return utc.format(&Rfc3339).map_err(error);
    }
    let instant = utc.unix_timestamp();
    let raw = instant as libc::time_t;
    if raw as i128 != instant as i128 {
        return Err("Timestamp outside the system range.".into());
    }
    let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
    // The OS resolves the offset for this instant, including DST. Only read
    // the caller-owned structure following a successful conversion.
    #[cfg(unix)]
    let ok = unsafe { !libc::localtime_r(&raw, tm.as_mut_ptr()).is_null() };
    #[cfg(windows)]
    let ok = unsafe { libc::localtime_s(tm.as_mut_ptr(), &raw) == 0 };
    if !ok {
        return Err("Local time unavailable.".into());
    }
    let tm = unsafe { tm.assume_init() };
    let civil = time::Date::from_ordinal_date(tm.tm_year + 1900, tm.tm_yday as u16 + 1)
        .map_err(error)?
        .with_hms(tm.tm_hour as u8, tm.tm_min as u8, tm.tm_sec as u8)
        .map_err(error)?;
    let offset =
        time::UtcOffset::from_whole_seconds((civil.assume_utc().unix_timestamp() - instant) as i32)
            .map_err(error)?;
    utc.to_offset(offset).format(&Rfc3339).map_err(error)
}
#[test]
fn converts_offset_and_local_without_losing_instant() {
    assert_eq!(
        timestamp_zone("2026-12-01T01:00:00+05:30", false).unwrap(),
        "2026-11-30T19:30:00Z"
    );
    assert_eq!(
        convert_timestamp(&timestamp_zone("1780439400", true).unwrap()).unwrap(),
        "1780439400"
    );
}
fn convert_timestamp(value: &str) -> Result<String, String> {
    if let Ok(seconds) = value.parse::<i64>() {
        OffsetDateTime::from_unix_timestamp(seconds)
            .map_err(error)?
            .format(&Rfc3339)
            .map_err(error)
    } else {
        OffsetDateTime::parse(value, &Rfc3339)
            .map(|date| date.unix_timestamp().to_string())
            .map_err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_tools_reject_invalid_or_expanding_input_and_preserve_tokens() {
        for invalid in [r#"{"a":1,}"#, r#""\x""#, "[1] 2", "NaN", ""] {
            assert!(json_output(invalid, 2, false).is_err());
        }
        let input = r#"{"n":123456789012345678901234,"n":"a b","a":[{},[]]}"#;
        for width in [0, 2, 4] {
            let formatted = json_output(input, width, false).unwrap();
            assert_eq!(json_output(&formatted, width, true).unwrap(), input);
        }
        let deep = format!(
            "{}{}{}",
            "[".repeat(100),
            "0,".repeat(12000) + "0",
            "]".repeat(100)
        );
        assert!(json_output(&deep, 4, false).is_err());
    }

    #[test]
    fn xml_rejects_excessive_nesting_and_output() {
        let deep = "<entry>".repeat(129) + &"</entry>".repeat(129);
        assert!(format_xml(&deep).unwrap_err().contains("nesting"));

        let source = "<node>".repeat(120) + &"<item/>".repeat(10_000) + &"</node>".repeat(120);
        assert!(source.len() < MAX_BYTES);
        assert!(format_xml(&source).unwrap_err().contains("exceeds 2 MiB"));
    }

    #[test]
    fn formatting_preserves_selection_and_file_boundaries() {
        for (tool, input) in [
            (Tool::JsonFormat, "{\"x\":0}"),
            (Tool::XmlFormat, "<r><c/></r>"),
            (Tool::SqlFormat, "select a from records;"),
        ] {
            for (before, after) in [("", ""), (" ", "  "), ("\n\t", "\n\n")] {
                let source = format!("{before}{input}{after}");
                let Output::Replace(formatted) = transform(tool, &source).unwrap() else {
                    panic!()
                };
                assert_eq!(formatted, format!("{before}{}{after}", formatted.trim()));
                let Output::Replace(second) = transform(tool, &formatted).unwrap() else {
                    panic!()
                };
                assert_eq!(formatted, second);
            }
        }
    }

    #[test]
    fn transformations_keep_json_tokens_and_xml_text() {
        let Output::Replace(json) =
            transform(Tool::JsonFormat, r#"{"z":9007199254740993,"a":[1]}"#).unwrap()
        else {
            panic!()
        };
        assert_eq!(
            json,
            "{\n  \"z\": 9007199254740993,\n  \"a\": [\n    1\n  ]\n}"
        );
        assert_eq!(
            format_xml("<a><b>日本語</b></a>").unwrap(),
            "<a>\n  <b>日本語</b>\n</a>\n"
        );
        assert!(format_xml("<a>word <b/> word</a>").is_err());
        assert_eq!(url_decode(&url_encode("a+日本語")).unwrap(), "a+日本語");
    }
}
