//! Immutable comparison snapshots. Share matching UTF-8 blocks with the
//! other side and the previous revision. A byte comparison is authoritative,
//! even when a shifted record provides a hint for the next block boundary.
mod index;
mod patch;
mod storage;
pub(crate) use patch::Reuse;
use storage::{Part, Storage};
pub(super) const MAX_ROWS: usize = 8_000_000;
pub(super) use index::{Index, Reader};
use std::{
    borrow::Cow,
    ops::Range,
    sync::{Arc, OnceLock},
};

#[derive(Clone, Default)]
pub struct Source(Arc<Content>);

#[derive(Default)]
struct Content {
    blocks: Vec<Block>,
    cache: storage::Cache,
    building: String,
    bytes: usize,
    index: OnceLock<Index>,
    syntax: OnceLock<(&'static str, Vec<u8>)>,
}

struct Block {
    start: usize,
    text: Arc<Text>,
}

struct Text {
    data: Storage,
    lines: OnceLock<usize>,
    breaks: OnceLock<index::Breaks>,
}

impl Text {
    fn new(data: String) -> Arc<Self> {
        Self::shared(Arc::new(data))
    }

    fn shared(data: Arc<String>) -> Arc<Self> {
        Arc::new(Self {
            data: Storage::Plain(data),
            lines: OnceLock::new(),
            breaks: OnceLock::new(),
        })
    }
}

impl From<String> for Source {
    fn from(text: String) -> Self {
        let bytes = text.len();
        Self(Arc::new(Content {
            blocks: vec![Block {
                start: 0,
                text: Text::new(text),
            }],
            bytes,
            ..Default::default()
        }))
    }
}

pub(super) const PREVIEW_BYTES: usize = 32 * 1024;

// Leave enough space around the nominal cut to follow a nearby insertion
// or deletion on the peer. The read window is always at most 256 KiB.
pub(crate) const WINDOW: i32 = 256 * 1024;
const DRIFT: usize = 4096;
const STRIDE: usize = WINDOW as usize - DRIFT - 128;
const CONTIGUOUS: usize = 8 << 20;
const MEMORY: &str = "Insufficient memory to compare these files.";

impl Source {
    pub(super) fn shared(data: Arc<String>) -> Self {
        let bytes = data.len();
        Self(Arc::new(Content {
            blocks: vec![Block {
                start: 0,
                text: Text::shared(data),
            }],
            bytes,
            ..Default::default()
        }))
    }

    pub(super) fn copy_cstring(
        &self,
        range: Range<usize>,
    ) -> Result<std::ffi::CString, &'static str> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(range.len() + 1)
            .map_err(|_| MEMORY)?;
        for part in self.parts(range) {
            bytes.extend_from_slice(part.as_bytes());
        }
        std::ffi::CString::new(bytes).map_err(|_| "The change contains a null character.")
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn report_storage(&self, peer: &Self) {
        let mut seen = std::collections::HashSet::new();
        let mut unique = 0usize;
        for b in self.0.blocks.iter().chain(&peer.0.blocks) {
            if seen.insert(Arc::as_ptr(&b.text)) {
                unique += b.text.stored();
            }
        }
        eprintln!(
            "Compare snapshots {} stored bytes in {} blocks",
            unique,
            seen.len()
        );
    }

    pub(crate) fn len(&self) -> usize {
        self.0.bytes
    }

    pub(super) fn packed(&self) -> bool {
        self.0.blocks.iter().any(|b| b.text.plain().is_none())
    }

    pub(super) fn tail(&self) -> Option<u8> {
        self.0.blocks.last()?.text.tail()
    }

    // Small and structured inputs keep a single allocation. Do not join a
    // segmented snapshot just to satisfy a tool's contiguous input contract.
    pub(crate) fn flat(&self) -> Option<&str> {
        match self.0.blocks.as_slice() {
            [] => Some(""),
            [only] => only.text.plain(),
            _ => None,
        }
    }

