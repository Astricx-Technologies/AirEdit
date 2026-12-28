use encoding_rs::{SHIFT_JIS, WINDOWS_1252};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    fs::{self, File, Metadata},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};
use tempfile::NamedTempFile;

mod revision;

pub const MAX_EDIT_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Windows1252,
    Latin1,
    ShiftJis,
}

impl Encoding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Windows1252 => "Windows-1252",
            Self::Latin1 => "Latin-1 (ISO-8859-1)",
            Self::ShiftJis => "Shift JIS",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
    Cr,
}

impl LineEnding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
            Self::Cr => "CR",
        }
    }

    fn value(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Format {
    pub encoding: Encoding,
    pub line_ending: LineEnding,
    pub mixed: bool,
    // Older sessions and new conversions write the usual UTF-16 signature.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub utf16_no_bom: bool,
}

impl Format {
    pub(crate) fn encoding_label(self) -> &'static str {
        match self.encoding {
            Encoding::Utf16Le if self.utf16_no_bom => "UTF-16 LE · no BOM",
            Encoding::Utf16Be if self.utf16_no_bom => "UTF-16 BE · no BOM",
            Encoding::Latin1 => "Latin-1",
            other => other.label(),
        }
    }

    fn bom(self) -> &'static [u8] {
        match self.encoding {
            Encoding::Utf8Bom => b"\xef\xbb\xbf",
            Encoding::Utf16Le if !self.utf16_no_bom => b"\xff\xfe",
            Encoding::Utf16Be if !self.utf16_no_bom => b"\xfe\xff",
            _ => b"",
        }
    }

    pub(crate) fn set_encoding(&mut self, encoding: Encoding) {
        if self.encoding != encoding {
            self.encoding = encoding;
            self.utf16_no_bom = false;
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DiskStamp {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<[u8; 32]>,
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64),
}

impl DiskStamp {
    pub(crate) fn from_metadata(metadata: &Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;

        Self {
            content: None,
            len: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            identity: (metadata.dev(), metadata.ino()),
        }
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn read(path: &Path) -> io::Result<Option<Self>> {
        Self::read_metadata(path).map(|metadata| metadata.as_ref().map(Self::from_metadata))
    }

    pub(crate) fn read_metadata(path: &Path) -> io::Result<Option<Metadata>> {
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_file() => Ok(Some(metadata)),
            Ok(_) => Err(invalid("The path is not a regular file.")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

#[cfg(indexed_binding)]
mod prepared;

#[derive(Deserialize)]
#[serde(from = "String")]
pub(crate) enum Text {
    Plain(String),
    #[cfg(indexed_binding)]
    Prepared(prepared::Prepared),
}

impl Default for Text {
    fn default() -> Self {
        Self::Plain(String::new())
    }
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        Self::Plain(text)
    }
}

impl Serialize for Text {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

const PREPARE_AT: u64 = 4 * 1024 * 1024;
// Session reads are destined for live tabs. Adopt their UTF-8 allocations
// earlier than general reads, where callers may need an owned String.
// At this threshold even a full session of smaller UTF-8 files fits the
// preload copy budget. Native buffers include their line count at attach.
pub(crate) const RESTORE_PREPARE_AT: u64 = 128 * 1024;
// A decoder has already materialized a String. Hand it to disk review and
// prepare its native copy on the worker even for medium-sized files.
pub(crate) const TRANSCODE_PREPARE_AT: u64 = 512 * 1024;

impl Text {
    /// A recovery checkpoint already holds editor text. Do not strip its BOM,
    /// transcode, or normalize line endings as for an external file.
    pub(crate) fn append_draft(&mut self, chunk: String) -> io::Result<()> {
        #[cfg(indexed_binding)]
        if let Self::Plain(text) = self
            && (text.len() + chunk.len()) as u64 >= PREPARE_AT
        {
            let mut buffer = prepared::Prepared::draft()?;
            buffer.append(text)?;
            *self = Self::Prepared(buffer);
        }
        match self {
            Self::Plain(text) if text.is_empty() => *text = chunk,
            Self::Plain(text) => text.push_str(&chunk),
            #[cfg(indexed_binding)]
            Self::Prepared(buffer) => return buffer.append(&chunk),
        }
        Ok(())
    }

    pub(crate) fn finish_draft(&mut self) {
        match self {
            Self::Plain(text) => {
                if text.capacity() - text.len() > 512 * 1024 {
                    text.shrink_to(text.len() + 1);
                }
            }
            #[cfg(indexed_binding)]
            Self::Prepared(buffer) => buffer.trim(),
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        self
    }

    pub(crate) fn into_string(self) -> String {
        match self {
            Self::Plain(text) => text,
            #[cfg(indexed_binding)]
            Self::Prepared(bytes) => bytes.as_str().to_owned(),
        }
    }
}

impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        match self {
            Self::Plain(text) => text,
            #[cfg(indexed_binding)]
            Self::Prepared(bytes) => bytes.as_str(),
        }
    }
}

pub struct Loaded {
    pub(crate) original: Option<crate::document::saved::Saved>,
    pub indent: crate::indent::Indent,
    pub path: PathBuf,
    pub text: Text,
    pub format: Format,
    pub stamp: DiskStamp,
}

impl Loaded {
    // Charge and copy on the opening worker before the editor adopts the
    // file allocation. Reads for Find, history and disk review skip this.
    pub(crate) fn with_original(mut self) -> Self {
        #[cfg(indexed_binding)]
        if !matches!(self.format.encoding, Encoding::Utf8 | Encoding::Utf8Bom)
            && let Text::Plain(text) = &mut self.text
            && text.len() as u64 >= TRANSCODE_PREPARE_AT
            && let Ok(buffer) = prepared::Prepared::copied(text)
        {
            self.original = crate::document::saved::Saved::from_string(std::mem::take(text));
            self.text = Text::Prepared(buffer);
            return self;
        }
        self.original = crate::document::saved::Saved::capture(&self.text);
        self
    }
}

enum ReadMode {
    Snapshot,
    Editing,
    Restore,
}

pub fn load_for_editing(path: &Path, encoding: Option<Encoding>, limit: u64) -> io::Result<Loaded> {
    read_with_position(path, encoding, limit, 0, ReadMode::Editing).map(|(file, _)| file)
}

pub fn load(path: &Path, encoding: Option<Encoding>) -> io::Result<Loaded> {
    load_limited(path, encoding, MAX_EDIT_BYTES)
}

pub fn load_limited(path: &Path, encoding: Option<Encoding>, limit: u64) -> io::Result<Loaded> {
    read_with_position(path, encoding, limit, 0, ReadMode::Snapshot).map(|(file, _)| file)
}

pub(crate) fn load_for_restore(path: &Path, encoding: Encoding, size: u64) -> io::Result<Loaded> {
    read_with_position(path, Some(encoding), size, 0, ReadMode::Restore).map(|(file, _)| file)
}

/// Convert a paged UTF-8 file's byte position to a normalized editor position
/// before dropping the original CRLF sequences.
pub fn load_at(
    path: &Path,
    encoding: Option<Encoding>,
    offset: usize,
) -> io::Result<(Loaded, i32)> {
    read_with_position(path, encoding, MAX_EDIT_BYTES, offset, ReadMode::Editing)
}

fn read_with_position(
    path: &Path,
    encoding: Option<Encoding>,
    limit: u64,
    offset: usize,
    mode: ReadMode,
) -> io::Result<(Loaded, i32)> {
    let path = path.canonicalize()?;
    if !fs::metadata(&path)?.is_file() {
        return Err(invalid("Choose a regular text file."));
    }
    let file = File::open(&path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(invalid("Choose a regular text file."));
    }
    if metadata.len() > limit {
        return Err(invalid(&format!(
            "This operation is limited to {} MiB per file.",
            limit / (1024 * 1024)
        )));
    }
    let mut stamp = DiskStamp::from_metadata(&metadata);
    // Folder scans, history and recovery must not walk ancestors for every
    // file. A restored file uses its recorded encoding and indentation.
    let (indent, fallback) = if matches!(mode, ReadMode::Editing) {
        crate::project_style::for_file(&path)
    } else {
        Default::default()
    };
    let decoder = Decoder {
        requested: encoding,
        fallback,
    };
    let prepare_at = if matches!(mode, ReadMode::Restore) {
        RESTORE_PREPARE_AT
    } else {
        PREPARE_AT
    };
    // Hash only the raw bytes of editable documents, before decoding or EOL normalization.
    let mut reader = revision::Reader::new(file, !matches!(mode, ReadMode::Snapshot));
    let (text, format, position) = read_text(
        &mut reader,
        metadata.len(),
        limit,
        decoder,
        offset,
        prepare_at,
    )?;
    stamp.content = reader.finish();
    if DiskStamp::read(&path)?.as_ref() != Some(&stamp) {
        return Err(changed_while_opening());
    }
    let mut loaded = Loaded {
        original: None,
        indent,
        path,
        text,
        stamp,
        format,
    };
    if matches!(mode, ReadMode::Editing) {
        loaded = loaded.with_original();
    }
    Ok((loaded, position))
}

fn changed_while_opening() -> io::Error {
    invalid("The file changed while it was being opened. Try again.")
}

fn read_text(
    file: &mut impl Read,
    size: u64,
    limit: u64,
    decoder: Decoder,
    offset: usize,
    _prepare_at: u64,
) -> io::Result<(Text, Format, i32)> {
    #[cfg(indexed_binding)]
    if (_prepare_at..=MAX_EDIT_BYTES).contains(&size)
        && matches!(
            decoder.requested,
            None | Some(Encoding::Utf8 | Encoding::Utf8Bom)
        )
    {
        return prepared::Prepared::read(file, size as usize, decoder, offset);
    }
    // Leave space for the terminator on the standard toolkit path.
    let mut bytes = Vec::with_capacity(size as usize + 1);
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(changed_while_opening());
    }
    let encoding = decoder.select(&bytes);
    decode_at(bytes, Some(encoding), offset)
        .map(|(text, format, pos)| (Text::Plain(text), format, pos))
}

pub fn decode(bytes: Vec<u8>, requested: Option<Encoding>) -> io::Result<(String, Format)> {
    decode_at(bytes, requested, 0).map(|(text, format, _)| (text, format))
}

#[derive(Default)]
struct Decoder {
    requested: Option<Encoding>,
    fallback: Option<Encoding>,
}

impl Decoder {
    // A project may specify the target encoding for a *future* conversion.
    // Respect explicit opens, signatures and existing readable UTF-8 first.
    fn select(&self, bytes: &[u8]) -> Encoding {
        let detected = detect_encoding(bytes, self.requested);
        if self.requested.is_none()
            && detected == Encoding::Utf8
            && let Some(encoding @ (Encoding::Latin1 | Encoding::Utf16Le | Encoding::Utf16Be)) =
                self.fallback
            && (memchr::memchr(0, bytes).is_some() || std::str::from_utf8(bytes).is_err())
        {
            return encoding;
        }
        detected
    }
}

fn detect_encoding(bytes: &[u8], requested: Option<Encoding>) -> Encoding {
    requested.unwrap_or_else(|| {
        if bytes.starts_with(b"\xef\xbb\xbf") {
            Encoding::Utf8Bom
        } else if bytes.starts_with(b"\xff\xfe") {
            Encoding::Utf16Le
        } else if bytes.starts_with(b"\xfe\xff") {
            Encoding::Utf16Be
        } else {
            Encoding::Utf8
        }
    })
}

// Paged offsets include the BOM. Manually selecting UTF-8 keeps it as text.
fn bom_bytes(bytes: &[u8], encoding: Encoding) -> usize {
    if encoding == Encoding::Utf8Bom && bytes.starts_with(b"\xef\xbb\xbf") {
        3
    } else {
        0
    }
}

fn check_text(text: &str) -> io::Result<()> {
    if text.contains('\0') {
        return Err(invalid(
            "This file contains binary data or needs a different encoding.",
        ));
    }
    if text.len() as u64 > MAX_EDIT_BYTES {
        return Err(invalid("Decoded text exceeds the 128 MiB editor limit."));
    }
    Ok(())
}

fn decode_at(
    mut bytes: Vec<u8>,
    requested: Option<Encoding>,
    offset: usize,
) -> io::Result<(String, Format, i32)> {
    let encoding = detect_encoding(&bytes, requested);
    let bom = bom_bytes(&bytes, encoding);
    let offset = offset.saturating_sub(bom);
    let text = match encoding {
        Encoding::Utf8 => String::from_utf8(bytes)
            .map_err(|_| invalid("This file is not UTF-8. Choose Open with Encoding."))?,
        Encoding::Utf8Bom => {
            bytes.drain(..bom);
            String::from_utf8(bytes).map_err(|_| invalid("Invalid UTF-8 text."))?
        }
        Encoding::Utf16Le | Encoding::Utf16Be => {
            return decode_utf16(&bytes, encoding, offset);
        }
        Encoding::Latin1 => return decode_latin1(&bytes, offset),
        Encoding::Windows1252 | Encoding::ShiftJis => {
            let codec = if encoding == Encoding::Windows1252 {
                WINDOWS_1252
            } else {
                SHIFT_JIS
            };
            codec
                .decode_without_bom_handling_and_without_replacement(&bytes)
                .ok_or_else(|| invalid("The file cannot be decoded with that encoding."))?
                .into_owned()
        }
    };
    normalize_decoded(
        text,
        Format {
            encoding,
            ..Format::default()
        },
        offset,
    )
}

// ISO-8859-1 maps each byte directly, including the control range where
// Windows-1252 uses different characters.
fn decode_latin1(bytes: &[u8], offset: usize) -> io::Result<(String, Format, i32)> {
    normalize_decoded(
        encoding_rs::mem::decode_latin1(bytes).into_owned(),
        Format {
            encoding: Encoding::Latin1,
            ..Format::default()
        },
        offset,
    )
}

fn decode_utf16(
    bytes: &[u8],
    encoding: Encoding,
    offset: usize,
) -> io::Result<(String, Format, i32)> {
    let codec = match encoding {
        Encoding::Utf16Le => encoding_rs::UTF_16LE,
        Encoding::Utf16Be => encoding_rs::UTF_16BE,
        _ => return Err(invalid("Expected UTF-16 encoding.")),
    };
    let mut format = Format {
        encoding,
        ..Format::default()
    };
    let payload = bytes.strip_prefix(format.bom());
    format.utf16_no_bom = payload.is_none();
    let text = codec
        .decode_without_bom_handling_and_without_replacement(payload.unwrap_or(bytes))
        .ok_or_else(|| invalid("Invalid UTF-16 text."))?
        .into_owned();
    normalize_decoded(text, format, offset)
}

fn normalize_decoded(
    text: String,
    mut format: Format,
    offset: usize,
) -> io::Result<(String, Format, i32)> {
    check_text(&text)?;
    let (text, line_ending, mixed, position) = normalize(text, offset, |_| {});
    format.line_ending = line_ending;
    format.mixed = mixed;
    Ok((text, format, position))
}

pub(crate) fn normalize(
    text: String,
    offset: usize,
    removed_cr: impl FnMut(usize),
) -> (String, LineEnding, bool, i32) {
    if !text.contains('\r') {
        let pos = offset.min(text.len());
        return (text, LineEnding::Lf, false, pos as i32);
    }
    let mut bytes = text.into_bytes();
    let (len, ending, mixed, position, _) = normalize_bytes(&mut bytes, offset, removed_cr);
    bytes.truncate(len);
    // Only ASCII CR and LF are rewritten, preserving the original UTF-8.
    let normalized = String::from_utf8(bytes).expect("ASCII line endings preserve UTF-8");
    (normalized, ending, mixed, position)
}

// Compact in place. Report CR positions in the original byte coordinates
// for the paged editor, even after earlier CRLF pairs have been shortened.
fn normalize_bytes(
    text: &mut [u8],
    offset: usize,
    mut removed_cr: impl FnMut(usize),
) -> (usize, LineEnding, bool, i32, i32) {
    let offset = offset.min(text.len());
    let mut read = 0;
    let mut write = 0;
    let mut cr = 0;
    let mut crlf = 0;
    let mut position = offset;
    while let Some(i) = memchr::memchr(b'\r', &text[read..]) {
        let end = read + i;
        if read != write {
            text.copy_within(read..end, write);
        }
        write += i;
        text[write] = b'\n';
        write += 1;
        read = end + 1;
        if text.get(read) == Some(&b'\n') {
            removed_cr(end);
            read += 1;
            crlf += 1;
            if read <= offset {
                position -= 1;
            }
        } else {
            cr += 1;
        }
    }
    if read != write {
        text.copy_within(read.., write);
    }
    let len = text.len() - crlf;
    let breaks = crate::buffer::line_breaks(&text[..len]);
    let endings = [breaks - cr - crlf, crlf, cr];
    let mut line_ending = LineEnding::Lf;
    if endings[1] > endings[0] && endings[1] >= endings[2] {
        line_ending = LineEnding::CrLf;
    } else if endings[2] > endings[0] {
        line_ending = LineEnding::Cr;
    }
    (
        len,
        line_ending,
        endings.into_iter().filter(|count| *count > 0).count() > 1,
        position as i32,
        breaks as i32,
    )
}

pub(crate) fn encode(text: &str, format: Format) -> io::Result<Cow<'_, [u8]>> {
    let text = if format.line_ending == LineEnding::Lf {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(text.replace('\n', format.line_ending.value()))
    };
    match format.encoding {
        Encoding::Utf8 => Ok(match text {
            Cow::Borrowed(text) => Cow::Borrowed(text.as_bytes()),
            Cow::Owned(text) => Cow::Owned(text.into_bytes()),
        }),
        Encoding::Utf8Bom => {
            let mut bytes = Vec::with_capacity(text.len() + 3);
            bytes.extend_from_slice(format.bom());
            bytes.extend_from_slice(text.as_bytes());
            Ok(Cow::Owned(bytes))
        }
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let le = format.encoding == Encoding::Utf16Le;
            let mut bytes = Vec::with_capacity(text.len() * 2 + format.bom().len());
            bytes.extend_from_slice(format.bom());
            for unit in text.encode_utf16() {
                let encoded = if le {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                };
                bytes.extend_from_slice(&encoded);
            }
            Ok(Cow::Owned(bytes))
        }
        Encoding::Latin1 => {
            if !encoding_rs::mem::is_str_latin1(&text) {
                return Err(invalid(
                    "Some characters cannot be saved as Latin-1. Select UTF-8.",
                ));
            }
            Ok(Cow::Owned(
                encoding_rs::mem::encode_latin1_lossy(&text).into_owned(),
            ))
        }
        Encoding::Windows1252 | Encoding::ShiftJis => {
            let codec = if format.encoding == Encoding::Windows1252 {
                WINDOWS_1252
            } else {
                SHIFT_JIS
            };
            let (bytes, _, had_errors) = codec.encode(&text);
            if had_errors {
                return Err(invalid(
                    "Some characters cannot be saved in this encoding. Select UTF-8.",
                ));
            }
            Ok(Cow::Owned(bytes.into_owned()))
        }
    }
}

pub fn validate_encoding(text: &str, format: Format) -> io::Result<()> {
    match format.encoding {
        // All Unicode scalars and all supported line endings are representable.
        Encoding::Utf8 | Encoding::Utf8Bom | Encoding::Utf16Le | Encoding::Utf16Be => Ok(()),
        _ => encode(text, format).map(drop),
    }
}

pub(crate) const SAVE_CHUNK: usize = 64 * 1024;

/// Write from the buffer in bounded pieces under a single stamp check.
/// A read failure in any piece leaves the original file in place.
pub(crate) fn save_blocks<S: AsRef<str>>(
    path: &Path,
    expected: Option<&DiskStamp>,
    chunks: impl Iterator<Item = io::Result<S>>,
    format: Format,
    private: bool,
) -> io::Result<DiskStamp> {
    let mut digest = Sha256::new();
    let file = persist_stream(path, expected, private, true, |file| {
        let mut output = |bytes: &[u8]| -> io::Result<()> {
            file.write_all(bytes)?;
            digest.update(bytes);
            Ok(())
        };
        // A BOM belongs to the file, even when the first block is empty.
        output(format.bom())?;
        if !matches!(format.encoding, Encoding::Utf8 | Encoding::Utf8Bom) {
            // Each input is valid UTF-8. All supported legacy encodings are
            // stateless across scalar boundaries, including Shift JIS.
            let bom = format.bom().len();
            for part in chunks {
                let part = part?;
                let mut rest = part.as_ref();
                while !rest.is_empty() {
                    let mut cut = rest.len().min(SAVE_CHUNK);
                    while !rest.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    let bytes = encode(&rest[..cut], format)?;
                    output(&bytes[bom..])?;
                    rest = &rest[cut..];
                }
            }
            return Ok(());
        }
        let ending = format.line_ending.value();
        let mut block = String::new();
        for part in chunks {
            let part = part?;
            let mut rest = part.as_ref();
            if format.line_ending == LineEnding::Lf {
                output(rest.as_bytes())?;
                continue;
            }
            while !rest.is_empty() {
                let mut limit = rest.len().min(SAVE_CHUNK);
                while !rest.is_char_boundary(limit) {
                    limit -= 1;
                }
                let mut chunk = &rest[..limit];
                rest = &rest[limit..];
                block.clear();
                block.reserve_exact(limit * ending.len());
                while let Some(index) = chunk.find('\n') {
                    block.push_str(&chunk[..index]);
                    block.push_str(ending);
                    chunk = &chunk[index + 1..];
                }
                block.push_str(chunk);
                output(block.as_bytes())?;
            }
        }
        Ok(())
    })?;
    // Bind the fingerprint to our own handle, never a racing replacement at path.
    let mut stamp = DiskStamp::from_metadata(&file.metadata()?);
    stamp.content = Some(digest.finalize().into());
    Ok(stamp)
}

pub fn save(
    path: &Path,
    expected: Option<&DiskStamp>,
    text: &str,
    format: Format,
) -> io::Result<DiskStamp> {
    save_blocks(path, expected, std::iter::once(Ok(text)), format, false)
}

pub fn write_checked(
    path: &Path,
    expected: Option<&DiskStamp>,
    bytes: &[u8],
    private: bool,
) -> io::Result<()> {
    write_stream(path, expected, private, |file| file.write_all(bytes))
}

pub(crate) fn write_stream(
    path: &Path,
    expected: Option<&DiskStamp>,
    private: bool,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    persist_stream(path, expected, private, false, write).map(drop)
}

fn persist_stream(
    path: &Path,
    expected: Option<&DiskStamp>,
    private: bool,
    allow_retouch: bool,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<File> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = NamedTempFile::new_in(parent)?;
    write(temporary.as_file_mut())?;
    if expected.is_some() && !private {
        temporary
            .as_file()
            .set_permissions(fs::metadata(path)?.permissions())?;
    }
    temporary.as_file().sync_all()?;
    if let Some(stamp) = expected {
        return replace_checked(
            temporary,
            path,
            stamp,
            allow_retouch && !private,
            std::thread::sleep,
        );
    }
    Ok(temporary.persist_noclobber(path)?)
}

// Sharing violations can be transient while a sync client reads the file.
// Revalidate before *every* attempt and never unlink the old file.
fn replace_checked(
    mut pending: NamedTempFile,
    path: &Path,
    stamp: &DiskStamp,
    allow_retouch: bool,
    mut pause: impl FnMut(std::time::Duration),
) -> io::Result<File> {
    let mut delays = [5, 10, 20, 40, 80].into_iter();
    let mut current = stamp.clone();
    loop {
        let observed = DiskStamp::read(path)?;
        if observed.as_ref() != Some(&current) {
            if allow_retouch && let Some(revised) = current.reconcile(path, observed.as_ref())? {
                current = revised;
            } else {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "The file changed on disk. Your edits are still open.",
                ));
            }
        }
        match pending.persist(path) {
            Ok(file) => return Ok(file),
            Err(err) => {
                if cfg!(windows)
                    && matches!(err.error.raw_os_error(), Some(5 | 32 | 33))
                    && let Some(ms) = delays.next()
                {
                    pending = err.file;
                    pause(std::time::Duration::from_millis(ms));
                } else {
                    return Err(err.error);
                }
            }
        }
    }
}

