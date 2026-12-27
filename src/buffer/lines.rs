//! Byte offsets in a borrowed FLTK gap buffer. Its line_start and line_end
//! decode one Unicode scalar per step. A minified line can have millions.
//! Keep the toolkit path for short distances and scan bounded blocks for LF.
use fltk_sys::text::*;
use std::{
    ffi::{CStr, c_char},
    ops::Range,
    ptr::NonNull,
};

const BLOCK: i32 = 64 * 1024;
const NEAR: i32 = 256;

struct Chunk(NonNull<c_char>);
impl Chunk {
    fn bytes(&self) -> &[u8] {
        // text_range allocates a NUL-terminated copy. Buffer input excludes NUL.
        unsafe { CStr::from_ptr(self.0.as_ptr()).to_bytes() }
    }
}
impl Drop for Chunk {
    fn drop(&mut self) {
        unsafe { libc::free(self.0.as_ptr().cast()) }
    }
}

impl super::Buffer {
    // Snapshot assembly never dispatches events or exposes native bytes
    // to a callback. The caller rechecks the revision on every UI turn.
    pub(crate) fn append_comparison(
        &self,
        bytes: i32,
        snapshot: &mut crate::workbench::CompareSource,
        previous: Option<&crate::workbench::CompareSource>,
        peer: &crate::workbench::CompareSource,
    ) -> Result<(), &'static str> {
        let from = i32::try_from(snapshot.len()).map_err(|_| "Unexpected comparison offset.")?;
        let lines = Lines::new(&self.native);
        let through = lines.align(from.saturating_add(bytes));
        if through <= from {
            return Err("Unexpected end of the document.");
        }
        let len = (through - from) as usize;
        // FLTK address(pos) skips its single gap. Test both endpoints
        // inside the range, including when the gap is at its end.
        // SAFETY: from and through-1 are valid offsets into the same live
        // allocation. No editor edit or yield can occur during this call.
        let (first, last) = unsafe {
            (
                Fl_Text_Buffer_address(self.native.as_ptr(), from),
                Fl_Text_Buffer_address(self.native.as_ptr(), through - 1),
            )
        };
        let chunk;
        let block = if !first.is_null() && first.wrapping_add(len - 1) == last {
            // SAFETY: matching addresses prove there is no intervening gap.
            // The borrowed span is validated and copied before returning.
            unsafe { std::slice::from_raw_parts(first.cast::<u8>(), len) }
        } else {
            chunk = lines.chunk(from, through);
            chunk.bytes()
        };
        if block.len() != len {
            return Err("Could not read the complete document.");
        }
        let text = std::str::from_utf8(block).map_err(|_| "Invalid UTF-8 in the document.")?;
        snapshot.append(text, lines.len as usize, previous, peer)
    }

    /// Literal cursor selection is synchronous. Read bounded windows and stop
    /// immediately once enough matches are selected. Read ahead by one needle
    /// so a split UTF-8 match is counted once, including self-overlapping text.
    pub(crate) fn occurrences(
        &self,
        span: Range<i32>,
        needle: &str,
        limit: usize,
        include: impl Fn(&Range<i32>) -> bool,
    ) -> Vec<Range<i32>> {
        let mut result = Vec::new();
        if needle.is_empty() || limit == 0 {
            return result;
        }
        let lines = Lines::new(&self.native);
        let mut start = lines.align(span.start);
        let end = lines.align(span.end);
        let size = needle.len() as i32;
        let finder = memchr::memmem::Finder::new(needle);
        while end - start >= size {
            let boundary = lines.align(end.min(start + 4 * BLOCK));
            let through = lines.align(end.min(boundary + size));
            let chunk = lines.chunk(start, through);
            let mut next = boundary;
            for offset in finder.find_iter(chunk.bytes()) {
                let at = start + offset as i32;
                if at >= boundary {
                    break;
                }
                let found = at..at + size;
                next = next.max(found.end);
                if include(&found) {
                    result.push(found);
                    if result.len() == limit {
                        return result;
                    }
                }
            }
            start = next;
        }
        result
    }
}

/// Cumulative LF counts at UTF-8 boundaries about 64 KiB apart. Grow
/// only when a jump crosses a block. No text or per-line storage is kept.
#[derive(Default)]
pub(super) struct Index(Vec<(i32, i32)>);

impl Index {
    pub(super) fn invalidate_from(&mut self, position: i32) {
        let valid = self.0.partition_point(|&(end, _)| end <= position);
        self.0.truncate(valid);
    }

    fn preceding(&self, predicate: impl Fn(&(i32, i32)) -> bool) -> (i32, i32) {
        let count = self.0.partition_point(predicate);
        self.0[..count].last().copied().unwrap_or_default()
    }

    fn remember(&mut self, start: i32, end: i32, count: i32) {
        if end - start >= BLOCK - 3 && self.0.last().map_or(0, |point| point.0) == start {
            self.0.push((end, count));
        }
    }
}

pub(super) struct Lines<'a> {
    native: &'a NonNull<Fl_Text_Buffer>,
    len: i32,
}

impl<'a> Lines<'a> {
    // The caller keeps the buffer attached and unchanged for this read.
    pub(super) fn new(native: &'a NonNull<Fl_Text_Buffer>) -> Self {
        Self {
            native,
            len: unsafe { Fl_Text_Buffer_length(native.as_ptr()) },
        }
    }