    // Structured tools accept at most 16 MiB. Only their worker may
    // request a contiguous view of a previously segmented text comparison.
    pub(super) fn make_structured(&mut self) {
        if self.len() <= 16 << 20 && self.flat().is_none() {
            *self = Self::from(self.slice(0..self.len()).into_owned());
        }
    }

    pub(crate) fn disk_peer(&self, text: &str) -> Result<Self, &'static str> {
        let mut result = Self::default();
        while result.len() < text.len() {
            let mut end = text.len().min(result.len() + WINDOW as usize);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            result.append(&text[result.len()..end], text.len(), None, self)?;
        }
        Ok(result)
    }

    pub(crate) fn append(
        &mut self,
        input: &str,
        total: usize,
        previous: Option<&Source>,
        peer: &Source,
    ) -> Result<(), &'static str> {
        let content = Arc::get_mut(&mut self.0).expect("only complete inputs are shared");
        debug_assert!(content.index.get().is_none());
        // Keep each large block independently releasable. A single unchanged
        // row must not pin an entire old file after subsequent replacements.
        if total <= CONTIGUOUS {
            if content.bytes == 0 {
                content
                    .building
                    .try_reserve_exact(total)
                    .map_err(|_| MEMORY)?;
            }
            content.building.push_str(input);
            content.bytes += input.len();
            if content.bytes == total {
                content.blocks.push(Block {
                    start: 0,
                    text: Text::new(std::mem::take(&mut content.building)),
                });
            }
            return Ok(());
        }
        let slot = content.blocks.len();
        let candidates = [previous, Some(peer)];
        let final_read = content.bytes + input.len() == total;
        // Never share an unfinished block with a writer. Snapshot assembly
        // runs on the UI thread and only completed blocks are published.
        let same = candidates
            .into_iter()
            .flatten()
            .filter(|s| s.0.blocks.len() > 1)
            .filter_map(|s| s.0.blocks.get(slot))
            .chain(content.blocks.last())
            .find(|b| {
                let n = b.text.len();
                (n >= STRIDE - DRIFT || (final_read && n == input.len())) && b.text.starts(input)
            });
        let text = if let Some(block) = same {
            Arc::clone(&block.text)
        } else {
            let end = if final_read {
                input.len()
            } else {
                let mut end = candidates
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.0.blocks.get(slot + 1))
                    .find_map(|next| next_boundary(input, next.text.head()))
                    .unwrap_or(STRIDE.min(input.len()));
                while !input.is_char_boundary(end) {
                    end -= 1;
                }
                end
            };
            Text::block(&input[..end], total)?
        };
        let start = content.bytes;
        content.bytes += text.len();
        content.blocks.push(Block { start, text });
        Ok(())
    }

    fn chunks(&self, range: Range<usize>) -> impl Iterator<Item = (&Block, Range<usize>)> {
        let blocks = &self.0.blocks;
        let first = blocks
            .partition_point(|b| b.start <= range.start)
            .saturating_sub(1);
        let end = first + blocks[first..].partition_point(|b| b.start < range.end);
        blocks[first..end].iter().map(move |b| {
            (
                b,
                range.start.saturating_sub(b.start)..(range.end - b.start).min(b.text.len()),
            )
        })
    }

    fn parts(&self, range: Range<usize>) -> impl Iterator<Item = Part> {
        self.chunks(range).map(|(b, range)| Part {
            data: self.0.read(b),
            range,
        })
    }

    pub(crate) fn slice(&self, range: Range<usize>) -> Cow<'_, str> {
        if let Some((block, r)) = self.chunks(range.clone()).next()
            && r.len() == range.len()
            && let Some(raw) = block.text.plain()
        {
            return Cow::Borrowed(&raw[r]);
        }
        let mut joined = String::with_capacity(range.len());
        for part in self.parts(range) {
            joined.push_str(&part);
        }
        Cow::Owned(joined)
    }

    // Never materialize the remainder of a multi-megabyte line to show a
    // clipped unified row. All slice offsets come from this source's index.
    pub(super) fn preview(&self, range: Range<usize>) -> String {
        let mut prefix = String::with_capacity(range.len().min(PREVIEW_BYTES));
        for part in self.parts(range) {
            let mut take = (PREVIEW_BYTES - prefix.len()).min(part.len());
            while !part.is_char_boundary(take) {
                take -= 1;
            }
            prefix.push_str(&part[..take]);
            if take < part.len() || prefix.len() == PREVIEW_BYTES {
                break;
            }
        }
        prefix.truncate(prefix.trim_end_matches(['\r', '\n']).len());
        prefix
    }

    // A line, or 512 consecutive lines, need not align to a chunk boundary.
    // Compare the common prefixes in place, even across different layouts.
    pub(super) fn matches(
        &self,
        a: Range<usize>,
        other: &Self,
        b: Range<usize>,
        ignore: bool,
    ) -> bool {
        if a.len() == b.len() && self.equal_bytes(a.clone(), other, b.clone()) {
            return true;
        }
        let significant = |c: &char| *c == '\n' || !c.is_whitespace();
        ignore
            && self
                .parts(a)
                .flat_map(Part::characters)
                .filter(significant)
                .eq(other
                    .parts(b)
                    .flat_map(Part::characters)
                    .filter(significant))
    }

    fn equal_bytes(&self, a: Range<usize>, other: &Self, b: Range<usize>) -> bool {
        let mut right = other.chunks(b).peekable();
        for (left, mut l) in self.chunks(a) {
            while !l.is_empty() {
                let Some((block, r)) = right.peek_mut() else {
                    return false;
                };
                let n = l.len().min(r.len());
                // Exact same block at the same offset proves equality.
                // Differing block cuts can split a multibyte code point.
                if !(l.start == r.start && Arc::ptr_eq(&left.text, &block.text))
                    && self.0.read(left).as_bytes()[l.start..l.start + n]
                        != other.0.read(block).as_bytes()[r.start..r.start + n]
                {
                    return false;
                }
                l.start += n;
                r.start += n;
                if r.start == r.end {
                    right.next();
                }
            }
        }
        true
    }

    // A refresh replaces only the edited source. Keep plain syntax with the
    // immutable text so transfers, swaps and rule changes can reuse it. The
    // caller applies the current diff to its own copy, never the cache.
    pub(super) fn syntax(&self, language: &'static str) -> Option<Vec<u8>> {
        if self.len() > crate::syntax::MAX_STYLED_BYTES {
            return None;
        }
        let compute = || {
            crate::syntax::Highlighter::default().compute(0, language, self.slice(0..self.len()))
        };
        #[cfg(feature = "desktop-qa")]
        if std::env::var_os("AIREDIT_QA_COLD_COMPARE_SYNTAX").is_some() {
            return Some(compute());
        }
        let (cached_language, plain) = self.0.syntax.get_or_init(|| (language, compute()));
        Some(if *cached_language == language {
            plain.clone()
        } else {
            // One snapshot may be compared under a different filename.
            compute()
        })
    }

    pub(super) fn prepare(&self) -> Result<usize, String> {
        Ok(Index::prepare(&self.0)?.width)
    }

    pub(crate) fn newlines(&self) -> usize {
        self.offsets().len() - 1 - usize::from(self.len() != 0 && self.tail() != Some(b'\n'))
    }

    pub(super) fn offsets(&self) -> &Index {
        self.0.index.get().expect("offsets prepared before display")
    }
}

fn next_boundary(input: &str, next: &[u8]) -> Option<usize> {
    let anchor = next.get(..64)?;
    let bytes = input.as_bytes();
    if bytes.get(STRIDE..STRIDE + anchor.len()) == Some(anchor) {
        return Some(STRIDE);
    }
    let start = STRIDE - DRIFT;
    let area = bytes.get(start..(STRIDE + DRIFT + anchor.len()).min(bytes.len()))?;
    memchr::memmem::find(area, anchor).map(|pos| start + pos)
}

#[cfg(test)]
mod tests;