pub fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn busy_checkpoint_retries_without_overwriting_intervening_changes() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        for conflict in [false, true] {
            fs::write(&path, b"old").unwrap();
            let stamp = DiskStamp::read(&path).unwrap().unwrap();
            let mut reader = Some(
                File::options()
                    .read(true)
                    .share_mode(1)
                    .open(&path)
                    .unwrap(),
            );
            let mut pending = NamedTempFile::new_in(dir.path()).unwrap();
            pending.write_all(b"new").unwrap();
            let result = replace_checked(pending, &path, &stamp, false, |_| {
                drop(reader.take().unwrap());
                assert_eq!(fs::read(&path).unwrap(), b"old");
                if conflict {
                    fs::write(&path, b"external").unwrap();
                }
            });
            assert!(reader.is_none());
            if conflict {
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
                assert_eq!(fs::read(&path).unwrap(), b"external");
            } else {
                result.unwrap();
                assert_eq!(fs::read(&path).unwrap(), b"new");
            }
        }
    }

    #[test]
    fn utf16_round_trips_signatures_and_chunks_in_both_byte_orders() {
        let dir = tempfile::tempdir().unwrap();
        for encoding in [Encoding::Utf16Le, Encoding::Utf16Be] {
            let bytes = |s: &str| {
                s.encode_utf16()
                    .flat_map(|unit| {
                        if encoding == Encoding::Utf16Le {
                            unit.to_le_bytes()
                        } else {
                            unit.to_be_bytes()
                        }
                    })
                    .collect::<Vec<u8>>()
            };
            for signed in [true, false] {
                let text = "a".repeat(SAVE_CHUNK - 1) + "🚀東京\nनमस्ते\n";
                let signature = if signed { "\u{feff}" } else { "" };
                let raw = bytes(&format!("{signature}{}", text.replace('\n', "\r\n")));
                let (decoded, format) = decode(raw.clone(), (!signed).then_some(encoding)).unwrap();
                assert_eq!(decoded, text);
                assert_eq!(format.utf16_no_bom, !signed);
                assert_eq!(format.line_ending, LineEnding::CrLf);
                assert_eq!(encode(&text, format).unwrap().as_ref(), raw);
                let path = dir.path().join(format!("{encoding:?}-{signed}"));
                let chunks = ["", &text, "\u{feff}END\n"].into_iter().map(Ok);
                save_blocks(&path, None, chunks, format, false).unwrap();
                assert_eq!(
                    fs::read(path).unwrap(),
                    [raw, bytes("\u{feff}END\r\n")].concat()
                );
                let empty = bytes(signature);
                let (text, format) = decode(empty.clone(), Some(encoding)).unwrap();
                assert_eq!(encode(&text, format).unwrap().as_ref(), empty);
            }
        }
    }

    #[test]
    fn utf16_signature_preferences_survive_recovery_and_reset_on_conversion() {
        let old = r#"{"encoding":"Utf16Be","line_ending":"Lf","mixed":false}"#;
        let previous: Format = serde_json::from_str(old).unwrap();
        assert_eq!(serde_json::to_string(&previous).unwrap(), old);
        assert_eq!(&*encode("A", previous).unwrap(), b"\xfe\xff\0A");
        let (_, plain) = decode(b"\0A".to_vec(), Some(Encoding::Utf16Be)).unwrap();
        let mut resumed: Format =
            serde_json::from_slice(&serde_json::to_vec(&plain).unwrap()).unwrap();
        resumed.set_encoding(Encoding::Utf16Be);
        assert_eq!(&*encode("B", resumed).unwrap(), b"\0B");
        resumed.set_encoding(Encoding::Utf8);
        assert_eq!(resumed, Format::default());
        resumed.set_encoding(Encoding::Utf16Le);
        assert_eq!(&*encode("C", resumed).unwrap(), b"\xff\xfeC\0");
    }

    #[test]
    fn legacy_decoding_keeps_control_bytes_and_rejects_malformed_utf16() {
        for encoding in [Encoding::Utf16Le, Encoding::Utf16Be] {
            for mut bytes in [
                vec![0x41],
                vec![0xd8, 0],
                vec![0xdc, 0],
                vec![0xd8, 0, 0, 65],
                vec![0, 0],
            ] {
                if encoding == Encoding::Utf16Le {
                    for pair in bytes.as_chunks_mut::<2>().0 {
                        pair.swap(0, 1);
                    }
                }
                assert!(decode(bytes, Some(encoding)).is_err());
            }
        }
        let raw: Vec<_> = (0x80..=0xff).collect();
        let (text, format) = decode(raw.clone(), Some(Encoding::Latin1)).unwrap();
        assert_eq!(
            text.chars().collect::<Vec<_>>(),
            raw.iter().copied().map(char::from).collect::<Vec<_>>()
        );
        assert_eq!(&*encode(&text, format).unwrap(), raw);
        assert!(encode("€", format).is_err());
    }

    #[test]
    fn every_stream_encoding_matches_one_shot_including_empty_files() {
        use Encoding::*;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saved");
        for (encoding, sample) in [
            (Utf8, "नमस्ते 🌿\n"),
            (Utf8Bom, "東京\n"),
            (Utf16Le, "கோப்பு 🏔️\n"),
            (Utf16Be, "مرحبا 🦋\n"),
            (Latin1, "façade\n"),
            (Windows1252, "€ ‘test’\n"),
            (ShiftJis, "日本語\n"),
        ] {
            for line_ending in [LineEnding::Lf, LineEnding::CrLf, LineEnding::Cr] {
                let format = Format {
                    encoding,
                    line_ending,
                    ..Format::default()
                };
                for body in [String::new(), sample.repeat(SAVE_CHUNK / sample.len() + 17)] {
                    let parts = body.as_str().split_inclusive('\n').map(Ok);
                    let expected = DiskStamp::read(&path).unwrap();
                    save_blocks(&path, expected.as_ref(), parts, format, false).unwrap();
                    assert_eq!(
                        fs::read(&path).unwrap(),
                        encode(&body, format).unwrap().as_ref(),
                        "{encoding:?} {line_ending:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn legacy_encoding_failure_after_output_keeps_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saved");
        fs::write(&path, "old").unwrap();
        let stamp = DiskStamp::read(&path).unwrap();
        for encoding in [Encoding::Latin1, Encoding::Windows1252, Encoding::ShiftJis] {
            let format = Format {
                encoding,
                ..Default::default()
            };
            assert!(
                save_blocks(
                    &path,
                    stamp.as_ref(),
                    [Ok("written into temp\n"), Ok("🐱")].into_iter(),
                    format,
                    false
                )
                .is_err()
            );
            assert_eq!(fs::read(&path).unwrap(), b"old");
        }
    }

    #[test]
    fn partial_buffer_read_never_overwrites_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        fs::write(&path, "original").unwrap();
        let stamp = DiskStamp::read(&path).unwrap();
        let chunks = [Ok("first block"), Err(invalid("incomplete read"))];
        assert!(
            save_blocks(
                &path,
                stamp.as_ref(),
                chunks.into_iter(),
                Format::default(),
                false
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "original");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn streamed_utf8_saves_keep_exact_bytes_across_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        let content = format!(
            "{}🧭नमस्ते\n{}\n東京\n",
            "a".repeat(SAVE_CHUNK - 1),
            "\n".repeat(SAVE_CHUNK)
        );
        let mut stamp = None;
        for encoding in [Encoding::Utf8, Encoding::Utf8Bom] {
            for line_ending in [LineEnding::Lf, LineEnding::CrLf, LineEnding::Cr] {
                let format = Format {
                    encoding,
                    line_ending,
                    ..Format::default()
                };
                for text in ["", content.as_str()] {
                    stamp = Some(save(&path, stamp.as_ref(), text, format).unwrap());
                    assert_eq!(
                        fs::read(&path).unwrap(),
                        encode(text, format).unwrap().as_ref()
                    );
                }
            }
        }
        fs::write(&path, "external edits").unwrap();
        assert!(save(&path, stamp.as_ref(), &content, Format::default()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "external edits");
    }

    #[test]
    fn mixed_endings_preserve_content_and_original_majority() {
        use LineEnding::*;
        for (source, expected, style, mixed) in [
            ("", "", Lf, false),
            ("a\r\r\nb", "a\n\nb", CrLf, true),
            ("\r\n\n", "\n\n", Lf, true),
            ("\r\n\n\r", "\n\n\n", Lf, true),
            ("\r\r\r\n\n", "\n\n\n\n", Cr, true),
            ("शहर\r\n東京\r\n🔷\r", "शहर\n東京\n🔷\n", CrLf, true),
            ("東京\nبيت\r测试\n", "東京\nبيت\n测试\n", Lf, true),
            ("नमस्ते\r", "नमस्ते\n", Cr, false),
        ] {
            assert_eq!(
                normalize(source.to_owned(), 0, |_| {}),
                (expected.to_owned(), style, mixed, 0)
            );
        }
    }

    #[test]
    fn compacted_line_endings_keep_all_original_page_offsets() {
        // Exercise adjacent CR, LF, CRLF and UTF-8 boundaries. Expected offsets
        // are measured on the input, never on the already shortened prefix.
        for mut key in 0..4_usize.pow(5) {
            let mut source = String::from("ह");
            for _ in 0..5 {
                source.push_str(["\r", "\n", "東京", " "][key % 4]);
                key /= 4;
            }
            let removed = source
                .match_indices("\r\n")
                .map(|(at, _)| at)
                .collect::<Vec<_>>();
            let expected = source.replace("\r\n", "\n").replace('\r', "\n");
            for offset in 0..=source.len() + 1 {
                let mut seen = Vec::new();
                let (text, _, _, pos) = normalize(source.clone(), offset, |at| seen.push(at));
                assert_eq!(text, expected);
                assert_eq!(seen, removed);
                assert_eq!(
                    pos as usize,
                    offset.min(source.len())
                        - removed.iter().filter(|&&at| at + 2 <= offset).count()
                );
            }
        }
    }

    #[test]
    fn utf8_files_keep_room_for_the_native_terminator() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("example.txt");
        for prefix in ["", "\u{feff}"] {
            for eol in ["\n", "\r", "\r\n"] {
                let data = format!("{prefix}{}", format!("東京 · ख{eol}").repeat(4096));
                fs::write(&path, &data).unwrap();
                let loaded = load(&path, None).unwrap();
                assert!(matches!(&loaded.text, Text::Plain(text) if text.capacity() > text.len()));
                assert_eq!(
                    encode(&loaded.text, loaded.format).unwrap().as_ref(),
                    data.as_bytes()
                );
            }
        }
    }

    #[test]
    fn paged_cursor_accounts_for_bom_and_line_endings() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("rows");
        let head = "\u{feff}naïve\r\n東京\r\n";
        std::fs::write(&path, format!("{head}next")).unwrap();
        let (loaded, position) = load_at(&path, Some(Encoding::Utf8Bom), head.len()).unwrap();
        assert_eq!(&loaded.text[position as usize..], "next");
    }

    #[test]
    fn paged_offsets_map_each_normalized_byte_boundary() {
        let content = "a\r\r\nदिली\n東京\r\n\r\r\n";
        for bom in ["", "\u{feff}"] {
            let bytes = format!("{bom}{content}").into_bytes();
            for offset in 0..=bytes.len() + 1 {
                let (decoded, _, pos) = decode_at(bytes.clone(), None, offset).unwrap();
                let prefix =
                    &content.as_bytes()[..offset.saturating_sub(bom.len()).min(content.len())];
                let expected =
                    prefix.len() - prefix.windows(2).filter(|pair| *pair == b"\r\n").count();
                assert_eq!(pos as usize, expected);
                assert_eq!(decoded, "a\n\nदिली\n東京\n\n\n");
            }
        }
    }

    #[test]
    fn latin1_round_trips_bytes_and_refuses_lossy_saves() {
        let input: Vec<u8> = (1..=255).filter(|b| *b != b'\r').collect();
        let (text, format) = decode(input.clone(), Some(Encoding::Latin1)).unwrap();
        assert!(text.contains('\u{80}'));
        assert!(!text.contains('€'));
        assert_eq!(encode(&text, format).unwrap().as_ref(), input);
        assert!(decode(vec![0], Some(Encoding::Latin1)).is_err());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("café.txt");
        std::fs::write(&path, b"caf\xe9\r\n").unwrap();
        let source = load(&path, Some(Encoding::Latin1)).unwrap();
        assert_eq!(source.text.as_str(), "café\n");
        assert!(save(&path, Some(&source.stamp), "€\n", source.format).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"caf\xe9\r\n");
    }

    #[test]
    fn formats_round_trip_without_changing_bytes() {
        for encoding in [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
            Encoding::ShiftJis,
        ] {
            let text = "春の日\nField notes\n";
            for line_ending in [LineEnding::Lf, LineEnding::CrLf, LineEnding::Cr] {
                let format = Format {
                    encoding,
                    line_ending,
                    ..Format::default()
                };
                let bytes = encode(text, format).unwrap().into_owned();
                assert_eq!(
                    decode(bytes, Some(encoding)).unwrap(),
                    (text.to_owned(), format)
                );
            }
        }
    }

    #[test]
    fn stale_save_keeps_external_edits() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("note.txt");
        fs::write(&path, "first").unwrap();
        let before = DiskStamp::read(&path).unwrap();
        fs::write(&path, "external edit").unwrap();
        assert!(save(&path, before.as_ref(), "draft", Format::default()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "external edit");
    }
}
