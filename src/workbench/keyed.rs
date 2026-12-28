//! Match records by identity while keeping edit coordinates in the original UTF-8.
mod suggestions;
use crate::json_index::{Error, Index, Node};
use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
    sync::Arc,
};
pub use suggestions::{Suggestion, suggest};

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Options {
    pub delimiter: Option<u8>,
    pub path: String,
    pub key: String,
    pub ignore: String,
}

pub struct Change {
    pub label: String,
    pub spans: [Range<usize>; 2],
    // Object properties and array items include their separator only when removed.
    pub(super) remove: [Range<usize>; 2],
    pub(super) insert: [Option<Arc<String>>; 2],
}

impl Change {
    // An empty CSV field still exists in both files. A missing record or
    // property has an insertion prepared on the side with the empty span.
    pub(super) fn absent(&self, side: usize) -> bool {
        self.spans[side].is_empty() && self.insert[side].is_some()
    }

    pub(super) fn one_sided(&self) -> bool {
        self.absent(0) || self.absent(1)
    }

    // Generated inserts already include JSON separators or reordered CSV
    // columns. Otherwise the peer's original span can be copied directly.
    pub(super) fn transfer(&self, side: usize) -> (Range<usize>, Option<&Arc<String>>) {
        let insert = self.insert[side].as_ref();
        let target = if insert.is_none() && self.spans[1 - side].is_empty() {
            &self.remove[side]
        } else {
            &self.spans[side]
        };
        (target.clone(), insert)
    }

    #[cfg(test)]
    pub fn edit(&self, side: usize, text: [&str; 2]) -> (Range<i32>, String) {
        let other = 1 - side;
        let (range, insert) = self.transfer(side);
        let replacement =
            insert.map_or_else(|| &text[other][self.spans[other].clone()], |s| s.as_str());
        (range.start as i32..range.end as i32, replacement.to_owned())
    }
}

#[derive(Clone, Copy)]
struct Item<'a> {
    value: Node<'a>,
    // A property transfer includes its key. A replacement uses only value.
    start: usize,
}

impl Item<'_> {
    fn entry(self) -> Range<usize> {
        self.start..self.value.byte_range().end
    }
}

// Compute a line number only on an error, never once per row.
fn line(text: &str, node: Node<'_>) -> usize {
    memchr::memchr_iter(b'\n', &text.as_bytes()[..node.byte_range().start]).count() + 1
}

fn fields<'a>(text: &str, node: Node<'a>) -> Result<BTreeMap<String, Item<'a>>, String> {
    if node.kind() != "object" {
        return Err("Expected a JSON object.".into());
    }
    let mut fields = BTreeMap::new();
    for (key, value) in node.items() {
        let key = key.ok_or("Invalid property")?;
        let name: String = serde_json::from_str(key.raw()).map_err(|e| e.to_string())?;
        let item = Item {
            value,
            start: key.byte_range().start,
        };
        if fields.insert(name.clone(), item).is_some() {
            return Err(format!(
                "Duplicate property {name} on line {}",
                line(text, key)
            ));
        }
    }
    Ok(fields)
}

struct Records<'a> {
    array: Node<'a>,
    rows: BTreeMap<String, Item<'a>>,
}

// The picker and the comparison must agree on identity. Preserve numeric
// tokens exactly and canonicalize string escapes without changing the type.
fn identifier(value: Node<'_>, key: &str, require_nonblank: bool) -> Result<String, String> {
    match value.kind() {
        "string" => {
            let value: String = serde_json::from_str(value.raw()).map_err(|e| e.to_string())?;
            if require_nonblank && value.trim().is_empty() {
                return Err("Blank identifier".into());
            }
            serde_json::to_string(&value).map_err(|e| e.to_string())
        }
        "number" => Ok(value.raw().to_owned()),
        _ => Err(format!("{key} must be a string or number.")),
    }
}

