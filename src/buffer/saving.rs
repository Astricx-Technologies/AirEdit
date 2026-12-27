//! Preserve the bytes present when Save was invoked. Only the unread suffix
//! needs tracking. Untouched text stays in FLTK, deleted text comes from its
//! modify callback, and newly inserted text never enters this snapshot.
use super::{Buffer, RefCell};
use std::rc::Rc;
use std::{collections::VecDeque, io, ops::Range};

const MAX_REMOVED: usize = 4 << 20;
const MAX_SPANS: usize = 1024;

enum Span {
    Live(Range<i32>),
    Deleted(String),
}

pub(super) struct Tail {
    spans: VecDeque<Span>,
    removed_bytes: usize,
    invalid: bool,
}

impl Tail {
    fn new(len: i32) -> Self {
        Self {
            spans: if len == 0 {
                VecDeque::new()
            } else {
                VecDeque::from([Span::Live(0..len)])
            },
            removed_bytes: 0,
            invalid: false,
        }
    }

    pub(super) fn edit(&mut self, at: i32, deleted: i32, inserted: i32, removed: &[u8]) {
        if self.invalid || self.spans.is_empty() {
            return;
        }
        if removed.len() != deleted as usize || self.spans.len() > MAX_SPANS {
            self.invalid = true;
            return;
        }
        let end = at + deleted;
        let delta = inserted - deleted;
        for span in std::mem::take(&mut self.spans) {
            let Span::Live(range) = span else {
                self.spans.push_back(span);
                continue;
            };
            if range.end <= at {
                self.spans.push_back(Span::Live(range));
                continue;
            }
            if range.start < at {
                self.spans.push_back(Span::Live(range.start..at));
            }
            let low = range.start.max(at);
            let high = range.end.min(end);
            if low < high {
                self.removed_bytes += (high - low) as usize;
                if self.removed_bytes > MAX_REMOVED {
                    self.invalid = true;
                    return;
                }
                let bytes = &removed[(low - at) as usize..(high - at) as usize];
                let Ok(text) = std::str::from_utf8(bytes) else {
                    self.invalid = true;
                    return;
                };
                self.spans.push_back(Span::Deleted(text.to_owned()));
            }
            if range.end > end {
                self.spans
                    .push_back(Span::Live(range.start.max(end) + delta..range.end + delta));
            }
        }
    }

    fn next(&mut self, read: impl FnOnce(Range<i32>) -> String) -> io::Result<Option<String>> {
        if self.invalid {
            return Err(io::Error::other(
                "Too many changes during save. Please save again.",
            ));
        }
        match self.spans.pop_front() {
            None => Ok(None),
            Some(Span::Deleted(text)) => Ok(Some(text)),
            Some(Span::Live(range)) => {
                let text = read(range.clone());
                if text.is_empty() || text.len() > range.len() {
                    return Err(io::Error::other("Could not read a save block."));
                }
                let next = range.start + text.len() as i32;
                if next < range.end {
                    self.spans.push_front(Span::Live(next..range.end));
                }
                Ok(Some(text))
            }
        }
    }
}

/// The writer keeps one request and at most one pending replacement.
/// The buffer has only weak references, so cancellation discards all data.
pub(crate) struct Snapshot {
    pub buffer: Rc<Buffer>,
    pub revision: u64,
    pub len: usize,
    tail: Rc<RefCell<Tail>>,
}

impl Snapshot {
    pub fn new(buffer: &Rc<Buffer>) -> Self {
        let tail = Rc::new(RefCell::new(Tail::new(buffer.len())));
        let mut observers = buffer.state.saving.borrow_mut();
        observers.retain(|weak| weak.strong_count() > 0);
        observers.push(Rc::downgrade(&tail));
        Self {
            buffer: buffer.clone(),
            revision: buffer.revision(),
            len: buffer.len() as usize,
            tail,
        }
    }

    pub fn next_block(&self) -> io::Result<Option<String>> {
        self.tail.borrow_mut().next(|range| {
            let end = self
                .buffer
                .align(range.start.saturating_add(512 * 1024).min(range.end));
            self.buffer.range(range.start..end)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_survives_edits_across_the_read_boundary() {
        let original = "hello 東京 – 💻\nनमस्ते world";
        let mut current = original.to_string();
        let mut tail = Tail::new(current.len() as i32);
        let mut snapshot = tail.next(|_| "hello ".to_string()).unwrap().unwrap();
        for (find, replace) in [
            ("lo 東", "слово"),
            ("во京", "edit"),
            ("💻", "न"),
            ("edit – न\nन", ""),
            ("world", "W!"),
        ] {
            let at = current.find(find).unwrap();
            tail.edit(
                at as i32,
                find.len() as i32,
                replace.len() as i32,
                find.as_bytes(),
            );
            current.replace_range(at..at + find.len(), replace);
        }
        tail.edit(0, 0, 3, &[]);
        current.insert_str(0, "new");
        while let Some(part) = tail
            .next(|range| current[range.start as usize..range.end as usize].to_owned())
            .unwrap()
        {
            snapshot.push_str(&part);
        }
        assert_eq!(snapshot, original);
    }

    #[test]
    fn interleaved_reads_and_edits_keep_each_original_byte_once() {
        let original = "α東京9🌿 ó\r\n".repeat(128);
        let mut text = original.clone();
        let mut snapshot = String::new();
        let mut tail = Tail::new(text.len() as i32);
        let mut step = 0usize;
        while let Some(piece) = tail
            .next(|range| {
                let start = range.start as usize;
                let mut end = (start + 29).min(range.end as usize);
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                text[start..end].to_owned()
            })
            .unwrap()
        {
            snapshot.push_str(&piece);
            let mut low = (step * 137) % text.len();
            while !text.is_char_boundary(low) {
                low -= 1;
            }
            let mut high = (low + step % 16).min(text.len());
            while !text.is_char_boundary(high) {
                high += 1;
            }
            let inserted = ["", "文", "foo", "➡️", "δ"][step % 5];
            tail.edit(
                low as i32,
                (high - low) as i32,
                inserted.len() as i32,
                &text.as_bytes()[low..high],
            );
            text.replace_range(low..high, inserted);
            step += 1;
        }
        assert!(step > 50);
        assert_eq!(snapshot, original);
    }

    #[test]
    fn excessive_or_missing_deleted_data_cancels_the_write() {
        for removed in [&b""[..], &vec![b'a'; MAX_REMOVED + 1]] {
            let mut tail = Tail::new(MAX_REMOVED as i32 + 1);
            tail.edit(0, MAX_REMOVED as i32 + 1, 0, removed);
            assert!(tail.next(|_| unreachable!()).is_err());
        }
    }
}
