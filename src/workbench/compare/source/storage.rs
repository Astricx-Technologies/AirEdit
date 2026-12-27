//! Only immutable snapshots use block compression. The two native edit
//! buffers remain directly editable. No temporary files or persisted data.
use super::{Block, Content, Text};
use std::{
    ops::Range,
    sync::{Arc, Mutex},
};

const PACK_AT: usize = 16 << 20;
const PREFIX: usize = 64;
const MIN_BLOCK: usize = 64 << 10;

pub(super) enum Storage {
    Plain(Arc<String>),
    Packed {
        len: usize,
        head: [u8; PREFIX],
        last: u8,
        records: Box<airedit_records::Records>,
    },
}

impl Text {
    pub(super) fn block(input: &str, total: usize) -> Result<Arc<Self>, &'static str> {
        if total > PACK_AT
            && input.len() >= MIN_BLOCK
            && let Some(records) = airedit_records::Records::pack(input)
        {
            return Ok(Arc::new(Self {
                data: Storage::Packed {
                    len: input.len(),
                    head: input.as_bytes()[..PREFIX].try_into().unwrap(),
                    last: input.as_bytes()[input.len() - 1],
                    records: Box::new(records),
                },
                lines: (crate::buffer::line_breaks(input.as_bytes())).into(),
                breaks: Default::default(),
            }));
        }
        let mut part = String::new();
        part.try_reserve_exact(input.len())
            .map_err(|_| super::MEMORY)?;
        part.push_str(input);
        Ok(Self::new(part))
    }

    pub(super) fn plain(&self) -> Option<&str> {
        match &self.data {
            Storage::Plain(s) => Some(s),
            Storage::Packed { .. } => None,
        }
    }

    pub(super) fn len(&self) -> usize {
        match &self.data {
            Storage::Plain(s) => s.len(),
            Storage::Packed { len, .. } => *len,
        }
    }

    pub(super) fn head(&self) -> &[u8] {
        match &self.data {
            Storage::Plain(s) => s.as_bytes(),
            Storage::Packed { head, .. } => head,
        }
    }

    pub(super) fn tail(&self) -> Option<u8> {
        match &self.data {
            Storage::Plain(s) => s.as_bytes().last().copied(),
            Storage::Packed { last, .. } => Some(*last),
        }
    }

    // Only our own immutable, bounded encoder output reaches the decoder.
    // Validate UTF-8 again before displaying or transferring any text.
    pub(super) fn unpack(&self) -> Arc<String> {
        match &self.data {
            Storage::Plain(s) => s.clone(),
            Storage::Packed { records, .. } => Arc::new(records.restore()),
        }
    }

    pub(super) fn starts(&self, input: &str) -> bool {
        if let Some(raw) = self.plain() {
            return input.starts_with(raw);
        }
        input.len() >= self.len()
            && input.as_bytes().starts_with(self.head())
            && input.as_bytes().get(self.len() - 1).copied() == self.tail()
            && input.starts_with(self.unpack().as_str())
    }

    #[cfg(any(test, all(target_os = "macos", feature = "desktop-qa")))]
    pub(super) fn stored(&self) -> usize {
        match &self.data {
            Storage::Plain(s) => s.len(),
            Storage::Packed { records, .. } => records.stored(),
        }
    }
}

// Two adjacent blocks cover a line crossing a seam. Cache ownership is
// per snapshot so closing the comparison also releases decompressed text.
// The lock protects only references, never decoding or native rendering.
#[derive(Default)]
pub(super) struct Cache(Mutex<[Entry; 2]>);
type Entry = Option<(usize, Arc<String>)>;
impl Content {
    pub(super) fn read(&self, block: &Block) -> Arc<String> {
        if let Storage::Plain(raw) = &block.text.data {
            return raw.clone();
        }
        {
            let cache = self.cache.0.lock().unwrap();
            for (pos, s) in cache.iter().flatten() {
                if *pos == block.start {
                    return s.clone();
                }
            }
        }
        let text = block.text.unpack();
        let mut cache = self.cache.0.lock().unwrap();
        cache[1] = cache[0].take();
        cache[0] = Some((block.start, text.clone()));
        text
    }
}

pub(super) struct Part {
    pub data: Arc<String>,
    pub range: Range<usize>,
}
impl std::ops::Deref for Part {
    type Target = str;
    fn deref(&self) -> &str {
        &self.data[self.range.clone()]
    }
}
impl Part {
    pub(super) fn characters(mut self) -> impl Iterator<Item = char> {
        std::iter::from_fn(move || {
            let c = self.chars().next()?;
            self.range.start += c.len_utf8();
            Some(c)
        })
    }
}
