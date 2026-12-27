use super::*;

fn chunks(parts: &[&str]) -> Source {
    let mut data = Content::default();
    for part in parts.iter().filter(|s| !s.is_empty()) {
        data.blocks.push(Block {
            start: data.bytes,
            text: Text::new((*part).to_owned()),
        });
        data.bytes += part.len();
    }
    Source(Arc::new(data))
}

#[test]
fn every_utf8_seam_preserves_width_offsets_and_hit_testing() {
    for text in [
        "",
        "\n",
        "短い\n\nline",
        "abc\t\u{200b}\n\n雪\r\n📝\t!",
        "\tअक्षर\nأهلا\n",
    ] {
        let boundaries: Vec<_> = text
            .char_indices()
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect();
        let expected = text
            .split_inclusive('\n')
            .map(super::super::super::columns)
            .max()
            .unwrap_or(0);
        let starts: Vec<_> = std::iter::once(0u32)
            .chain(text.split_inclusive('\n').scan(0, |sum, s| {
                *sum += s.len() as u32;
                Some(*sum)
            }))
            .collect();
        let full = Source::from(text.to_owned());
        for (i, &a) in boundaries.iter().enumerate() {
            for &b in &boundaries[i..] {
                let src = chunks(&[&text[..a], &text[a..b], &text[b..]]);
                assert_eq!(src.prepare().unwrap(), expected);
                let index = src.offsets();
                assert_eq!(index.len(), starts.len());
                for row in 0..=starts.len() {
                    assert_eq!(index.get(row), starts.get(row).copied());
                }
                for byte in 0..=text.len() as u32 + 1 {
                    assert_eq!(
                        index.partition_point(|n| n < byte),
                        starts.partition_point(|&n| n < byte)
                    );
                    assert_eq!(
                        index.partition_point(|n| n <= byte),
                        starts.partition_point(|&n| n <= byte)
                    );
                }
                assert_eq!(src.slice(a..b), &text[a..b]);
                assert_eq!(src.slice(0..text.len()), text);
                assert!(src.matches(0..text.len(), &full, 0..text.len(), false));
                assert!(full.matches(0..text.len(), &src, 0..text.len(), false));
            }
        }
    }
}

#[test]
fn compare_whitespace_across_seams_keeps_newlines_and_preview_boundaries() {
    let a = chunks(&["\t東京", " ", "α\n"]);
    let b = chunks(&["東", "京α", "\n"]);
    assert!(!a.matches(0..a.len(), &b, 0..b.len(), false));
    assert!(a.matches(0..a.len(), &b, 0..b.len(), true));
    assert!(!a.matches(0..a.len(), &b, 0..b.len() - 1, true));
    let prefix = "x".repeat(32766);
    let line = chunks(&[&prefix, "📝", "  tail\n"]);
    assert_eq!(line.preview(0..line.len()), prefix);
    assert_eq!(line.preview(prefix.len()..line.len()), "📝  tail");
}

#[test]
fn shifted_chunks_reuse_only_identical_text_and_keep_original_index() {
    let mut initial = String::new();
    // Distinct, multibyte lines with soft boundaries in different places.
    for n in 0..40 {
        initial.push_str(&format!("{n:08}"));
        initial.push_str(&"a".repeat(STRIDE - 9));
        initial.push('\n');
    }
    initial.replace_range(STRIDE - 1..STRIDE + 2, "雪");
    let original = Source::default().disk_peer(&initial).unwrap();
    assert_eq!(original.0.blocks[0].text.len(), STRIDE - 1);
    original.prepare().unwrap();
    let mut shifted = initial.clone();
    shifted.insert_str(123, "दाम\n");
    shifted.replace_range(STRIDE * 20 + 151..STRIDE * 20 + 154, "new");
    let current = original.disk_peer(&shifted).unwrap();
    current.prepare().unwrap();
    assert_eq!(current.slice(0..current.len()), shifted);
    assert_eq!(original.slice(0..original.len()), initial);
    assert_eq!(original.newlines() + 1, current.newlines());
    assert!(!Arc::ptr_eq(
        &current.0.blocks[0].text,
        &original.0.blocks[0].text
    ));
    let shared = current
        .0
        .blocks
        .iter()
        .zip(&original.0.blocks)
        .filter(|(a, b)| Arc::ptr_eq(&a.text, &b.text))
        .count();
    assert!(shared >= 36, "only {shared} of 40 blocks shared");
    assert!(current.flat().is_none());
    let mut structured = current.clone();
    structured.make_structured();
    assert_eq!(structured.flat(), Some(shifted.as_str()));
    assert!(current.flat().is_none());
    let mut suffix_change = shifted.clone();
    suffix_change.push_str("\nlast");
    let mut refreshed = Source::default();
    while refreshed.len() < suffix_change.len() {
        let from = refreshed.len();
        let mut end = (from + WINDOW as usize).min(suffix_change.len());
        while !suffix_change.is_char_boundary(end) {
            end -= 1;
        }
        refreshed
            .append(
                &suffix_change[from..end],
                suffix_change.len(),
                Some(&current),
                &original,
            )
            .unwrap();
    }
    refreshed.prepare().unwrap();
    assert_eq!(refreshed.slice(0..refreshed.len()), suffix_change);
    assert!(Arc::ptr_eq(
        &refreshed.0.blocks[0].text,
        &current.0.blocks[0].text
    ));
    assert_eq!(refreshed.newlines(), current.newlines() + 1);
}

