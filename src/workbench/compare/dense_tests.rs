use super::*;

pub(super) fn fixture(a: String, b: String, ignore: bool) -> PreparedComparison {
    Comparison {
        revisions: [1, 1],
        ids: [1, 2],
        page: None,
        keyed: None,
        original: "previous.txt".into(),
        modified: "updated.txt".into(),
        before: a.into(),
        after: b.into(),
        ignore,
    }
    .prepare_checked()
    .unwrap()
}

#[test]
fn reversed_changes_match_inserts_deletes_and_reject_an_unrelated_target() {
    let before = "first\n東京\nsecond\nthird\nlast\n";
    let after = "first\nsecond\nthird\nप्रयास\nlast\n";
    let original = fixture(before.into(), after.into(), false);
    let reversed = fixture(after.into(), before.into(), false);
    assert_eq!(original.alignment.hunks.len(), 2);
    for (index, [left, right]) in original.alignment.hunks.iter().enumerate() {
        assert_eq!(
            reversed.swapped_change([right.clone(), left.clone()]),
            Some(index)
        );
        assert_eq!(
            reversed.swapped_change([right, left.start..left.end + 1]),
            None
        );
    }
}

#[test]
fn alternating_changes_keep_every_transfer_and_counter_reachable() {
    let n = 131_075;
    let diff = fixture("old\nfixed\n".repeat(n), "new\nfixed\n".repeat(n), false);
    let alignment = &diff.alignment;
    let hunks = &alignment.hunks;
    assert_eq!(
        (alignment.added, alignment.removed, alignment.rows),
        (n, n, 3 * n)
    );
    assert_eq!(hunks.len(), n);
    for i in [0, 1, 84, 85, 86, 87, 100_000, n - 2, n - 1] {
        let row = i * 2;
        assert_eq!(hunks.at(i), [row..row + 1, row..row + 1]);
        assert_eq!(alignment.unified_hit(3 * i + 2), None);
        assert_eq!(
            alignment.unified_scroll_target(3 * i + 2..3 * i + 4),
            (i + 1 < n).then_some(i + 1)
        );
        for side in [0, 1] {
            assert_eq!(alignment.unified_hit(3 * i + side), Some(i));
            assert_eq!(
                alignment.unified_scroll_target(3 * i + side..3 * i + side + 1),
                Some(i)
            );
            assert_eq!(alignment.unified_row(side, row), 3 * i + side);
            assert_eq!(diff.change_at(side, (10 * i + 1) as i32), Some(i));
            assert_eq!(diff.change_at(side, (10 * i + 5) as i32), None);
            assert_eq!(diff.line(3 * i + side).unwrap().text, ["old", "new"][side]);
            assert_eq!(diff.line(3 * i + 2).unwrap().text, "fixed");
        }
    }
    let last = diff.visible_changes(1, n * 2 - 4, n * 2);
    assert_eq!(last.collect::<Vec<_>>(), vec![n - 2, n - 1]);
}

#[test]
fn a_medium_dense_file_does_not_collapse_at_the_myers_deadline() {
    let mut old = String::new();
    let mut new = String::new();
    for i in 0..25_000 {
        old.push_str(&format!("old{i}\nr{i}\n"));
        new.push_str(&format!("new{i}\nr{i}\n"));
    }
    let data = fixture(old, new, false);
    assert_eq!(data.alignment.hunks.len(), 25_000);
    assert_eq!(
        data.alignment.hunks.at(24_999),
        [49_998..49_999, 49_998..49_999]
    );
}

#[test]
fn a_long_rewrite_does_not_exhaust_alignment_before_insertions() {
    let mut before = "old\n".repeat(2304);
    let mut after = "new\n".repeat(2304);
    let content = (0..130_000)
        .map(|i| format!("data{i}\n"))
        .collect::<String>();
    before.push_str(&content);
    after.push_str(&content.replacen("data500\n", "add1\nadd2\nadd3\ndata500\n", 1));
    before.push_str("alpha\n");
    after.push_str("beta\n");
    let expected = [
        [0..2304, 0..2304],
        [2804..2804, 2804..2807],
        [132304..132305, 132307..132308],
    ];
    for side in 0..2 {
        let data = fixture(before.clone(), after.clone(), false);
        let actual = data.alignment.hunks.iter().collect::<Vec<_>>();
        let mut want = expected.clone();
        if side == 1 {
            for h in &mut want {
                h.swap(0, 1);
            }
        }
        assert_eq!(actual, want);
        std::mem::swap(&mut before, &mut after);
    }
}

#[test]
fn resynchronization_verifies_similar_prefixes_and_unicode_whitespace() {
    let shared = "नमस्ते".repeat(30);
    let left = format!("a\nb\n{shared}xy\nabc\u{2003}def\nlast");
    let right = format!("c\nd\n{shared}xyz\nextra\nabcdef\nfinal");
    let sources = [left, right].map(Source::from);
    for s in &sources {
        s.prepare().unwrap();
    }
    let mut ranges = vec![];
    align_stream(
        [&sources[0], &sources[1]],
        true,
        &sources.each_ref().map(Source::offsets),
        |a, b| ranges.push([a, b]),
    );
    assert_eq!(ranges, [[0..3, 0..4], [4..5, 5..6]]);
}

