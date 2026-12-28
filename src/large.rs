use crate::files::{self, DiskStamp, Encoding, Format};
mod containers;
mod save;
pub(crate) use containers::{Container, verify_viewer};
mod find;
pub use find::{Hits, scan};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

pub const AUTO_PAGE_BYTES: u64 = 32 * 1024 * 1024;
pub const PAGE_BYTES: u64 = 192 * 1024;
const LINE_LIMIT: usize = 1024 * 1024;

#[derive(Clone)]
pub struct Patch {
    pub path: PathBuf,
    pub stamp: DiskStamp,
    pub index: u64,
    pub start: u64,
    pub end: u64,
    pub revision: u64,
}

pub fn commit(patch: &Patch, text: &str, progress: impl FnMut(u8, u64)) -> io::Result<DiskStamp> {
    use std::io::Write;
    let mut input = checked_file(&patch.path, &patch.stamp)?;
    if patch.start > patch.end || patch.end > patch.stamp.len() || text.contains('\0') {
        return Err(files::invalid("Invalid page edit."));
    }
    input.seek(SeekFrom::Start(patch.start))?;
    let mut source = vec![0u8; (patch.end - patch.start) as usize];
    input.read_exact(&mut source)?;
    let crlf = source.windows(2).filter(|pair| *pair == b"\r\n").count();
    let cr = memchr::memchr_iter(b'\r', &source).count();
    let lf = memchr::memchr_iter(b'\n', &source).count();
    let replacement = if cr == 0 {
        text.to_string()
    } else if crlf == cr && crlf == lf {
        text.replace('\n', "\r\n")
    } else if lf == 0 {
        text.replace('\n', "\r")
    } else {
        return Err(files::invalid(
            "Mixed line endings on this page. Save your edits separately.",
        ));
    };
    let tail = patch.stamp.len() - patch.end;
    let total = patch.start + replacement.len() as u64 + tail;
    save::check_space(&patch.path, total)?;
    let mut job = save::Progress::new(total, progress);
    input.rewind()?;
    files::write_stream(&patch.path, Some(&patch.stamp), false, |output| {
        job.copy(&mut input, output, patch.start)?;
        output.write_all(replacement.as_bytes())?;
        job.advance(replacement.len() as u64);
        input.seek(SeekFrom::Start(patch.end))?;
        job.copy(&mut input, output, tail)?;
        if input.read(&mut [0])? != 0 {
            return Err(changed());
        }
        // Release the source handle before write_stream atomically replaces
        // the file. Windows can deny replacement while a reader is open.
        drop(input);
        Ok(())
    })?;
    require_stamp(&patch.path)
}

pub struct Page {
    pub index: u64,
    pub last_index: u64,
    pub start: u64,
    pub end: u64,
    // Find can read through the last byte of a crossing match. Byte
    // navigation and page controls still use the ordinary page boundary.
    pub boundary: u64,
    run_breaks: Vec<std::ops::Range<usize>>,
    pub has_newline: bool,
    // Offsets are relative to the page, even past 4 GiB on disk. This
    // halves the index size for long runs of short Windows log records.
    removed_cr: Vec<u32>,
}

// Native text renderers can drop a run that starts very far offscreen.
// Give one grapheme every few hundred bytes an equivalent style so the
// toolkit starts a new draw call. Offsets and the text itself stay intact.
fn run_breaks(text: &str) -> Vec<std::ops::Range<usize>> {
    use unicode_segmentation::GraphemeCursor;
    const STEP: usize = 768;
    let mut breaks = Vec::new();
    let mut at = STEP;
    while at < text.len() {
        if memchr::memchr2(b'\n', b'\t', &text.as_bytes()[at - STEP..at]).is_some() {
            at += STEP;
            continue;
        }
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        let mut cursor = GraphemeCursor::new(at, text.len(), true);
        let Ok(Some(start)) = cursor.next_boundary(text, 0) else {
            break;
        };
        let Ok(Some(end)) = cursor.next_boundary(text, 0) else {
            break;
        };
        breaks.push(start..end);
        at = end + STEP;
    }
    breaks
}

impl Page {
    pub fn split_draw_runs(&self, styles: &mut [u8]) {
        for range in &self.run_breaks {
            if let Some(codes) = styles.get_mut(range.clone()) {
                for code in codes {
                    *code += crate::syntax::RUN_STYLE_OFFSET;
                }
            }
        }
    }

