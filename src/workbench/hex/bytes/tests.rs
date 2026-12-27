use super::*;
use std::{fs, io::Write};
static RUN: AtomicBool = AtomicBool::new(false);

#[test]
fn rejects_invalid_offsets_and_search_bytes() {
    assert_eq!(offset("0X1a", 27), Ok(26));
    assert_eq!(offset("23", 25), Ok(23));
    assert_eq!(offset("0x100000000", 1 << 33), Ok(1 << 32));
    for bad in ["", "-1", "0xa", "10", "ff", "18446744073709551616"] {
        assert!(offset(bad, 10).is_err())
    }
    assert!(offset("0", 0).is_err());
    assert_eq!(query(" 0xfF00 0b\tFF", false).unwrap(), [255, 0, 11, 255]);
    assert_eq!(query(" 雪 ", true).unwrap(), " 雪 ".as_bytes());
    for bad in ["", "  ", "0x", "0", "٠٠", "AA 2 3", "F G", "FF2", "FF,00"] {
        assert!(query(bad, false).is_err(), "{bad}")
    }
    assert!(query(&"f".repeat(2049), true).is_err());
    assert!(query(&"FF".repeat(1025), false).is_err());
}
#[test]
fn dump_preserves_addresses_and_masks_controls() {
    let text = dump(&[0, 65, 255, 32], 1 << 32, 10);
    assert!(text.starts_with("0100000000   00 41 FF 20 "));
    assert!(text.ends_with(".A. \n"));
    assert_eq!(hex_pairs(&[255, 0, 10]), "FF 00 0A");
}
#[cfg(unix)]
#[test]
fn navigation_above_four_gib_is_bounded_and_preserves_the_last_byte() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("large.bin");
    let mut f = File::create(&path).unwrap();
    let at = (1u64 << 32) + 3;
    f.seek(SeekFrom::Start(at)).unwrap();
    f.write_all(&[255, 66, 0, 254]).unwrap();
    drop(f);
    let stamp = require_stamp(&path).unwrap();
    let Reply::Loaded(block, Some(selected)) =
        read(&path, Some(&stamp), Request::Jump(at + 3), &RUN).unwrap()
    else {
        panic!()
    };
    assert!(block.data.len() <= CAP as usize);
    assert_eq!(block.start % 16, 0);
    assert_eq!(block.slice(selected).unwrap(), [254]);
    assert!(block.slice(0..1).is_none());
    let Reply::Copied(bytes) = read(&path, Some(&stamp), Request::Copy(at..at + 4), &RUN).unwrap()
    else {
        panic!()
    };
    assert_eq!(bytes, "FF 42 00 FE");
    assert!(read(&path, Some(&stamp), Request::Copy(0..at), &RUN).is_err());
    let Reply::Loaded(_, Some(hit)) = read(
        &path,
        Some(&stamp),
        Request::Find {
            needle: vec![66, 0, 254],
            start: at - 5,
            reverse: false,
        },
        &RUN,
    )
    .unwrap() else {
        panic!()
    };
    assert_eq!(hit, at + 1..at + 4);
}
#[test]
fn empty_and_partial_pages_handle_reload_and_reject_stale_copies() {
    let mut f = tempfile::NamedTempFile::new().unwrap();
    let path = f.path().to_owned();
    let Reply::Loaded(empty, Some(r)) = read(&path, None, Request::Reload(0), &RUN).unwrap() else {
        panic!()
    };
    assert_eq!(r, 0..0);
    assert!(empty.data.is_empty());
    f.write_all(&vec![255; CAP as usize + 1]).unwrap();
    assert!(read(&path, Some(&empty.stamp), Request::Scroll(0), &RUN).is_err());
    let Reply::Loaded(head, _) = read(&path, None, Request::Reload(0), &RUN).unwrap() else {
        panic!()
    };
    let Reply::Loaded(last, None) =
        read(&path, Some(&head.stamp), Request::Scroll(u64::MAX), &RUN).unwrap()
    else {
        panic!()
    };
    assert_eq!(last.slice(CAP..CAP + 1).unwrap(), [255]);
    assert_eq!(head.start, 0);
    assert_eq!(head.data.len(), CAP as usize);
    assert!(
        read(
            &path,
            Some(&head.stamp),
            Request::Jump(CAP),
            &AtomicBool::new(true)
        )
        .is_err()
    );
    let Reply::Loaded(end, Some(hit)) =
        read(&path, Some(&head.stamp), Request::Jump(CAP), &RUN).unwrap()
    else {
        panic!()
    };
    assert_eq!(end.slice(hit).unwrap(), [255]);
    fs::write(&path, b"another file").unwrap();
    assert!(read(&path, Some(&head.stamp), Request::Copy(0..1), &RUN).is_err());
    let Reply::Loaded(_, Some(hit)) = read(&path, None, Request::Reload(CAP), &RUN).unwrap() else {
        panic!()
    };
    assert_eq!(hit, 11..12);
}
#[test]
fn every_pivot_agrees_with_naive_search_including_overlap_and_wrap() {
    let mut file = tempfile::tempfile().unwrap();
    let data = b"\0aaaaa\xffaaaaa\0";
    file.write_all(data).unwrap();
    let n = data.len() as u64;
    for needle in [
        b"aaa".as_slice(),
        b"\0",
        b"aaaaa",
        b"\xffa",
        b"missing",
        b"aaaaaaaaaaaaaaaaaa",
    ] {
        let hits: Vec<_> = data
            .windows(needle.len())
            .enumerate()
            .filter(|(_, w)| *w == needle)
            .map(|(i, _)| i as u64)
            .collect();
        for pivot in 0..=n + 1 {
            let next = hits.iter().find(|&&p| p >= pivot).or(hits.first()).copied();
            let previous = hits
                .iter()
                .rev()
                .find(|&&p| p < pivot)
                .or(hits.last())
                .copied();
            assert_eq!(
                find(&mut file, n, needle, pivot, false, &RUN).unwrap(),
                next
            );
            assert_eq!(
                find(&mut file, n, needle, pivot, true, &RUN).unwrap(),
                previous
            );
        }
    }
}
#[test]
fn matches_cross_read_boundaries_in_both_directions() {
    let mut file = tempfile::tempfile().unwrap();
    let needle = "資料".as_bytes();
    let at = CHUNK - 2;
    let size = 2 * CHUNK + needle.len() as u64 - 1;
    file.set_len(size).unwrap();
    file.seek(SeekFrom::Start(at)).unwrap();
    file.write_all(needle).unwrap();
    for (pos, reverse) in [(0, false), (size, true), (at + 1, false), (at, true)] {
        assert_eq!(
            find(&mut file, size, needle, pos, reverse, &RUN).unwrap(),
            Some(at)
        );
    }
    assert_eq!(
        find(&mut file, size, needle, 0, false, &AtomicBool::new(true))
            .unwrap_err()
            .kind(),
        io::ErrorKind::Interrupted
    );
}
