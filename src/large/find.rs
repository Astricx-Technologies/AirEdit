//! Bounded Find for paged logs. Save a restart point every STRIDE
//! matches and coarsen the checkpoints on extremely dense logs.
mod long;
use super::{DiskStamp, LINE_LIMIT, changed, checked_file, require_stamp};
use regex::Regex;
use std::{
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    ops::Range,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const WINDOW: u64 = 4096;
const STRIDE: u64 = 1024;
const MAX_POINTS: usize = 1024 * 1024 / size_of::<Checkpoint>();

#[derive(Clone, Copy, Default)]
struct Checkpoint {
    offset: u64,
    first: u64,
    // A nonzero end records an already validated long line. In this
    // case offset points directly at match number first inside it.
    start: u64,
    end: u64,
}

struct Index {
    points: Vec<Checkpoint>,
    stride: u64,
}

impl Index {
    fn push(&mut self, index: u64, point: Checkpoint) {
        if !index.is_multiple_of(self.stride) {
            return;
        }
        if self.points.len() == MAX_POINTS {
            for i in 0..MAX_POINTS / 2 {
                self.points[i] = self.points[2 * i];
            }
            self.points.truncate(MAX_POINTS / 2);
            self.stride *= 2;
        }
        self.points.push(point);
    }
}

#[derive(Clone, Default)]
pub struct Hits {
    pub ranges: Vec<Range<u64>>,
    pub first: u64,
    pub total: u64,
    pub skipped: u64,
    pub unsupported: u64,
    // Ordinal of the first match at or past the original caret, or total
    // if the caret was past the last match.
    anchor: u64,
    index: Option<Arc<Index>>,
}

impl Hits {
    #[cfg(all(feature = "desktop-qa", target_os = "macos"))]
    pub(crate) fn retained_bytes(&self) -> usize {
        self.ranges.capacity() * size_of::<Range<u64>>()
            + self
                .index
                .as_ref()
                .map_or(0, |i| i.points.capacity() * size_of::<Checkpoint>())
    }

    pub fn complete(&self) -> bool {
        self.index.is_some()
    }

    pub fn destination(&self, selected: Option<u64>, delta: i64) -> Option<u64> {
        let n = i128::from(self.total);
        let target = i128::from(selected.unwrap_or(self.anchor)) + i128::from(delta);
        if self.complete() {
            (n != 0).then(|| target.rem_euclid(n) as u64)
        } else {
            (0..n).contains(&target).then_some(target as u64)
        }
    }

    pub fn get(&self, index: u64) -> Option<&Range<u64>> {
        self.ranges
            .get(usize::try_from(index.checked_sub(self.first)?).ok()?)
    }

    /// Only the immutable, bounded checkpoint table crosses to the reader.
    pub fn reader(&self) -> Self {
        Self {
            ranges: Vec::new(),
            first: self.first,
            total: self.total,
            anchor: self.anchor,
            skipped: self.skipped,
            unsupported: self.unsupported,
            index: self.index.clone(),
        }
    }

    pub fn fetch(
        mut self,
        target: u64,
        path: &Path,
        stamp: &DiskStamp,
        regex: &Regex,
        cancel: &AtomicBool,
    ) -> io::Result<Self> {
        let index = self
            .index
            .as_ref()
            .ok_or_else(|| io::Error::other("Search is still running."))?;
        if target >= self.total {
            return Err(io::Error::other("Match outside search results."));
        }
        self.first = target
            .saturating_sub(WINDOW / 2)
            .min(self.total.saturating_sub(WINDOW));
        let end = (self.first + WINDOW).min(self.total);
        let point = index.points[(self.first / index.stride) as usize];
        self.ranges.clear();
        walk(path, stamp, regex, cancel, point, |i, span, _| {
            if i >= self.first {
                self.ranges.push(span);
            }
            i + 1 < end
        })?;
        if self.ranges.len() as u64 != end - self.first {
            return Err(changed());
        }
        Ok(self)
    }
}

/// Keep results around the caret and deliver the first selection immediately.
/// Publish only three bounded snapshots, regardless of file size.
pub fn scan(
    path: &Path,
    stamp: &DiskStamp,
    regex: &Regex,
    cancel: &AtomicBool,
    caret: u64,
    mut preview: impl FnMut(Hits),
) -> io::Result<Hits> {
    let mut index = Index {
        points: Vec::new(),
        stride: STRIDE,
    };
    let mut hits = Hits::default();
    (hits.skipped, hits.unsupported) = walk(
        path,
        stamp,
        regex,
        cancel,
        Checkpoint::default(),
        |i, span, line| {
            index.push(i, line);
            if span.start < caret {
                hits.anchor = i + 1;
                // Keep the immediately preceding results for Shift+Enter.
                if hits.ranges.len() as u64 >= WINDOW / 2 {
                    hits.ranges.drain(..WINDOW as usize / 4);
                    hits.first += WINDOW / 4;
                }
            }
            hits.total = i + 1;
            if hits.ranges.len() < WINDOW as usize {
                hits.ranges.push(span);
                if matches!(hits.total - hits.anchor, 1 | 256 | 2048) {
                    preview(hits.clone());
                }
            }
            true
        },
    )?;
    hits.index = Some(Arc::new(index));
    Ok(hits)
}

// Stamp checks bracket the initial scan and every detached cache fill.
fn walk(
    path: &Path,
    stamp: &DiskStamp,
    regex: &Regex,
    cancel: &AtomicBool,
    point: Checkpoint,
    mut visit: impl FnMut(u64, Range<u64>, Checkpoint) -> bool,
) -> io::Result<(u64, u64)> {
    let mut long = long::Reader::new(path, stamp, regex, cancel);
    let mut ordinal = point.first;
    let mut file = checked_file(path, stamp)?;
    // A long-record checkpoint points to a known matching byte. Resume
    // within the record, then continue with the next full line.
    let mut offset = if point.end != 0 {
        point.end
    } else {
        point.offset
    };
    file.seek(SeekFrom::Start(offset))?;
    let remaining = stamp.len().checked_sub(offset).ok_or_else(changed)?;
    let mut reader = BufReader::with_capacity(128 * 1024, file.take(remaining));
    if point.end != 0 {
        if !long.search(point, &mut ordinal, &mut visit)? {
            if require_stamp(path)? != *stamp {
                return Err(changed());
            }
            return Ok((0, 0));
        }
        if let Some(&byte) = reader.fill_buf()?.first() {
            if !matches!(byte, b'\r' | b'\n') {
                return Err(changed());
            }
            reader.consume(1);
            offset += 1;
            if byte == b'\r' && reader.fill_buf()?.first() == Some(&b'\n') {
                reader.consume(1);
                offset += 1;
            }
        }
    }
    let mut line = Vec::with_capacity(4096);
    let mut skipped = 0;
    let mut unsupported = 0;
    'search: while offset < stamp.len() {
        let start = offset;
        let mut position = start;
        line.clear();
        let mut streaming = false;
        let mut valid = true;
        let end = loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "Search canceled.",
                ));
            }
            let bytes = reader.fill_buf()?;
            if bytes.is_empty() {
                return Err(changed());
            }
            let delimiter = memchr::memchr2(b'\n', b'\r', bytes);
            let count = delimiter.unwrap_or(bytes.len());
            let terminator = bytes.get(count).copied();
            if valid && line.len() + count > LINE_LIMIT {
                if !streaming && start == 0 && line.starts_with(b"\xef\xbb\xbf") {
                    position += 3;
                }
                streaming = true;
                valid = long::drain_valid(&mut line);
            }
            if valid {
                line.extend_from_slice(&bytes[..count]);
            }
            reader.consume(count + usize::from(terminator.is_some()));
            offset += count as u64;
            if let Some(terminator) = terminator {
                let end = offset;
                offset += 1;
                if terminator == b'\r' && reader.fill_buf()?.first() == Some(&b'\n') {
                    reader.consume(1);
                    offset += 1;
                }
                break end;
            }
            if offset == stamp.len() {
                break offset;
            }
        };
        let Ok(text) = std::str::from_utf8(&line) else {
            skipped += 1;
            continue;
        };
        if !valid || text.contains('\0') {
            skipped += 1;
        } else if streaming {
            if !long.supported() {
                skipped += 1;
                unsupported += 1;
                continue;
            }
            let record = Checkpoint {
                offset: position,
                first: ordinal,
                start: position,
                end,
            };
            if !long.search(record, &mut ordinal, &mut visit)? {
                break;
            }
        } else {
            let text = if start == 0 && text.starts_with('\u{feff}') {
                position += 3;
                &text[3..]
            } else {
                text
            };
            let checkpoint = Checkpoint {
                offset: start,
                first: ordinal,
                ..Default::default()
            };
            for hit in regex.find_iter(text) {
                if cancel.load(Ordering::Relaxed) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                let span = position + hit.start() as u64..position + hit.end() as u64;
                if !visit(ordinal, span, checkpoint) {
                    break 'search;
                }
                ordinal += 1;
            }
        }
    }
    if require_stamp(path)? != *stamp {
        return Err(changed());
    }
    Ok((skipped, unsupported))
}