    /// Inverse of position() for the editor's normalized byte positions.
    /// The first disk byte at a CRLF boundary is the start of the newline.
    pub fn disk_offset(&self, position: i32) -> u64 {
        let normalized = position.max(0) as u64;
        let mut low = 0;
        let mut high = self.removed_cr.len();
        while low < high {
            let mid = low + (high - low) / 2;
            if u64::from(self.removed_cr[mid]) - mid as u64 >= normalized {
                high = mid;
            } else {
                low = mid + 1;
            }
        }
        self.start + (normalized + low as u64).min(self.end - self.start)
    }

    pub fn position(&self, offset: u64) -> i32 {
        let offset = offset.clamp(self.start, self.end) - self.start;
        (offset
            - self
                .removed_cr
                .partition_point(|&cr| u64::from(cr) < offset) as u64) as i32
    }
}

pub struct Opened {
    pub path: PathBuf,
    pub stamp: DiskStamp,
    pub format: Format,
    pub page: Page,
    pub text: String,
}

pub enum DocumentData {
    Text(files::Loaded),
    Large(Opened),
}

pub fn open(path: &Path, requested: Option<Encoding>) -> io::Result<DocumentData> {
    let path = path.canonicalize()?;
    let stamp = require_stamp(&path)?;
    if requested.is_none() {
        containers::check(&path, &stamp, false)?;
    }
    let result = open_source(&path, &stamp, requested);
    if requested.is_none()
        && result
            .as_ref()
            .is_err_and(|e| e.kind() == io::ErrorKind::InvalidData)
    {
        containers::check(&path, &stamp, true)?;
    }
    result
}

fn open_source(
    path: &Path,
    stamp: &DiskStamp,
    requested: Option<Encoding>,
) -> io::Result<DocumentData> {
    if stamp.len() <= AUTO_PAGE_BYTES
        || (requested.is_some() && stamp.len() <= files::MAX_EDIT_BYTES)
    {
        let file = files::load_for_editing(path, requested, files::MAX_EDIT_BYTES)?;
        return Ok(DocumentData::Text(file));
    }
    if requested.is_some_and(|encoding| !matches!(encoding, Encoding::Utf8 | Encoding::Utf8Bom)) {
        return Err(files::invalid("Large File Mode supports UTF-8 text."));
    }
    open_page(path, stamp, 0).map(DocumentData::Large)
}

pub fn require_stamp(path: &Path) -> io::Result<DiskStamp> {
    DiskStamp::read(path)?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "The file was removed."))
}

fn checked_file(path: &Path, stamp: &DiskStamp) -> io::Result<File> {
    let file = File::open(path)?;
    if DiskStamp::from_metadata(&file.metadata()?) != *stamp {
        return Err(changed());
    }
    Ok(file)
}

fn changed() -> io::Error {
    files::invalid("The file changed on disk. Reload the large file to continue.")
}

// Normal opens and session preloads have no search selection.
// A UTF-8 scalar at the right edge can add up to three bytes. A page
// made entirely of CRLF pairs needs at most one index per two bytes.
pub(crate) const MAX_PAGE_READ: u64 = PAGE_BYTES + 3;
const _: () = assert!(MAX_PAGE_READ <= u32::MAX as u64);

pub(crate) fn page_reservation(size: u64) -> (u64, u64) {
    let bytes = size.min(MAX_PAGE_READ);
    let pairs = bytes / 2;
    let index = if pairs == 0 {
        0
    } else {
        pairs.next_power_of_two().max(4) * size_of::<u32>() as u64
    };
    (bytes + 1 + index, bytes)
}

pub fn open_page(path: &Path, stamp: &DiskStamp, index: u64) -> io::Result<Opened> {
    open_target(path, stamp, index, None)
}

