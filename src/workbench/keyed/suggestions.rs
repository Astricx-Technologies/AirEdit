//! On-demand matching suggestions. Inspect every row of a candidate key
//! and count actual pairs before offering it. Never apply a rule here.
use super::{Options, fields, identifier, json_tree};
use crate::json_index::Node;
use crate::workbench::delimited;
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Clone)]
pub struct Suggestion {
    pub rule: Options,
    pub matched: usize,
    pub largest: usize,
}

const MAX_COLUMNS: usize = 512;
const MAX_ARRAYS: usize = 512;
const TOP_KEYS: usize = 10;

type Values = HashSet<String>;
type Columns = BTreeMap<String, Values>;

fn usable(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.len() <= 128
        && !name.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

fn volatile(name: &str) -> bool {
    name.len() <= 10
        && matches!(
            name.to_ascii_lowercase().as_str(),
            "timestamp"
                | "updatedat"
                | "updated_at"
                | "requestid"
                | "request_id"
                | "runid"
                | "run_id"
                | "traceid"
                | "trace_id"
        )
}

// Only offer exclusions whose full names fit beside the key. Longer
// lists remain available through the explicit Ignore field in Compare.
fn exclusions<'a>(key: &str, names: impl Iterator<Item = &'a String>) -> String {
    let mut ignore = String::new();
    for name in names.filter(|n| n.as_str() != key && volatile(n)) {
        if !ignore.is_empty() {
            ignore.push_str(", ");
        }
        ignore.push_str(name);
        if key.len() + ignore.len() > 36 {
            return String::new();
        }
    }
    ignore
}

fn add(out: &mut Vec<Suggestion>, rule: Options, a: &Values, b: &Values) {
    let matched = a.intersection(b).count();
    if matched == 0 {
        return;
    }
    out.push(Suggestion {
        rule,
        matched,
        largest: a.len().max(b.len()),
    });
    // Repeated long paths should never accumulate for every column.
    if out.len() >= TOP_KEYS * 4 {
        keep_best(out);
    }
}

fn keep_best(options: &mut Vec<Suggestion>) {
    // Prefer high coverage first. A trace ID or an all-unique price column
    // should not displace a stable record ID. Keep all fields by default.
    options.sort_by_cached_key(|s| {
        let key = s.rule.key.to_ascii_lowercase();
        let preference = if key == "id" {
            0
        } else if volatile(&key) {
            3
        } else if key.ends_with("id") || matches!(key.as_str(), "sku" | "uuid" | "key") {
            1
        } else {
            2
        };
        (
            std::cmp::Reverse(s.matched as u64 * 1_000_000 / s.largest as u64),
            std::cmp::Reverse(s.matched),
            preference,
        )
    });
    options.truncate(TOP_KEYS);
}

fn rank(mut options: Vec<Suggestion>) -> Vec<Suggestion> {
    keep_best(&mut options);
    let mut result = Vec::new();
    for suggestion in options {
        if !suggestion.rule.ignore.is_empty() {
            let mut full = suggestion.clone();
            full.rule.ignore.clear();
            result.push(full);
        }
        result.push(suggestion);
    }
    result
}

fn table(
    pair: [&str; 2],
    sep: u8,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<Suggestion>, String> {
    let mut inputs = Vec::new();
    for text in pair {
        if cancelled() {
            return Ok(vec![]);
        }
        let rows = delimited::rows(text, sep, 1_000_000)?;
        let Some((_, _, _, names)) = rows.first() else {
            return Ok(vec![]);
        };
        if names.len() < 2 || rows.len() < 2 {
            return Ok(vec![]);
        }
        if names.len() > MAX_COLUMNS {
            return Err("Suggestions support up to 512 columns.".into());
        }
        let columns: BTreeMap<_, _> = names
            .iter()
            .enumerate()
            .map(|(i, span)| (delimited::value(text, span), i))
            .collect();
        if columns.len() != names.len() || columns.keys().any(|s| s.trim().is_empty()) {
            return Err("Use unique, nonempty column names.".into());
        }
        if rows.iter().any(|(_, _, _, r)| r.len() != names.len()) {
            return Err("Check the column count in each row.".into());
        }
        inputs.push((text, columns, rows));
    }
    let columns = &inputs[0].1;
    if !columns.keys().eq(inputs[1].1.keys()) {
        return Err("The two header rows need the same column names.".into());
    }
    let mut result = vec![];
    // Only one column pair is resident at a time. Do not duplicate the
    // whole spreadsheet just to discover the matching values.
    'next: for name in columns.keys().filter(|s| usable(s)) {
        let mut sets = [Values::new(), Values::new()];
        for (k, (text, names, rows)) in inputs.iter().enumerate() {
            let column = names[name];
            for (i, (_, _, _, cells)) in rows[1..].iter().enumerate() {
                if i % 512 == 0 && cancelled() {
                    return Ok(vec![]);
                }
                let id = delimited::value(text, &cells[column]);
                if id.trim().is_empty() || id.len() > 512 || !sets[k].insert(id) {
                    continue 'next;
                }
            }
        }
        add(
            &mut result,
            Options {
                delimiter: Some(sep),
                path: String::new(),
                key: name.clone(),
                ignore: exclusions(name, columns.keys()),
            },
            &sets[0],
            &sets[1],
        );
    }
    Ok(result)
}

