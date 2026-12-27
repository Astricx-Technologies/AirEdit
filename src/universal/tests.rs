use super::*;
#[test]
fn long_line_preview_shows_the_match_and_keeps_its_location() {
    let req = Request {
        query: "delayed".into(),
        live: vec![Source {
            id: 7,
            revision: 9,
            path: None,
            name: "Notes".into(),
            kind: "Untitled".into(),
            text: Some(LiveText::Inline(format!(
                "first\n{} delayed",
                "貨物".repeat(30_000)
            ))),
        }],
        ..Default::default()
    };
    let hits = search(req, || true);
    assert_eq!(hits[0].line, 2);
    assert_eq!(&hits[0].title[hits[0].marked.clone().unwrap()], "delayed");
    assert!(hits[0].title.starts_with('…') && hits[0].title.contains("delayed"));
    let Target::Live(7, Some(found)) = &hits[0].target else {
        panic!("missing live range")
    };
    assert_eq!(found.range, 180007..180014);
    assert_eq!(found.original, "delayed");
    assert_eq!(found.revision, Some(9));
}

#[test]
fn live_wins_and_history_requires_explicit_opt_in() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let file = root.join("notes.rs");
    std::fs::write(&file, "old zebra").unwrap();
    let state = root.join("state");
    let meta = files::DiskStamp::read(&file).unwrap().unwrap();
    history::capture(&state.join("history"), &file, &meta, files::Encoding::Utf8).unwrap();
    let make = |query: &str| Request {
        query: query.into(),
        live: vec![Source {
            id: 1,
            revision: 9,
            path: Some(file.clone()),
            name: "notes.rs".into(),
            kind: "Open".into(),
            text: Some(LiveText::Inline("first\nfn zebra(){}".into())),
        }],
        root: Some(root.clone()),
        state: Some(state.clone()),
        recent: vec![file.clone()],
    };
    let hits = search(make("ZeBrA"), || true);
    assert_eq!(hits.len(), 1);
    assert!(hits[0].detail.contains("Symbol"));
    assert_eq!(hits[0].line, 2);
    let saved = search(make("history:zebra"), || true);
    assert_eq!(saved[0].title, "old zebra");
    let Target::History(_, Some(found)) = &saved[0].target else {
        panic!("missing history range")
    };
    assert_eq!(found.range, 4..9);
    assert_eq!(found.original, "zebra");
    assert!(found.revision.is_none());
    assert!(search(make("zebra"), || false).is_empty());
}

#[test]
fn locations_follow_encoded_files_and_original_case() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let path = root.join("routed.txt");
    std::fs::write(&path, "\u{feff}東京\r\n\t  ग्राहक 🍃 İSTANBUL Kite  \r\n").unwrap();
    let loaded = files::load(&path, None).unwrap();
    for query in ["recent:kite", "folder:Kite"] {
        let hits = search(
            Request {
                query: query.into(),
                root: Some(root.clone()),
                recent: vec![path.clone()],
                ..Default::default()
            },
            || true,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line, 2);
        let Target::File(file, Some(hit)) = &hits[0].target else {
            panic!("missing file range")
        };
        assert_eq!(file, &path);
        assert_eq!(hit.format, loaded.format);
        assert_eq!(hit.stamp, loaded.stamp);
        assert_eq!(
            &loaded.text[hit.range.start as usize..hit.range.end as usize],
            "Kite"
        );
    }
}

#[test]
fn declarations_select_the_name_even_when_the_return_type_matches() {
    let text = " header\r\n\u{3000}public Invoice getInvoice(Invoice input) {";
    let hits = search(
        Request {
            query: "symbols:invoice".into(),
            live: vec![Source {
                id: 2,
                name: "Invoice.java".into(),
                path: None,
                revision: 23,
                kind: "Open".into(),
                text: Some(LiveText::Inline(text.into())),
            }],
            ..Default::default()
        },
        || true,
    );
    assert_eq!(hits.len(), 1);
    let Target::Live(2, Some(found)) = &hits[0].target else {
        panic!("missing symbol range")
    };
    assert_eq!(
        found.range.start as usize,
        text.find("getInvoice").unwrap() + 3
    );
    assert_eq!(found.original, "Invoice");
    let marked = hits[0].marked.clone().unwrap();
    assert!(hits[0].title[..marked.start].ends_with("get"));
    assert_eq!(&hits[0].title[marked], "Invoice");
    assert_eq!(found.revision, Some(23));
}