/// Keep every byte of a split CRLF or UTF-8 scalar on the same page.
/// A byte jump may target a continuation byte before the aligned start.
pub fn open_target(
    path: &Path,
    stamp: &DiskStamp,
    index: u64,
    target: Option<std::ops::Range<u64>>,
) -> io::Result<Opened> {
    let mut file = checked_file(path, stamp)?;
    let size = stamp.len();
    let mut header = [0; 3];
    let count = file.read(&mut header)?;
    let bom = count == 3 && header == [0xef, 0xbb, 0xbf];
    if header.starts_with(&[0xff, 0xfe]) || header.starts_with(&[0xfe, 0xff]) {
        return Err(files::invalid("Large File Mode supports UTF-8 text."));
    }
    // For the handful of lengths with 1–3 bytes on the nominal last
    // page, the preceding character can absorb the entire remainder.
    let mut last_index = page_bound(size);
    let last_start = last_index * PAGE_BYTES;
    if last_index > 0 && size - last_start <= 3 && boundary(&mut file, last_start, size)? == size {
        last_index -= 1;
    }
    let mut index = index.min(last_index);
    let mut start_at = |i: u64| {
        if i == 0 && bom {
            Ok(3)
        } else {
            boundary(&mut file, i * PAGE_BYTES, size)
        }
    };
    let mut start = start_at(index)?;
    let page_end = if index > 0 && target.as_ref().is_some_and(|range| range.start < start) {
        index -= 1;
        let end = start;
        start = start_at(index)?;
        end
    } else if index == last_index {
        size
    } else {
        start_at(index + 1)?
    };
    // A Find hit ends on a UTF-8 boundary inside the same record.
    // Keep the whole selection available for Copy and Edit Current Page.
    // The extra bytes are temporary and never affect ordinary page turns.
    let end = match target {
        Some(range)
            if (start..page_end).contains(&range.start)
                && range.end > page_end
                && range.end <= size
                && range.end - range.start <= PAGE_BYTES =>
        {
            range.end
        }
        _ => page_end,
    };
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity((end - start) as usize + 1);
    file.take(end - start).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != end - start || require_stamp(path)? != *stamp {
        return Err(changed());
    }
    if bytes.contains(&0) {
        return Err(files::invalid("The page contains binary data."));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| files::invalid("Large File Mode supports UTF-8 text."))?;
    let mut removed_cr = Vec::new();
    let (text, line_ending, mixed, _) = files::normalize(text, 0, |offset| {
        removed_cr.push(offset as u32);
    });
    let format = Format {
        encoding: if bom {
            Encoding::Utf8Bom
        } else {
            Encoding::Utf8
        },
        line_ending,
        mixed,
        ..Format::default()
    };
    Ok(Opened {
        path: path.to_owned(),
        stamp: stamp.clone(),
        format,
        page: Page {
            index,
            last_index,
            start,
            end,
            boundary: page_end,
            run_breaks: run_breaks(&text),
            has_newline: text.contains('\n'),
            removed_cr,
        },
        text,
    })
}

fn boundary(file: &mut File, mut position: u64, size: u64) -> io::Result<u64> {
    if position == 0 || position >= size {
        return Ok(position);
    }
    let mut pair = [0; 2];
    file.seek(SeekFrom::Start(position - 1))?;
    file.read_exact(&mut pair)?;
    if pair == *b"\r\n" {
        return Ok(position + 1);
    }
    let mut byte = [pair[1]];
    let original = position;
    while byte[0] & 0xc0 == 0x80 && position < size {
        position += 1;
        if position - original > 3 {
            return Err(files::invalid("Invalid UTF-8 page boundary."));
        }
        if position < size {
            file.read_exact(&mut byte)?;
        }
    }
    Ok(position)
}