#[test]
fn every_equal_gap_reconstructs_both_documents_after_mixed_edits() {
    let mut seed = 42u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed >> 16
    };
    let rows = [
        "A\n",
        "B\n",
        "C\n",
        "مرحبا\n",
        "🦀\tXYZ\n",
        "雪\n",
        "\n",
        "AA\n",
    ];
    for _ in 0..120 {
        let sources: [Source; 2] = std::array::from_fn(|_| {
            let mut s = String::new();
            for _ in 0..next() % 90 {
                s.push_str(rows[next() as usize % rows.len()]);
            }
            if next() % 2 == 0 && !s.is_empty() {
                s.pop();
            }
            Source::from(s)
        });
        for s in &sources {
            s.prepare().unwrap();
        }
        let offsets = sources.each_ref().map(Source::offsets);
        let mut last = [0, 0];
        let mut equal = |ends: [usize; 2], starts: [usize; 2]| {
            let text: [_; 2] = std::array::from_fn(|i| {
                assert!(last[i] <= ends[i] && ends[i] <= starts[i]);
                let span = offsets[i].at(last[i]) as usize..offsets[i].at(ends[i]) as usize;
                last[i] = starts[i];
                sources[i].slice(span)
            });
            assert_eq!(text[0], text[1]);
        };
        align_stream([&sources[0], &sources[1]], false, &offsets, |a, b| {
            assert!(!a.is_empty() || !b.is_empty());
            equal([a.start, b.start], [a.end, b.end]);
        });
        let end = offsets.map(|index| index.len() - 1);
        equal(end, end);
    }
}

#[test]
fn wide_shift_keeps_later_prices_independently_transferable() {
    use std::fmt::Write;
    let mut base = String::new();
    for i in 0..140_000 {
        writeln!(base, "entry {i:06}").unwrap();
    }
    let original = base.clone();
    let mut modified = base.replacen("entry 098125", "price 199.99", 1);
    modified.insert_str(
        "entry 000000\n".len() * 270,
        &"imported row\n".repeat(25_300),
    );
    let mut pair = [original, modified];
    let mut expected = [[270..270, 270..25_570], [98_125..98_126, 123_425..123_426]];
    for _ in 0..2 {
        let data = fixture(pair[0].clone(), pair[1].clone(), false);
        let actual: Vec<_> = data.alignment.hunks.iter().collect();
        assert_eq!(actual, expected);
        for side in 0..2 {
            let (range, text) =
                hunk_edit(pair.each_ref().map(String::as_str), &actual[1], side).unwrap();
            assert_eq!(range.len(), 13);
            assert_eq!(text.len(), 13);
            assert_ne!(&pair[side][range.start as usize..range.end as usize], text);
        }
        pair.swap(0, 1);
        for e in &mut expected {
            e.swap(0, 1);
        }
    }
}

#[test]
#[ignore = "timing fixture for two unrelated 16 MiB text files"]
fn unrelated_records_keep_a_single_change() {
    use std::fmt::Write;
    let sources = ['A', 'B'].map(|label| {
        let mut text = String::with_capacity(16 << 20);
        for i in 0..524_288 {
            writeln!(text, "{label} {i:08} {:020}", i * 17).unwrap();
        }
        assert_eq!(text.len(), 16 << 20);
        let source = Source::from(text);
        source.prepare().unwrap();
        source
    });
    let now = std::time::Instant::now();
    let diff = align(
        [&sources[0], &sources[1]],
        false,
        &sources.each_ref().map(Source::offsets),
    );
    eprintln!("16 MiB unrelated alignment {:?}", now.elapsed());
    assert_eq!(diff.hunks.len(), 1);
    assert_eq!(diff.hunks.at(0), [0..524_288, 0..524_288]);
}

#[test]
fn one_common_row_keeps_a_price_separate_after_unequal_rewrites() {
    let tail = "end\n".repeat(130_000);
    for ignore in [true, false] {
        let anchor = if ignore {
            "Order\u{2003} ID: 42"
        } else {
            "Order ID: 42"
        };
        let mut files = [
            format!("{}Order ID: 42\n111\n{tail}", "old\n".repeat(1711)),
            format!("{}{anchor}\n222\n{tail}", "replacement\n".repeat(23_770)),
        ];
        let mut expected = [[0..1711, 0..23770], [1712..1713, 23771..23772]];
        for _ in 0..2 {
            let diff = fixture(files[0].clone(), files[1].clone(), ignore);
            let actual = diff.alignment.hunks.iter().collect::<Vec<_>>();
            assert_eq!(actual, expected);
            for side in 0..2 {
                let (range, value) =
                    hunk_edit(files.each_ref().map(String::as_str), &actual[1], side).unwrap();
                let mut target = files[side].clone();
                let before = &files[side][range.start as usize..range.end as usize];
                assert!(matches!(before.trim(), "111" | "222"));
                let price = if before.trim() == "111" { "222" } else { "111" };
                target.replace_range(range.start as usize..range.end as usize, &value);
                assert_eq!(target, files[side].replacen(before.trim(), price, 1));
            }
            files.swap(0, 1);
            expected.iter_mut().for_each(|pair| pair.swap(0, 1));
        }
    }
}

