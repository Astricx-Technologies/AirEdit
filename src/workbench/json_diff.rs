//! Changed JSON paths only. Keep exact byte spans in the original pair so a
//! user can inspect a changed value without rewriting or normalizing either file.
use crate::json_index::{Error, Index, Node};
use std::{collections::BTreeMap, ops::Range};

mod browse;
#[cfg(test)]
mod tests;
pub(crate) use browse::{Location, Page, Target};

pub const LIMIT: usize = 2 << 20;

pub struct Entry {
    pub label: String,
    pub detail: String,
    pub spans: [Option<Range<i32>>; 2],
    pub children: Box<[Entry]>,
    // Index each scalar once, off the UI thread. Display previews may truncate.
    search: String,
}

type Check<T> = Result<T, &'static str>;

fn short(s: &str) -> String {
    let mut it = s.chars().map(|c| if c.is_control() { ' ' } else { c });
    let mut label: String = it.by_ref().take(48).collect();
    if it.next().is_some() {
        label.push('…');
    }
    label
}

fn field(name: String) -> String {
    if !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
    {
        name
    } else {
        format!("[{}]", serde_json::to_string(&name).unwrap())
    }
}

fn members<'a>(
    node: Node<'a>,
    remaining: usize,
    cancelled: &impl Fn() -> bool,
) -> Check<BTreeMap<String, Node<'a>>> {
    let mut items = BTreeMap::new();
    for (key, value) in node.items() {
        let key = key.ok_or("Expected a JSON property.")?;
        if items.len() >= remaining {
            return Err(LIMIT_ERROR);
        }
        if items.len().is_multiple_of(256) && cancelled() {
            return Err("JSON comparison cancelled.");
        }
        let name = serde_json::from_str(key.raw()).map_err(|_| "Invalid JSON property.")?;
        if items.insert(name, value).is_some() {
            return Err("Duplicate JSON property. Use text comparison to see both values.");
        }
    }
    Ok(items)
}

const VALUES: usize = 100_000;
const DEPTH: usize = 64;
const LIMIT_ERROR: &str = "JSON comparison supports 100,000 values and 64 levels.";