/// Upper bound when the current disk version has not been read yet.
/// Once loaded, Page::last_index reflects the actual aligned boundaries.
pub fn page_bound(size: u64) -> u64 {
    size.saturating_sub(1) / PAGE_BYTES
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex::Regex;
    use std::{fs, io::Write, sync::atomic::AtomicBool};

    #[test]
    fn split_endings_and_scalars_never_create_an_empty_final_page() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.log");
        for token in ["\r\n", "é", "東", "🌔"] {
            for before in 1..token.len() {
                let prefix = PAGE_BYTES as usize - before;
                for suffix in ["", "x", "ok\n"] {
                    let source = "a".repeat(prefix) + token + suffix;
                    fs::write(&path, &source).unwrap();
                    let stamp = require_stamp(&path).unwrap();
                    let first = open_page(&path, &stamp, 0).unwrap();
                    let last = open_page(&path, &stamp, u64::MAX).unwrap();
                    let last_index = u64::from(!suffix.is_empty());
                    assert_eq!(first.page.last_index, last_index);
                    assert_eq!(last.page.index, last_index);
                    assert_eq!(last.page.end, stamp.len());
                    assert!(!last.text.is_empty());
                    assert_eq!(first.page.end, (prefix + token.len()) as u64);
                    if last_index == 1 {
                        assert_eq!(first.page.end, last.page.start);
                        assert_eq!(last.text, suffix);
                        let exact =
                            open_target(&path, &stamp, 1, Some(first.page.end..first.page.end))
                                .unwrap();
                        assert_eq!(exact.page.index, 1);
                    }
                    // Even when opening from a different page, the target
                    // byte still belongs to the token on the preceding page.
                    for offset in PAGE_BYTES..first.page.end {
                        let jumped = open_target(&path, &stamp, 1, Some(offset..offset)).unwrap();
                        assert_eq!(jumped.page.index, 0);
                        assert_eq!(jumped.page.position(offset), first.page.position(offset));
                        assert_eq!(jumped.text, first.text);
                    }
                }
            }
        }
    }

    #[test]
    fn native_run_splits_leave_each_extended_grapheme_intact() {
        use unicode_segmentation::UnicodeSegmentation;
        let text = "xफ़ि👩🏾‍💻東京a\u{301}🇮🇳".repeat(2_000);
        let breaks = run_breaks(&text);
        assert!(breaks.len() > 50);
        let clusters = text
            .grapheme_indices(true)
            .map(|(start, g)| start..start + g.len())
            .collect::<Vec<_>>();
        for run in breaks {
            let n = clusters
                .binary_search_by_key(&run.start, |r| r.start)
                .unwrap();
            assert_eq!(clusters[n], run);
        }
        assert!(run_breaks(&"short\tfields\n".repeat(10_000)).is_empty());
    }

    #[test]
    fn crossing_find_selection_copies_and_edits_a_whole_match() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.log");
        let prefix = format!("header\r\n{}", "x".repeat(PAGE_BYTES as usize - 10));
        let needle = "東京 shipment";
        let start = prefix.len() as u64;
        let end = start + needle.len() as u64;
        let suffix = " kept\r\nlast record";
        fs::write(&path, format!("{prefix}{needle}{suffix}")).unwrap();
        let stamp = require_stamp(&path).unwrap();
        let hit = open_target(&path, &stamp, 0, Some(start..end)).unwrap();
        let page = &hit.page;
        assert_eq!(page.boundary, PAGE_BYTES + 1);
        assert_eq!(page.end, end);
        let range = page.position(start) as usize..page.position(end) as usize;
        assert_eq!(&hit.text[range.clone()], needle);
        assert_eq!(
            open_page(&path, &stamp, 1).unwrap().page.start,
            page.boundary
        );
        let mut draft = hit.text;
        draft.replace_range(range, "new");
        let patch = Patch {
            path: path.clone(),
            stamp,
            index: 0,
            start: page.start,
            end: page.end,
            revision: 0,
        };
        commit(&patch, &draft, |_, _| {}).unwrap();
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            format!("{prefix}new{suffix}")
        );
    }

    #[test]
    fn relative_crlf_index_round_trips_beyond_four_gib() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.log");
        let contents = "\r\n".repeat(PAGE_BYTES as usize / 2);
        fs::write(&path, contents).unwrap();
        let stamp = require_stamp(&path).unwrap();
        let mut opened = open_page(&path, &stamp, 0).unwrap();
        let page = &mut opened.page;
        let index_bytes = page.removed_cr.capacity() * size_of::<u32>();
        assert!(page_reservation(stamp.len()).0 >= stamp.len() + index_bytes as u64);
        // Rebase a fully populated page without creating a multi-GB file.
        let base = PAGE_BYTES * 36_000;
        assert!(base > u64::from(u32::MAX));
        page.start += base;
        page.end += base;
        for i in 0..=opened.text.len() as i32 {
            let disk = base + i as u64 * 2;
            assert_eq!(page.disk_offset(i), disk);
            assert_eq!(page.position(disk), i);
            assert_eq!(page.position(disk + 1), i);
        }
        assert_eq!(page.disk_offset(-1), base);
        assert_eq!(page.disk_offset(i32::MAX), page.end);
        assert_eq!(page.position(0), 0);
        assert_eq!(page.position(u64::MAX), opened.text.len() as i32);
    }

    #[test]
    fn page_edit_preserves_other_pages_and_rejects_external_updates() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("events.log");
        let prefix = "before\r\n";
        let body = "old\r\n";
        let tail = "尾\r\n".repeat(250000);
        std::fs::write(&file, format!("{prefix}{body}{tail}")).unwrap();
        let patch = Patch {
            path: file.clone(),
            stamp: require_stamp(&file).unwrap(),
            index: 0,
            start: prefix.len() as u64,
            end: (prefix.len() + body.len()) as u64,
            revision: 0,
        };
        commit(&patch, "another value\n", |_, _| {}).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format!("{prefix}another value\r\n{tail}")
        );
        assert!(commit(&patch, "lost", |_, _| {}).is_err());
    }

    #[test]
    fn page_and_full_offsets_agree_after_bom_and_mixed_endings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.log");
        let content = format!("\u{feff}{}", "東京\r\nनमस्ते\rCafé\n🧭\r\n".repeat(18000));
        fs::write(&path, &content).unwrap();
        let stamp = require_stamp(&path).unwrap();
        let second = open_page(&path, &stamp, 1).unwrap();
        assert!(second.format.mixed);
        assert_eq!(second.format.encoding, Encoding::Utf8Bom);
        assert_eq!(second.format.line_ending, files::LineEnding::CrLf);
        let (file, base) =
            files::load_at(&path, Some(Encoding::Utf8Bom), second.page.start as usize).unwrap();
        let absolute = content.rfind("Café").unwrap();
        let raw = content[..second.page.end as usize].rfind("Café").unwrap();
        assert!(raw < absolute);
        let pos = second.page.position(raw as u64);
        let full = (base + pos) as usize;
        assert_eq!(&file.text[full..full + "Café".len()], "Café");
        assert_eq!(full, content[3..raw].replace("\r\n", "\n").len());
    }

    #[test]
    fn pages_keep_utf8_and_crlf_boundaries_and_match_offsets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.log");
        let mut output = File::create(&path).unwrap();
        output
            .write_all(&vec![b'a'; PAGE_BYTES as usize - 1])
            .unwrap();
        output
            .write_all("雪\r\ntrail\r\nnext trail\r\n".as_bytes())
            .unwrap();
        let stamp = require_stamp(&path).unwrap();
        let first = open_page(&path, &stamp, 0).unwrap();
        let second = open_page(&path, &stamp, 1).unwrap();
        assert!(first.text.ends_with('雪'));
        assert_eq!(first.page.end, second.page.start);
        assert_eq!(second.format.line_ending, files::LineEnding::CrLf);
        assert!(!second.format.mixed);
        assert_eq!(second.page.position(second.page.start), 0);
        assert_eq!(
            second.page.position(second.page.end),
            second.text.len() as i32
        );
        assert_eq!(second.text, "\ntrail\nnext trail\n");
        let hits = scan(
            &path,
            &stamp,
            &Regex::new("trail").unwrap(),
            &AtomicBool::new(false),
            0,
            |_| {},
        )
        .unwrap();
        assert_eq!(hits.total, 2);
        for i in 0..=second.text.len() as i32 {
            assert_eq!(second.page.position(second.page.disk_offset(i)), i);
        }
        for hit in hits.ranges {
            assert_eq!(
                &second.text[second.page.position(hit.start) as usize
                    ..second.page.position(hit.end) as usize],
                "trail"
            );
        }
        fs::write(&path, "changed").unwrap();
        assert!(open_page(&path, &stamp, 0).is_err());
    }
}

