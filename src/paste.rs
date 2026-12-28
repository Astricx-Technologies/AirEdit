//! Explicit, local clipboard transformations. Ordinary paste never enters this module.
use crate::{
    tools::{self, Output, Tool},
    workbench::delimited,
};
use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
};

pub struct Input {
    pub id: u64,
    pub revision: u64,
    pub range: Range<i32>,
    pub text: String,
    // Only Browse JSON initializes this cache. It lives exactly as long as
    // the clipboard snapshot and is shared by all branches and pages.
    pub tree: std::sync::OnceLock<Result<crate::json_index::Index, &'static str>>,
}

#[derive(Clone, Copy)]
pub enum Kind {
    Builtin(Tool),
    Local,
    Utc,
    /// UTF-8 offsets into the exact, normalized clipboard snapshot.
    Value(usize, usize),
    Csv,
    CsvRecords,
    Json,
    JsonRows,
    Markdown,
    Duplicates,
    Common,
    Difference,
    Errors,
    Groups,
}

pub fn kinds(text: &str, selection: bool) -> Vec<(&'static str, Kind)> {
    use Kind::*;
    let mut result = Vec::new();
    let trimmed = text.trim();
    // Only rank from a short sample. Full parsing and transforms run on demand.
    let mut end = trimmed.len().min(8192);
    while !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    let sample = &trimmed[..end];
    let first = sample.split_ascii_whitespace().next().unwrap_or_default();
    let sql = [
        "select", "with", "insert", "delete", "update", "alter", "create", "drop", "explain",
    ]
    .iter()
    .any(|word| first.eq_ignore_ascii_case(word));
    let log = sample.lines().take(40).any(|line| {
        let line = line.trim_start();
        line.starts_with("at ") || line.starts_with("File \"") || error_start(line).is_some()
    });
    if sql {
        result.push(("Format SQL", Builtin(Tool::SqlFormat)));
    }
    if trimmed.starts_with('{')
        || trimmed.strip_prefix('[').is_some_and(|rest| {
            rest.trim_start().starts_with([
                '{', '[', ']', '"', '-', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 't',
                'f', 'n',
            ])
        })
    {
        result.extend([
            ("Format JSON", Builtin(Tool::JsonFormat)),
            (
                "Validate JSON without inserting",
                Builtin(Tool::JsonValidate),
            ),
        ]);
    }
    if trimmed.starts_with('<') && trimmed.ends_with('>') {
        result.push(("Format XML", Builtin(Tool::XmlFormat)));
    }
    if !text.contains('\t') && sample.lines().take(2).filter(|l| l.contains(',')).count() == 2 {
        result.push(("CSV to JSON records", CsvRecords));
    }
    if log && result.is_empty() {
        result.extend([
            ("Errors and stack frames", Errors),
            ("Group repeated errors", Groups),
        ]);
    }
    let table = text.contains('\t');
    if table {
        result.push(("Spreadsheet to CSV", Csv));
        result.push(("Spreadsheet to JSON rows", JsonRows));
        // Newlines inside a quoted cell do not make a header and a data
        // row. Full validation of large input still belongs to the worker.
        let body = text.trim_end_matches(['\r', '\n']);
        if body.contains('\n') && (body.len() > 8192 || has_data_row(body)) {
            result.push(("Spreadsheet to JSON records", Json));
        }
        result.push(("Spreadsheet to Markdown table", Markdown));
    }
    if selection {
        result.extend([
            ("Lines in both lists", Common),
            ("Selection minus clipboard lines", Difference),
        ]);
    }
    if text.contains('\n') {
        result.extend([
            ("Keep duplicate lines once", Duplicates),
            ("Keep unique lines", Builtin(Tool::UniqueLines)),
        ]);
        if (log || !table) && !result.iter().any(|(_, k)| matches!(k, Errors)) {
            result.extend([
                ("Errors and stack frames", Errors),
                ("Group repeated errors", Groups),
            ]);
        }
    }
    if trimmed.len() <= 64 && tools::timestamp_zone(trimmed, false).is_ok() {
        result.extend([
            ("Show timestamp in local time", Local),
            ("Show timestamp in UTC", Utc),
        ]);
        result.push((
            "Convert Unix timestamp or RFC 3339",
            Builtin(Tool::Timestamp),
        ));
    }
    if !sql && !table {
        result.push(("Format SQL", Builtin(Tool::SqlFormat)));
    }
    result.push(("Remove trailing whitespace", Builtin(Tool::TrimLines)));
    result
}

pub(crate) fn error_start(line: &str) -> Option<usize> {
    let lower = line.to_ascii_lowercase();
    ["error", "fatal", "exception", "panic", "traceback"]
        .iter()
        .filter_map(|k| lower.find(k))
        .min()
}
fn has_data_row(text: &str) -> bool {
    // An escaped quote is doubled, so it leaves the state unchanged.
    let mut quoted = false;
    for byte in text.bytes() {
        if byte == b'"' {
            quoted = !quoted;
        } else if byte == b'\n' && !quoted {
            return true;
        }
    }
    false
}

