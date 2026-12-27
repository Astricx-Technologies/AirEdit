//! Bounded windows for Search Everywhere. Keep byte offsets in the
//! document's normalized UTF-8 and count each matching logical line once.
use super::*;

const CONTEXT: usize = TERM_LIMIT * 4 + 512;
const OVERLAP: usize = 2 * CONTEXT;

#[derive(Default)]
struct Window<'a> {
    text: &'a str,
    base: usize,
    lines: usize,
    clipped: bool,
    partial: bool,
}

impl Scan<'_> {
    pub(super) fn live(&mut self, src: &Source) -> bool {
        let first = self.hits.len();
        self.name(&src.kind, &src.name, || Target::Live(src.id, None));
        let Some(input) = &src.text else { return true };
        let len = match input {
            LiveText::Inline(text) => text.len(),
            LiveText::Stream { len, .. } => *len,
        };
        // Preserve at least half the scan allowance for files on disk,
        // even when live edits span hundreds of MiB.
        self.bytes = (self.bytes + len).min(BUDGET / 2);
        let target = |range, original: &str| {
            Target::Live(
                src.id,
                Some(TextMatch {
                    range,
                    original: original.to_owned(),
                    revision: Some(src.revision),
                }),
            )
        };
        let read = match input {
            LiveText::Inline(text) => {
                self.rows(
                    &src.kind,
                    &src.name,
                    first,
                    Window {
                        text,
                        ..Default::default()
                    },
                    target,
                );
                return true;
            }
            LiveText::Stream { read, .. } => read,
        };
        let (mut base, mut lines) = (0, 0);
        let mut clipped = false;
        let mut skip = false;
        while base < len && self.hits.len() < RESULTS && self.hits.len() - first < 15 {
            if !(self.current)() {
                return false;
            }
            let Some(text) = read(base) else { return false };
            if text.is_empty() || text.len() > len - base {
                return false;
            }
            let end = base + text.len();
            if skip {
                // A hit in a long line has already been considered, including
                // when it was rejected by the symbols-only filter.
                if let Some(lf) = memchr::memchr(b'\n', text.as_bytes()) {
                    base += lf + 1;
                    lines += 1;
                    skip = false;
                } else {
                    base = end;
                }
                continue;
            }
            // Prefer a real line boundary. Re-read any incomplete tail on
            // the next turn without retaining another copy of that tail.
            let size = if end == len {
                text.len()
            } else {
                memchr::memrchr(b'\n', text.as_bytes()).map_or(0, |p| p + 1)
            };
            let partial = size == 0;
            let part = if partial { &text[..] } else { &text[..size] };
            let matched = self.rows(
                &src.kind,
                &src.name,
                first,
                Window {
                    text: part,
                    base,
                    lines,
                    clipped,
                    partial,
                },
                target,
            );
            if !partial {
                lines += memchr::memchr_iter(b'\n', part.as_bytes()).count();
                base += size;
                clipped = false;
            } else if matched {
                base = end;
                clipped = false;
                skip = true;
            } else {
                // Minified data may have no line breaks at all. Retain only
                // enough context to find crossing matches and their prefix.
                let mut cut = text.len().saturating_sub(OVERLAP);
                while !text.is_char_boundary(cut) {
                    cut -= 1;
                }
                if cut == 0 {
                    return false;
                }
                clipped |= !text[..cut].trim_start().is_empty();
                base += cut;
            }
        }
        true
    }

    pub(super) fn look(
        &mut self,
        kind: &str,
        name: &str,
        text: &str,
        target: impl Fn(Option<Range<i32>>) -> Target,
    ) {
        if self.hits.len() >= RESULTS || !(self.current)() {
            return;
        }
        let first = self.hits.len();
        self.name(kind, name, || target(None));
        self.rows(
            kind,
            name,
            first,
            Window {
                text,
                ..Default::default()
            },
            |range, _| target(Some(range)),
        );
    }

    fn name(&mut self, kind: &str, name: &str, target: impl FnOnce() -> Target) {
        if self.scope != Scope::Symbols
            && let Some(found) = self.literal.find(name)
        {
            self.hits.push(Hit {
                title: name.to_owned(),
                marked: Some(found.range()),
                detail: kind.into(),
                target: target(),
                line: 0,
            });
        }
    }

    fn rows(
        &mut self,
        kind: &str,
        name: &str,
        first: usize,
        window: Window<'_>,
        target: impl Fn(Range<i32>, &str) -> Target,
    ) -> bool {
        let mut offset = 0;
        let mut line_number = window.lines;
        let text = window.text;
        while self.hits.len() < RESULTS && self.hits.len() - first < 15 {
            let remaining = &text[offset..];
            let Some(found) = self.next_match(remaining) else {
                break;
            };
            // Keep enough right context for an entire match, a declaration
            // prefix and a 96-character preview before publishing this row.
            if window.partial && found.start + CONTEXT > text.len() {
                break;
            }
            let before = &remaining.as_bytes()[..found.start];
            let left = memchr::memrchr(b'\n', before).map_or(0, |i| i + 1);
            let right = memchr::memchr(b'\n', &remaining.as_bytes()[found.end..])
                .map_or(remaining.len(), |i| found.end + i);
            line_number += 1 + memchr::memchr_iter(b'\n', before).count();
            let clipped = window.clipped && offset == 0 && left == 0;
            let line = remaining[left..right].trim_start();
            let leading = right - line.len();
            let base = window.base + offset + leading;
            let line = line.trim_end();
            offset += (right + 1).min(remaining.len());
            let mut end = line.len().min(512);
            while !line.is_char_boundary(end) {
                end -= 1;
            }
            let prefix = &line[..end];
            // A return type or receiver can contain the same text as the
            // declared name. A symbol result must reveal the declaration.
            let symbol = (!clipped)
                .then(|| declaration(prefix))
                .flatten()
                .and_then(|name| {
                    let found = self.literal.find(name)?;
                    let start = name.as_ptr() as usize - prefix.as_ptr() as usize;
                    Some(start + found.start()..start + found.end())
                });
            if self.scope == Scope::Symbols && symbol.is_none() {
                continue;
            }
            let span = symbol
                .clone()
                .unwrap_or(found.start - leading..found.end - leading);
            let range = (base + span.start) as i32..(base + span.end) as i32;
            // Work in the original UTF-8 byte offsets. A minified document
            // can be one long line, so walk backwards only over the context.
            let start = line[..span.start]
                .char_indices()
                .rev()
                .nth(63)
                .map_or(0, |(i, _)| i);
            let end = line[span.end..]
                .char_indices()
                .nth(96)
                .map_or(line.len(), |(i, _)| span.end + i);
            // Trim context inward at joined characters. The exact matched bytes
            // must remain selectable even in a very long combining sequence.
            let start = crate::buffer::cluster_edge(line, start, true).min(span.start);
            let end = crate::buffer::cluster_edge(line, end, false).max(span.end);
            let mut title = if start > 0 || clipped {
                String::from("…")
            } else {
                String::new()
            };
            let mark = title.len() + span.start - start;
            title.push_str(&line[start..end]);
            self.hits.push(Hit {
                title: title.replace('\t', " "),
                marked: Some(mark..mark + span.len()),
                detail: format!(
                    "{kind}{} · {name}:{}",
                    if symbol.is_some() { " · Symbol" } else { "" },
                    line_number
                ),
                target: target(range, &line[span]),
                line: line_number as i32,
            });
        }
        offset > 0
    }
}
