//! Only this worker reads from disk. The UI keeps a bounded window of raw
//! bytes, independent of file length, text encoding and line endings.
use crate::{
    files::{DiskStamp, invalid},
    large::require_stamp,
};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    ops::Range,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) const CAP: u64 = 64 * 1024;
const CHUNK: u64 = 256 * 1024;
const MAX_NEEDLE: usize = 1024;

#[derive(Debug)]
pub(super) struct Block {
    pub stamp: DiskStamp,
    pub start: u64,
    pub data: Vec<u8>,
}
impl Block {
    pub fn slice(&self, span: Range<u64>) -> Option<&[u8]> {
        let a = usize::try_from(span.start.checked_sub(self.start)?).ok()?;
        let b = usize::try_from(span.end.checked_sub(self.start)?).ok()?;
        self.data.get(a..b)
    }
}

pub(super) enum Request {
    Reload(u64),
    Scroll(u64),
    Jump(u64),
    Find {
        needle: Vec<u8>,
        start: u64,
        reverse: bool,
    },
    Copy(Range<u64>),
}
#[derive(Debug)]
pub(super) enum Reply {
    Loaded(Block, Option<Range<u64>>),
    NoMatch,
    Copied(String),
}

fn changed() -> io::Error {
    invalid("File changed on disk. Reload to inspect the current bytes.")
}
fn check(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(io::Error::from(io::ErrorKind::Interrupted))
    } else {
        Ok(())
    }
}

pub(super) fn offset(value: &str, size: u64) -> Result<u64, &'static str> {
    let value = value.trim();
    let parsed = if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16)
    } else {
        value.parse()
    };
    let at = parsed.map_err(|_| "Enter a decimal offset or hex with a 0x prefix.")?;
    (at < size)
        .then_some(at)
        .ok_or("Offset is outside the file.")
}

pub(super) fn query(value: &str, text: bool) -> Result<Vec<u8>, &'static str> {
    let bytes = if text {
        value.as_bytes().to_vec()
    } else {
        let raw = value.trim();
        let raw = raw
            .strip_prefix("0x")
            .or_else(|| raw.strip_prefix("0X"))
            .unwrap_or(raw);
        let mut high = None;
        let mut bytes = Vec::new();
        for c in raw.chars() {
            if c.is_ascii_whitespace() && high.is_none() {
                continue;
            }
            let nibble = c.to_digit(16).ok_or("Enter hex pairs like 00 41 FF.")? as u8;
            if let Some(h) = high.take() {
                bytes.push(h * 16 + nibble)
            } else {
                high = Some(nibble)
            }
        }
        if high.is_some() {
            return Err("Each byte needs two hex digits.");
        }
        bytes
    };
    match bytes.len() {
        0 => Err("Enter a search term."),
        1..=MAX_NEEDLE => Ok(bytes),
        _ => Err("Search up to 1,024 bytes at a time."),
    }
}

// Split the set of possible match *starts*, then read the needle's remaining
// bytes past each chunk. Even overlapping matches survive a cut or wrap.
fn find(
    file: &mut File,
    len: u64,
    needle: &[u8],
    start: u64,
    reverse: bool,
    cancel: &AtomicBool,
) -> io::Result<Option<u64>> {
    if !(1..=MAX_NEEDLE).contains(&needle.len()) {
        return Err(invalid("Invalid search length."));
    }
    let extra = needle.len() as u64 - 1;
    let count = len.saturating_sub(extra);
    let pivot = start.min(count);
    let parts = if reverse {
        [0..pivot, pivot..count]
    } else {
        [pivot..count, 0..pivot]
    };
    let mut data = vec![0; (CHUNK + extra) as usize];
    for mut part in parts {
        while !part.is_empty() {
            check(cancel)?;
            let take = CHUNK.min(part.end - part.start);
            let pos = if reverse { part.end - take } else { part.start };
            let block = &mut data[..(take + extra) as usize];
            file.seek(SeekFrom::Start(pos))?;
            file.read_exact(block)?;
            let found = if reverse {
                memchr::memmem::rfind(block, needle)
            } else {
                memchr::memmem::find(block, needle)
            };
            if let Some(i) = found {
                return Ok(Some(pos + i as u64));
            }
            if reverse {
                part.end = pos
            } else {
                part.start += take
            }
        }
    }
    Ok(None)
}

pub(super) fn read(
    path: &Path,
    expected: Option<&DiskStamp>,
    task: Request,
    cancel: &AtomicBool,
) -> io::Result<Reply> {
    check(cancel)?;
    let stamp = require_stamp(path)?;
    if !matches!(task, Request::Reload(_)) && expected != Some(&stamp) {
        return Err(changed());
    }
    let mut file = File::open(path)?;
    let verify = |file: &File| -> io::Result<()> {
        check(cancel)?;
        if DiskStamp::from_metadata(&file.metadata()?) != stamp || require_stamp(path)? != stamp {
            return Err(changed());
        }
        Ok(())
    };
    verify(&file)?;
    let len = stamp.len();
    let (at, selection) = match task {
        Request::Reload(pos) | Request::Jump(pos) => {
            let n = pos.min(len.saturating_sub(1));
            (n, Some(n..(n + 1).min(len)))
        }
        Request::Scroll(pos) => (pos.min(len.saturating_sub(1)), None),
        Request::Find {
            needle,
            start,
            reverse,
        } => {
            let Some(pos) = find(&mut file, len, &needle, start, reverse, cancel)? else {
                verify(&file)?;
                return Ok(Reply::NoMatch);
            };
            (pos, Some(pos..pos + needle.len() as u64))
        }
        Request::Copy(span) => {
            if span.is_empty() || span.end > len || span.end - span.start > CAP {
                return Err(invalid("Copy up to 64 KiB at once."));
            }
            file.seek(SeekFrom::Start(span.start))?;
            let mut selected = vec![0; (span.end - span.start) as usize];
            file.read_exact(&mut selected)?;
            verify(&file)?;
            return Ok(Reply::Copied(hex_pairs(&selected)));
        }
    };
    let start = at.saturating_sub(CAP / 2) & !15;
    let mut data = vec![0; CAP.min(len - start) as usize];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(&mut data)?;
    verify(&file)?;
    Ok(Reply::Loaded(Block { stamp, start, data }, selection))
}

pub(super) fn hex_pairs(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 3);
    for &byte in bytes {
        if !out.is_empty() {
            out.push(' ')
        }
        let _ = write!(out, "{byte:02X}");
    }
    out
}

pub(super) fn dump(bytes: &[u8], start: u64, digits: usize) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for (index, row) in bytes.chunks(16).enumerate() {
        let _ = write!(
            out,
            "{:0digits$X}   {:48}  ",
            start + 16 * index as u64,
            hex_pairs(row)
        );
        for &byte in row {
            out.push(if byte.is_ascii_graphic() || byte == b' ' {
                byte as char
            } else {
                '.'
            });
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests;