#[test]
fn stop_an_in_progress_live_scan_and_never_read_a_skipped_tabs_backing_file() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sample.txt");
    std::fs::write(&path, "fallen leaf").unwrap();
    let source = |text: Option<String>| Source {
        id: 3,
        name: "sample.txt".into(),
        path: Some(path.clone()),
        revision: 1,
        kind: "Unsaved".into(),
        text: text.map(LiveText::Inline),
    };
    let req = |query: &str, text| Request {
        query: query.into(),
        live: vec![source(text)],
        recent: vec![path.clone()],
        ..Default::default()
    };
    let checks = std::cell::Cell::new(0);
    let results = search(
        req(
            "open:leaf",
            Some(format!("leaf\n{}leaf", "a\n".repeat(SCAN_BLOCK * 6))),
        ),
        || {
            checks.set(checks.get() + 1);
            checks.get() < 10
        },
    );
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].line, 1);
    assert!(checks.get() >= 10, "scan must reach the cancellation point");
    assert!(search(req("recent:leaf", None), || true).is_empty());
    let hits = search(req("recent:sample", None), || true);
    assert!(matches!(hits[0].target, Target::Live(3, None)));
    assert_eq!(hits[0].line, 0);
}

#[test]
fn cross_block_unicode_offsets_skip_repeated_hits_on_one_line() {
    let padding = "n\n".repeat(SCAN_BLOCK / 2 - 2);
    let query = "k".repeat(TERM_LIMIT);
    let value = "K".repeat(TERM_LIMIT);
    let text = format!("{padding}  {value} {query}\n\n  {value}");
    let hits = search(
        Request {
            query: format!("open:{query}"),
            live: vec![Source {
                id: 10,
                path: None,
                revision: 8,
                kind: "Open".into(),
                name: "Lines".into(),
                text: Some(LiveText::Inline(text.clone())),
            }],
            ..Default::default()
        },
        || true,
    );
    assert_eq!(hits.len(), 2);
    for (i, hit) in hits.iter().enumerate() {
        assert_eq!(hit.line as usize, SCAN_BLOCK / 2 - 1 + i * 2);
        let Target::Live(_, Some(found)) = &hit.target else {
            panic!("missing result")
        };
        assert_eq!(found.original, value);
        assert_eq!(
            found.range.start as usize,
            if i == 0 {
                padding.len() + 2
            } else {
                text.len() - value.len()
            }
        );
    }
}

#[test]
fn filter_catalog_and_exact_controls() {
    for &(scope, prefix, ..) in Scope::FILTERS {
        assert!(
            Scope::parse(&format!(" {} invoice ", prefix.to_uppercase())) == (scope, "invoice")
        );
    }
    assert!(Scope::parse("https://example.org") == (Scope::All, "https://example.org"));
    let lookup = |query: &str| {
        search(
            Request {
                query: query.into(),
                ..Default::default()
            },
            || true,
        )
    };
    let settings = lookup("settings:word wrap");
    assert!(matches!(settings[0].target,Target::Setting(item) if item.name=="Word wrap"));
    assert!(
        lookup("settings:")
            .iter()
            .all(|hit| matches!(hit.target, Target::Setting(_)))
    );
    let commands = lookup("commands:open");
    assert!(matches!(commands[0].target, Target::Command(Action::Open)));
    assert!(
        commands
            .iter()
            .all(|hit| matches!(hit.target, Target::Command(_)))
    );
}

