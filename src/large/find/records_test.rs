use super::*;
use std::fs;

fn check(lines: &[&str], regex: &Regex) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("export.jsonl");
    let mut data = "\u{feff}".to_string();
    let mut expected = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if i != 0 {
            data.push_str(["\r\n", "\n", "\r"][i % 3]);
        }
        let start = data.len() as u64;
        expected.extend(
            regex
                .find_iter(line)
                .map(|h| start + h.start() as u64..start + h.end() as u64),
        );
        data.push_str(line);
    }
    fs::write(&path, data).unwrap();
    let stamp = require_stamp(&path).unwrap();
    let stop = AtomicBool::new(false);
    let target = expected.len() / 2;
    let hits = scan(&path, &stamp, regex, &stop, expected[target].start, |_| {}).unwrap();
    assert_eq!(hits.total as usize, expected.len(), "pattern {regex}");
    assert_eq!(hits.skipped, 0);
    assert_eq!(hits.destination(None, 0), Some(target as u64));
    for i in [expected.len() - 1, 0, target, expected.len() / 3] {
        let batch = hits
            .reader()
            .fetch(i as u64, &path, &stamp, regex, &stop)
            .unwrap();
        let begin = batch.first as usize;
        for (n, span) in batch.ranges.iter().enumerate() {
            assert_eq!(
                span,
                &expected[begin + n],
                "match {} for {regex}",
                begin + n
            );
        }
    }
}

#[test]
fn paged_find_matches_inside_a_single_minified_record() {
    let mut row = "x".repeat(128 * 1024 - 2);
    row.push_str("🙂Key.");
    row.push_str(&"x".repeat(LINE_LIMIT - row.len() - 1));
    row.push_str("🙂key. end");
    let lines = [row.as_str(), "key", "", "key", row.as_str()];
    for re in [r"(?i)key", r"^|🙂.{3}\b|end$|$", r"\A.|🙂|.\z", r"\bkey\b"] {
        check(&lines, &Regex::new(re).unwrap());
    }
}

#[test]
fn long_record_refills_keep_overlap_and_empty_match_semantics() {
    let cluster = format!("{}aaaba 你好", ".".repeat(117));
    let row = cluster.repeat(10_000);
    check(
        &[&row, "aaaaa", &row, "last"],
        &Regex::new(r"^|aaa|aa|a|你好|\b|$").unwrap(),
    );
}

#[test]
fn invalid_tail_does_not_publish_a_valid_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mixed.log");
    let mut data = vec![];
    for suffix in [&b"\0"[..], b"\xf0\x9f", b"\xff"] {
        data.extend_from_slice(b"target");
        data.extend_from_slice(&vec![b'x'; LINE_LIMIT + 100]);
        data.extend_from_slice(suffix);
        data.push(b'\n');
    }
    let offset = data.len() as u64;
    data.extend_from_slice(b"target");
    fs::write(&path, data).unwrap();
    let stamp = require_stamp(&path).unwrap();
    let hits = scan(
        &path,
        &stamp,
        &Regex::new("target").unwrap(),
        &AtomicBool::new(false),
        0,
        |preview| assert_eq!(preview.get(0).unwrap().start, offset),
    )
    .unwrap();
    assert_eq!(hits.total, 1);
    assert_eq!(hits.skipped, 3);
}

#[test]
fn long_record_cancel_and_changed_file_stop_refills() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.log");
    let data = "event  ".repeat(160_000);
    fs::write(&path, &data).unwrap();
    let stop = AtomicBool::new(false);
    let stamp = require_stamp(&path).unwrap();
    let re = Regex::new("event").unwrap();
    let result = scan(&path, &stamp, &re, &stop, 0, |_| {
        stop.store(true, Ordering::Relaxed)
    });
    assert_eq!(result.err().unwrap().kind(), io::ErrorKind::Interrupted);
    stop.store(false, Ordering::Relaxed);
    let hits = scan(&path, &stamp, &re, &stop, 0, |_| {}).unwrap();
    assert_eq!(hits.total, 160_000);
    assert_eq!(
        hits.index.as_ref().unwrap().points[110].offset,
        110 * STRIDE * 7
    );
    fs::write(&path, "changed").unwrap();
    assert!(
        hits.reader()
            .fetch(120_000, &path, &stamp, &re, &stop)
            .is_err()
    );
}

#[test]
fn unbounded_regex_reports_incomplete_results_and_keeps_short_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.json");
    fs::write(
        &path,
        format!(
            "a{}b\r\nabc\r\n{}\r\nbad\0",
            "x".repeat(LINE_LIMIT),
            "a".repeat(LINE_LIMIT)
        ),
    )
    .unwrap();
    let stamp = require_stamp(&path).unwrap();
    let stop = AtomicBool::new(false);
    let re = Regex::new("^a.*$").unwrap();
    let hits = scan(&path, &stamp, &re, &stop, 0, |_| {}).unwrap();
    assert_eq!((hits.total, hits.skipped, hits.unsupported), (2, 2, 1));
    let refill = hits.reader().fetch(1, &path, &stamp, &re, &stop).unwrap();
    assert_eq!(refill.skipped, 2);
    assert_eq!(refill.unsupported, 1);
    assert_eq!(refill.ranges, hits.ranges);
}

#[test]
fn bounded_case_insensitive_queries_and_split_scalars_use_real_context() {
    let mut row = ".".repeat(128 * 1024 - 1);
    row.push_str("KKKKa");
    row.push_str(&".".repeat(LINE_LIMIT - row.len() - 5));
    row.push_str("FIND雪FIND雪");
    let re = crate::search::pattern("kkkka", Default::default()).unwrap();
    check(&[&row], &re);
    check(&[&row], &Regex::new(r"FIND雪|FIND|雪$").unwrap());
}
