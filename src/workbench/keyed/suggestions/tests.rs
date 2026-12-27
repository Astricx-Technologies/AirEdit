use super::super::compare;
use super::suggest;
use std::fmt::Write as _;

#[test]
fn nested_record_sets_with_metadata() {
    let input = r#"{"alerts":[{"id":1}],"data":{"orders":[{"orderId":1},{"orderId":2}]}}"#;
    let options = suggest([input, input], || false).unwrap();
    assert_eq!(options.len(), 2);
    assert_eq!(options[0].rule.path, "/data/orders");
    assert_eq!(options[0].rule.key, "orderId");
    assert_eq!(options[1].rule.path, "/alerts");
}

#[test]
fn reject_unrelated_values_and_incompatible_headers() {
    assert!(
        suggest(["id,n\n1,a", "id,n\n2,b"], || false)
            .unwrap()
            .is_empty()
    );
    for invalid in ["id,name\n1,b", "id,id\n1,b", "id,\n1,b", "id,n\n1,b,2"] {
        assert!(suggest(["id,n\n1,a", invalid], || false).is_err());
    }
}

#[test]
fn no_automatic_exclusions_and_keys_are_unique_on_both_sides() {
    let pair = [
        "id,price,timestamp\n1,10,a\n2,10,a",
        "price,id,timestamp\n20,2,b\n30,1,c",
    ];
    let cols = suggest(pair, || false).unwrap();
    assert_eq!(cols.len(), 2);
    assert_eq!(cols[0].rule.key, "id");
    assert!(cols[0].rule.ignore.is_empty());
    assert_eq!(cols[1].rule.ignore, "timestamp");
    assert_eq!(compare(pair, &cols[0].rule).unwrap().len(), 4);
    assert_eq!(compare(pair, &cols[1].rule).unwrap().len(), 2);
}

#[test]
fn escaped_paths_and_typed_identities_agree_with_transfers() {
    let pair = [
        r#"{"alerts":[],"data":{"a/b~":[{"id":1},{"id":"1"},{"id":"A"},{"id":9007199254740992},{"id":1.0}]}}"#,
        r#"{"data":{"a\/b~":[{"id":"\u0041"},{"id":1e0},{"id":9007199254740993},{"id":"1"},{"id":1}]}}"#,
    ];
    let options = suggest(pair, || false).unwrap();
    assert_eq!(options.len(), 1);
    let opt = &options[0];
    assert_eq!(opt.rule.path, "/data/a~1b~0");
    assert_eq!((opt.matched, opt.largest), (3, 5));
    let changes = compare(pair, &opt.rule).unwrap();
    assert_eq!(changes.len(), 4);
    assert!(changes.iter().all(|c| c.label.contains("whole record")));
}

#[test]
fn reject_duplicate_missing_blank_or_non_scalar_keys() {
    let valid = r#"[{"id":"A"},{"id":2}]"#;
    for second in [
        r#""\u0041""#,
        r#"" \t ""#,
        r#""""#,
        "null",
        "true",
        "[]",
        "{}",
    ] {
        let invalid = format!(r#"[{{"id":"A"}},{{"id":{second}}}]"#);
        for pair in [[valid, invalid.as_str()], [invalid.as_str(), valid]] {
            assert!(suggest(pair, || false).unwrap().is_empty());
        }
    }
    assert!(
        suggest([valid, r#"[{"id":"A"},{}]"#], || false)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn matching_quoted_records_above_one_hundred_thousand_cells() {
    for sep in [',', '\t'] {
        let mut left = format!("id{sep}name{sep}x{sep}y{sep}z\n");
        let mut right = format!("y{sep}name{sep}x{sep}z{sep}id\n");
        for i in 0..20_000 {
            writeln!(left, "\"a{sep}\n{i}\"{sep}n{sep}1{sep}2{sep}3").unwrap();
            writeln!(right, "2{sep}n{sep}1{sep}3{sep}\"a{sep}\n{}\"", 20_000 - i).unwrap();
        }
        let opts = suggest([&left, &right], || false).unwrap();
        assert_eq!(opts.len(), 1);
        assert_eq!(opts[0].rule.key, "id");
        assert_eq!(opts[0].rule.delimiter, Some(sep as u8));
        assert_eq!((opts[0].matched, opts[0].largest), (19_999, 20_000));
    }
}

#[test]
fn cancelled_scan_discards_all_candidates() {
    let csv = format!("id,x\n{}", "1,a\n".repeat(1000));
    let json = format!(r#"[{}{{"id":2}}]"#, r#"{"id":1},"#.repeat(1000));
    for source in [csv, json] {
        let calls = std::cell::Cell::new(0);
        let options = suggest([&source, &source], || {
            calls.set(calls.get() + 1);
            calls.get() >= 4
        })
        .unwrap();
        assert!(calls.get() >= 4);
        assert!(options.is_empty());
    }
}

#[test]
fn high_coverage_wins_even_after_truncating_earlier_candidates() {
    let fields = (0..200)
        .map(|i| format!(r#""a{i}":{i}"#))
        .collect::<Vec<_>>()
        .join(",");
    let json =
        format!(r#"[{{{fields},"id":1,"timestamp":0,"updated_at":0,"requestId":0,"traceId":0}}]"#);
    let options = suggest([&json, &json], || false).unwrap();
    assert_eq!(options.len(), super::TOP_KEYS);
    assert_eq!(options[0].rule.key, "id");
    assert!(options.iter().all(|opt| opt.rule.ignore.is_empty()));
}
