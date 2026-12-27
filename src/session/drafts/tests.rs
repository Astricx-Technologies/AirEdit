use super::{BLOCK, blocks, read};
use crate::session::{MAX_TABS, Session, Storage};
use serde_json::{json, to_value};
use std::fs;

fn tab(text: Option<&str>) -> serde_json::Value {
    json!({"name":"Plan", "text":text, "cursor":5, "bookmarks":[2,5],
        "format":{"encoding":"Utf8","line_ending":"Lf","mixed":false}})
}

#[test]
fn every_fragment_boundary_matches_the_standard_reader() {
    let body = "🧑🏽‍💻 हिन्दी മലയാളം 東京 שָׁלוֹם\n\u{1} \t,\\\"text\":\" ,\"text\":\" \\\\ \\u0000 🚀";
    let raw = json!({"tabs":[tab(Some(body)),tab(None),tab(Some("")),tab(Some(body))]})
        .to_string()
        .replace('🚀', r"\ud83d\ude80");
    let source = raw.as_bytes();
    let expected = to_value(serde_json::from_slice::<Session>(source).unwrap()).unwrap();
    for size in 16..=source.len() + 1 {
        let decoded = blocks(source, size)
            .unwrap()
            .unwrap_or_else(|| panic!("block size {size}"));
        assert_eq!(to_value(decoded).unwrap(), expected, "block size {size}");
    }
}

#[test]
fn synthetic_quotes_cannot_complete_truncated_or_invalid_data() {
    let raw = json!({"tabs":[tab(Some("before\\\n\t\"🚀-after"))]}).to_string();
    for size in [16, 33, 64, 128, 512] {
        for end in 0..raw.len() {
            assert!(
                blocks(&raw.as_bytes()[..end], size).unwrap().is_none(),
                "end {end}, size {size}"
            );
        }
        for invalid in [r"\ud83d", r"\ude80", r"\u12", r"\a", "\t", "\0", r#"a"b"#] {
            let bad = raw.replace('🚀', invalid);
            assert!(
                serde_json::from_str::<Session>(&bad).is_err(),
                "unexpectedly valid {bad:?}"
            );
            let decoded = blocks(bad.as_bytes(), size).unwrap();
            assert!(
                decoded.is_none(),
                "{invalid:?} block {size}: {bad:?} => {:?}",
                decoded.unwrap().tabs[0].text.as_deref()
            );
        }
        let mut bad = raw.as_bytes().to_vec();
        bad[raw.find('🚀').unwrap()] = 0xff;
        assert!(blocks(&bad[..], size).unwrap().is_none());
        assert!(
            blocks(format!("{raw}x").as_bytes(), size)
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn unfamiliar_layouts_rewind_without_associating_text_with_another_tab() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open_in(dir.path().into()).unwrap();
    let tabs = [tab(Some("first")), tab(None), tab(Some("last"))];
    let extra = json!({"tabs":tabs,"nested":{"key":42,"text":"not a draft"}});
    for raw in [
        extra.to_string(),
        serde_json::to_string_pretty(&extra).unwrap(),
        json!({"tabs":tabs,"extra":"\u{0}"}).to_string(),
    ] {
        assert!(blocks(raw.as_bytes(), 32).unwrap().is_none());
        fs::write(&storage.path, &raw).unwrap();
        let session = storage.read_session(0).unwrap();
        assert_eq!(
            session
                .tabs
                .iter()
                .map(|t| t.text.as_deref())
                .collect::<Vec<_>>(),
            [Some("first"), None, Some("last")]
        );
        assert_eq!(fs::read_to_string(&storage.path).unwrap(), raw);
    }
}

#[test]
fn saved_multiblock_text_restores_in_order_with_caret_and_bookmarks() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open_in(dir.path().into()).unwrap();
    let body = "Plan\n中🌿 \\ \"\t\r\n".repeat(BLOCK / 5);
    let session: Session = serde_json::from_value(json!({"active":2,
        "tabs":[tab(Some(&body)),tab(None),tab(Some("last"))]}))
    .unwrap();
    storage.save(&session).unwrap();
    assert!(
        read(fs::File::open(&storage.path).unwrap())
            .unwrap()
            .is_some()
    );
    assert_eq!(
        to_value(storage.read_session(0).unwrap()).unwrap(),
        to_value(session).unwrap()
    );
}

#[test]
fn mid_size_compact_and_legacy_profiles_round_trip_without_truncation() {
    let root = tempfile::tempdir().unwrap();
    let storage = Storage::open_in(root.path().into()).unwrap();
    let text = "é\\\"\n📝 हिंदी — Ελληνικά\tمرحبا\n".repeat(55_000);
    let mut body = json!({"active":1,"tabs":[tab(Some("short")),tab(Some(&text)),tab(None)]});
    for pretty in [false, true] {
        let raw = if pretty {
            serde_json::to_vec_pretty(&body)
        } else {
            serde_json::to_vec(&body)
        }
        .unwrap();
        assert!((super::super::STREAM_DRAFTS_AT..32 << 20).contains(&(raw.len() as u64)));
        fs::write(&storage.path, &raw).unwrap();
        let decoded = storage.load().unwrap();
        assert_eq!(decoded.active, 1);
        assert_eq!(decoded.tabs[0].text.as_deref(), Some("short"));
        assert_eq!(decoded.tabs[1].text.as_deref(), Some(text.as_str()));
        assert_eq!(decoded.tabs[1].bookmarks, [2, 5]);
        assert!(decoded.tabs[2].text.is_none());
        fs::write(&storage.path, &raw[..raw.len() - 1]).unwrap();
        assert!(storage.load().is_err());
        assert_eq!(fs::read(&storage.path).unwrap(), raw[..raw.len() - 1]);
    }
    body["tabs"][1]["text"] = format!("{text}\0trailing data").into();
    fs::write(&storage.path, serde_json::to_vec(&body).unwrap()).unwrap();
    assert!(
        storage
            .load()
            .is_err_and(|e| e.to_string().contains("null character"))
    );
}

#[test]
fn excess_tabs_are_never_silently_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open_in(dir.path().into()).unwrap();
    let tabs = vec![tab(Some("draft")); MAX_TABS];
    let mut data = json!({"tabs":tabs});
    fs::write(&storage.path, data.to_string()).unwrap();
    assert_eq!(storage.read_session(0).unwrap().tabs.len(), MAX_TABS);
    data["tabs"]
        .as_array_mut()
        .unwrap()
        .push(tab(Some("last unsaved tab")));
    let raw = data.to_string();
    fs::write(&storage.path, &raw).unwrap();
    for result in [storage.load(), storage.read_session(0)] {
        assert!(result.is_err_and(|e| e.to_string().contains("Too many tabs")));
    }
    let oversized: Session = serde_json::from_str(&raw).unwrap();
    assert!(storage.save(&oversized).is_err());
    assert_eq!(fs::read_to_string(&storage.path).unwrap(), raw);
}

