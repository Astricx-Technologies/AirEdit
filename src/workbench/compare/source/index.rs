//! Immutable block-relative line positions are valid even when an earlier
//! insertion changes every following byte offset. Only a small directory of
//! absolute positions and the widths of lines across seams need rebuilding.
use super::{Content, Text};
use std::sync::Arc;

pub(super) struct Breaks {
    ends: Arc<Ends>,
    head: usize,
    inner: usize,
    tail: usize,
}

// Many logs and exports have a fixed record size. Store just the first
// newline and the distance between successive ones when the entire block
// has been verified. A block may start or end in the middle of a record.
enum Ends {
    Regular { first: u32, step: u32, count: usize },
    Explicit(Vec<u32>),
}

impl Ends {
    fn len(&self) -> usize {
        match self {
            Self::Regular { count, .. } => *count,
            Self::Explicit(v) => v.len(),
        }
    }

    fn at(&self, i: usize) -> u32 {
        match self {
            Self::Regular { first, step, count } => {
                debug_assert!(i < *count);
                first + i as u32 * step
            }
            Self::Explicit(v) => v[i],
        }
    }

    fn partition_point(&self, test: impl Fn(u32) -> bool) -> usize {
        let (mut start, mut end) = (0, self.len());
        while start < end {
            let mid = (start + end) / 2;
            if test(self.at(mid)) {
                start = mid + 1;
            } else {
                end = mid;
            }
        }
        start
    }
}

impl Text {
    fn regular_lines(&self, text: &str) -> Option<Breaks> {
        let count = self.line_count();
        if count < 16 || !text.is_ascii() {
            return None;
        }
        let bytes = text.as_bytes();
        let first = memchr::memchr(b'\n', bytes)? + 1;
        let last = memchr::memrchr(b'\n', bytes)? + 1;
        let step = (last - first) / (count - 1);
        if (count - 1) * step != last - first {
            return None;
        }
        // line_count counted every LF independently. Check every interior
        // position too, so neither missing nor extra line breaks can pass.
        let mut end = first + step;
        while end < last {
            if bytes[end - 1] != b'\n' {
                return None;
            }
            end += step;
        }
        Some(Breaks {
            ends: Arc::new(Ends::Regular {
                first: first as u32,
                step: step as u32,
                count,
            }),
            head: first,
            inner: step,
            tail: bytes.len() - last,
        })
    }

    fn line_count(&self) -> usize {
        *self
            .lines
            .get_or_init(|| memchr::memchr_iter(b'\n', self.plain().unwrap().as_bytes()).count())
    }

    fn scan(&self) -> &Breaks {
        self.breaks.get_or_init(|| {
            let data = self.unpack();
            let text = data.as_str();
            let tabs = memchr::memchr(b'\t', text.as_bytes()).is_some();
            if !tabs && let Some(lines) = self.regular_lines(text) {
                return lines;
            }
            let mut ends = Vec::with_capacity(self.line_count());
            let mut head = 0;
            let mut inner = 0;
            let mut start = 0;
            let width = |line: &str| {
                if !tabs && line.is_ascii() {
                    line.len()
                } else {
                    super::super::columns(line)
                }
            };
            for pos in memchr::memchr_iter(b'\n', text.as_bytes()) {
                let end = pos + 1;
                let len = end - start;
                if start == 0 {
                    head = width(&text[..end]);
                } else if len > inner || (tabs && len * 4 > inner) {
                    inner = inner.max(width(&text[start..end]));
                }
                ends.push(end as u32);
                start = end;
            }
            Breaks {
                ends: Arc::new(Ends::Explicit(ends)),
                head,
                inner,
                tail: width(&text[start..]),
            }
        })
    }
}

struct Group {
    block: usize,
    base: u32,
    first: usize,
    ends: Arc<Ends>,
}

pub(in crate::workbench::compare) struct Index {
    groups: Vec<Group>,
    size: u32,
    rows: usize,
    pub(super) width: usize,
}

impl Index {
    pub(super) fn prepare(content: &Content) -> Result<&Self, String> {
        if let Some(index) = content.index.get() {
            return Ok(index);
        }
        if content.bytes > crate::tools::DIFF_BYTES {
            return Err("Comparison exceeds 128 MiB per side.".into());
        }
        let tail = content
            .blocks
            .last()
            .is_some_and(|b| b.text.len() != 0 && b.text.tail() != Some(b'\n'));
        let rows = content
            .blocks
            .iter()
            .map(|b| b.text.line_count())
            .sum::<usize>()
            + usize::from(tail);
        if rows > super::MAX_ROWS {
            return Err("Use a range with up to eight million lines per side.".into());
        }
        Ok(content.index.get_or_init(|| {
            let mut groups = Vec::with_capacity(content.blocks.len());
            let mut first = 1;
            let mut width = 0;
            let mut carry = 0;
            for (number, block) in content.blocks.iter().enumerate() {
                let lines = block.text.scan();
                if lines.ends.len() == 0 {
                    carry += lines.tail;
                    continue;
                }
                groups.push(Group {
                    block: number,
                    base: block.start as u32,
                    first,
                    ends: Arc::clone(&lines.ends),
                });
                first += lines.ends.len();
                width = width.max(carry + lines.head).max(lines.inner);
                carry = lines.tail;
            }
            Self {
                groups,
                size: content.bytes as u32,
                rows,
                width: width.max(carry),
            }
        }))
    }

