//! Search valid, long records without materializing the line. The first pass
//! validates through the delimiter, so even previews exclude a corrupt tail.
use super::{Checkpoint, DiskStamp, LINE_LIMIT, changed, checked_file};
use regex::Regex;
use std::{
    cell::OnceCell,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    ops::Range,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const STEP: u64 = 128 * 1024;

// The Regex API does not expose builder flags. Include the maximum for
// both case settings used by Find, including Unicode simple case folding.
// Never approximate an unbounded match by clipping it to a window.
fn max_width(regex: &Regex) -> Option<u64> {
    let width = |fold| {
        regex_syntax::ParserBuilder::new()
            .multi_line(true)
            .case_insensitive(fold)
            .build()
            .parse(regex.as_str())
            .ok()?
            .properties()
            .maximum_len()
    };
    let bound = width(false)?.max(width(true)?);
    (bound <= LINE_LIMIT).then_some(bound as u64)
}

fn prefix(bytes: &[u8]) -> Option<&str> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text),
        Err(error) if error.error_len().is_none() => {
            std::str::from_utf8(&bytes[..error.valid_up_to()]).ok()
        }
        Err(_) => None,
    }
}

/// Keep up to three incomplete bytes for the next validation block.
pub(super) fn drain_valid(block: &mut Vec<u8>) -> bool {
    let Some(text) = prefix(block) else {
        return false;
    };
    if text.contains('\0') {
        return false;
    }
    let n = text.len();
    block.copy_within(n.., 0);
    block.truncate(block.len() - n);
    true
}

pub(super) struct Reader<'a> {
    path: &'a Path,
    stamp: &'a DiskStamp,
    regex: &'a Regex,
    cancel: &'a AtomicBool,
    width: OnceCell<Option<u64>>,
    file: Option<File>,
    buffer: Vec<u8>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(
        path: &'a Path,
        stamp: &'a DiskStamp,
        regex: &'a Regex,
        cancel: &'a AtomicBool,
    ) -> Self {
        Self {
            path,
            stamp,
            regex,
            cancel,
            width: OnceCell::new(),
            file: None,
            buffer: Vec::new(),
        }
    }

    pub(super) fn supported(&self) -> bool {
        self.width.get_or_init(|| max_width(self.regex)).is_some()
    }

    /// A refill can resume at an already verified match start, with the same
    /// context as the initial scan. Each window owns starts up to its cutoff.
    pub(super) fn search(
        &mut self,
        record: Checkpoint,
        ordinal: &mut u64,
        visit: &mut impl FnMut(u64, Range<u64>, Checkpoint) -> bool,
    ) -> io::Result<bool> {
        let width = self
            .width
            .get_or_init(|| max_width(self.regex))
            .ok_or_else(changed)?;
        if self.file.is_none() {
            self.file = Some(checked_file(self.path, self.stamp)?);
        }
        let file = self.file.as_mut().unwrap();
        let mut cursor = record.offset;
        let mut last_end = None;
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            // Preserve the actual neighbouring scalars for anchors and word
            // boundaries. Only the final window can own an empty hit at EOF.
            let start = cursor.saturating_sub(4).max(record.start);
            let cutoff = cursor.saturating_add(STEP).min(record.end);
            let end = cutoff.saturating_add(width + 4).min(record.end);
            file.seek(SeekFrom::Start(start))?;
            self.buffer.resize((end - start) as usize, 0);
            file.read_exact(&mut self.buffer)?;
            let skip = self
                .buffer
                .iter()
                .take_while(|&&b| b & 0xc0 == 0x80)
                .count();
            let base = start + skip as u64;
            let text = prefix(&self.buffer[skip..]).ok_or_else(changed)?;
            if base > cursor
                || base + (text.len() as u64) < cutoff
                || memchr::memchr3(0, b'\r', b'\n', text.as_bytes()).is_some()
            {
                return Err(changed());
            }
            let mut from = (cursor - base) as usize;
            if !text.is_char_boundary(from) {
                return Err(changed());
            }
            let final_part = cutoff == record.end;
            while let Some(hit) = self.regex.find_at(text, from) {
                let span = base + hit.start() as u64..base + hit.end() as u64;
                if !final_part && span.start >= cutoff {
                    break;
                }
                if self.cancel.load(Ordering::Relaxed) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                // As in Regex::find_iter, skip an empty match immediately
                // after a non-empty one, and advance one scalar on empty hits.
                if !hit.is_empty() || last_end != Some(span.start) {
                    let checkpoint = Checkpoint {
                        offset: span.start,
                        first: *ordinal,
                        ..record
                    };
                    last_end = Some(span.end);
                    if !visit(*ordinal, span, checkpoint) {
                        return Ok(false);
                    }
                    *ordinal += 1;
                }
                from = hit.end();
                if hit.is_empty() {
                    let Some(next) = text[from..].chars().next() else {
                        break;
                    };
                    from += next.len_utf8();
                }
            }
            if final_part {
                return Ok(true);
            }
            // Never restart inside a match spanning the nominal cutoff.
            from = from.max((cutoff - base) as usize);
            while !text.is_char_boundary(from) {
                from += 1;
            }
            cursor = base + from as u64;
        }
    }
}