#[test]
fn split_decoder_never_accepts_a_partial_escape_or_changes_the_next_field() {
    let worker = super::Decoder::spawn().unwrap();
    let mut hits = 0;
    let mut fallback = 0;
    for token in [
        r#"\""#,
        r#"\\"#,
        r#"\n"#,
        "🚀",
        r#"\ud83d\ude80"#,
        r#"\u0000"#,
        r#"\u26"#,
        r#"\q"#,
        r#"\ud800"#,
        r#"","text":""#,
    ] {
        for shift in 0..=token.len() + 2 {
            let mut bytes = format!(
                "\"{}{}{}\"",
                "x".repeat(128 - shift),
                token,
                "y".repeat(128 + shift)
            )
            .into_bytes();
            let alt = worker
                .split(&mut bytes)
                .map(|(mut first, (len, more, second))| {
                    first.push_str(&second);
                    (len, more, first)
                });
            let exact = super::fragment(&mut bytes);
            if let Some(both) = alt {
                hits += 1;
                assert_eq!(Some(both), exact, "{token}, offset {shift}");
            } else {
                fallback += 1;
            }
        }
    }
    assert!(hits > 0 && fallback > 0);

    // A real quote in the first half ends the field. The second, speculative
    // half must not disturb the remaining metadata or the next job.
    let mut bytes = br#""name","cursor":49,"next":"abcd\uD83D\uDE80""#.to_vec();
    let untouched = bytes.clone();
    assert!(worker.split(&mut bytes).is_none());
    assert_eq!(bytes, untouched);
    let mut next = br#""abcdefghijabcdefghijabcdefghij""#.to_vec();
    let (first, (_, more, second)) = worker.split(&mut next).unwrap();
    assert!(more);
    assert_eq!(first + &second, "abcdefghijabcdefghijabcdefghij");
}

