//! Preserve exact quoted source slices so a cell transfer is one undoable change.
use super::keyed::{Change, Options};
use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
};

struct Row {
    cells: Vec<Range<usize>>,
    span: Range<usize>,
    delete: Range<usize>,
}

struct Table {
    columns: BTreeMap<String, usize>,
    rows: BTreeMap<String, Row>,
}

pub(super) fn value(text: &str, range: &Range<usize>) -> String {
    let raw = &text[range.clone()];
    if raw.starts_with('"') {
        raw[1..raw.len() - 1].replace("\"\"", "\"")
    } else {
        raw.to_owned()
    }
}

pub(super) type ParsedRow = (usize, usize, usize, Vec<Range<usize>>);
pub(super) fn rows(text: &str, sep: u8, limit: usize) -> Result<Vec<ParsedRow>, String> {
    let mut rows = Vec::new();
    visit_rows(text, sep, limit, usize::MAX, |start, end, cursor, cells| {
        rows.push((start, end, cursor, std::mem::take(cells)));
        Ok(())
    })?;
    Ok(rows)
}

// Reuse one scratch row when the caller only needs compact field offsets.
pub(super) fn visit_rows(
    text: &str,
    sep: u8,
    limit: usize,
    max_columns: usize,
    mut visit: impl FnMut(usize, usize, usize, &mut Vec<Range<usize>>) -> Result<(), String>,
) -> Result<(), String> {
    let bytes = text.as_bytes();
    let mut cursor = usize::from(text.starts_with('\u{feff}')) * 3;
    let mut count = 0;
    let mut cells = Vec::new();
    while cursor < bytes.len() {
        let start = cursor;
        cells.clear();
        loop {
            if cells.len() >= max_columns {
                return Err(format!(
                    "This table exceeds {max_columns} columns. Use the source tab."
                ));
            }
            count += 1;
            if count > limit {
                return Err("Too many cells for this operation.".into());
            }
            let from = cursor;
            if bytes.get(from) == Some(&b'"') {
                cursor += 1;
                loop {
                    let n =
                        memchr::memchr(b'"', &bytes[cursor..]).ok_or("Unclosed quoted field")?;
                    cursor += n + 1;
                    if bytes.get(cursor) != Some(&b'"') {
                        break;
                    }
                    cursor += 1;
                }
            } else {
                cursor = memchr::memchr3(sep, b'\n', b'"', &bytes[cursor..])
                    .map_or(bytes.len(), |offset| cursor + offset);
                if bytes.get(cursor) == Some(&b'"') {
                    return Err("Quote inside an unquoted field.".into());
                }
            }
            cells.push(from..cursor);
            match bytes.get(cursor) {
                Some(b'\n') | None => break,
                Some(&byte) if byte == sep => cursor += 1,
                _ => return Err("Unexpected text after a quoted cell.".into()),
            }
        }
        let end = cursor;
        if cursor < bytes.len() {
            cursor += 1
        }
        visit(start, end, cursor, &mut cells)?;
    }
    Ok(())
}

// Automatic paste hints need stronger evidence than a stray tab or comma.
// Scan only the caller's short sample, using the same quoting rules as preview.
pub(crate) fn looks_like_table(sample: &str, sep: u8) -> bool {
    let mut columns = 0;
    let mut populated = 0;
    let result = visit_rows(sample, sep, 4096, 512, |_, _, _, cells| {
        if cells.len() < 2 || (columns != 0 && cells.len() != columns) {
            return Err("Inconsistent table shape".into());
        }
        let mut values = 0;
        for span in cells.iter() {
            let raw = sample[span.clone()].trim_end_matches('\r');
            let value = raw.trim();
            // Ordinary sentences tend to use comma-space. CSV-to-JSON
            // also needs a name for every column in the first row.
            if sep == b',' && columns == 0 && (value.is_empty() || raw != value) {
                return Err("Ambiguous CSV header".into());
            }
            if value.starts_with("# ") || value.starts_with("//") {
                return Err("Aligned comment".into());
            }
            if !value.is_empty() {
                values += 1;
            }
        }
        columns = cells.len();
        if values >= 2 {
            populated += 1;
        }
        Ok(())
    });
    result.is_ok() && populated >= 2
}

pub(crate) fn matrix(text: &str, sep: u8) -> Result<Vec<Vec<String>>, String> {
    rows(text, sep, 100_000).map(|rows| {
        rows.into_iter()
            .map(|(_, _, _, cells)| cells.iter().map(|span| value(text, span)).collect())
            .collect()
    })
}

fn parse(text: &str, sep: u8, key: &str) -> Result<Table, String> {
    let mut table = Table {
        columns: BTreeMap::new(),
        rows: BTreeMap::new(),
    };
    for (start, end, cursor, cells) in rows(text, sep, 1_000_000)? {
        if table.columns.is_empty() {
            for (index, cell) in cells.iter().enumerate() {
                let name = value(text, cell);
                if name.trim().is_empty() || table.columns.insert(name, index).is_some() {
                    return Err("Use unique, nonempty column names.".into());
                }
            }
            if !table.columns.contains_key(key) {
                return Err(format!("Missing column {key}."));
            }
            continue;
        }
        if cells.len() != table.columns.len() {
            return Err(format!("Wrong column count at byte {start}."));
        }
        let id = value(text, &cells[table.columns[key]]);
        if id.trim().is_empty() || id.len() > 512 {
            return Err("Use nonempty keys up to 512 bytes.".into());
        }
        let delete = if end == cursor && !table.rows.is_empty() {
            start - 1..end
        } else {
            start..cursor
        };
        if table
            .rows
            .insert(
                id.clone(),
                Row {
                    cells,
                    span: start..end,
                    delete,
                },
            )
            .is_some()
        {
            return Err(format!("Duplicate {key} = {id}"));
        }
    }
    if table.columns.is_empty() {
        return Err("Missing header row.".into());
    }
    Ok(table)
}

