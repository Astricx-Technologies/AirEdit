//! Only the event thread may read the native buffers. Give the event loop
//! a chance to handle keys, tab switches and close requests during a review.
use super::*;
use std::time::{Duration, Instant};

const BLOCK: i32 = 128 * 1024;
const TURN: Duration = Duration::from_millis(2);

pub(super) struct Capture {
    source: (u64, u64),
    focus: (u64, u64),
    applying: bool,
    local: String,
    merged: String,
    #[cfg(feature = "desktop-qa")]
    timing: (usize, Duration),
}

fn append(text: &mut String, buffer: &Buffer) -> Result<(), &'static str> {
    let start = text.len() as i32;
    let end = buffer.align((start + BLOCK).min(buffer.len()));
    let part = buffer.range(start..end);
    if end <= start || part.len() != (end - start) as usize {
        return Err("Could not read the full review. Both tabs are unchanged.");
    }
    text.push_str(&part);
    Ok(())
}

impl Capture {
    fn copy(&mut self, editor: &Editor) -> Result<Option<usize>, &'static str> {
        let start = Instant::now();
        let active = editor.document();
        let Some(index) = editor.documents.iter().position(|d| key(d) == self.source) else {
            return Err("The original tab changed. Start a fresh review.");
        };
        let source = &editor.documents[index];
        if key(active) != self.focus
            || editor.folder_state.applying
            || source.private
            || source.large.is_some()
        {
            return Err("Tab or edits changed. Run the review again.");
        }
        if self.focus != self.source
            && active
                .review
                .as_deref()
                .and_then(|link| editor.review_source(link))
                != Some(index)
        {
            return Err("Original tab unavailable. Save a separate copy.");
        }
        for _ in 0..16 {
            if self.local.len() < source.buffer.len() as usize {
                append(&mut self.local, &source.buffer)?;
            } else if self.applying && self.merged.len() < active.buffer.len() as usize {
                append(&mut self.merged, &active.buffer)?;
            } else {
                break;
            }
            if start.elapsed() >= TURN {
                break;
            }
        }
        let ready = self.local.len() == source.buffer.len() as usize
            && (!self.applying || self.merged.len() == active.buffer.len() as usize);
        #[cfg(feature = "desktop-qa")]
        {
            self.timing.0 += 1;
            self.timing.1 = self.timing.1.max(start.elapsed());
            if ready && self.timing.0 > 1 {
                eprintln!(
                    "Review copy turns {}, longest {:.3} ms",
                    self.timing.0,
                    self.timing.1.as_secs_f64() * 1000.
                );
            }
        }
        Ok(ready.then_some(index))
    }
}

impl Editor {
    pub(super) fn start_review_copy(&mut self, source: usize, applying: bool) {
        let doc = &self.documents[source];
        let active = self.document();
        if doc.buffer.len() as usize > merge::LIMIT
            || applying && active.buffer.len() as usize > merge::DRAFT_LIMIT
        {
            self.ui.notice("Review is too large. Save a separate copy.");
            return;
        }
        self.review.capture = Some(Capture {
            source: key(doc),
            focus: key(active),
            applying,
            local: String::with_capacity(doc.buffer.len() as usize),
            merged: String::with_capacity(if applying {
                active.buffer.len() as usize
            } else {
                0
            }),
            #[cfg(feature = "desktop-qa")]
            timing: Default::default(),
        });
        self.review.running = true;
        self.copy_review();
    }

    pub(in crate::editor) fn copy_review(&mut self) {
        let Some(mut job) = self.review.capture.take() else {
            return;
        };
        match job.copy(self) {
            Ok(None) => {
                self.review.capture = Some(job);
                let sender = self.sender;
                app::add_timeout3(0.0003, move |_| sender.send(Message::CopyReview));
            }
            Err(why) => {
                self.review.running = false;
                if job.focus == key(self.document()) && self.document().review.is_some() {
                    self.review_failed(why);
                } else {
                    self.ui.notice(why);
                }
            }
            Ok(Some(index)) if job.applying => {
                self.verify_review(index, job.local, job.merged);
            }
            Ok(Some(index)) => self.prepare_review(index, job.local),
        }
    }
}
