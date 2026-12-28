//! Own the future edit buffer while the file worker reads and validates it.
//! A stale load or any error drops the allocation without touching FLTK.
use super::*;
use fltk_sys::text::Fl_Text_Buffer;
use std::ptr::NonNull;

unsafe extern "C" {
    fn airedit_allocate_text(capacity: i32) -> *mut u8;
    fn airedit_resize_text(data: *mut u8, capacity: i32) -> *mut u8;
    fn airedit_release_text(data: *mut u8);
    fn airedit_adopt_text(dst: *mut Fl_Text_Buffer, data: *mut u8, len: i32, capacity: i32)
    -> bool;
}

// The widget expects a trailing 1 KiB edit gap even at the size limit.
const GAP: i32 = 1024;
const GROWTH: i32 = 8 << 20;

struct Allocation(NonNull<u8>);

// SAFETY: unique ownership of plain bytes, no widget or thread-local state.
// Allocation and free use the same native allocator on every platform.
unsafe impl Send for Allocation {}
// SAFETY: only immutable UTF-8 slices can be shared after construction.
// Installing or freeing the bytes consumes the sole owner.
unsafe impl Sync for Allocation {}

impl Allocation {
    fn new(capacity: i32) -> io::Result<Self> {
        // SAFETY: capacity is a positive byte count with room for the edit gap.
        NonNull::new(unsafe { airedit_allocate_text(capacity) })
            .map(Self)
            .ok_or_else(|| io::Error::from(io::ErrorKind::OutOfMemory))
    }

    fn resize(&mut self, capacity: i32) -> io::Result<()> {
        // SAFETY: same native allocator, no live slices, positive size.
        // Failure leaves the previous allocation owned by self.
        let ptr = unsafe { airedit_resize_text(self.0.as_ptr(), capacity) };
        self.0 = NonNull::new(ptr).ok_or_else(|| io::Error::from(io::ErrorKind::OutOfMemory))?;
        Ok(())
    }
}

impl Drop for Allocation {
    fn drop(&mut self) {
        unsafe { airedit_release_text(self.0.as_ptr()) }
    }
}

pub(crate) struct Prepared {
    storage: Allocation,
    capacity: i32,
    len: i32,
    breaks: i32,
}

impl Prepared {
    pub(super) fn draft() -> io::Result<Self> {
        Self::empty(GROWTH + GAP)
    }

    pub(super) fn copied(text: &str) -> io::Result<Self> {
        let capacity = i32::try_from(text.len())
            .ok()
            .and_then(|n| n.checked_add(GAP))
            .ok_or_else(|| invalid("Decoded text is too large."))?;
        let mut buffer = Self::empty(capacity)?;
        buffer.append(text)?;
        Ok(buffer)
    }

    fn empty(capacity: i32) -> io::Result<Self> {
        Ok(Self {
            storage: Allocation::new(capacity)?,
            capacity,
            len: 0,
            breaks: 0,
        })
    }

    pub(super) fn append(&mut self, part: &str) -> io::Result<()> {
        // Keep the allocation arithmetic safe even if the checkpoint limit changes.
        let len = i32::try_from(part.len())
            .ok()
            .and_then(|added| self.len.checked_add(added))
            .filter(|len| *len <= i32::MAX - GAP - GROWTH)
            .ok_or_else(|| invalid("This recovery draft is too large."))?;
        if len + GAP > self.capacity {
            let capacity = len + GROWTH + GAP;
            self.storage.resize(capacity)?;
            self.capacity = capacity;
        }
        // SAFETY: the new suffix fits and cannot overlap part. No reference to
        // uninitialized spare bytes is formed, and the prefix remains UTF-8.
        unsafe {
            self.storage
                .0
                .as_ptr()
                .add(self.len as usize)
                .copy_from_nonoverlapping(part.as_ptr(), part.len());
        }
        self.len = len;
        self.breaks += crate::buffer::line_breaks(part.as_bytes()) as i32;
        Ok(())
    }

    pub(super) fn trim(&mut self) {
        let capacity = self.len + GAP;
        if self.capacity - capacity > 512 * 1024 && self.storage.resize(capacity).is_ok() {
            self.capacity = capacity;
        }
    }