    pub(in crate::workbench::compare) fn len(&self) -> usize {
        self.rows + 1
    }

    pub(in crate::workbench::compare) fn get(&self, line: usize) -> Option<u32> {
        (line <= self.rows).then(|| self.at(line))
    }

    pub(in crate::workbench::compare) fn at(&self, line: usize) -> u32 {
        if line == 0 {
            return 0;
        }
        if line == self.rows {
            return self.size;
        }
        let i = self.groups.partition_point(|g| g.first <= line);
        let group = &self.groups[i - 1];
        group.base + group.ends.at(line - group.first)
    }

    pub(in crate::workbench::compare) fn partition_point(
        &self,
        test: impl Fn(u32) -> bool,
    ) -> usize {
        if !test(0) {
            return 0;
        }
        let i = self
            .groups
            .partition_point(|g| test(g.base + g.ends.at(g.ends.len() - 1)));
        if let Some(g) = self.groups.get(i) {
            return g.first + g.ends.partition_point(|n| test(g.base + n));
        }
        // If the last line is unterminated, its end is an extra sentinel.
        self.rows + usize::from(test(self.size))
    }
}

// Scanning millions of adjacent rows should not binary search four offsets
// and two text blocks on each step. Cache the current immutable group and
// use the segmented comparison for a row that straddles two blocks.
struct Local<'a> {
    first: usize,
    ends: &'a Ends,
    text: Arc<String>,
}

pub(in crate::workbench::compare) struct Reader<'a> {
    source: &'a super::Source,
    index: &'a Index,
    local: std::cell::RefCell<Option<Local<'a>>>,
}

impl<'a> Reader<'a> {
    pub(in crate::workbench::compare) fn new(source: &'a super::Source, index: &'a Index) -> Self {
        Self {
            source,
            index,
            local: Default::default(),
        }
    }

    fn row(&self, row: usize) -> Option<std::cell::Ref<'_, [u8]>> {
        if !self
            .local
            .borrow()
            .as_ref()
            .is_some_and(|cached| row >= cached.first && row + 1 < cached.first + cached.ends.len())
        {
            let i = self.index.groups.partition_point(|g| g.first <= row);
            if i == 0 {
                return None;
            }
            let group = &self.index.groups[i - 1];
            if row + 1 >= group.first + group.ends.len() {
                return None;
            }
            let local = Local {
                first: group.first,
                ends: &group.ends,
                text: self.source.0.read(&self.source.0.blocks[group.block]),
            };
            self.local.replace(Some(local));
        }
        Some(std::cell::Ref::map(self.local.borrow(), |slot| {
            let local = slot.as_ref().unwrap();
            let n = row - local.first;
            &local.text.as_bytes()[local.ends.at(n) as usize..local.ends.at(n + 1) as usize]
        }))
    }

    pub(in crate::workbench::compare) fn span(
        &self,
        row: usize,
        count: usize,
    ) -> std::ops::Range<usize> {
        self.index.at(row) as usize..self.index.at(row + count) as usize
    }

    pub(in crate::workbench::compare) fn same(
        &self,
        i: usize,
        other: &Self,
        j: usize,
        ignore: bool,
    ) -> bool {
        if !std::ptr::eq(self, other)
            && let (Some(a), Some(b)) = (self.row(i), other.row(j))
        {
            if *a == *b {
                return true;
            }
            if !ignore {
                return false;
            }
        }
        self.source
            .matches(self.span(i, 1), other.source, other.span(j, 1), ignore)
    }

    // Include the middle of long fixed-width records, where a common
    // prefix and suffix would otherwise put every record in one bucket.
    pub(in crate::workbench::compare) fn key(&self, row: usize, ignore: bool) -> u64 {
        use std::hash::{DefaultHasher, Hasher};
        let mut hash = DefaultHasher::new();
        if ignore {
            for ch in self
                .source
                .parts(self.span(row, 1))
                .flat_map(super::Part::characters)
            {
                if ch == '\n' || !ch.is_whitespace() {
                    hash.write_u32(ch as u32);
                }
            }
        } else if let Some(bytes) = self.row(row) {
            hash.write(&bytes);
        } else {
            for piece in self.source.parts(self.span(row, 1)) {
                hash.write(piece.as_bytes());
            }
        }
        hash.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_width_index_checks_interior_breaks_and_handles_partial_records() {
        let regular = format!("a\n{}zzz", "abcd\n".repeat(30));
        let mut irregular = regular.clone();
        // Same length, first and last LF, and count. One break is misplaced.
        irregular.replace_range(35..37, "\nd");
        for (data, compact) in [
            (regular, true),
            (irregular, false),
            ("a\tcd\n".repeat(30), false),
            ("élf\n".repeat(30), false),
            ("\n".repeat(16), true),
        ] {
            let text = Text::new(data);
            let lines = text.scan();
            assert_eq!(matches!(&*lines.ends, Ends::Regular { .. }), compact);
            let expected: Vec<_> = text
                .plain()
                .unwrap()
                .match_indices('\n')
                .map(|(at, _)| at as u32 + 1)
                .collect();
            assert_eq!(lines.ends.len(), expected.len());
            for (i, &end) in expected.iter().enumerate() {
                assert_eq!(lines.ends.at(i), end);
            }
            for pos in 0..=text.len() as u32 {
                assert_eq!(
                    lines.ends.partition_point(|n| n <= pos),
                    expected.partition_point(|&n| n <= pos)
                );
            }
        }
    }
}
