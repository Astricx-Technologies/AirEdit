//! A lossless, in-memory representation of fixed-width text records.
//! Only the varying byte ranges of each record need to be stored. The
//! record width is a hint. Every column is checked against every record.
//! Blocks may start and end in the middle of a record or character field.
use std::ops::Range;

pub struct Records {
    template: Box<[u8]>,
    columns: Vec<(Range<usize>, Vec<u8>)>,
    rows: usize,
    tail: Box<[u8]>,
}

impl Records {
    pub fn pack(text: &str) -> Option<Self> {
        let input = text.as_bytes();
        let mut breaks = input
            .iter()
            .take(4096)
            .enumerate()
            .filter_map(|(i, &b)| (b == b'\n').then_some(i));
        let first = breaks.next()?;
        let width = breaks.next()? - first;
        if !(4..=1024).contains(&width)
            || input.len() / width < 64
            || breaks.next()? != first + 2 * width
        {
            return None;
        }
        let template = &input[..width];
        let rows = input.len() / width;
        let mut changes = [0u8; 1024];
        let mask = &mut changes[..width];
        let mut chunks = input.chunks_exact(width);
        let tail = chunks.remainder();
        for row in &mut chunks {
            for ((m, &a), &b) in mask.iter_mut().zip(row).zip(template) {
                *m |= a ^ b;
            }
        }
        if mask.iter().filter(|&&b| b != 0).count() * 4 > width * 3 {
            return None;
        }
        let mut columns = Vec::new();
        let mut start = 0;
        while start < width {
            if mask[start] == 0 {
                start += 1;
                continue;
            }
            let mut end = start + 1;
            while end < width && mask[end] != 0 {
                end += 1;
            }
            if columns.len() == 8 {
                return None;
            }
            let mut data = Vec::new();
            data.try_reserve_exact(rows * (end - start)).ok()?;
            for row in input.chunks_exact(width) {
                data.extend_from_slice(&row[start..end]);
            }
            columns.push((start..end, data));
            start = end;
        }
        Some(Self {
            template: template.into(),
            columns,
            rows,
            tail: tail.into(),
        })
    }

    pub fn stored(&self) -> usize {
        self.template.len()
            + self.tail.len()
            + self.columns.iter().map(|(_, c)| c.len()).sum::<usize>()
    }

    pub fn restore(&self) -> String {
        let width = self.template.len();
        let mut result = self.template.repeat(self.rows);
        for (range, values) in &self.columns {
            for (row, value) in result
                .chunks_exact_mut(width)
                .zip(values.chunks_exact(range.len()))
            {
                row[range.clone()].copy_from_slice(value);
            }
        }
        result.extend_from_slice(&self.tail);
        String::from_utf8(result).expect("records from immutable UTF-8 source")
    }
}