fn spreadsheet(text: &str, kind: Kind) -> Result<String, String> {
    let (kind, separator) = if matches!(kind, Kind::CsvRecords) {
        (Kind::Json, b',')
    } else {
        (kind, b'\t')
    };
    let mut rows = delimited::matrix(text, separator)?.into_iter();
    let header = rows.next().ok_or("Empty table")?;
    if header.is_empty() || header.len() > 512 {
        return Err("Choose a table with up to 512 columns.".into());
    }
    let mut output = String::new();
    if matches!(kind, Kind::Json) {
        if rows.len() == 0 {
            return Err(
                "JSON records need a header and data. Choose JSON rows to keep the first row."
                    .into(),
            );
        }
        let mut seen = HashSet::new();
        if header
            .iter()
            .any(|k| k.trim().is_empty() || !seen.insert(k))
        {
            return Err("JSON needs a unique header for every column.".into());
        }
    }
    if matches!(kind, Kind::Json | Kind::JsonRows) {
        output.push('[');
    }
    for (idx, row) in std::iter::once(header.clone()).chain(rows).enumerate() {
        if row.len() != header.len() {
            return Err(format!("Column count differs in row {}.", idx + 1));
        }
        match kind {
            Kind::Csv => {
                if idx > 0 {
                    output.push('\n');
                }
                for (col, cell) in row.iter().enumerate() {
                    if col > 0 {
                        output.push(',');
                    }
                    output.push('"');
                    output.push_str(&cell.replace('"', "\"\""));
                    output.push('"');
                }
            }
            Kind::JsonRows => {
                if idx > 0 {
                    output.push(',');
                }
                output.push_str("\n  ");
                output.push_str(&serde_json::to_string(&row).map_err(|e| e.to_string())?);
            }
            Kind::Json => {
                if idx == 0 {
                    continue;
                }
                if idx > 1 {
                    output.push(',');
                }
                output.push_str("\n  {");
                for (col, (name, cell)) in header.iter().zip(&row).enumerate() {
                    if col > 0 {
                        output.push_str(", ");
                    }
                    output.push_str(&serde_json::to_string(name).map_err(|e| e.to_string())?);
                    output.push_str(": ");
                    output.push_str(&serde_json::to_string(cell).map_err(|e| e.to_string())?);
                    if output.len() > tools::MAX_BYTES {
                        return Err("Table expands beyond 2 MiB.".into());
                    }
                }
                output.push('}');
            }
            Kind::Markdown => {
                if idx > 0 {
                    output.push('\n');
                }
                output.push('|');
                for cell in &row {
                    output.push(' ');
                    output.push_str(
                        &cell
                            .replace('\\', "\\\\")
                            .replace('|', "\\|")
                            .replace('\n', "<br>"),
                    );
                    output.push_str(" |");
                }
                if idx == 0 {
                    output.push_str("\n|");
                    output.push_str(&" --- |".repeat(row.len()));
                }
            }
            _ => unreachable!(),
        }
        if output.len() > tools::MAX_BYTES {
            return Err("Table expands beyond 2 MiB.".into());
        }
    }
    if matches!(kind, Kind::Json | Kind::JsonRows) {
        if output.len() + 2 > tools::MAX_BYTES {
            return Err("Table expands beyond 2 MiB.".into());
        }
        output.push_str("\n]");
    }
    Ok(output)
}