#[test]
fn grown_recovery_buffers_preserve_editor_bytes_across_multiple_drafts() {
    let root = tempfile::tempdir().unwrap();
    let store = Storage::open_in(root.path().into()).unwrap();
    let text = format!(
        "\u{feff}前\r\n{}\r末",
        "α\u{301}\t東京 👩‍💻\\\"\nहिन्दी\r\n".repeat(235_000)
    );
    assert!(text.len() > (8 << 20));
    let expected = json!({"active":2,"tabs":[tab(Some(&text)),tab(None),
        tab(Some("other")),tab(Some(&text)),tab(Some(""))]});
    let bytes = serde_json::to_vec(&expected).unwrap();
    fs::write(&store.path, &bytes).unwrap();
    let decoded = store.load().unwrap();
    assert_eq!(decoded.tabs.len(), 5);
    assert_eq!(decoded.active, 2);
    for tab in [&decoded.tabs[0], &decoded.tabs[3]] {
        #[cfg(indexed_binding)]
        assert!(matches!(tab.text, Some(crate::files::Text::Prepared(_))));
        assert!(tab.text.as_deref() == Some(text.as_str()));
        assert_eq!(tab.bookmarks, [2, 5]);
    }
    assert!(decoded.tabs[1].text.is_none());
    assert_eq!(decoded.tabs[2].text.as_deref(), Some("other"));
    assert_eq!(decoded.tabs[4].text.as_deref(), Some(""));
    assert_eq!(fs::metadata(&store.path).unwrap().len(), bytes.len() as u64);
    store.save(&decoded).unwrap();
    let next = store.load().unwrap();
    assert!(next.tabs[3].text.as_deref() == Some(text.as_str()));
}

#[test]
fn recovery_refuses_corrupt_bytes_after_the_parallel_boundary_without_overwriting() {
    let temp = tempfile::tempdir().unwrap();
    let store = Storage::open_in(temp.path().into()).unwrap();
    let row = r#"東京\\\t\"delta\"\n"#;
    let body = row.repeat((6 << 20) / row.len());
    let prefix = r#"{"tabs":[{"text":null,"name":"note","cursor":1,"format":{"encoding":"Utf8","line_ending":"Lf","mixed":false}},{"name":"second","cursor":0,"format":{"encoding":"Utf8","line_ending":"Lf","mixed":false},"text":""#;
    let suffix = r#""}]}"#;
    for bad in [
        br"\u0000".as_slice(),
        br"\ud800",
        br"\q",
        b"\xff",
        b"\xe0\x80",
    ] {
        let raw = [
            prefix.as_bytes(),
            body.as_bytes(),
            bad,
            row.as_bytes(),
            suffix.as_bytes(),
        ]
        .concat();
        fs::write(&store.path, &raw).unwrap();
        assert!(store.load().is_err(), "bad suffix {bad:?}");
        assert!(fs::read(&store.path).unwrap() == raw);
    }
}

#[test]
fn large_originals_cannot_evict_drafts_or_overwrite_the_last_good_checkpoint() {
    let root = tempfile::tempdir().unwrap();
    let store = Storage::open_in(root.path().into()).unwrap();
    let body = || {
        let mut session: Session = serde_json::from_value(json!({
            "active":1,"tabs":[tab(Some("unsaved A")),tab(Some("unsaved B"))]
        }))
        .unwrap();
        session.tabs[0].original = Some(std::sync::Arc::new("old A".into()));
        session.tabs[1].original = Some(std::sync::Arc::new(
            "b".repeat(crate::document::saved::SMALL + 1),
        ));
        session
    };
    store.checkpoint(body()).unwrap();
    assert_eq!(
        store.load().unwrap().tabs[1]
            .original
            .as_ref()
            .unwrap()
            .len(),
        crate::document::saved::SMALL + 1
    );
    store.checkpoint_limited(body(), 64 << 10).unwrap();
    let restored = store.load().unwrap();
    assert_eq!(
        restored.tabs[0].original.as_deref().map(String::as_str),
        Some("old A")
    );
    assert!(restored.tabs[1].original.is_none());
    assert_eq!(restored.tabs[0].text.as_deref(), Some("unsaved A"));
    assert_eq!(restored.tabs[1].text.as_deref(), Some("unsaved B"));
    let previous = fs::read(&store.path).unwrap();
    let mut newer = body();
    newer.tabs[0].text = Some("newer".into());
    assert!(store.checkpoint_limited(newer, 1).is_err());
    assert_eq!(fs::read(&store.path).unwrap(), previous);
}