fn visit(
    pair: [Option<Node>; 2],
    label: String,
    depth: usize,
    budget: &mut usize,
    cancelled: &impl Fn() -> bool,
) -> Check<Option<Entry>> {
    if *budget == 0 || depth > DEPTH {
        return Err(LIMIT_ERROR);
    }
    if budget.is_multiple_of(256) && cancelled() {
        return Err("JSON comparison cancelled.");
    }
    *budget -= 1;
    let [a, b] = pair;
    let container = |n: Node| matches!(n.kind(), "object" | "array");
    if let (Some(l), Some(r)) = (a, b)
        && !container(l)
        && l.raw() == r.raw()
    {
        return Ok(None);
    }
    let spans = pair.map(|item| item.map(Node::range));
    let mut children = Vec::new();
    let remaining = *budget;
    let mut push = |items, name| -> Check<()> {
        if let Some(entry) = visit(items, name, depth + 1, budget, cancelled)? {
            // Most changed records have one changed field. Avoid allocating
            // space for four full entries for every such record.
            if children.is_empty() {
                children.reserve_exact(1);
            }
            children.push(entry);
        }
        Ok(())
    };
    let mut search = label.to_lowercase();
    let mut scalar = |node: Node| {
        let raw = node.raw();
        search.push('\n');
        if node.kind() == "string"
            && raw.contains('\\')
            && let Ok(decoded) = serde_json::from_str::<String>(raw)
        {
            search.push_str(&decoded.to_lowercase());
        }
        search.push('\n');
        search.push_str(&raw.to_lowercase());
        short(raw)
    };
    let kind = a.or(b).ok_or("Missing JSON value.")?.kind();
    let detail = if let (Some(l), Some(r)) = (a, b)
        && l.kind() != r.kind()
        && (container(l) || container(r))
    {
        // There is no meaningful child pairing after a change of type.
        push([a, None], "Old value".into())?;
        push([None, b], "New value".into())?;
        format!("{} → {}", l.kind(), r.kind())
    } else if matches!(kind, "object" | "array") {
        if kind == "object" {
            let [left, mut right] = [
                a.map(|n| members(n, remaining, cancelled))
                    .transpose()?
                    .unwrap_or_default(),
                b.map(|n| members(n, remaining, cancelled))
                    .transpose()?
                    .unwrap_or_default(),
            ];
            for (name, value) in left {
                push([Some(value), right.remove(&name)], field(name))?;
            }
            for (name, value) in right {
                push([None, Some(value)], field(name))?;
            }
        } else {
            let [mut left, mut right] = pair.map(|item| item.into_iter().flat_map(Node::children));
            // One extra iteration lets visit report an exceeded budget.
            for i in 0..=remaining {
                let items = [left.next(), right.next()];
                if matches!(items, [None, None]) {
                    break;
                }
                push(items, format!("[{i}]"))?;
            }
        }
        let count = children.len();
        if a.is_some() && b.is_some() {
            if count == 0 {
                return Ok(None);
            }
            format!("{count} changed")
        } else {
            let direction = if a.is_none() { "Added" } else { "Removed" };
            let unit = if kind == "object" { "field" } else { "item" };
            format!(
                "{direction} · {count} {unit}{}",
                if count == 1 { "" } else { "s" }
            )
        }
    } else {
        match (a, b) {
            (Some(l), Some(r)) => {
                format!("{} → {}", scalar(l), scalar(r))
            }
            (Some(l), None) => format!("Removed · {}", scalar(l)),
            (None, Some(r)) => format!("Added · {}", scalar(r)),
            (None, None) => unreachable!(),
        }
    };
    Ok(Some(Entry {
        label,
        detail,
        spans,
        children: children.into_boxed_slice(),
        search,
    }))
}

fn parse(text: &str, cancelled: &dyn Fn() -> bool) -> Check<Index> {
    Index::new(text, VALUES, DEPTH, cancelled).map_err(|e| match e {
        Error::Limit => LIMIT_ERROR,
        Error::Cancelled => "JSON comparison cancelled.",
        Error::Invalid => "Both panes must contain valid JSON.",
    })
}

pub fn compare(src: [&str; 2], cancelled: impl Fn() -> bool) -> Check<Entry> {
    if src[0].len() + src[1].len() > LIMIT {
        return Err("Choose two JSON documents up to 2 MiB combined.");
    }
    let left = parse(src[0], &cancelled)?;
    let right = parse(src[1], &cancelled)?;
    let mut budget = VALUES;
    visit(
        [Some(left.root(src[0])), Some(right.root(src[1]))],
        "Root".into(),
        0,
        &mut budget,
        &cancelled,
    )?
    .ok_or("JSON values match. Object order and whitespace are ignored.")
}

#[test]
fn reveals_exact_paths_and_paired_byte_ranges() {
    let compare = |src| compare(src, || false);
    let old = r#"{"a":[{"city":"東京","price":9}],"b":false}"#;
    let new = r#"{"b":false,"a":[{"city":"東京","price":12}]}"#;
    let root = compare([old, new]).unwrap();
    assert_eq!(root.children.len(), 1);
    let price = &root.children[0].children[0].children[0];
    assert_eq!(price.label, "price");
    for (side, expected) in ["9", "12"].iter().enumerate() {
        let range = price.spans[side].clone().unwrap();
        assert_eq!(
            &[old, new][side][range.start as usize..range.end as usize],
            *expected
        );
    }
    assert!(compare(["{}", "{"]).is_err());
    assert!(compare([r#"{"a":1,"a":2}"#, "{}"]).is_err());
    let added = compare(["[]", "[1]"]).unwrap();
    assert_eq!(added.children[0].spans, [None, Some(1..2)]);
}