#[cfg(test)]
mod records_test;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn repeated_fills_keep_utf8_bom_crlf_and_line_context() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.log");
        let mut text = "\u{feff}".to_string();
        let mut expected = Vec::new();
        let re = Regex::new(r"^|है|🙂|$").unwrap();
        for i in 0..20_000 {
            let line = if i % 2 == 0 {
                "है\n"
            } else {
                "K है🙂\r\n"
            };
            let offset = text.len() as u64;
            expected.extend(
                re.find_iter(line.trim_end())
                    .map(|h| offset + h.start() as u64..offset + h.end() as u64),
            );
            text.push_str(line);
        }
        fs::write(&path, text).unwrap();
        let stamp = require_stamp(&path).unwrap();
        let stop = AtomicBool::new(false);
        let mut snapshots = Vec::new();
        let anchor = 30_025;
        let hits = scan(
            &path,
            &stamp,
            &re,
            &stop,
            expected[anchor].start,
            |partial| snapshots.push(partial),
        )
        .unwrap();
        assert!(hits.complete());
        assert_eq!(hits.total, expected.len() as u64);
        assert_eq!(hits.destination(None, 0), Some(anchor as u64));
        assert_eq!(hits.destination(None, -1), Some(anchor as u64 - 1));
        assert_eq!(hits.destination(Some(0), -1), Some(hits.total - 1));
        assert_eq!(hits.destination(Some(hits.total - 1), 1), Some(0));
        assert_eq!(snapshots.len(), 3);
        for partial in snapshots {
            assert!(!partial.complete());
            assert_eq!(partial.destination(Some(0), -1), None);
            assert_eq!(partial.destination(Some(partial.total - 1), 1), None);
            assert_eq!(partial.get(anchor as u64), Some(&expected[anchor]));
        }
        for index in [0, 1023, 1024, 19_999, 20_000, hits.total - 1, 38_021, 1] {
            let chunk = hits
                .reader()
                .fetch(index, &path, &stamp, &re, &stop)
                .unwrap();
            assert_eq!(chunk.total, hits.total);
            assert_eq!(chunk.get(index), Some(&expected[index as usize]));
            assert_eq!(chunk.ranges.len(), WINDOW as usize);
            assert_eq!(
                chunk.ranges,
                expected[chunk.first as usize..][..chunk.ranges.len()]
            );
        }
    }

    #[test]
    fn checkpoints_within_a_single_long_line_replay_whole_matches() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("many.log");
        let text = "aab".repeat(50_000);
        fs::write(&path, &text).unwrap();
        let re = Regex::new("aa|b").unwrap();
        let stamp = require_stamp(&path).unwrap();
        let stop = AtomicBool::new(false);
        let hits = scan(&path, &stamp, &re, &stop, stamp.len(), |_| panic!()).unwrap();
        assert_eq!(hits.total, 100_000);
        assert_eq!(hits.destination(None, 0), Some(0));
        assert_eq!(hits.destination(None, -1), Some(99_999));
        for index in [0, 4096, 70_003, 99_999] {
            let chunk = hits
                .reader()
                .fetch(index, &path, &stamp, &re, &stop)
                .unwrap();
            let pos = index / 2 * 3;
            let expected = if index % 2 == 0 {
                pos..pos + 2
            } else {
                pos + 2..pos + 3
            };
            assert_eq!(chunk.get(index), Some(&expected));
        }
    }

    #[test]
    fn dense_checkpoints_coarsen_without_losing_alignment() {
        let mut points = Index {
            points: vec![],
            stride: STRIDE,
        };
        for i in 0..MAX_POINTS as u64 * 3 {
            let first = i * STRIDE;
            points.push(
                first,
                Checkpoint {
                    offset: 3 * first,
                    first,
                    ..Default::default()
                },
            );
        }
        assert_eq!(points.stride, 4 * STRIDE);
        assert!(points.points.capacity() <= MAX_POINTS);
        for (i, point) in points.points.iter().enumerate() {
            assert_eq!(point.first, i as u64 * points.stride);
            assert_eq!(point.offset, 3 * point.first);
        }
    }

    #[test]
    fn cancellation_no_matches_and_stale_files_are_safe() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.log");
        let mut text = vec![b'a'; LINE_LIMIT + 1];
        text.extend_from_slice(b"\r\ninvalid\xff\nbinary\0data\r");
        text.extend_from_slice(&b"found\r\n".repeat(25_000));
        fs::write(&path, &text).unwrap();
        let stamp = require_stamp(&path).unwrap();
        let stop = AtomicBool::new(false);
        let re = Regex::new("found").unwrap();
        let none = scan(
            &path,
            &stamp,
            &Regex::new("absent").unwrap(),
            &stop,
            0,
            |_| panic!(),
        )
        .unwrap();
        assert_eq!(none.destination(None, 1), None);
        assert_eq!(none.skipped, 2);
        let hits = scan(&path, &stamp, &re, &stop, 0, |_| {}).unwrap();
        assert_eq!(hits.total, 25_000);
        let result = scan(&path, &stamp, &re, &stop, 0, |_| {
            stop.store(true, Ordering::Relaxed)
        });
        assert_eq!(result.err().unwrap().kind(), io::ErrorKind::Interrupted);
        assert_eq!(
            hits.reader()
                .fetch(21_000, &path, &stamp, &re, &stop)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::Interrupted
        );
        stop.store(false, Ordering::Relaxed);
        fs::write(&path, "changed").unwrap();
        assert!(
            hits.reader()
                .fetch(21_000, &path, &stamp, &re, &stop)
                .is_err()
        );
        assert!(scan(&path, &stamp, &re, &stop, 0, |_| panic!()).is_err());
    }
}