fn records<'a>(text: &str, root: Node<'a>, options: &Options) -> Result<Records<'a>, String> {
    let mut array = root;
    for part in options
        .path
        .trim()
        .strip_prefix('/')
        .unwrap_or(options.path.trim())
        .split('/')
        .filter(|s| !s.is_empty())
    {
        let field = part.replace("~1", "/").replace("~0", "~");
        array = fields(text, array)?
            .get(&field)
            .ok_or_else(|| format!("Missing array path at {field}"))?
            .value;
    }
    if array.kind() != "array" {
        return Err("Enter the array path, e.g. /orders. Leave blank for a root array.".into());
    }
    let mut rows = BTreeMap::new();
    for row in array.children() {
        let fields = fields(text, row)?;
        let key = options.key.trim();
        let value = fields
            .get(key)
            .ok_or_else(|| format!("Missing {key} on line {}", line(text, row)))?
            .value;
        let id = identifier(value, key, false)?;
        if rows
            .insert(
                id.clone(),
                Item {
                    start: row.byte_range().start,
                    value: row,
                },
            )
            .is_some()
        {
            return Err(format!(
                "Duplicate {key} = {id} on line {}",
                line(text, row)
            ));
        }
    }
    Ok(Records { array, rows })
}

// JSON allows only whitespace between siblings and their comma. Remove
// the following separator if present, otherwise the preceding one. Leave
// the outer indentation of the first or only child exactly as it was.
fn removal(text: &str, entry: Range<usize>) -> Range<usize> {
    if let Some(next) = text[entry.end..].trim_ascii_start().strip_prefix(',') {
        entry.start..text.len() - next.trim_ascii_start().len()
    } else if let Some(prev) = text[..entry.start].trim_ascii_end().strip_suffix(',') {
        prev.trim_ascii_end().len()..entry.end
    } else {
        entry
    }
}