#[derive(Default)]
struct Array {
    unique: Columns,
    transient: BTreeSet<String>,
}

fn inspect_array(text: &str, node: Node<'_>, cancelled: &dyn Fn() -> bool) -> Option<Array> {
    let mut found = Array::default();
    for (idx, record) in node.children().enumerate() {
        if idx % 256 == 0 && cancelled() {
            return None;
        }
        if record.child_count() > MAX_COLUMNS {
            return None;
        }
        let row = fields(text, record).ok()?;
        if idx == 0 {
            for name in row.keys().filter(|s| usable(s)) {
                found.unique.insert(name.clone(), HashSet::new());
            }
        }
        // Four distinct names are enough to exceed the optional label
        // budget in most cases. Bound unusual casing variants as well.
        if found.transient.len() <= 8 {
            found
                .transient
                .extend(row.keys().filter(|name| volatile(name)).take(9).cloned());
        }
        found.unique.retain(|name, set| {
            let Some(field) = row.get(name) else {
                return false;
            };
            // Even six-byte Unicode escapes cannot shorten a larger
            // token into a valid, bounded identifier.
            if field.value.byte_range().len() > 512 * 6 + 2 {
                return false;
            }
            let Ok(id) = identifier(field.value, name, true) else {
                return false;
            };
            id.len() + name.len() + 3 <= 512 && set.insert(id)
        });
        if found.unique.is_empty() {
            return None;
        }
    }
    (!found.unique.is_empty()).then_some(found)
}

fn arrays(text: &str, cancelled: &dyn Fn() -> bool) -> Result<BTreeMap<String, Array>, String> {
    let tree = json_tree(text, cancelled)?;
    let root = tree.root(text);
    let mut found = BTreeMap::new();
    let mut stack = vec![(root, String::new())];
    while let Some((node, path)) = stack.pop() {
        if cancelled() {
            break;
        }
        match node.kind() {
            "array" => {
                if let Some(info) = inspect_array(text, node, cancelled) {
                    if found.len() >= MAX_ARRAYS {
                        return Err(
                            "Too many record arrays. Choose the array and key manually.".into()
                        );
                    }
                    found.insert(path, info);
                }
            }
            "object" => {
                for (name, item) in fields(text, node)? {
                    if !matches!(item.value.kind(), "array" | "object") || !usable(&name) {
                        continue;
                    }
                    let path = format!("{path}/{}", name.replace('~', "~0").replace('/', "~1"));
                    if path.len() <= 512 {
                        if stack.len() >= 4096 {
                            return Err(
                                "Too many nested objects. Choose the array and key manually."
                                    .into(),
                            );
                        }
                        stack.push((item.value, path));
                    }
                }
            }
            _ => (),
        }
    }
    Ok(found)
}

fn json(pair: [&str; 2], cancelled: &dyn Fn() -> bool) -> Result<Vec<Suggestion>, String> {
    let left = arrays(pair[0], cancelled)?;
    if cancelled() {
        return Ok(vec![]);
    }
    let right = arrays(pair[1], cancelled)?;
    let mut result = vec![];
    for (path, a) in left {
        let Some(b) = right.get(&path) else {
            continue;
        };
        for (name, values) in a.unique {
            if cancelled() {
                return Ok(vec![]);
            }
            let Some(other) = b.unique.get(&name) else {
                continue;
            };
            let ignore = if a.transient.len() <= 8 && b.transient.len() <= 8 {
                exclusions(&name, a.transient.intersection(&b.transient))
            } else {
                String::new()
            };
            add(
                &mut result,
                Options {
                    delimiter: None,
                    path: path.clone(),
                    key: name,
                    ignore,
                },
                &values,
                other,
            );
        }
    }
    Ok(result)
}

pub fn suggest(pair: [&str; 2], cancelled: impl Fn() -> bool) -> Result<Vec<Suggestion>, String> {
    if pair.iter().any(|s| s.len() > 16 << 20) {
        return Err("Use up to 16 MiB per file for key suggestions.".into());
    }
    if cancelled() {
        return Ok(vec![]);
    }
    let candidates = if pair[0].trim_start().starts_with(['{', '[']) {
        json(pair, &cancelled)
    } else {
        let sep = if pair[0].lines().next().is_some_and(|s| s.contains('\t')) {
            b'\t'
        } else {
            b','
        };
        table(pair, sep, &cancelled)
    };
    if cancelled() {
        return Ok(vec![]);
    }
    Ok(rank(candidates?))
}

#[cfg(test)]
mod tests;
