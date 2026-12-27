//! Incremental recovery snapshots. FLTK owns the buffers on the event thread.
//! Only complete, immutable text and metadata travel to the session writer.
use super::{Buffer, Document, Editor, Session};
use serde::{Serialize, Serializer};
use std::{
    collections::HashMap,
    fmt, io,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

const BLOCK: i32 = 128 * 1024;
const TURN: Duration = Duration::from_millis(2);
const MAX_BLOCKS: usize = 16;

#[derive(Default)]
pub(super) struct Batch {
    drafts: HashMap<u64, PartialDraft>,
    #[cfg(feature = "desktop-qa")]
    timing: (usize, Duration),
}

impl Editor {
    pub(super) fn in_session(&self, doc: &Document) -> bool {
        !doc.private
            && self.pages.get(&doc.id).is_none_or(|page| {
                self.preferences.recover_json.get()
                    && page.json_pad.as_ref().is_some_and(|pad| pad.dirty())
            })
    }

    pub(super) fn checkpoint_buffer<'a>(&'a self, doc: &'a Document) -> Option<&'a Rc<Buffer>> {
        if let Some(page) = self.pages.get(&doc.id) {
            return page.json_pad.as_ref().map(|pad| &pad.input);
        }
        (doc.dirty() || self.folder_state.sheets.contains_key(&doc.id)).then_some(&doc.buffer)
    }
}

impl Batch {
    pub(super) fn advance(&mut self, editor: &Editor) -> io::Result<Option<Session<Blocks>>> {
        let start = Instant::now();
        let mut remaining = MAX_BLOCKS;
        // Revisit current tabs, including those completed during earlier turns.
        // Saving, closing or reordering a tab must not publish stale data.
        self.drafts
            .retain(|_, draft| draft.source.strong_count() > 0);
        for doc in editor.documents.iter().filter(|doc| editor.in_session(doc)) {
            let Some(buffer) = editor.checkpoint_buffer(doc) else {
                self.drafts.remove(&doc.id);
                continue;
            };
            let draft = self.drafts.entry(doc.id).or_default();
            draft.refresh(buffer);
            while draft.copy_block(buffer)? {
                remaining -= 1;
                if remaining == 0 || start.elapsed() >= TURN {
                    #[cfg(feature = "desktop-qa")]
                    self.measure(start, false);
                    return Ok(None);
                }
            }
        }
        // No events run between final revision checks and capturing metadata.
        let session = editor.session_with(|id, _| self.drafts.remove(&id).unwrap().blocks);
        #[cfg(feature = "desktop-qa")]
        self.measure(start, true);
        Ok(Some(session))
    }

    #[cfg(feature = "desktop-qa")]
    fn measure(&mut self, start: Instant, complete: bool) {
        self.timing.0 += 1;
        self.timing.1 = self.timing.1.max(start.elapsed());
        if complete && self.timing.0 > 1 {
            eprintln!(
                "Recovery copy turns {}, longest {:.3} ms",
                self.timing.0,
                self.timing.1.as_secs_f64() * 1000.
            );
        }
    }
}

#[derive(Default)]
struct PartialDraft {
    source: Weak<Buffer>,
    revision: u64,
    blocks: Blocks,
    next: usize,
}

impl PartialDraft {
    fn refresh(&mut self, buffer: &Rc<Buffer>) {
        let same_buffer = self.source.as_ptr() == Rc::as_ptr(buffer);
        if same_buffer && self.revision == buffer.revision() {
            return;
        }
        self.next = 0;
        if !same_buffer
            || !buffer.visit_edits(self.revision, |at, deleted, inserted| {
                self.blocks.rebase(at, deleted, inserted)
            })
        {
            self.blocks.0.clear();
            self.source = Rc::downgrade(buffer);
        }
        self.revision = buffer.revision();
    }

    fn copy_block(&mut self, buffer: &Buffer) -> io::Result<bool> {
        let pieces = &mut self.blocks.0;
        let mut start = self.next.checked_sub(1).map_or(0, |i| pieces[i].end());
        while let Some(piece) = pieces.get(self.next).filter(|p| p.start == start) {
            start = piece.end();
            self.next += 1;
        }
        if start == buffer.len() && self.next == pieces.len() {
            return Ok(false);
        }
        let limit = pieces
            .get(self.next)
            .map_or(buffer.len(), |piece| piece.start);
        let end = buffer.align(start.saturating_add(BLOCK).min(limit));
        let text = buffer.range(start..end);
        if end <= start || text.len() != (end - start) as usize {
            return Err(io::Error::other("Could not read the entire draft."));
        }
        pieces.insert(self.next, Piece { start, text });
        self.next += 1;
        Ok(true)
    }
}

struct Piece {
    start: i32,
    text: String,
}

impl Piece {
    fn end(&self) -> i32 {
        self.start + self.text.len() as i32
    }
}

#[derive(Default)]
pub(super) struct Blocks(Vec<Piece>);

impl Blocks {
    // Preserve unaffected bytes even during continuous typing near the top
    // of a large file. Only holes left by intersecting edits need a new copy.
    fn rebase(&mut self, at: i32, deleted: i32, inserted: i32) {
        self.0.retain_mut(|piece| {
            if piece.end() <= at {
                return true;
            }
            if piece.start >= at + deleted {
                piece.start += inserted - deleted;
                return true;
            }
            false
        });
    }
}

// Stream a single escaped JSON string with the existing on-disk schema.
// No additional contiguous draft allocation is needed by the writer.
impl fmt::Display for Blocks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for piece in &self.0 {
            f.write_str(&piece.text)?;
        }
        Ok(())
    }
}

impl Serialize for Blocks {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successive_replacements_only_keep_unaffected_intervals() {
        let mut blocks = Blocks(
            (0..5)
                .map(|index| Piece {
                    start: index * 3,
                    text: format!("{index:03}"),
                })
                .collect(),
        );
        blocks.rebase(4, 4, 8);
        blocks.rebase(0, 0, 7);
        blocks.rebase(20, 3, 0);
        assert_eq!(
            blocks
                .0
                .iter()
                .map(|p| (p.start, p.text.as_str()))
                .collect::<Vec<_>>(),
            [(7, "000"), (20, "004")]
        );
        blocks.rebase(10, 10, 0);
        assert_eq!(blocks.0[1].start, 10);
        blocks.rebase(8, 0, 1);
        assert_eq!(blocks.0.len(), 1);
        assert_eq!(blocks.0[0].start, 11);
        blocks.rebase(0, 14, 0);
        assert!(blocks.0.is_empty());
    }

    #[test]
    fn recovery_pieces_serialize_as_one_legacy_string() {
        let mut pieces = Blocks::default();
        for text in ["", "a\\b\n", "例\t\"", "👩‍💻", "\r\n"] {
            pieces.0.push(Piece {
                start: pieces.0.last().map_or(0, Piece::end),
                text: text.to_owned(),
            });
        }
        assert_eq!(
            serde_json::to_vec(&pieces).unwrap(),
            serde_json::to_vec("a\\b\n例\t\"👩‍💻\r\n").unwrap()
        );
        assert_eq!(serde_json::to_string(&Blocks::default()).unwrap(), "\"\"");
    }
}
