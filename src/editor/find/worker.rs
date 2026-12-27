//! Keep native buffers on the event thread. One worker per window examines
//! immutable snapshots. Only the latest queued operation can follow it.
use super::{Buffer, Key, Target, search};
use regex::Regex;
use std::{
    ops::Range,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    time::Instant,
};

const INLINE: usize = 32 * 1024;
const BLOCK: usize = 256 * 1024;

pub(super) enum Operation {
    Search,
    Replace {
        template: String,
        range: Option<Range<usize>>,
        cursor: usize,
    },
}

pub(super) enum ResultData {
    Prefix(search::Matches),
    Matches(Regex, search::Matches),
    Replacement {
        template: String,
        count: usize,
        all: bool,
        runs: Vec<(Range<usize>, std::ffi::CString)>,
        lines: Option<crate::buffer::BulkLines>,
        cursor: (usize, usize),
    },
}

pub(super) struct Reply {
    pub key: Key,
    pub result: Result<ResultData, String>,
}

struct Request {
    key: Key,
    action: Operation,
    pattern: Option<Regex>,
}

impl Request {
    fn run(
        self,
        text: &str,
        cancelled: &AtomicBool,
        preview: Option<&mut dyn FnMut(search::Matches)>,
    ) -> Reply {
        let keep_going = || !cancelled.load(Ordering::Relaxed);
        let result = (|| {
            let pattern = match self.pattern {
                Some(p) => p,
                None => search::pattern(&self.key.query, self.key.options)
                    .map_err(|e| format!("Invalid regular expression: {e}"))?,
            };
            match self.action {
                Operation::Search => {
                    let found = search::matches_while(
                        &pattern,
                        &self.key.query,
                        self.key.options,
                        text,
                        keep_going,
                        preview,
                    );
                    Ok(ResultData::Matches(pattern, found))
                }
                Operation::Replace {
                    template,
                    range,
                    cursor,
                } => {
                    let all = range.is_none();
                    let (patches, count, mapped) = if let Some(span) = range {
                        let value = search::replacement(
                            &pattern, text, &span, &template, self.key.options.regex,
                        ).ok_or("Could not expand the replacement. Check its size and capture references.")?;
                        if (text.len() - span.len() + value.len()) as u64
                            > crate::files::MAX_EDIT_BYTES
                        {
                            return Err("The replacement would exceed the editor limit.".into());
                        }
                        (vec![(span, value)], 1, cursor)
                    } else {
                        search::replacements(
                            &pattern,
                            text,
                            &template,
                            self.key.options.regex,
                            keep_going,
                            Some(cursor),
                        )
                        .map_err(|err| err.to_string())?
                    };
                    let mut runs = Vec::with_capacity(patches.len());
                    for (span, value) in patches {
                        if text[span.clone()] != value {
                            runs.push((
                                span,
                                std::ffi::CString::new(value)
                                    .map_err(|_| "Text contains a null byte.")?,
                            ));
                        }
                    }
                    let lines = crate::buffer::BulkLines::prepare(text, &runs, keep_going);
                    Ok(ResultData::Replacement {
                        lines,
                        cursor: (cursor, mapped),
                        template,
                        count,
                        all,
                        runs,
                    })
                }
            }
        })();
        Reply {
            key: self.key,
            result,
        }
    }
}

struct Task {
    key: Key,
    stop: Arc<AtomicBool>,
    receiver: Receiver<Reply>,
}

struct Copy {
    target: Target,
    text: Arc<String>,
}

#[derive(Default)]
pub(super) struct Worker {
    queued: Option<(Request, Rc<Buffer>)>,
    running: Option<Task>,
    copy: Option<Copy>,
    pub scheduled: bool,
}

impl Worker {
    pub fn pending(&self) -> bool {
        self.queued.is_some()
            || self
                .running
                .as_ref()
                .is_some_and(|r| !r.stop.load(Ordering::Relaxed))
    }

    pub fn cancel(&mut self, keep: Option<Target>) {
        if let Some(worker) = &self.running {
            worker.stop.store(true, Ordering::Relaxed);
        }
        self.queued = None;
        if self.copy.as_ref().map(|s| s.target) != keep {
            self.copy = None;
        }
    }

    pub fn submit(
        &mut self,
        key: Key,
        buffer: Rc<Buffer>,
        action: Operation,
        pattern: Option<Regex>,
    ) -> Option<Reply> {
        self.cancel(Some(key.target));
        let request = Request {
            key,
            action,
            pattern,
        };
        // Simple short literal searches have no scheduling latency.
        if buffer.len() as usize <= INLINE
            && !request.key.options.regex
            && request.key.query.len() <= 256
            && matches!(request.action, Operation::Search)
        {
            return Some(request.run(&buffer.text(), &AtomicBool::new(false), None));
        }
        self.queued = Some((request, buffer));
        None
    }

    pub fn has_work(&self) -> bool {
        self.running.is_some() || self.queued.is_some()
    }

    pub fn poll(&mut self) -> Option<Reply> {
        if let Some(task) = self.running.take() {
            match task.receiver.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.running = Some(task);
                    return None;
                }
                Ok(prefix) if matches!(prefix.result, Ok(ResultData::Prefix(_))) => {
                    let cancelled = task.stop.load(Ordering::Relaxed);
                    self.running = Some(task);
                    return (!cancelled).then_some(prefix);
                }
                reply if !task.stop.load(Ordering::Relaxed) => {
                    return Some(reply.unwrap_or_else(|_| Reply {
                        key: task.key,
                        result: Err("The search stopped unexpectedly. Try again.".into()),
                    }));
                }
                _ => {}
            }
        }
        let (request, buffer) = self.queued.as_ref()?;
        if buffer.revision() != request.key.target.revision {
            self.cancel(None);
            return None;
        }
        let size = buffer.len() as usize;
        let copy = self.copy.get_or_insert_with(|| Copy {
            target: request.key.target,
            text: Arc::new(String::with_capacity(size)),
        });
        let start = Instant::now();
        for _ in 0..8 {
            let from = copy.text.len();
            if from == size {
                break;
            }
            let end = buffer.align((from + BLOCK).min(size) as i32);
            let block = buffer.range(from as i32..end);
            if block.is_empty() {
                let key = request.key.clone();
                self.cancel(None);
                return Some(Reply {
                    key,
                    result: Err("Could not read the complete document.".into()),
                });
            }
            Arc::get_mut(&mut copy.text)
                .expect("only complete snapshots are shared")
                .push_str(&block);
            if start.elapsed().as_micros() >= 1300 {
                break;
            }
        }
        if copy.text.len() < size {
            return None;
        }
        let source = copy.text.clone();
        let (request, _) = self.queued.take().unwrap();
        let key = request.key.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        // One prefix and one final reply. Never wait on the UI to free a
        // slot during cancellation, tab changes or shutdown.
        let (sender, receiver) = mpsc::sync_channel(2);
        if std::thread::Builder::new()
            .name("find-text".into())
            .spawn(move || {
                let key = request.key.clone();
                let mut publish = |hits| {
                    let _ = sender.send(Reply {
                        key: key.clone(),
                        result: Ok(ResultData::Prefix(hits)),
                    });
                };
                let _ = sender.send(request.run(&source, &cancel, Some(&mut publish)));
            })
            .is_err()
        {
            return Some(Reply {
                key,
                result: Err("Couldn’t start search. Try again.".into()),
            });
        }
        self.running = Some(Task {
            key,
            receiver,
            stop,
        });
        None
    }

    pub fn delay(&self) -> f64 {
        if self.running.is_some() { 0.008 } else { 0.001 }
    }
}