fn compare_members(
    text: [&str; 2],
    parents: [Node<'_>; 2],
    items: [Option<Item<'_>>; 2],
    label: String,
    out: &mut Vec<Change>,
) -> Result<(), String> {
    if label.len() > 1024 {
        return Err("Property path exceeds 1 KiB.".into());
    }
    if let [Some(a), Some(b)] = items {
        let values = [a.value.raw(), b.value.raw()];
        if values[0] == values[1] {
            return Ok(());
        }
        if a.value.kind() == "string"
            && b.value.kind() == "string"
            && serde_json::from_str::<String>(values[0]).ok()
                == serde_json::from_str::<String>(values[1]).ok()
        {
            return Ok(());
        }
        if a.value.kind() == "object" && b.value.kind() == "object" {
            return compare_objects(text, [a.value, b.value], &label, &HashSet::new(), out);
        }
        if a.value.kind() == "array"
            && b.value.kind() == "array"
            && a.value.child_count() == b.value.child_count()
        {
            for (index, (l, r)) in a.value.children().zip(b.value.children()).enumerate() {
                compare_members(
                    text,
                    [a.value, b.value],
                    [l, r].map(|value| {
                        Some(Item {
                            value,
                            start: value.byte_range().start,
                        })
                    }),
                    format!("{label}[{index}]"),
                    out,
                )?;
            }
            return Ok(());
        }
    }
    if out.len() >= 20_000 {
        return Err("Over 20,000 changes. Choose a smaller array.".into());
    }
    let spans = std::array::from_fn(|i| {
        items[i].map_or_else(
            || {
                let end = parents[i].byte_range().end - 1;
                end..end
            },
            |item| item.value.byte_range(),
        )
    });
    let remove = std::array::from_fn(|i| {
        items[i].map_or_else(|| spans[i].clone(), |item| removal(text[i], item.entry()))
    });
    let insert = std::array::from_fn(|i| {
        if items[i].is_none() {
            let entry = items[1 - i]?.entry();
            let separator = if parents[i].child_count() == 0 {
                ""
            } else {
                ", "
            };
            Some(Arc::new(format!("{separator}{}", &text[1 - i][entry])))
        } else {
            None
        }
    });
    out.push(Change {
        label,
        spans,
        remove,
        insert,
    });
    Ok(())
}

fn compare_objects(
    text: [&str; 2],
    parents: [Node<'_>; 2],
    label: &str,
    ignore: &HashSet<&str>,
    out: &mut Vec<Change>,
) -> Result<(), String> {
    let left = fields(text[0], parents[0])?;
    let right = fields(text[1], parents[1])?;
    for key in left
        .keys()
        .chain(right.keys().filter(|k| !left.contains_key(*k)))
    {
        if ignore.contains(key.as_str()) {
            continue;
        }
        compare_members(
            text,
            parents,
            [left.get(key).copied(), right.get(key).copied()],
            format!("{label}  ›  {key}"),
            out,
        )?;
    }
    Ok(())
}

fn json_tree(source: &str, cancelled: &dyn Fn() -> bool) -> Result<Index, String> {
    if source.len() > 16 << 20
        || source
            .bytes()
            .filter(|b| matches!(b, b',' | b'[' | b'{'))
            .take(250001)
            .count()
            > 250000
    {
        return Err("Use JSON up to 16 MiB and 250,000 separators per side.".into());
    }
    // Validate strict JSON and bound recursion before walking the source tree.
    serde_json::from_str::<serde_json::Value>(source).map_err(|e| e.to_string())?;
    // The root and the first child of an object or array do not require a
    // comma. Counting opening delimiters as separators covers those children.
    Index::new(source, 250_001, 128, cancelled).map_err(|error| match error {
        Error::Cancelled => "Cancelled".into(),
        Error::Limit => "Use JSON up to 16 MiB and 250,000 separators per side.".into(),
        Error::Invalid => "Invalid JSON".into(),
    })
}

pub fn compare(text: [&str; 2], options: &Options) -> Result<Vec<Change>, String> {
    let key = options.key.trim();
    if key.is_empty() {
        return Err("Enter a unique key field.".into());
    }
    let ignore: HashSet<_> = options
        .ignore
        .split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .collect();
    if ignore.contains(key) {
        return Err("The key field cannot be ignored.".into());
    }
    if let Some(separator) = options.delimiter {
        if text.iter().any(|s| s.len() > 16 << 20) {
            return Err("Use CSV or TSV up to 16 MiB per side.".into());
        }
        return super::delimited::compare(text, options, &ignore, separator);
    }
    let mut trees = Vec::new();
    for (side, source) in ["Left", "Right"].into_iter().zip(text) {
        trees.push(json_tree(source, &|| false).map_err(|e| format!("{side} · {e}"))?);
    }
    let l = records(text[0], trees[0].root(text[0]), options).map_err(|e| format!("Left · {e}"))?;
    let r =
        records(text[1], trees[1].root(text[1]), options).map_err(|e| format!("Right · {e}"))?;
    let mut changes = Vec::new();
    for id in l
        .rows
        .keys()
        .chain(r.rows.keys().filter(|id| !l.rows.contains_key(*id)))
    {
        let label = format!("{key} = {id}");
        if label.len() > 512 {
            return Err("Record identifier exceeds 512 bytes.".into());
        }
        let pair = [l.rows.get(id).copied(), r.rows.get(id).copied()];
        if let [Some(a), Some(b)] = pair {
            compare_objects(text, [a.value, b.value], &label, &ignore, &mut changes)?;
        } else {
            let detail = if pair[0].is_some() {
                "only on left"
            } else {
                "only on right"
            };
            compare_members(
                text,
                [l.array, r.array],
                pair,
                format!("{label}  ·  {detail}  ·  whole record"),
                &mut changes,
            )?;
        }
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> Options {
        Options {
            delimiter: None,
            key: "orderId".into(),
            path: "/orders".into(),
            ignore: "timestamp, runId".into(),
        }
    }
    #[test]
    fn shuffled_ten_thousand() {
        let orders = |reverse: bool| {
            let records = (0..10_000)
                .map(|n| {
                    let id = if reverse { 9999 - n } else { n };
                    let price = if reverse && id == 127 { 101 } else { 100 };
                    format!(r#"{{"orderId":{id},"timestamp":{reverse},"price":{price}}}"#)
                })
                .collect::<Vec<_>>();
            format!(r#"{{"orders":[{}]}}"#, records.join(","))
        };
        let left = orders(false);
        let right = orders(true);
        let diff = compare([&left, &right], &config()).unwrap();
        assert_eq!(diff.len(), 1);
        assert!(diff[0].label.contains("127"));
        for side in 0..2 {
            let (span, value) = diff[0].edit(side, [&left, &right]);
            let mut actual = [&left, &right][side].clone();
            actual.replace_range(span.start as usize..span.end as usize, &value);
            let expected = if side == 0 {
                left.replacen(
                    r#""orderId":127,"timestamp":false,"price":100"#,
                    r#""orderId":127,"timestamp":false,"price":101"#,
                    1,
                )
            } else {
                right.replace("101}", "100}")
            };
            assert_eq!(actual, expected);
        }
    }
    #[test]
    fn keyed_prices_keep_the_exact_number_token() {
        let left = r#"{"orders":[{"orderId":1,"price":0}]}"#;
        let right = r#"{"orders":[{"orderId":1,"price":-4.90e+002}]}"#;
        let changes = compare([left, right], &config()).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].edit(0, [left, right]).1, "-4.90e+002");
    }

    #[test]
    fn unsafe_inputs_block_transfers() {
        let values = Options {
            path: String::new(),
            ..config()
        };
        for invalid in [
            r#"[{"orderId":1},{"orderId":1}]"#,
            r#"[{"orderId":1,"orderId":2}]"#,
            "[{}]",
            "[null]",
            "[] trailing",
            "[1,]",
        ] {
            assert!(compare(["[]", invalid], &values).is_err(), "{invalid}");
        }
    }
    #[test]
    fn single_removal_preserves_surrounding_whitespace_and_valid_separators() {
        let options = Options {
            path: String::new(),
            ..config()
        };
        let fields = [
            r#""orderId":1"#,
            r#""note" : "😀, , ]\"""#,
            r#""tags" : [1, 2]"#,
        ];
        let rows = [r#"{"orderId":1}"#, r#"{"orderId":2}"#, r#"{"orderId":3}"#];
        for (entries, open, close, removable) in [
            (fields, "[{\r\n  ", "\r\n}]", 1..3),
            (rows, "[\r\n  ", "\r\n]", 0..3),
        ] {
            let build = |removed: Option<usize>| {
                let kept: Vec<_> = entries
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &e)| (Some(i) != removed).then_some(e))
                    .collect();
                format!("{open}{}{close}", kept.join(" \t,\r\n  "))
            };
            let all = build(None);
            for i in removable {
                let fewer = build(Some(i));
                for (pair, dest) in [([&all[..], &fewer[..]], 0), ([&fewer[..], &all[..]], 1)] {
                    let changes = compare(pair, &options).unwrap();
                    assert_eq!(changes.len(), 1);
                    let (span, value) = changes[0].edit(dest, pair);
                    let mut edited = all.clone();
                    edited.replace_range(span.start as usize..span.end as usize, &value);
                    assert_eq!(edited, fewer);
                }
            }
        }
    }

    #[test]
    fn transfer_property_and_record_in_both_directions() {
        let options = Options {
            path: String::new(),
            ..config()
        };
        for (a, b) in [
            (
                r#"[{"orderId":"é","nested":{}}]"#,
                r#"[{"orderId":"é","nested":{"雪":[false]}}]"#,
            ),
            ("[]", r#"[{"orderId":2}]"#),
            (r#"[{"orderId":1},{"orderId":"1"}]"#, r#"[{"orderId":"1"}]"#),
        ] {
            let changes = compare([a, b], &options).unwrap();
            assert_eq!(changes.len(), 1);
            for side in 0..2 {
                let (span, value) = changes[0].edit(side, [a, b]);
                let mut dest = [a, b][side].to_owned();
                dest.replace_range(span.start as usize..span.end as usize, &value);
                assert!(
                    compare([dest.as_str(), [a, b][1 - side]], &options)
                        .unwrap()
                        .is_empty()
                );
            }
        }
    }
}