pub fn transform(kind: Kind, text: &str, selected: &str) -> Result<Output, String> {
    use Kind::*;
    if text.len() > tools::MAX_BYTES || selected.len() > tools::MAX_BYTES || text.contains('\0') {
        return Err("Choose text up to 2 MiB.".into());
    }
    let result = match kind {
        Value(start, end) => text
            .get(start..end)
            .ok_or("That JSON value is unavailable.")?
            .to_owned(),
        Local | Utc => crate::tools::timestamp_zone(text.trim(), matches!(kind, Local))?,
        Builtin(tool) => return tools::transform(tool, text),
        Csv | CsvRecords | Json | JsonRows | Markdown => spreadsheet(text, kind)?,
        Common | Difference | Duplicates => {
            let mut seen = HashSet::new();
            let mut emitted = HashSet::new();
            if matches!(kind, Duplicates) {
                text.lines()
                    .filter(|s| !seen.insert(*s) && emitted.insert(*s))
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                seen.extend(text.lines());
                selected
                    .lines()
                    .filter(|s| seen.contains(s) == matches!(kind, Common) && emitted.insert(*s))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        Errors | Groups => {
            let mut lines = Vec::new();
            let mut groups = BTreeMap::new();
            for line in text.lines() {
                if let Some(i) = error_start(line) {
                    lines.push(line);
                    *groups.entry(&line[i..]).or_insert(0usize) += 1;
                } else if line.trim_start().starts_with("at ")
                    || line.trim_start().starts_with("File \"")
                {
                    lines.push(line);
                }
            }
            if matches!(kind, Errors) {
                lines.join("\n")
            } else {
                groups
                    .into_iter()
                    .map(|(k, n)| format!("{n} × {k}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
    };
    if result.is_empty() {
        return Ok(Output::Notice("No matching lines. Selection kept."));
    }
    if result.len() > tools::MAX_BYTES {
        return Err("Output exceeds 2 MiB.".into());
    }
    Ok(Output::Replace(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn output(kind: Kind, text: &str, selected: &str) -> String {
        let Output::Replace(value) = transform(kind, text, selected).unwrap() else {
            panic!()
        };
        value
    }
    #[test]
    fn rank_by_content_and_never_use_a_stray_t_as_a_date() {
        let sql = kinds("SELECT *\nFROM things", false);
        assert!(matches!(sql[0].1, Kind::Builtin(Tool::SqlFormat)));
        assert!(
            !sql.iter()
                .any(|(_, k)| matches!(k, Kind::Utc | Kind::Local))
        );
        for value in ["2026-12-26T06:30:00+05:30", "1735689600"] {
            assert!(
                kinds(value, false)
                    .iter()
                    .any(|(_, k)| matches!(k, Kind::Utc))
            );
        }
        assert!(matches!(
            kinds("[ERROR] Could not connect", false)[0].1,
            Kind::Errors
        ));
        assert!(matches!(kinds("sku\tprice\n01\t8", false)[0].1, Kind::Csv));
        assert!(matches!(
            kinds(r#"[{"error":"file"}]"#, false)[0].1,
            Kind::Builtin(Tool::JsonFormat)
        ));
        let sample = format!("{}日", "x".repeat(8191));
        assert!(!kinds(&sample, false).is_empty());
    }
    #[test]
    fn spreadsheet_preserves_quoted_cells_and_numbers_as_text() {
        let rows = "id\tname\n001\t\"a,b\n\"\"c\"\"\"";
        assert_eq!(
            output(Kind::Csv, rows, ""),
            "\"id\",\"name\"\n\"001\",\"a,b\n\"\"c\"\"\""
        );
        let json: serde_json::Value = serde_json::from_str(&output(Kind::Json, rows, "")).unwrap();
        assert_eq!(json[0]["id"], "001");
        assert_eq!(json[0]["name"], "a,b\n\"c\"");
        assert!(transform(Kind::Json, "id\tid\n1\t2", "").is_err());
    }
    #[test]
    fn single_spreadsheet_row_never_replaces_selection_with_empty_records() {
        for one in ["001\t東京", "001\t東京\n", "001\t\"one\ntwo\"\n"] {
            assert!(transform(Kind::Json, one, "").is_err());
            assert!(!kinds(one, false).iter().any(|(_, kind)| matches!(
                kind,
                Kind::Json | Kind::Errors | Kind::Groups | Kind::Builtin(Tool::SqlFormat)
            )));
        }
    }
    #[test]
    fn json_rows_keep_every_cell_even_without_unique_headers() {
        let one = "001\t東京\n";
        assert!(
            !kinds(one, false)
                .iter()
                .any(|(_, k)| matches!(k, Kind::Json))
        );
        for (text, expected) in [
            (one, serde_json::json!([["001", "東京"]])),
            (
                "id\tid\n\"a\nb\"\t\n",
                serde_json::json!([["id", "id"], ["a\nb", ""]]),
            ),
        ] {
            assert!(
                kinds(text, false)
                    .iter()
                    .any(|(_, k)| matches!(k, Kind::JsonRows))
            );
            let rows: serde_json::Value =
                serde_json::from_str(&output(Kind::JsonRows, text, "")).unwrap();
            assert_eq!(rows, expected);
        }
        assert!(transform(Kind::JsonRows, "id\tcount\n1", "").is_err());
    }
    #[test]
    fn set_actions_retain_order_and_no_matches_keep_selection() {
        assert_eq!(output(Kind::Common, "b\na", "a\nx\nb\na"), "a\nb");
        assert_eq!(output(Kind::Difference, "b\na", "a\nx\nb\na"), "x");
        assert_eq!(output(Kind::Duplicates, "b\na\nb\nb", ""), "b");
        assert!(matches!(
            transform(Kind::Difference, "a", "a"),
            Ok(Output::Notice(_))
        ));
        assert_eq!(
            output(Kind::Groups, "1 ERROR stop\n2 ERROR stop", ""),
            "2 × ERROR stop"
        );
    }
}