#[cfg(test)]
mod project_open {
    use super::*;
    use crate::files::LineEnding;

    fn open_text(path: &Path, encoding: Option<Encoding>) -> files::Loaded {
        let DocumentData::Text(loaded) = open(path, encoding).unwrap() else {
            panic!("Expected a complete editable document")
        };
        loaded
    }

    #[test]
    fn auto_open_uses_nested_rules_and_preserves_unmarked_encodings() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join(".editorconfig"),
            "root=true\n[*.txt]\ncharset=latin1\nindent_size=3\n",
        )
        .unwrap();
        let dir = root.path().join("drafts");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join(".editorconfig"),
            "[Little.txt]\ncharset=utf-16LE\n[Big.txt]\ncharset=UTF-16BE\n[Skip.txt]\ncharset=unset\n").unwrap();
        for (name, encoding) in [
            ("Legacy", Encoding::Latin1),
            ("Little", Encoding::Utf16Le),
            ("Big", Encoding::Utf16Be),
        ] {
            let path = dir.join(format!("{name}.txt"));
            let original = if encoding == Encoding::Latin1 {
                "café\n"
            } else {
                "café 東京\n"
            };
            let format = Format {
                encoding,
                utf16_no_bom: encoding != Encoding::Latin1,
                line_ending: LineEnding::CrLf,
                ..Format::default()
            };
            let encoded = files::encode(original, format).unwrap();
            std::fs::write(&path, &encoded).unwrap();
            let file = open_text(&path, None);
            assert_eq!(file.indent.step, 3);
            assert_eq!(file.text.as_str(), original);
            assert_eq!(file.format, format);
            assert_eq!(&std::fs::read(&path).unwrap()[..], encoded.as_ref());
            let edited = format!("{original}validé\n");
            files::save(&path, Some(&file.stamp), &edited, file.format).unwrap();
            assert_eq!(
                std::fs::read(&path).unwrap(),
                files::encode(&edited, format).unwrap().as_ref()
            );
            assert_eq!(open_text(&path, None).text.as_str(), edited);
        }
        let path = dir.join("Skip.txt");
        std::fs::write(&path, b"caf\xe9").unwrap();
        assert!(open(&path, None).is_err());
    }

    #[test]
    fn signatures_user_choices_and_utf8_override_a_conflicting_project() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("new.txt");
        std::fs::write(
            root.path().join(".editorconfig"),
            "root=true\n[*.txt]\ncharset=latin1\n",
        )
        .unwrap();
        for encoding in [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
        ] {
            let text = "Zürich · हिन्दी\n";
            let bytes = files::encode(
                text,
                Format {
                    encoding,
                    ..Default::default()
                },
            )
            .unwrap();
            std::fs::write(&file, bytes).unwrap();
            let data = open_text(&file, None);
            assert_eq!(data.format.encoding, encoding);
            assert_eq!(data.text.as_str(), text);
        }
        std::fs::write(&file, b"\x80").unwrap();
        assert_eq!(
            open_text(&file, Some(Encoding::Windows1252)).text.as_str(),
            "€"
        );
        assert!(open(&file, Some(Encoding::Utf8)).is_err());
        for invalid in [
            b"\xEF\xBB\xBF\xE9".as_slice(),
            b"\xFF\xFE\x41",
            b"\xFF\x00\x22",
            b"abc\x00",
        ] {
            std::fs::write(&file, invalid).unwrap();
            assert!(open(&file, None).is_err());
        }
    }

    #[test]
    fn project_fallback_stays_out_of_scans_and_prevents_lossy_writes() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("résumé.txt");
        std::fs::write(
            root.path().join(".editorconfig"),
            "root=true\n[*.txt]\ncharset=latin1\n",
        )
        .unwrap();
        let original = b"r\xe9sum\xe9\r\n";
        std::fs::write(&file, original).unwrap();
        let doc = open_text(&file, None);
        assert_eq!(doc.text.as_str(), "résumé\n");
        assert!(files::load(&file, None).is_err());
        assert!(files::load_for_restore(&file, Encoding::Utf8, files::MAX_EDIT_BYTES).is_err());
        let restored =
            files::load_for_restore(&file, Encoding::Latin1, files::MAX_EDIT_BYTES).unwrap();
        assert_eq!(doc.text.as_str(), restored.text.as_str());
        assert!(files::save(&file, Some(&doc.stamp), "résumé 東京\n", doc.format).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), original);
    }

    #[test]
    fn project_decoder_works_above_the_native_buffer_threshold() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join(".editorconfig"),
            "root=true\n[*.txt]\ncharset=latin1\n[Little.txt]\ncharset=utf-16le\n",
        )
        .unwrap();
        let path = root.path().join("Large.txt");
        let mut bytes = vec![b'a'; 4 << 20];
        bytes.extend_from_slice(b"\xe9\r\n");
        std::fs::write(&path, &bytes).unwrap();
        let data = open_text(&path, None);
        assert!(data.text.ends_with("é\n"));
        assert_eq!(data.format.encoding, Encoding::Latin1);
        assert_eq!(
            files::encode(&data.text, data.format).unwrap().as_ref(),
            bytes
        );
        let path = root.path().join("Little.txt");
        let bytes = b"A\0\r\0\n\0".repeat(720_000);
        std::fs::write(&path, &bytes).unwrap();
        let data = open_text(&path, None);
        assert!(data.text.starts_with("A\nA\n"));
        assert_eq!(data.format.encoding, Encoding::Utf16Le);
        assert!(data.format.utf16_no_bom);
        assert_eq!(
            files::encode(&data.text, data.format).unwrap().as_ref(),
            bytes
        );
    }
}