#[test]
fn scoped_search_considers_live_text_before_disk_and_separates_notes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let file = root.join("main.rs");
    std::fs::write(&file, "stale zebra").unwrap();
    let note = root.join("note.md");
    let lookup = |prefix: &str| {
        search(
            Request {
                query: format!("{prefix}:zebra"),
                root: Some(root.clone()),
                recent: vec![file.clone(), note.clone()],
                live: vec![
                    Source {
                        id: 1,
                        revision: 9,
                        name: "main.rs".into(),
                        path: Some(file.clone()),
                        kind: "Unsaved".into(),
                        text: Some(LiveText::Inline("fn zebra() {}\nzebra();".into())),
                    },
                    Source {
                        id: 2,
                        revision: 9,
                        name: "Note".into(),
                        path: Some(note.clone()),
                        kind: "Scratchpad".into(),
                        text: Some(LiveText::Inline("note zebra".into())),
                    },
                    Source {
                        id: 3,
                        revision: 9,
                        name: "Draft".into(),
                        path: None,
                        kind: "Untitled".into(),
                        text: Some(LiveText::Inline("draft zebra".into())),
                    },
                ],
                ..Default::default()
            },
            || true,
        )
    };
    for prefix in ["folder", "recent"] {
        let hits = lookup(prefix);
        assert_eq!(hits.len(), 2);
        assert!(
            hits.iter()
                .all(|hit| matches!(hit.target, Target::Live(1, _)))
        );
    }
    assert_eq!(lookup("open").len(), 4);
    assert_eq!(lookup("symbols").len(), 1);
    let notes = lookup("notes");
    assert_eq!(notes.len(), 1);
    assert!(matches!(notes[0].target, Target::Live(2, _)));
}

#[test]
fn symbol_filter_discriminates_declarations_from_uses() {
    let lines = [
        "public ResponseEntity<Shipment> getShipment(Long id) {",
        "return repository.getShipment(id);",
        "public void cancel(Shipment s) {",
        "pub(crate) async fn ship_now() {}",
        "func (c Cargo) ShipOrder() error {",
        "CREATE TABLE IF NOT EXISTS shipment_status(id int)",
        "// class Shipment",
        "class ShipmentService {",
        "let value = new Shipment();",
    ];
    let hits = search(
        Request {
            query: "symbols:ship".into(),
            live: vec![Source {
                id: 1,
                revision: 9,
                kind: "Untitled".into(),
                path: None,
                name: "Draft".into(),
                text: Some(LiveText::Inline(lines.join("\n"))),
            }],
            ..Default::default()
        },
        || true,
    );
    assert_eq!(
        hits.iter().map(|h| h.line).collect::<Vec<_>>(),
        [1, 4, 5, 6, 8]
    );
}

#[test]
fn short_folder_labels_distinguish_a_draft_and_a_saved_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let live = root.join("mobile/src/order.rs");
    let disk = root.join("web/src/order.rs");
    std::fs::create_dir_all(disk.parent().unwrap()).unwrap();
    std::fs::write(&disk, "ready\nready").unwrap();
    let query = |term: &str| {
        search(
            Request {
                query: format!("folder:{term}"),
                root: Some(root.clone()),
                live: vec![Source {
                    id: 5,
                    revision: 1,
                    name: "order.rs".into(),
                    kind: "Unsaved".into(),
                    path: Some(live.clone()),
                    text: Some(LiveText::Inline("ready\ndraft\ndraft".into())),
                }],
                ..Default::default()
            },
            || true,
        )
    };
    for term in ["order.rs", "ready"] {
        let hits = query(term);
        assert!(hits[0].detail.ends_with(" · mobile"));
        assert!(hits[1..].iter().all(|hit| hit.detail.ends_with(" · web")));
    }
    let hits = query("draft");
    assert_eq!(hits.len(), 2);
    assert!(hits[0].detail.ends_with("order.rs:2"));
}

