use super::*;

fn tree(old: &str, new: &str) -> Entry {
    compare([old, new], || false).unwrap()
}
fn filter(root: &Entry, query: &str) -> Page {
    let mut loc = Location::default();
    loc.filter(query.into());
    root.page(&loc, || false).unwrap()
}
fn open(page: &Page, title: &str) -> Location {
    let row = page.items.iter().find(|row| row.title == title).unwrap();
    let Target::Open(next) = &row.target else {
        panic!("Expected a branch for {title}")
    };
    next.clone()
}
fn selection(page: &Page, side: usize, source: &str) -> String {
    let Target::Reveal { spans: ranges, .. } = &page.items[page.selected].target else {
        panic!("Expected a leaf")
    };
    let range = ranges[side].clone().unwrap();
    source[range.start as usize..range.end as usize].to_owned()
}

#[test]
fn one_sided_arrays_retain_exact_spans_and_omit_unchanged_keys() {
    let text = r#"{"id":45,"items":[{"city":"東京"},{"city":"Zürich","value":null}]}"#;
    for side in [0, 1] {
        let mut src = [r#"{"id":45}"#; 2];
        src[side] = text;
        let root = tree(src[0], src[1]);
        assert!(filter(&root, "id").items.is_empty());
        let page = filter(&root, "ZÜRICH");
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].title, "items[1].city");
        assert_eq!(selection(&page, side, text), r#""Zürich""#);
        let Target::Reveal {
            spans,
            branch: false,
        } = &page.items[0].target
        else {
            panic!()
        };
        assert!(spans[1 - side].is_none());
        let branch = open(&filter(&root, ""), "items");
        let mut page = root.page(&branch, || false).unwrap();
        assert_eq!(page.items[page.selected].title, "[0]");
        page.selected = page.items.len() - 1;
        assert_eq!(
            selection(&page, side, text),
            r#"[{"city":"東京"},{"city":"Zürich","value":null}]"#
        );
    }
}

