//! Per-document editing preferences. Text conversion is always a separate preview.
use serde::{Deserialize, Serialize};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Style {
    #[default]
    Automatic,
    Spaces,
    Tabs,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Indent {
    pub style: Style,
    #[serde(deserialize_with = "width")]
    pub step: usize,
    #[serde(deserialize_with = "width")]
    pub tab_width: usize,
}

fn width<'de, D: serde::Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
    Ok(usize::deserialize(d)?.clamp(1, 16))
}

impl Default for Indent {
    fn default() -> Self {
        Self::new(Style::Automatic, 4, 4)
    }
}

impl Indent {
    pub fn new(style: Style, step: usize, tab_width: usize) -> Self {
        Self {
            style,
            step: step.clamp(1, 16),
            tab_width: tab_width.clamp(1, 16),
        }
    }

    pub fn label(self) -> String {
        let name = match self.style {
            Style::Automatic => "Auto",
            Style::Spaces => "Spaces",
            Style::Tabs => "Tabs",
        };
        format!("{name}: {}", self.step)
    }

    pub(crate) fn next_tab_stop(self, column: usize) -> usize {
        column + (self.tab_width - column % self.tab_width)
    }

    pub fn columns(self, text: &str) -> usize {
        text.graphemes(true).fold(0, |col, g| {
            if g == "\t" {
                self.next_tab_stop(col)
            } else {
                col + 1
            }
        })
    }

    // Hard tabs advance to a stop, never by a fixed number of columns.
    fn padding(self, mut column: usize, end: usize) -> String {
        let mut result = String::new();
        if self.style != Style::Spaces {
            while column < end {
                let next = self.next_tab_stop(column);
                if next > end {
                    break;
                }
                result.push('\t');
                column = next;
            }
        }
        result.push_str(&" ".repeat(end - column));
        result
    }

    pub fn block(self, current: &str) -> String {
        let column = self.columns(current);
        self.padding(0, column + self.step)
    }

    // Return the number of leading spaces to take back and the new bytes.
    // When two short indents reach a hard stop, leave a single tab, without
    // touching alignment after code or crossing an earlier caret.
    pub fn tab(self, left: &str, complete: bool) -> (usize, String) {
        if self.style == Style::Automatic {
            return (0, "\t".into());
        }
        let column = self.columns(left);
        let padding = self.padding(column, column + self.step - column % self.step);
        let take = if complete
            && padding.starts_with('\t')
            && left.ends_with(' ')
            && left.bytes().all(|b| matches!(b, b' ' | b'\t'))
        {
            column % self.tab_width
        } else {
            0
        };
        (take, padding)
    }

    fn leading(self, current: &str, outdent: bool) -> String {
        let columns = self.columns(current);
        let target = if outdent {
            columns.saturating_sub(1) / self.step * self.step
        } else {
            columns + self.step
        };
        let mut rules = self;
        if rules.style == Style::Automatic && !current.contains('\t') {
            rules.style = Style::Spaces;
        }
        rules.padding(0, target)
    }
}

pub struct Edit {
    pub range: Range<i32>,
    pub text: String,
    pub selections: Vec<Range<i32>>,
}

// Operate on one bounded envelope so multiple lines/cursors share a single undo.
// Ranges are sorted and disjoint. A selection ending at the next row's start
// excludes that row. Multiple carets in one row must only outdent it once.
pub fn rows(
    buffer: &crate::buffer::Buffer,
    ranges: &[Range<i32>],
    outdent: bool,
) -> Result<Option<Edit>, &'static str> {
    let start = buffer.line_start(ranges[0].start);
    let last = ranges.last().unwrap();
    let last_row = buffer.line_range(last.end - i32::from(!last.is_empty()));
    if last_row.end - start > 2 << 20 {
        return Err("Indent up to 2 MiB at a time.");
    }
    let rules = buffer.indent();
    let range = start..last_row.end;
    let source = buffer.range(range.clone());
    let mut text = String::with_capacity(source.len());
    let mut selections = ranges.to_vec();
    let mut first = 0;
    let mut offset = start;
    let mut changed = false;
    // split includes an empty final row if the last caret is at line start.
    for (index, line) in source.split('\n').enumerate() {
        if index != 0 {
            text.push('\n');
        }
        let end = offset + line.len() as i32;
        while first < ranges.len() && ranges[first].end < offset {
            first += 1;
        }
        let hit = ranges[first..]
            .iter()
            .take_while(|r| r.start <= end)
            .any(|r| r.end > offset || r.is_empty());
        let old = line.len() - line.trim_start_matches([' ', '\t']).len();
        // A single pathological line can expand each tab into sixteen spaces.
        // Bound the work before allocating the replacement.
        if hit && old > 128 * 1024 {
            return Err("This line has over 128 KiB of leading whitespace.");
        }
        let new = if hit
            && (!line.is_empty()
                || outdent
                || ranges[first..]
                    .iter()
                    .take_while(|r| r.start <= end)
                    .any(Range::is_empty))
        {
            rules.leading(&line[..old], outdent)
        } else {
            line[..old].to_owned()
        };
        let base = start + text.len() as i32;
        let delta = new.len() as i32 - old as i32;
        for (r, result) in ranges[first..]
            .iter()
            .zip(&mut selections[first..])
            .take_while(|(r, _)| r.start <= end)
        {
            let map = |pos: i32| base + (pos - offset + delta).max(0);
            if r.start >= offset {
                result.start = if !r.is_empty() && r.start == offset {
                    base
                } else {
                    map(r.start)
                };
            }
            if r.end <= end {
                result.end = if !r.is_empty() && r.end == offset {
                    base
                } else {
                    map(r.end)
                };
            }
        }
        changed |= line[..old] != new;
        text.push_str(&new);
        text.push_str(&line[old..]);
        if text.len() > 4 << 20 {
            return Err("Indent fewer lines at a time.");
        }
        offset = end + 1;
    }
    if last.end > range.end {
        selections.last_mut().unwrap().end = start + text.len() as i32 + 1;
    }
    if !changed {
        return Ok(None);
    }
    if buffer.len() as usize - range.len() + text.len() > crate::files::MAX_EDIT_BYTES as usize {
        return Err("The edit would exceed 128 MiB.");
    }
    Ok(Some(Edit {
        range,
        text,
        selections,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stops_and_steps_are_independent() {
        let hard = Indent::new(Style::Tabs, 2, 4);
        assert_eq!(hard.tab("", true), (0, "  ".into()));
        assert_eq!(hard.tab("  ", true), (2, "\t".into()));
        assert_eq!(hard.tab("\t  ", true), (2, "\t".into()));
        assert_eq!(hard.tab("  ", false), (0, "\t".into()));
        assert_eq!(hard.tab("a ", true), (0, "\t".into()));
        assert_eq!(hard.tab("      ", true), (2, "\t".into()));
        assert_eq!(hard.block("  "), "\t");
        assert_eq!(hard.leading("\t", true), "  ");
        let soft = Indent::new(Style::Spaces, 4, 8);
        assert_eq!(soft.tab("\tx", true).1, "   ");
        assert_eq!(soft.tab("a\u{301}", true).1, "   ");
        assert_eq!(soft.block("\t"), " ".repeat(12));
        assert_eq!(Indent::default().tab("a", true).1, "\t");
        let safe: Indent =
            serde_json::from_str(r#"{"style":"Spaces","step":0,"tab_width":120}"#).unwrap();
        assert_eq!(safe, Indent::new(Style::Spaces, 1, 16));
    }
}