fn stream_request(query: &str, text: LiveText) -> Request {
    Request {
        query: query.into(),
        live: vec![Source {
            id: 47,
            revision: 5,
            name: "draft.rs".into(),
            path: None,
            kind: "Untitled".into(),
            text: Some(text),
        }],
        ..Default::default()
    }
}

fn windowed(text: &str, size: usize) -> LiveText {
    let text = text.to_owned();
    LiveText::Stream {
        len: text.len(),
        read: Box::new(move |at| {
            let mut end = (at + size).min(text.len());
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            Some(text[at..end].to_owned())
        }),
    }
}

// Compare the observable ranges, one-result-per-line rule, snippets and
// navigation offsets against the contiguous algorithm across awkward cuts.
fn compare_windows(text: &str, query: &str) {
    let run = |input| {
        search(stream_request(query, input), || true)
            .into_iter()
            .map(|h| {
                let Target::Live(47, Some(m)) = h.target else {
                    panic!("Missing live result")
                };
                assert_eq!(m.revision, Some(5));
                assert_eq!(
                    m.original,
                    text[m.range.start as usize..m.range.end as usize]
                );
                let span = h.marked.unwrap();
                assert_eq!(m.original, h.title[span.clone()]);
                (h.line, h.detail, h.title, span, m.range)
            })
            .collect::<Vec<_>>()
    };
    let expected = run(LiveText::Inline(text.to_owned()));
    assert!(!expected.is_empty());
    for size in [4096, 5317, 8192, 8203, 16384] {
        assert_eq!(expected, run(windowed(text, size)), "cut at {size}");
    }
}

#[test]
fn stream_preserves_symbols_after_indent_but_never_in_a_clipped_statement() {
    let huge = "     ".repeat(7382);
    let text = format!(
        "class Archive {{\n{huge}public Ticket getTicket(Ticket id) {{\n{}public Ticket falseTicket() {{\n\n\tfn ticket_ship() {{\n",
        "東京".repeat(7219)
    );
    compare_windows(&text, "symbols:ticket");
    compare_windows(&text, "open:ticket");
}

#[test]
fn streamed_crossing_term_matches_once_even_across_a_megabyte_without_newlines() {
    let needle = "K".repeat(TERM_LIMIT);
    let prefix = "字".repeat(2725);
    let text = format!(
        "\n{prefix}{needle}{} {needle}\n{needle}\n\nordinary\n{}東京 {needle}",
        "あ".repeat(350_010),
        "h".repeat(18_000)
    );
    compare_windows(&text, &format!("open:{}", "k".repeat(TERM_LIMIT)));
}

#[test]
fn result_context_trims_whole_graphemes_without_moving_the_match() {
    let before = "x".repeat(63);
    let after = "y".repeat(95);
    for cluster in ["e\u{301}", "👩‍💻", "कि", "🇮🇳"] {
        let text = format!("head{cluster}{before}Token{after}{cluster}tail");
        let req = stream_request("open:token", LiveText::Inline(text));
        let hits = search(req, || true);
        assert_eq!(hits[0].title, format!("…{before}Token{after}"));
        assert_eq!(&hits[0].title[hits[0].marked.clone().unwrap()], "Token");
    }
}

#[test]
fn digit_prefilter_keeps_unicode_matches_that_cross_block_boundaries() {
    let text = format!(
        "{}AK-90542 //\n{}aK-90542",
        "a".repeat(SCAN_BLOCK - 4),
        "b".repeat(2 * SCAN_BLOCK)
    );
    compare_windows(&text, "open:ak-90542");
}

#[test]
fn streaming_handles_many_short_rows_and_matches_at_block_edges_and_eof() {
    let mut rows = String::new();
    for size in [4094, 4095, 4096, 4097, 5160, 8191, 8192, 8193, 16383, 16384] {
        rows.push_str(&"②\n".repeat(size / 4));
        rows.push_str(&" ".repeat(size % 4));
        rows.push_str("京都 Route-7 東京\n");
    }
    rows.push_str("Route-7");
    compare_windows(&rows, "open:route-7");
}