pub(super) fn compare(
    text: [&str; 2],
    config: &Options,
    ignored: &HashSet<&str>,
    sep: u8,
) -> Result<Vec<Change>, String> {
    let key = config.key.trim();
    let a = parse(text[0], sep, key).map_err(|e| format!("Left · {e}"))?;
    let b = parse(text[1], sep, key).map_err(|e| format!("Right · {e}"))?;
    if !a.columns.keys().eq(b.columns.keys()) {
        return Err("The two header rows need the same column names.".into());
    }
    let mut changes = Vec::new();
    let mut columns = a.columns.keys().collect::<Vec<_>>();
    columns.sort_by_key(|name| a.columns[*name]);
    for id in a
        .rows
        .keys()
        .chain(b.rows.keys().filter(|name| !a.rows.contains_key(*name)))
    {
        let pair = [a.rows.get(id), b.rows.get(id)];
        if let [Some(left), Some(right)] = pair {
            for &name in &columns {
                if name == key || ignored.contains(name.as_str()) {
                    continue;
                }
                let spans = [
                    left.cells[a.columns[name]].clone(),
                    right.cells[b.columns[name]].clone(),
                ];
                if value(text[0], &spans[0]) == value(text[1], &spans[1]) {
                    continue;
                }
                let insert = std::array::from_fn(|i| {
                    if spans[1 - i].is_empty() {
                        Some(std::sync::Arc::new(String::new()))
                    } else {
                        None
                    }
                });
                changes.push(Change {
                    label: format!("{key} = {id}  ›  {name}"),
                    remove: spans.clone(),
                    spans,
                    insert,
                });
                if changes.len() > 20_000 {
                    return Err("Over 20,000 changes.".into());
                }
            }
        } else {
            let dest = usize::from(pair[1].is_none());
            let source = 1 - dest;
            let row = pair[source].unwrap();
            let tables = [&a, &b];
            let mut ordered = vec![""; columns.len()];
            for field in &columns {
                ordered[tables[dest].columns[*field]] =
                    &text[source][row.cells[tables[source].columns[*field]].clone()];
            }
            let mut line = ordered.join(&(sep as char).to_string());
            if text[dest].ends_with('\n') {
                line.push('\n')
            } else {
                line.insert(0, '\n')
            }
            let mut spans = std::array::from_fn(|side| text[side].len()..text[side].len());
            spans[source] = row.span.clone();
            let mut remove = spans.clone();
            remove[source] = row.delete.clone();
            let mut insert = [None, None];
            insert[dest] = Some(std::sync::Arc::new(line));
            let location = if source == 0 { "left" } else { "right" };
            changes.push(Change {
                label: format!("{key} = {id} · only on {location} · whole row"),
                spans,
                remove,
                insert,
            });
            if changes.len() > 20_000 {
                return Err("Over 20,000 changes.".into());
            }
        }
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_empty_cell_is_a_changed_pair_and_a_missing_row_is_one_sided() {
        let opts = Options {
            key: "id".into(),
            path: String::new(),
            ignore: String::new(),
            delimiter: Some(b','),
        };
        let left = "id,amount
A,
B,10
";
        let right = "id,amount
A,20
";
        for pair in [[left, right], [right, left]] {
            let changes = super::super::keyed::compare(pair, &opts).unwrap();
            assert_eq!(changes.len(), 2);
            for change in changes {
                assert_eq!(change.one_sided(), change.label.contains("whole row"));
            }
        }
    }

    #[test]
    fn tsv_column_mapping_and_absent_rows_transfer_both_ways() {
        let opts = Options {
            key: "id".into(),
            path: String::new(),
            ignore: String::new(),
            delimiter: Some(b'\t'),
        };
        let left = "id\tvalue\nB\t7\nA\t4";
        let right = "value\tid\n4\tA\n";
        let diff = super::super::keyed::compare([left, right], &opts).unwrap();
        assert_eq!(diff.len(), 1);
        for side in 0..2 {
            let mut text = [left, right][side].to_owned();
            let (range, new) = diff[0].edit(side, [left, right]);
            text.replace_range(range.start as usize..range.end as usize, &new);
            assert!(
                super::super::keyed::compare([&text, [left, right][1 - side]], &opts)
                    .unwrap()
                    .is_empty()
            );
        }
    }

    #[test]
    fn shuffled_export_keeps_quoted_cells_and_independent_column_order() {
        let config = Options {
            key: "id".into(),
            ignore: "stamp".into(),
            path: String::new(),
            delimiter: Some(b','),
        };
        let left = "id,price,stamp\n1,\"€1,00\",9\n2,,9\n";
        let right = "price,id,stamp\n\"6\n7\",2,10\n\"€1,00\",1,10";
        let changes = super::super::keyed::compare([left, right], &config).unwrap();
        assert_eq!(changes.len(), 1);
        for side in 0..2 {
            let (range, replacement) = changes[0].edit(side, [left, right]);
            let mut edited = [left, right][side].to_string();
            edited.replace_range(range.start as usize..range.end as usize, &replacement);
            assert!(
                super::super::keyed::compare([&edited, [left, right][1 - side]], &config)
                    .unwrap()
                    .is_empty()
            );
        }
        assert!(
            super::super::keyed::compare([left, "id,price,stamp\n1,2,a\n1,4,b"], &config).is_err()
        );
    }
}