#[test]
fn repeated_runs_have_shared_data_and_independent_absolute_positions() {
    let unit = "123456789012345\n";
    let text = unit.repeat((CONTIGUOUS + STRIDE) / unit.len());
    let source = Source::default().disk_peer(&text).unwrap();
    let first = &source.0.blocks[0];
    let other = &source.0.blocks[10];
    assert!(Arc::ptr_eq(&first.text, &other.text));
    assert_eq!(source.prepare().unwrap(), unit.len());
    for row in [
        1,
        2,
        STRIDE / unit.len(),
        10 * STRIDE / unit.len(),
        text.len() / unit.len(),
    ] {
        assert_eq!(source.offsets().at(row) as usize, row * unit.len());
    }
    let alt = source.disk_peer(&text).unwrap();
    assert!(Arc::ptr_eq(&first.text, &alt.0.blocks[0].text));
    assert!(!alt.0.blocks.is_empty());
}

#[test]
fn index_matches_editor_width_and_line_endings() {
    for text in [
        "",
        "\n",
        "a",
        "東京\nहिन्दी\n",
        "a\nb\n\n📝",
        "abcde\n\t\t",
        "one\r\ntwo\n",
    ] {
        let source = Source::from(text.to_owned());
        let expected = text
            .split_inclusive('\n')
            .map(super::super::super::columns)
            .max()
            .unwrap_or(0);
        assert_eq!(source.prepare().unwrap(), expected);
        let starts: Vec<_> = std::iter::once(0)
            .chain(text.split_inclusive('\n').scan(0, |sum, s| {
                *sum += s.len() as u32;
                Some(*sum)
            }))
            .collect();
        let index = source.offsets();
        assert_eq!(
            (0..index.len()).map(|i| index.at(i)).collect::<Vec<_>>(),
            starts
        );
        assert_eq!(source.newlines(), text.matches('\n').count());
        let copy = source.clone();
        assert_eq!(copy.prepare().unwrap(), expected);
        assert!(std::ptr::eq(copy.offsets(), source.offsets()));
    }
}

#[test]
fn oversized_line_count_rejected_before_allocating_offsets() {
    let source = Source::from(format!("{}x", "\n".repeat(8_000_000)));
    assert!(source.prepare().is_err());
    assert!(source.0.index.get().is_none());
}

#[test]
fn long_record_keys_and_transfer_bytes_survive_every_block_boundary() {
    let text = format!("head\n{}  हिन्दी  1003\nlast", "日".repeat(100));
    let whole = Source::from(text.clone());
    whole.prepare().unwrap();
    let reference = Reader::new(&whole, whole.offsets());
    for (seam, _) in text.char_indices() {
        let pieces = chunks(&[&text[..seam], &text[seam..]]);
        pieces.prepare().unwrap();
        let reader = Reader::new(&pieces, pieces.offsets());
        for ignore in [false, true] {
            for i in 0..3 {
                assert_eq!(
                    reference.key(i, ignore),
                    reader.key(i, ignore),
                    "seam {seam}"
                );
            }
        }
        let bytes = pieces.copy_cstring(5..text.len() - 4).unwrap();
        assert_eq!(bytes.as_bytes(), &text.as_bytes()[5..text.len() - 4]);
    }
    let binary = chunks(&["begin", "\0", "end"]);
    assert!(binary.copy_cstring(0..binary.len()).is_err());
}

#[test]
fn compact_indices_cover_partial_lines_across_uneven_block_seams() {
    let text = format!("{}missing LF", "0000123\n".repeat(120));
    let source = chunks(&[&text[..282], &text[282..573], &text[573..]]);
    assert_eq!(source.prepare().unwrap(), 10);
    let index = source.offsets();
    let mut expected: Vec<u32> = (0..=120).map(|i| i * 8).collect();
    expected.push(text.len() as u32);
    assert_eq!(index.len(), expected.len());
    for (row, &offset) in expected.iter().enumerate() {
        assert_eq!(index.at(row), offset);
    }
    for pos in 0..=text.len() as u32 + 1 {
        assert_eq!(
            index.partition_point(|n| n < pos),
            expected.partition_point(|&n| n < pos)
        );
        assert_eq!(
            index.partition_point(|n| n <= pos),
            expected.partition_point(|&n| n <= pos)
        );
    }
}