#[test]
fn streamed_search_stops_fetching_when_full_or_cancelled() {
    let input = LiveText::Stream {
        len: 128 << 20,
        read: Box::new(|at| {
            assert_eq!(at, 0, "Read after the per-source limit");
            Some("book-123\n".repeat(500))
        }),
    };
    let hits = search(stream_request("open:book-123", input), || true);
    assert_eq!(hits.len(), 15);
    assert_eq!(hits.last().unwrap().line, 15);
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = cancel.clone();
    let input = LiveText::Stream {
        len: 128 << 20,
        read: Box::new(move |at| {
            assert_eq!(at, 0, "Read after superseding the query");
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
            Some("book-123\n".repeat(500))
        }),
    };
    let hits = search(stream_request("open:book-123", input), || {
        !cancel.load(std::sync::atomic::Ordering::Relaxed)
    });
    assert!(hits.is_empty());
}

#[test]
fn dropped_or_empty_read_cannot_publish_partial_matches_or_a_stale_disk_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("drop.txt");
    std::fs::write(&file, "story on disk").unwrap();
    for end in [None, Some(String::new())] {
        let input = LiveText::Stream {
            len: 4096 * 3,
            read: Box::new(move |at| {
                if at == 0 {
                    Some(format!("live story\n{}\n", "b".repeat(4078)))
                } else {
                    end.clone()
                }
            }),
        };
        let mut req = stream_request("story", input);
        req.root = Some(tmp.path().to_owned());
        req.live[0].path = Some(file.clone());
        assert!(search(req, || true).is_empty());
    }
}

#[test]
fn local_batch_precedes_io_and_keeps_the_same_order_after_qualification() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let active = root.join("mobile/order.txt");
    let other = root.join("web/order.txt");
    for path in [&active, &other] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "delivery from disk").unwrap();
    }
    let mut request = stream_request(
        "delivery",
        LiveText::Inline("delivery one\ndelivery two".into()),
    );
    request.live[0].path = Some(active.clone());
    request.live[0].name = "order.txt".into();
    request.recent = vec![active, other.clone()];
    request.root = Some(root);
    let mut preview = vec![];
    let hits = search_batches(
        request,
        || true,
        |local| {
            assert_eq!(local.len(), 2);
            for item in &local {
                assert!(matches!(item.target, Target::Live(47, Some(_))));
                assert!(!item.detail.contains("mobile"));
            }
            preview = local;
            std::fs::write(&other, "delivery updated").unwrap();
            true
        },
    );
    assert_eq!(hits.len(), 3);
    for (a, b) in preview.iter().zip(&hits) {
        assert_eq!((a.line, &a.title, &a.marked), (b.line, &b.title, &b.marked));
        assert_eq!(b.detail, format!("{} · mobile", a.detail));
    }
    assert_eq!(hits[2].title, "delivery updated");
    assert!(hits[2].detail.ends_with(" · web"));
}

#[test]
fn local_scopes_never_request_a_disk_slot_and_cancellation_stops_the_scan() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("invoices.txt");
    std::fs::write(&file, "invoice").unwrap();
    let make = |query: &str| {
        let mut req = stream_request(query, LiveText::Inline("invoice".into()));
        req.root = Some(tmp.path().to_owned());
        req.recent = vec![file.clone()];
        req.state = Some(tmp.path().join("state"));
        req
    };
    for term in ["open:invoice", "commands:open", "settings:word wrap"] {
        let hits = search_batches(make(term), || true, |_| panic!("File access for {term}"));
        assert!(!hits.is_empty());
    }
    for term in [
        "invoice",
        "folder:invoice",
        "recent:invoice",
        "history:invoice",
        "notes:invoice",
        "symbols:invoice",
    ] {
        let mut requested = false;
        let hits = search_batches(
            make(term),
            || true,
            |_| {
                requested = true;
                false
            },
        );
        assert!(
            requested && hits.is_empty(),
            "expected interruptible read for {term}"
        );
    }
}