#[test]
fn large_import_before_repeated_rows_leaves_them_alone() {
    let body = "account active\n".repeat(132_000);
    let old = format!("heading\n{body}price,10\n");
    let new = format!("heading\n{}{body}price,20\n", "preorder\n".repeat(12_333));
    let data = fixture(old, new, false);
    assert_eq!(data.alignment.hunks.at(0), [1..1, 1..12_334]);
    assert_eq!(
        data.alignment.hunks.at(1),
        [132_001..132_002, 144_334..144_335]
    );
}

#[test]
fn wide_shift_with_rewritten_prefix_resumes_at_first_common_row() {
    let mut shared = String::new();
    for i in 0..600 {
        shared.push_str(&format!("{}record{i:05}\n", "日".repeat(50)));
    }
    for ignore in [false, true] {
        let alternate = if ignore {
            shared.replace("record", "re\u{2003}cord  ")
        } else {
            shared.clone()
        };
        let mut inputs = [
            format!("{}{}old\n", "obsolete\n".repeat(1711), shared),
            format!("{}{}new\n", "replacement\n".repeat(23_770), alternate),
        ];
        for side in 0..2 {
            let sources = inputs.clone().map(Source::from);
            for s in &sources {
                s.prepare().unwrap();
            }
            let mut actual = vec![];
            align_stream(
                [&sources[0], &sources[1]],
                ignore,
                &sources.each_ref().map(Source::offsets),
                |a, b| actual.push([a, b]),
            );
            let mut want = [[0..1711, 0..23770], [2311..2312, 24370..24371]];
            if side == 1 {
                for h in &mut want {
                    h.swap(0, 1)
                }
            }
            assert_eq!(actual, want, "whitespace={ignore}");
            inputs.swap(0, 1);
        }
    }
}

#[test]
fn block_marks_follow_line_offsets_after_an_insertion_and_swap() {
    let left = "header\nitem\nrow 102.95      12\ncity 東京 12\nroute 👩‍💻 arrives\nfooter\n";
    let right = "new\nheader\nitem\nrow 158.95      55\ncity 東京 93\nroute 👩‍🔬 arrives\nfooter\n";
    let cache = inline::Cache::default();
    for (a, b, side) in [(left, right, 0), (right, left, 1)] {
        let data = fixture(a.into(), b.into(), false);
        assert!(data.inline(0, &cache).is_none());
        let h = data.alignment.hunks.at(1);
        assert_eq!(h[side], 2..5);
        assert_eq!(h[1 - side], 3..6);
        assert!(data.pair(&h, 3, &cache).is_none());
        let lead = data.inline(1, &cache).unwrap();
        assert_eq!(lead, data.pair(&h, 0, &cache).unwrap());
        for (row, expected) in [
            (0, [vec!["02", "12"], vec!["58", "55"]]),
            (1, [vec!["12"], vec!["93"]]),
            (2, [vec!["👩‍💻"], vec!["👩‍🔬"]]),
        ] {
            let pair = data.pair(&h, row, &cache).unwrap();
            for (i, doc) in [left, right].into_iter().enumerate() {
                let span = pair[side ^ i];
                assert_eq!(span.line, 2 + i + row);
                let line = doc.lines().nth(span.line).unwrap();
                assert_eq!(
                    span.marks().map(|r| &line[r]).collect::<Vec<_>>(),
                    expected[i]
                );
            }
        }
        assert!(data.pair(&h, 3, &cache).is_none());
    }
}

#[test]
fn cached_marks_expire_on_rediff_and_ring_reuse() {
    let cache = inline::Cache::default();
    let a = (0..400)
        .map(|i| format!("id {i}, price: 18\n"))
        .collect::<String>();
    let b = a.replace("price: 18", "price: 19");
    let old = fixture(a.clone(), b, false);
    let block = old.alignment.hunks.at(0);
    for row in (0..400).chain((0..400).rev()) {
        let spans = old.pair(&block, row, &cache).unwrap();
        assert_eq!(spans[0].line, row);
        assert_eq!(spans[0].from(), format!("id {row}, price: 1").len());
    }
    let updated = fixture(a.clone(), a.replace("id ", "sku "), false);
    assert_eq!(updated.inline(0, &cache).unwrap()[0].from(), 0);
}

#[test]
fn never_pair_unequal_replacements_or_drop_inserted_lines() {
    let a = "before\norder 10\norder 20\nafter\n";
    let b = "before\norder 30\norder 44\norder 50\nafter\n";
    let data = fixture(a.into(), b.into(), false);
    assert!(data.inline(0, &inline::Cache::default()).is_none());
    assert_eq!(data.alignment.hunks.at(0), [1..3, 1..4]);
}