#[test]
fn positional_search_includes_original_indices_and_pages_beyond_100_hits() {
    let src = |right: bool| {
        let items = (0..750)
            .map(|i| {
                format!(
                    r#"{{"price":{}}}"#,
                    if right && i % 3 == 0 { i + 1 } else { i }
                )
            })
            .collect::<Vec<_>>();
        format!(r#"{{"items":[{}]}}"#, items.join(","))
    };
    let right = src(true);
    let root = tree(&src(false), &right);
    let first = filter(&root, "PRICE");
    assert_eq!(first.items.len(), 101);
    let next = open(&first, "Next page");
    assert_eq!(next.query, "PRICE");
    let second = root.page(&next, || false).unwrap();
    assert_eq!(second.items[second.selected].title, "items[300].price");
    assert_eq!(selection(&second, 1, &right), "301");
    let third = root.page(&open(&second, "Next page"), || false).unwrap();
    assert_eq!(third.items.len(), 51);
    let end = filter(&root, "items[747].price");
    assert_eq!(selection(&end, 1, &right), "748");
    let branch = open(&filter(&root, ""), "items");
    let page = root.page(&branch, || false).unwrap();
    let next = root.page(&open(&page, "Next page"), || false).unwrap();
    let child = open(&next, "[495]");
    let up = child.parent().unwrap();
    let restored = root.page(&up, || false).unwrap();
    assert_eq!(restored.items[restored.selected].title, "[495]");
}

#[test]
fn distinguishes_dotted_keys_and_values_beyond_display_preview() {
    let key = "deliveryDetails".repeat(7);
    let right = format!(
        r#"{{"a.b":{{"":"\u6771\u4eac"}},"a":{{"b":2}},"{key}":{{"price":"{}needle"}}}}"#,
        "x".repeat(512)
    );
    let root = tree("{}", &right);
    let escaped = filter(&root, "東京");
    assert_eq!(escaped.items[0].title, r#"["a.b"][""]"#);
    assert_eq!(selection(&escaped, 1, &right), r#""\u6771\u4eac""#);
    let page = filter(&root, "needle");
    assert_eq!(page.items.len(), 1);
    assert_eq!(
        selection(&filter(&root, &format!("{key}.price")), 1, &right),
        selection(&page, 1, &right)
    );
    assert_eq!(selection(&filter(&root, "a.b"), 1, &right), "2");
}

#[test]
fn changed_kinds_and_empty_containers_are_navigable() {
    let right = r#"{"a":[{"key":true}],"b":[]}"#;
    let left = r#"{"a":1,"b":{}}"#;
    let root = tree(left, right);
    let a = open(&filter(&root, ""), "a");
    let mut page = root.page(&a, || false).unwrap();
    assert_eq!(selection(&page, 0, left), "1");
    page.selected = page.items.len() - 1;
    assert_eq!(selection(&page, 1, right), r#"[{"key":true}]"#);
    assert_eq!(selection(&filter(&root, "true"), 1, right), "true");
    let added = tree("{}", r#"{"empty":[]}"#);
    assert_eq!(
        selection(&filter(&added, "empty"), 1, r#"{"empty":[]}"#),
        "[]"
    );
    assert_eq!(selection(&filter(&tree("1", "2"), ""), 0, "1"), "1");
}

#[test]
fn bounds_invalid_subtrees_and_cancels_before_returning_partial_results() {
    let invalid = r#"{"new":{"v":0,"\u0076":1}}"#;
    assert!(compare(["{}", invalid], || false).is_err());
    assert!(compare(["[]", "[1]"], || true).is_err());
    let root = tree("[]", "[1,2,3]");
    let mut loc = Location::default();
    loc.filter("1".into());
    assert!(root.page(&loc, || true).is_err());
    let too_deep = format!("{}0{}", "[".repeat(65), "]".repeat(65));
    assert!(compare(["[]", &too_deep], || false).is_err());
    let wide = format!("[{}1]", "1,".repeat(100000));
    assert!(compare(["[]", &wide], || false).is_err());
    let data = "[,{}]".repeat(6000);
    let escaped = serde_json::to_string(&data).unwrap();
    assert_eq!(
        selection(&filter(&tree("null", &escaped), ""), 1, &escaped),
        escaped
    );
}

#[test]
fn transfers_preserve_raw_scalar_and_container_boundaries() {
    let left = " \t{\r\n \"x\": [false, {\"escaped\": null}, 0.0, 1, true]\r\n}  ";
    let right = r#" { "x"  : [ true , {"esc\u0061ped" : "a\"\\,]}:[東京"} , -4.90e+002, { "a": [1,2] }, null ] } "#;
    let root = tree(left, right);
    let changes = &root.children[0].children;
    assert_eq!(changes.len(), 5);
    for (i, (old, new)) in [
        ("false", "true"),
        (
            r#"{"escaped": null}"#,
            r#"{"esc\u0061ped" : "a\"\\,]}:[東京"}"#,
        ),
        ("0.0", "-4.90e+002"),
        ("1", r#"{ "a": [1,2] }"#),
        ("true", "null"),
    ]
    .into_iter()
    .enumerate()
    {
        for (side, (text, expected)) in [(left, old), (right, new)].into_iter().enumerate() {
            let span = changes[i].spans[side].clone().unwrap();
            assert_eq!(&text[span.start as usize..span.end as usize], expected);
        }
    }
    assert_eq!(changes[1].children.len(), 1);
    assert_eq!(changes[1].children[0].label, "escaped");
    assert_eq!(
        selection(&filter(&root, "東京"), 1, right),
        r#""a\"\\,]}:[東京""#
    );
}

#[test]
fn rejects_bad_json_and_stops_midway_through_large_inputs() {
    for bad in [
        r#""open"#,
        "12 42",
        "",
        "1e+",
        "{]",
        "[0,]",
        "truefalse",
        r#"{"a" :1, "\u0061":2}"#,
    ] {
        assert!(compare(["{}", bad], || false).is_err(), "{bad}");
    }
    let calls = std::cell::Cell::new(0);
    let many = format!("[{}10]", "0,".repeat(10_000));
    assert!(
        compare([&many, &many], || {
            calls.set(calls.get() + 1);
            calls.get() > 5
        })
        .is_err()
    );
    assert!(calls.get() > 5);
}

#[test]
fn accepts_padded_exponents_without_rounding() {
    let root = tree("0", "-4.90e+002");
    assert_eq!(root.spans[1], Some(0..10));
}

#[test]
fn index_visits_each_direct_child_once_and_preserves_the_source() {
    use serde_json::{Value, json};
    fn verify(node: super::Node<'_>, expected: &Value) {
        assert_eq!(
            &serde_json::from_str::<Value>(node.raw()).unwrap(),
            expected
        );
        let mut children = node.children();
        match expected {
            Value::Object(fields) => {
                for (name, value) in fields {
                    verify(children.next().unwrap(), &json!(name));
                    verify(children.next().unwrap(), value);
                }
            }
            Value::Array(values) => {
                for value in values {
                    verify(children.next().unwrap(), value);
                }
            }
            _ => {}
        }
        assert!(children.next().is_none());
    }

    let mut source = json!({"fields": [null, true, false, "", -1, -2.75, 1.5e35, {}, []]});
    let key = "comma,colon:quote\"and\\backslash";
    for n in 0..12 {
        source = json!({(key): [n, "भारत 😀 \t\n \\\"", source], "": {}});
    }
    for text in [
        source.to_string(),
        serde_json::to_string_pretty(&source).unwrap(),
    ] {
        let index = super::parse(&text, &|| false).unwrap();
        verify(index.root(&text), &source);
    }
}

#[test]
fn index_counts_values_without_charging_property_names() {
    let nested = format!("{}0{}", "[".repeat(super::DEPTH), "]".repeat(super::DEPTH));
    fn index(text: &str) -> super::Check<()> {
        super::parse(text, &|| false).map(|_| ())
    }
    assert!(index(&nested).is_ok());
    assert!(index(&format!("[{nested}]")).is_err());
    let fields = r#"{"k":1},"#.repeat((super::VALUES - 2) / 2);
    assert!(index(&format!("[{fields}2]")).is_ok());
    assert!(index(&format!("[{fields}2,3]")).is_err());
}