    fn align(&self, at: i32) -> i32 {
        unsafe { Fl_Text_Buffer_utf8_align(self.native.as_ptr(), at.clamp(0, self.len)) }
    }

    fn chunk(&self, start: i32, end: i32) -> Chunk {
        debug_assert!(0 <= start && start <= end && end <= self.len);
        Chunk(
            NonNull::new(unsafe { Fl_Text_Buffer_text_range(self.native.as_ptr(), start, end) })
                .expect("text range"),
        )
    }

    fn near_break(&self, start: i32, end: i32) -> bool {
        unsafe { Fl_Text_Buffer_count_lines(self.native.as_ptr(), start, end) > 0 }
    }

    pub(super) fn breaks(&self, mut start: i32, end: i32) -> i32 {
        debug_assert!(0 <= start && start <= end && end <= self.len);
        if end - start <= NEAR {
            return unsafe { Fl_Text_Buffer_count_lines(self.native.as_ptr(), start, end) };
        }
        // Seeking across megabytes by decoding one scalar per step stalls
        // the status bar. LF is a single UTF-8 byte, regardless of script.
        let mut count = 0;
        while start < end {
            let next = if end - start <= BLOCK {
                end
            } else {
                self.align(start + BLOCK)
            };
            let chunk = self.chunk(start, next);
            count += memchr::memchr_iter(b'\n', chunk.bytes()).count() as i32;
            start = next;
        }
        count
    }

    pub(super) fn row(&self, index: &mut Index, anchor: (i32, i32), position: i32) -> i32 {
        let (offset, line) = anchor;
        if position.abs_diff(offset) <= BLOCK as u32 {
            return if offset <= position {
                line + self.breaks(offset, position)
            } else {
                line - self.breaks(position, offset)
            };
        }
        let (mut start, mut count) = index.preceding(|&(end, _)| end <= position);
        while start < position {
            let end = self.align(start.saturating_add(BLOCK).min(position));
            count += self.breaks(start, end);
            index.remember(start, end, count);
            start = end;
        }
        count
    }

    pub(super) fn start(&self, pos: i32) -> i32 {
        let mut end = self.align(pos);
        if end <= NEAR || self.near_break(self.align(end - NEAR), end) {
            return unsafe { Fl_Text_Buffer_line_start(self.native.as_ptr(), end) };
        }
        while end > 0 {
            let start = self.align(end - BLOCK);
            if let Some(i) = memchr::memrchr(b'\n', self.chunk(start, end).bytes()) {
                return start + i as i32 + 1;
            }
            end = start;
        }
        0
    }

    pub(super) fn end(&self, pos: i32) -> i32 {
        let mut start = self.align(pos);
        if self.len - start <= NEAR || self.near_break(start, self.align(start + NEAR)) {
            return unsafe { Fl_Text_Buffer_line_end(self.native.as_ptr(), start) };
        }
        while start < self.len {
            let end = self.align(start.saturating_add(BLOCK));
            if let Some(i) = memchr::memchr(b'\n', self.chunk(start, end).bytes()) {
                return start + i as i32;
            }
            start = end;
        }
        self.len
    }

    pub(super) fn column(&self, mut start: i32, position: i32) -> usize {
        let mut column = 1;
        while start < position {
            let end = self.align(start.saturating_add(BLOCK).min(position));
            column += String::from_utf8_lossy(self.chunk(start, end).bytes())
                .chars()
                .count();
            start = end;
        }
        column
    }

    // One-based scalar column, matching the status bar. Never allocate an
    // entire long line to locate a caret, or continue through its newline.
    pub(super) fn at_column(&self, mut start: i32, column: usize) -> i32 {
        let mut skip = column.saturating_sub(1);
        while skip != 0 && start < self.len {
            // A short jump only needs at most four bytes per remaining scalar.
            let read = skip.min(BLOCK as usize / 4) as i32 * 4;
            let end = self.align(start.saturating_add(read));
            let bytes = self.chunk(start, end);
            let line = bytes.bytes();
            let stop = memchr::memchr(b'\n', line).unwrap_or(line.len());
            let text = String::from_utf8_lossy(&line[..stop]);
            if text.is_ascii() {
                if skip <= stop {
                    return start + skip as i32;
                }
                skip -= stop;
            } else {
                for (offset, _) in text.char_indices() {
                    if skip == 0 {
                        return start + offset as i32;
                    }
                    skip -= 1;
                }
            }
            if stop < line.len() {
                return start + stop as i32;
            }
            start = end;
        }
        start
    }

    pub(super) fn at_index(&self, index: &mut Index, row: i32) -> i32 {
        if row <= 0 {
            return 0;
        }
        // A checkpoint on the requested line may be in the middle of it.
        let (mut start, previous) = index.preceding(|&(_, line)| line < row);
        let mut remaining = row - previous;
        while start < self.len {
            let end = self.align(start.saturating_add(BLOCK));
            let chunk = self.chunk(start, end);
            let count = memchr::memchr_iter(b'\n', chunk.bytes()).count() as i32;
            if remaining <= count {
                let offset = memchr::memchr_iter(b'\n', chunk.bytes())
                    .nth((remaining - 1) as usize)
                    .unwrap();
                return start + offset as i32 + 1;
            }
            remaining -= count;
            index.remember(start, end, row - remaining);
            start = end;
        }
        self.len
    }
}