    pub(super) fn read(
        file: &mut impl Read,
        size: usize,
        decoder: Decoder,
        offset: usize,
    ) -> io::Result<(Text, Format, i32)> {
        if size as u64 > MAX_EDIT_BYTES {
            return Err(invalid("Decoded text exceeds the 128 MiB editor limit."));
        }
        let capacity = i32::try_from(size + GAP as usize).expect("bounded by MAX_EDIT_BYTES");
        let storage = Allocation::new(capacity)?;
        // calloc initialized the entire region. Only the prefix is file data.
        let input = unsafe { std::slice::from_raw_parts_mut(storage.0.as_ptr(), size) };
        if let Err(error) = file.read_exact(input) {
            return Err(if error.kind() == io::ErrorKind::UnexpectedEof {
                changed_while_opening()
            } else {
                error
            });
        }
        if file.read(&mut [0; 1])? != 0 {
            return Err(changed_while_opening());
        }
        let encoding = decoder.select(input);
        if encoding == Encoding::Latin1 {
            return decode_latin1(input, offset)
                .map(|(s, format, pos)| (Text::Plain(s), format, pos));
        }
        if !matches!(encoding, Encoding::Utf8 | Encoding::Utf8Bom) {
            return decode_utf16(input, encoding, offset)
                .map(|(s, format, pos)| (Text::Plain(s), format, pos));
        }
        let bom = bom_bytes(input, encoding);
        let offset = offset.saturating_sub(bom);
        if bom != 0 {
            input.copy_within(bom.., 0);
        }
        let bytes = &mut input[..size - bom];
        let text = std::str::from_utf8(bytes)
            .map_err(|_| invalid("This file is not UTF-8. Choose Open with Encoding."))?;
        check_text(text)?;
        let (len, line_ending, mixed, pos, breaks) = if text.contains('\r') {
            normalize_bytes(bytes, offset, |_| {})
        } else {
            (
                text.len(),
                LineEnding::Lf,
                false,
                offset.min(text.len()) as i32,
                crate::buffer::line_breaks(bytes) as i32,
            )
        };
        let value = Self {
            storage,
            capacity,
            len: len as i32,
            breaks,
        };
        Ok((
            Text::Prepared(value),
            Format {
                encoding,
                line_ending,
                mixed,
                ..Format::default()
            },
            pos,
        ))
    }

    pub(crate) fn as_str(&self) -> &str {
        // SAFETY: read validates UTF-8 and append accepts only UTF-8 slices.
        // Normalization only substitutes or removes ASCII line endings.
        unsafe {
            let bytes = std::slice::from_raw_parts(self.storage.0.as_ptr(), self.len as usize);
            std::str::from_utf8_unchecked(bytes)
        }
    }

    /// # Safety
    /// The destination must be a valid, newly constructed, empty and
    /// unattached FLTK buffer on the event thread.
    pub(crate) unsafe fn install(self, dst: NonNull<Fl_Text_Buffer>) -> Result<i32, Self> {
        let accepted = unsafe {
            airedit_adopt_text(
                dst.as_ptr(),
                self.storage.0.as_ptr(),
                self.len,
                self.capacity,
            )
        };
        if !accepted {
            return Err(self);
        }
        // The native destructor now owns this allocation.
        std::mem::forget(self.storage);
        Ok(self.breaks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_input_has_the_same_encoding_caret_and_bytes_as_normal_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.txt");
        let mut source = "\u{feff}नमस्ते\r\n東京\nmixed\rfour\r\n".to_string();
        let offset = source.len();
        source.push_str(&"x".repeat(4 << 20));
        source.push_str("\r\nlast");
        fs::write(&path, &source).unwrap();
        for encoding in [None, Some(Encoding::Utf8), Some(Encoding::Utf8Bom)] {
            let (opened, caret) = load_at(&path, encoding, offset).unwrap();
            let (expected, format, pos) =
                decode_at(source.as_bytes().to_vec(), encoding, offset).unwrap();
            let Text::Prepared(text) = opened.text else {
                panic!("missing prepared text")
            };
            assert_eq!(text.as_str(), expected);
            assert_eq!(text.breaks, 5);
            assert_eq!(caret, pos);
            assert_eq!(opened.format, format);
            assert!(format.mixed);
        }
    }

    #[test]
    fn utf16_detected_on_large_input_reuses_the_read_buffer_for_decoding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large-utf16");
        for pair in [b"\xff\xfeA\0", b"\xfe\xff\0A"] {
            let mut raw = pair[..2].to_vec();
            raw.extend_from_slice(&pair[2..].repeat(PREPARE_AT as usize / 2));
            fs::write(&path, &raw).unwrap();
            let file = load(&path, None).unwrap().with_original();
            assert_eq!(file.format.bom(), &pair[..2]);
            assert_eq!(file.text.as_str(), "A".repeat(PREPARE_AT as usize / 2));
            assert!(matches!(file.text, Text::Prepared(_)));
            raw.pop();
            fs::write(&path, &raw).unwrap();
            assert!(load(&path, None).is_err());
        }
    }

    #[test]
    fn changing_lengths_bad_text_and_abandoned_imports_never_reach_the_editor() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture");
        fs::write(&path, b"one\ntwo\n").unwrap();
        for size in [7, 9] {
            let mut file = File::open(&path).unwrap();
            let err = Prepared::read(&mut file, size, Decoder::default(), 0)
                .err()
                .unwrap();
            assert_eq!(err.to_string(), changed_while_opening().to_string());
        }
        for data in [
            b"bad\0".as_slice(),
            b"bad\xff",
            b"\xef\xbb\xbf\xce",
            b"\xff\xfeZ",
        ] {
            fs::write(&path, data).unwrap();
            assert!(
                Prepared::read(
                    &mut File::open(&path).unwrap(),
                    data.len(),
                    Decoder::default(),
                    0
                )
                .is_err()
            );
        }
        // UTF-16 detected after opening must use the existing transcoder.
        fs::write(&path, b"\xff\xfeZ\0").unwrap();
        let (decoded, format, _) =
            Prepared::read(&mut File::open(&path).unwrap(), 4, Decoder::default(), 0).unwrap();
        assert_eq!(format.encoding, Encoding::Utf16Le);
        assert_eq!(decoded.as_str(), "Z");
    }
}
