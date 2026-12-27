//! Read the toolkit's gap buffer without allocating a second full-size copy.
//! No references to native storage escape this module.
use super::{Buffer, Fl_Text_Buffer_address, Range};

impl Buffer {
    /// Exact byte comparison, including embedded line breaks. A stale range
    /// must fail even when clamping it would return the expected text.
    pub(crate) fn matches_range(&self, range: Range<i32>, expected: &str) -> bool {
        if range.start < 0
            || range.end > self.len()
            || range.start > range.end
            || range.len() != expected.len()
        {
            return false;
        }
        if range.is_empty() {
            return range.start == self.len() || self.align(range.start) == range.start;
        }
        // SAFETY: Only byte comparisons follow, with no edit or event dispatch.
        let (head, tail) = unsafe { self.parts(range) };
        let (left, right) = expected.as_bytes().split_at(head.len());
        head == left && tail == right
    }

    pub(crate) fn matches_text(&self, expected: &str) -> bool {
        self.matches_range(0..self.len(), expected)
    }

    pub fn text(&self) -> String {
        // SAFETY: Both parts are copied locally before control can return to FLTK.
        let (head, tail) = unsafe { self.parts(0..self.len()) };
        if tail.is_empty() {
            return String::from_utf8_lossy(head).into_owned();
        }
        let mut bytes = Vec::with_capacity(head.len() + tail.len());
        bytes.extend_from_slice(head);
        bytes.extend_from_slice(tail);
        String::from_utf8(bytes)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
    }

    /// # Safety
    /// The range must be in bounds. Do not edit, call user code or yield to
    /// the toolkit while either slice is live. Even a shared Buffer reference
    /// can move the native gap via interior mutability.
    unsafe fn parts(&self, range: Range<i32>) -> (&[u8], &[u8]) {
        if range.is_empty() {
            return (&[], &[]);
        }
        let address = |offset: usize| {
            // SAFETY: address accepts byte offsets, including UTF-8 continuation
            // bytes. Only offsets strictly inside the nonempty range are queried.
            unsafe {
                Fl_Text_Buffer_address(self.native.as_ptr(), range.start + offset as i32)
                    .cast::<u8>()
            }
        };
        let len = range.len();
        let first = address(0);
        let boundary = contiguous_prefix(len, |i| first.wrapping_add(i) == address(i));
        // SAFETY: FLTK has one gap. Positions before boundary are contiguous
        // from first. If a gap was crossed the remainder starts at its far
        // edge. Never include uninitialized gap bytes or request address(len).
        unsafe {
            let tail = if boundary == len {
                &[]
            } else {
                std::slice::from_raw_parts(address(boundary), len - boundary)
            };
            (std::slice::from_raw_parts(first, boundary), tail)
        }
    }
}

// Most reads are contiguous. A gap inside the range creates a single
// transition from adjacent to displaced addresses, even after a large paste.
fn contiguous_prefix(len: usize, adjacent: impl Fn(usize) -> bool) -> usize {
    if len <= 1 || adjacent(len - 1) {
        return len;
    }
    let (mut lo, mut hi) = (0, len - 1);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if adjacent(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

#[test]
fn only_probe_valid_offsets_and_never_include_the_gap() {
    for len in (0usize..=131).chain([1023, 1024, 1025, 65537, 128 << 20]) {
        let gaps = [1, 2, len / 3, len / 2, len.saturating_sub(1), len];
        for gap in gaps
            .into_iter()
            .filter(|&p| p <= len && (len == 0 || p > 0))
        {
            assert_eq!(
                contiguous_prefix(len, |at| {
                    assert!(at < len);
                    at < gap
                }),
                gap
            );
        }
    }
}