#[test]
fn fixed_records_pack_variable_columns_and_short_tails_losslessly() {
    use airedit_records::Records;
    let mut text = String::new();
    for n in 0..512 {
        let name = if n % 2 == 1 { "東京" } else { "深圳" };
        text.push_str(&format!("id:{n:04}\t{name} 👋 cost:{:04}\r\n", 511 - n));
    }
    let width = text.find('\n').unwrap() + 1;
    // The first and last record in a block can be partial. The point
    // where varying bytes start can even be inside a UTF-8 sequence.
    for (start, _) in text[..width].char_indices() {
        for (end, _) in text[text.len() - width..].char_indices() {
            let part = &text[start..text.len() - width + end];
            let records = Records::pack(part).unwrap();
            assert!(records.stored() < part.len() / 2);
            assert_eq!(records.restore(), part);
        }
    }
    let constant = "same\n".repeat(512);
    assert_eq!(Records::pack(&constant).unwrap().restore(), constant);
}

#[test]
fn record_hint_never_drops_irregular_data_and_rejects_poor_savings() {
    use airedit_records::Records;
    let dense = "aBcDeFgHiJkLmNoPqRsT\nAbCdEfGhIjKlMnOpQrSt\n".repeat(5000);
    let scattered = "a-b-c-d-e-f-g-h-i-\nA-B-C-D-E-F-G-H-I-\n".repeat(5000);
    for text in [
        dense,
        scattered,
        "x".repeat(128 << 10),
        "abc\nshort\nlonger\n".repeat(9000),
    ] {
        assert!(Records::pack(&text).is_none());
        let block = Text::block(&text, 32 << 20).unwrap();
        assert_eq!(block.plain(), Some(text.as_str()));
    }
    let mut irregular = "data:00000\n".repeat(9000);
    irregular.replace_range(55008..55011, "\n99");
    let b = Text::block(&irregular, 32 << 20).unwrap();
    assert!(b.stored() < irregular.len() / 2);
    assert_eq!(b.unpack().as_str(), irregular);
    assert!(Text::block(&irregular, 16 << 20).unwrap().plain().is_some());
    let mut different = irregular.clone();
    different.replace_range(55009..55010, "8");
    assert!(b.starts(&irregular));
    assert!(!b.starts(&different));
}

#[test]
fn packed_and_flat_readers_agree_across_utf8_boundaries_and_cache_evictions() {
    let text = "कंपनी\t🚚 東京 000123.45\n".repeat(32000);
    let mut data = Content::default();
    let mut start = 0;
    while start < text.len() {
        let mut end = (start + 113701).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let block = Text::block(&text[start..end], 32 << 20).unwrap();
        if end - start >= 65536 {
            assert!(block.stored() < block.len() / 2);
        }
        data.blocks.push(Block { start, text: block });
        start = end;
    }
    data.bytes = text.len();
    let packed = Source(Arc::new(data));
    let flat = Source::from(text.clone());
    let first = Arc::downgrade(&packed.0.read(&packed.0.blocks[0]));
    assert!(first.upgrade().is_some());
    assert_eq!(packed.prepare().unwrap(), flat.prepare().unwrap());
    assert_eq!(packed.newlines(), 32000);
    assert!(packed.matches(0..text.len(), &flat, 0..text.len(), false));
    assert!(first.upgrade().is_none());
    let read = Reader::new(&packed, packed.offsets());
    let other = Reader::new(&flat, flat.offsets());
    for i in (0..32000).step_by(37).rev() {
        let range = read.span(i, 1);
        assert_eq!(range, other.span(i, 1));
        assert!(read.same(i, &other, i, false));
        assert_eq!(read.key(i, false), other.key(i, false));
        assert_eq!(
            packed.copy_cstring(range.clone()).unwrap().as_bytes(),
            text[range].as_bytes()
        );
    }
    let from = read.span(2900, 4200);
    let cleaned = Source::from(text[from.clone()].replace('\t', "   "));
    assert!(packed.matches(from.clone(), &cleaned, 0..cleaned.len(), true));
    assert!(!packed.matches(from, &cleaned, 0..cleaned.len(), false));
}

#[test]
fn packed_snapshot_keeps_middle_change_and_reuses_identical_neighbors() {
    let row = "warehouse,SH-004002,price,012.45\n";
    let original = row.repeat((17 << 20) / row.len());
    let before = Source::default().disk_peer(&original).unwrap();
    assert!(before.0.blocks[0].text.plain().is_none());
    let mut value = original.clone();
    let at = 270000 * row.len() + row.len() - 3;
    value.replace_range(at..at + 1, "9");
    let after = before.disk_peer(&value).unwrap();
    assert!(!before.matches(0..before.len(), &after, 0..after.len(), false));
    assert_eq!(before.slice(at..at + 2), "45");
    assert_eq!(after.slice(at..at + 2), "95");
    assert_eq!(after.slice(0..value.len()), value);
    assert_eq!(
        before
            .0
            .blocks
            .iter()
            .zip(&after.0.blocks)
            .filter(|(a, b)| !Arc::ptr_eq(&a.text, &b.text))
            .count(),
        1
    );
}
