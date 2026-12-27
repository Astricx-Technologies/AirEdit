//! Index byte ranges in one pass after serde_json validates the whole input.
//! Keep each range only once, including property names. A container's width
//! skips its descendants when walking siblings. All offsets fit in u32 under
//! the 16 MiB input cap. Property names are spans too, but only values count
//! toward the limit. No part of the input is rewritten or reserialized.
#[derive(Debug)]
pub(crate) enum Error {
    Invalid,
    Limit,
    Cancelled,
}
use Error::Invalid;

struct Span {
    start: u32,
    end: u32,
    width: u32,
    children: u32,
}

pub(crate) struct Index {
    spans: Vec<Span>,
}

impl Index {
    pub fn new(
        text: &str,
        max_values: usize,
        max_depth: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, Error> {
        if text.len() > 16 << 20 {
            return Err(Error::Limit);
        }
        if cancelled() {
            return Err(Error::Cancelled);
        }
        serde_json::from_str::<&serde_json::value::RawValue>(text).map_err(|_| Invalid)?;
        let bytes = text.as_bytes();
        let mut spans: Vec<Span> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        let mut values: usize = 0;
        let mut pos = 0;
        while pos < bytes.len() {
            let start = pos;
            let byte = bytes[pos];
            pos += 1;
            match byte {
                b'}' | b']' => {
                    let parent = open.pop().ok_or(Invalid)?;
                    spans[parent].end = pos as u32;
                    spans[parent].width = (spans.len() - parent) as u32;
                    continue;
                }
                b':' => {
                    // The preceding string was a property name, not a value.
                    values = values.checked_sub(1).ok_or(Invalid)?;
                    continue;
                }
                b',' | b' ' | b'\n' | b'\r' | b'\t' => continue,
                _ => {}
            }
            values += 1;
            if values > max_values || open.len() > max_depth {
                return Err(Error::Limit);
            }
            if spans.len().is_multiple_of(256) && cancelled() {
                return Err(Error::Cancelled);
            }
            if let Some(&parent) = open.last() {
                spans[parent].children += 1;
            }
            match byte {
                b'[' | b'{' => open.push(spans.len()),
                b'"' => loop {
                    // Escaped quotes and backslashes both consume the next byte.
                    let next = *bytes.get(pos).ok_or(Invalid)?;
                    pos += 1;
                    match next {
                        b'"' => break,
                        b'\\' => pos += 1,
                        _ => {}
                    }
                },
                _ => {
                    // Numbers and literal keywords contain only these ASCII bytes.
                    while pos < bytes.len()
                        && matches!(bytes[pos],
                        b'0'..=b'9' | b'a'..=b'z' | b'E' | b'+' | b'-' | b'.')
                    {
                        pos += 1;
                    }
                }
            }
            spans.push(Span {
                start: start as u32,
                end: pos as u32,
                width: 1,
                children: 0,
            });
        }
        if spans.is_empty() || !open.is_empty() {
            return Err(Invalid);
        }
        Ok(Self { spans })
    }

    /// Supply the immutable input that was indexed. Clipboard snapshots keep
    /// this table beside their text, so the table does not own another copy.
    pub fn root<'a>(&'a self, text: &'a str) -> Node<'a> {
        Node {
            text,
            spans: &self.spans,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Node<'a> {
    text: &'a str,
    spans: &'a [Span],
}

impl<'a> Node<'a> {
    pub fn range(self) -> std::ops::Range<i32> {
        let first = &self.spans[0];
        first.start as i32..first.end as i32
    }

    pub fn byte_range(self) -> std::ops::Range<usize> {
        let first = &self.spans[0];
        first.start as usize..first.end as usize
    }

    pub fn raw(self) -> &'a str {
        &self.text[self.byte_range()]
    }

    pub fn child_count(self) -> usize {
        let count = self.spans[0].children as usize;
        if self.kind() == "object" {
            count / 2
        } else {
            count
        }
    }

    /// Direct array items or object properties, in source order.
    pub fn items(self) -> impl Iterator<Item = (Option<Self>, Self)> {
        let object = self.kind() == "object";
        let mut tokens = self.children();
        std::iter::from_fn(move || {
            let key = if object { Some(tokens.next()?) } else { None };
            Some((key, tokens.next()?))
        })
    }

    pub fn kind(self) -> &'static str {
        match self.raw().as_bytes()[0] {
            b'{' => "object",
            b'[' => "array",
            b'"' => "string",
            b'n' => "null",
            b't' => "true",
            b'f' => "false",
            _ => "number",
        }
    }

    pub fn children(self) -> impl Iterator<Item = Self> {
        let mut rest = &self.spans[1..];
        std::iter::from_fn(move || {
            let (spans, tail) = rest.split_at(rest.first()?.width as usize);
            rest = tail;
            Some(Self {
                text: self.text,
                spans,
            })
        })
    }
}
