//! Decode the large string fields of a checkpoint a block at a time.
//! serde_json owns all string parsing, including escapes and surrogate pairs.
//! No new disk format, memory mapping, second file, or extra user data.
#[cfg(test)]
mod tests;

use super::Restored;
use memchr::memmem;
use std::{
    cell::OnceCell,
    io::{self, Read},
    sync::mpsc::{self, Receiver, SyncSender},
};

const BLOCK: usize = 512 * 1024;
const META_LIMIT: usize = 4 * 1024 * 1024;
const FIELD: &[u8] = b",\"text\":\"";
const SLOT: &[u8] = br"\u0000";

/// Try the compact JSON written by AirEdit. Any unfamiliar layout uses
/// the regular Serde reader instead, from the beginning of the same file.
pub(super) fn read(reader: impl Read) -> io::Result<Option<Restored>> {
    blocks(reader, BLOCK)
}

fn blocks(mut reader: impl Read, size: usize) -> io::Result<Option<Restored>> {
    let helper = OnceCell::new();
    let mut metadata = Vec::new();
    let mut drafts = Vec::new();
    let mut current: Option<crate::files::Text> = None;
    // Reserve one byte on each side for framing a string fragment.
    let mut buf = Vec::with_capacity(size + 3);
    buf.push(b'"');
    let field = memmem::Finder::new(FIELD);
    loop {
        let room = size + 1 - buf.len();
        let read = reader.by_ref().take(room as u64).read_to_end(&mut buf)?;
        let last = read < room;
        let end = buf.len();
        buf.push(b'"');
        let mut pos = 1;
        while pos < end {
            if let Some(text) = &mut current {
                let input = &mut buf[pos - 1..];
                // Leave short fields and small sessions on the serial path.
                let split =
                    if text.len() >= 4 << 20 && input.len() >= BLOCK && input.contains(&b'\\') {
                        helper
                            .get_or_init(Decoder::start)
                            .as_ref()
                            .and_then(|worker| worker.split(input))
                    } else {
                        None
                    };
                let (consumed, more, chunk) = if let Some((first, second)) = split {
                    text.append_draft(first)?;
                    second
                } else if let Some(value) = fragment(input) {
                    value
                } else {
                    return Ok(None);
                };
                text.append_draft(chunk)?;
                pos += consumed;
                if more {
                    if last || pos == 1 {
                        return Ok(None);
                    }
                    break;
                }
                text.finish_draft();
                drafts.push(current.take().unwrap());
            } else if let Some(at) = field.find(&buf[pos..end]) {
                let after = pos + at + FIELD.len();
                metadata.extend_from_slice(&buf[pos..after]);
                metadata.extend_from_slice(SLOT);
                metadata.push(b'"');
                pos = after;
                current = Some(Default::default());
            } else {
                // Keep enough bytes to find a field straddling two blocks.
                let next = if last {
                    end
                } else {
                    pos.max(end.saturating_sub(FIELD.len() - 1))
                };
                metadata.extend_from_slice(&buf[pos..next]);
                pos = next;
                break;
            }
            if drafts.len() > super::MAX_TABS {
                return Ok(None);
            }
        }
        if metadata.len() > META_LIMIT {
            return Ok(None);
        }
        if last {
            break;
        }
        buf.copy_within(pos..end, 1);
        buf.truncate(end - pos + 1);
    }

    // U+0000 cannot occur in a native draft. Reject a literal slot supplied
    // anywhere in the file, unexpected nested fields and unmatched entries.
    if current.is_some()
        || drafts.is_empty()
        || memmem::find_iter(&metadata, SLOT).count() != drafts.len()
    {
        return Ok(None);
    }
    let Ok(mut session) = serde_json::from_slice::<Restored>(&metadata) else {
        return Ok(None);
    };
    let mut drafts = drafts.into_iter();
    for tab in &mut session.tabs {
        if tab.text.as_deref() == Some("\0") {
            let Some(text) = drafts.next() else {
                return Ok(None);
            };
            tab.text = Some(text);
        }
    }
    Ok(drafts.next().is_none().then_some(session))
}

type Fragment = (usize, bool, String);

/// The reader and at most one temporary worker each decode half of a large
/// fragment. There is one in-flight prefix. No part of a draft leaves the process.
struct Decoder {
    input: SyncSender<Vec<u8>>,
    result: Receiver<Option<String>>,
}

impl Decoder {
    fn start() -> Option<Self> {
        if std::thread::available_parallelism().ok()?.get() < 2 {
            return None;
        }
        Self::spawn().ok()
    }

    fn spawn() -> io::Result<Self> {
        let (input, jobs) = mpsc::sync_channel::<Vec<u8>>(1);
        let (done, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("draft-decoder".into())
            .spawn(move || {
                for bytes in jobs {
                    if done
                        .send(serde_json::from_slice::<String>(&bytes).ok())
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(Self { input, result })
    }

    fn split(&self, buf: &mut [u8]) -> Option<(String, Fragment)> {
        // Pick a UTF-8 boundary away from backslashes. Serde must accept the
        // entire framed prefix as one string. A real terminator, partial
        // escape or worker error falls back to the original single decoder.
        let mid = buf.len() / 2;
        let n = (mid..(mid + 8).min(buf.len() - 1))
            .find(|&i| buf[i] != b'\\' && buf[i + 1] & 0xc0 != 0x80)?;
        let mut prefix = Vec::with_capacity(n + 2);
        prefix.push(b'"');
        prefix.extend_from_slice(&buf[1..=n]);
        prefix.push(b'"');
        self.input.send(prefix).ok()?;
        let saved = buf[n];
        let suffix = fragment(&mut buf[n..]);
        buf[n] = saved;
        let first = self.result.recv().ok()??;
        let (used, more, second) = suffix?;
        Some((first, (n + used, more, second)))
    }
}

/// Read exactly one JSON string or a complete prefix. A real closing
/// quote ends the field. The synthetic one ends only the current block.
fn fragment(buf: &mut [u8]) -> Option<Fragment> {
    buf[0] = b'"';
    let mut end = buf.len() - 1;
    // Avoid decoding the entire block again for common split characters.
    // Serde still validates both fragments and handles unusual escapes.
    if buf[end - 1] >= 128 {
        let start = (end.saturating_sub(4)..end)
            .rev()
            .find(|&i| buf[i] & 0xc0 != 0x80);
        if let Some(start) = start {
            let last = &buf[start..end];
            if let Err(error) = std::str::from_utf8(last) {
                end = (start + error.valid_up_to()).max(1);
            }
        }
    } else if buf[end - 1] == b'\\' {
        let trailing = buf[1..end]
            .iter()
            .rev()
            .take_while(|&&b| b == b'\\')
            .count();
        end -= trailing % 2;
    }
    // A boundary can cut a UTF-8 codepoint, a backslash escape, or two
    // six-byte Unicode escapes representing one supplementary character.
    for cut in (end.saturating_sub(11).max(1)..=end).rev() {
        let saved = std::mem::replace(&mut buf[cut], b'"');
        let mut decoder = serde_json::Deserializer::from_slice(&buf[..=cut]).into_iter::<String>();
        let chunk = decoder.next();
        let used = decoder.byte_offset();
        buf[cut] = saved;
        if let Ok(chunk) = chunk? {
            let more = used == cut + 1;
            return Some((used - 1 - usize::from(more), more, chunk));
        }
    }
    None
}
