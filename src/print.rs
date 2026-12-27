//! Page using the same geometry for the page range dialog and each print surface.
use fltk::{
    draw as d,
    enums::{Color, Font},
    printer::Printer,
};
use unicode_segmentation::UnicodeSegmentation;

#[cfg(target_os = "macos")]
#[path = "print/core_text.rs"]
pub(crate) mod core_text;
#[cfg(fltk_pdf)]
#[path = "print/surface.rs"]
pub(crate) mod surface;
#[cfg(all(not(target_os = "macos"), fltk_pdf))]
pub(crate) mod worker;

pub(crate) const LINES: usize = 60;
const MAX_ROWS: usize = LINES * 500;
const TOO_LONG: &str = "Select a smaller range to print up to 500 pages.";

// Reserve both page edges, plus a small allowance for italic overhangs.
// Keep every individual text-shaping call bounded on unbroken log lines.
const ROW_WIDTH: f64 = 528.;
const MAX_RUN: usize = 8192;
const TOO_WIDE: &str = "A single character is too wide or complex to print safely.";
const CODE_SIZE: i32 = 10;

fn layout(
    text: &str,
    tab_width: usize,
    measure: impl Fn(&str) -> f64,
) -> Result<Vec<String>, &'static str> {
    let mut lines = Vec::new();
    let mut ends = Vec::with_capacity(128);
    for line in text.lines() {
        let expanded;
        let mut remaining = if line.contains('\t') {
            // Match the document's logical tab stops. Expand
            // before wrapping so a continuation keeps the source indents.
            let mut out = String::with_capacity(line.len());
            let mut col = 0;
            for g in line.graphemes(true) {
                if g == "\t" {
                    let spaces = tab_width - col % tab_width;
                    out.extend(std::iter::repeat_n(' ', spaces));
                    col += spaces;
                } else {
                    out.push_str(g);
                    col += 1;
                }
                if out.len() > MAX_ROWS * 128 {
                    return Err(TOO_LONG);
                }
            }
            expanded = out;
            expanded.as_str()
        } else {
            line
        };
        loop {
            if lines.len() >= MAX_ROWS {
                return Err(TOO_LONG);
            }
            ends.clear();
            for (offset, cluster) in remaining.grapheme_indices(true).take(128) {
                let end = offset + cluster.len();
                if end > MAX_RUN {
                    break;
                }
                ends.push(end);
            }
            let count = if remaining.is_empty() {
                0
            } else {
                let last = *ends.last().ok_or(TOO_WIDE)?;
                if measure(&remaining[..last]) <= ROW_WIDTH {
                    last
                } else {
                    // Measure whole candidate runs so contextual shaping,
                    // combining marks and fallback fonts affect line breaks.
                    let n = ends.partition_point(|&end| measure(&remaining[..end]) <= ROW_WIDTH);
                    *ends[..n].last().ok_or(TOO_WIDE)?
                }
            };
            lines.push(remaining[..count].to_owned());
            remaining = &remaining[count..];
            if remaining.is_empty() {
                break;
            }
        }
    }
    if lines.is_empty() {
        return Err("Nothing to print.");
    }
    Ok(lines)
}

pub(crate) fn measured(text: &str, tab_width: usize) -> Result<Vec<String>, &'static str> {
    let previous = (d::font(), d::size());
    d::set_font(Font::Courier, CODE_SIZE);
    let result = layout(text, tab_width, d::width);
    if previous.1 > 0 {
        d::set_font(previous.0, previous.1);
    }
    result
}

pub(crate) fn draw_page(lines: &[String], page: usize) {
    d::set_draw_color(Color::Black);
    d::set_font(Font::Courier, CODE_SIZE);
    let start = (page - 1) * LINES;
    for (i, line) in lines[start..].iter().take(LINES).enumerate() {
        d::draw_text(line, 20, 20 + i as i32 * 13);
    }
    d::set_font(Font::Helvetica, 9);
    let footer = format!("Page {page} of {}", lines.len().div_ceil(LINES));
    d::draw_text(&footer, 285 - (d::width(&footer) / 2.).round() as i32, 807);
}

pub(crate) fn page_scale(w: i32, h: i32) -> Result<f32, &'static str> {
    if w <= 0 || h <= 0 {
        return Err("Printer has no printable area.");
    }
    Ok((w as f32 / 570.).min(h as f32 / 820.))
}

pub fn print(text: &str, tab_width: usize) -> Result<(), &'static str> {
    let lines = measured(text, tab_width)?;
    let pages = lines.len().div_ceil(LINES) as i32;
    let mut p = Printer::default();
    let (first, last) = p
        .begin_job(pages)
        .map_err(|_| "Print cancelled or unavailable.")?;
    let result = (|| {
        let (w, h) = p.printable_rect();
        let scale = page_scale(w, h)?;
        for page in first.unwrap_or(1).max(1)..=last.unwrap_or(pages).min(pages) {
            p.begin_page()
                .map_err(|_| "Could not start a printed page.")?;
            p.scale(scale, scale);
            draw_page(&lines, page as usize);
            p.end_page()
                .map_err(|_| "Could not finish a printed page.")?;
        }
        Ok(())
    })();
    p.end_job();
    result
}
#[cfg(test)]
fn fixture(text: &str) -> Result<Vec<String>, &'static str> {
    layout(text, 4, |line| {
        line.graphemes(true)
            .map(|g| if g.is_ascii() { 6. } else { 12. })
            .sum()
    })
}

#[test]
fn wide_and_narrow_fallback_fonts_wrap_at_measured_edges() {
    let text = "a".repeat(88) + "Z";
    let wide = layout(&text, 4, |line| line.len() as f64 * 12.).unwrap();
    assert_eq!(
        wide.iter().map(String::len).collect::<Vec<_>>(),
        [44, 44, 1]
    );
    assert_eq!(wide.concat(), text);
    assert_eq!(layout("x\tA", 8, |_| 1.).unwrap(), ["x       A"]);
    assert_eq!(layout("x\tA", 2, |_| 1.).unwrap(), ["x A"]);
    let narrow = layout(&text, 4, |line| line.len() as f64 * 5.).unwrap();
    assert_eq!(narrow, [text]);
    assert_eq!(
        fixture("e\u{301}\tA\tB\r\n\r\nC").unwrap(),
        ["e\u{301}   A   B", "", "C"]
    );
    assert_eq!(
        fixture(&format!("x{}", "\u{301}".repeat(MAX_RUN))),
        Err(TOO_WIDE)
    );
    assert_eq!(layout("Z", 4, |_| ROW_WIDTH + 1.), Err(TOO_WIDE));
}

#[test]
fn preserves_unicode_and_page_boundaries() {
    let s = "नमस्ते 世界".repeat(26);
    assert_eq!(fixture(&s).unwrap().concat(), s);
    assert_eq!(
        fixture(&"line\n".repeat(61)).unwrap().len().div_ceil(LINES),
        2
    );
    assert!(fixture(&"\n".repeat(30_001)).is_err());
}

#[test]
fn page_break_does_not_split_graphemes() {
    for glyph in ["e\u{301}", "क्ष", "🇮🇳", "👩🏽‍💻"] {
        let source = format!("{}{}{glyph}", "x\n".repeat(LINES - 1), "x".repeat(87));
        let pages = fixture(&source).unwrap();
        assert_eq!(pages[LINES - 1].len(), 87);
        assert_eq!(pages[LINES], glyph);
    }
}
