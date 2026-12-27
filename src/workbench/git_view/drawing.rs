//! Git list and patch headers use the same scale and change colors as Compare.
use super::*;
use crate::{appearance::Palette, icons::Size};

type Rect = (i32, i32, i32, i32);

fn row_surface((x, y, w, h): Rect, selected: bool, p: Palette) -> Color {
    d::set_draw_color(p.paper);
    d::draw_rectf(x, y, w, h);
    if selected {
        d::set_draw_color(p.focus);
        appearance::fill_rounded(x + 5, y + 1, w - 10, h - 2, 5);
        p.focus
    } else {
        p.paper
    }
}

fn caption(value: &str, (x, y, w, h): Rect, font: Font, size: i32, ink: Color) {
    if w < 11 {
        return;
    }
    d::set_font(font, size);
    let label = ui::compact_name(value, f64::from(w - 1), d::width);
    text(&label, (x, y, w, h), font, size, ink);
}

// A subject is prose. Keep its opening words together when the list
// narrows. File rows still preserve the extension in a middle ellipsis.
fn prose(value: &str, rect: Rect, font: Font, size: i32, ink: Color) {
    use unicode_segmentation::UnicodeSegmentation;
    if rect.2 < 12 {
        return;
    }
    d::set_font(font, size);
    let width = f64::from(rect.2 - 1);
    // No need to shape the complete subject of a huge commit message.
    let mut ends = value.grapheme_indices(true).take(161).map(|(i, _)| i);
    let mut offsets = [0; 161];
    let mut count = 0;
    for index in &mut ends {
        offsets[count] = index;
        count += 1;
    }
    if count < offsets.len() && d::width(value) <= width {
        text(value, rect, font, size, ink);
        return;
    }
    let available = width - d::width("…");
    let best = offsets[..count].partition_point(|&i| d::width(&value[..i]) <= available);
    let end = offsets[best.saturating_sub(1)];
    text(
        &format!("{}…", value[..end].trim_end()),
        rect,
        font,
        size,
        ink,
    );
}

pub(super) fn commit(view: &ViewData, index: usize, rect: Rect, p: Palette) {
    let Some(commit) = view.overview.commits.get(index) else {
        return;
    };
    let (x, y, w, h) = rect;
    let selected = view.commit == Some(index);
    let background = row_surface(rect, selected, p);
    let secondary = appearance::legible(p.muted, background);
    let left = x + view.graph.draw(index, rect, selected, background, p);
    let width = w - (left - x) - 15;
    if !selected {
        d::set_draw_color(p.line);
        d::draw_rectf(left, y + h - 1, width, 1);
    }
    prose(
        &commit.subject,
        (left, y + 4, width, 20),
        Font::HelveticaBold,
        13,
        p.ink,
    );
    text(
        &commit.id[..8],
        (left, y + 24, 65, 19),
        ui::EDITOR_FONT,
        12,
        secondary,
    );
    d::set_font(Font::Helvetica, 12);
    let date_width = d::width(&commit.date).ceil() as i32 + 2;
    let mut author_width = width - 74;
    if author_width >= date_width + 80 {
        text(
            &commit.date,
            (left + width - date_width, y + 24, date_width, 19),
            Font::Helvetica,
            12,
            secondary,
        );
        author_width -= date_width + 12;
    }
    prose(
        &commit.author,
        (left + 74, y + 24, author_width, 19),
        Font::Helvetica,
        12,
        secondary,
    );
}

fn stat_width(file: &git::File, (x, y, w, h): Rect, background: Color, p: Palette) -> i32 {
    let mut right = x + w - 15;
    if let Some(stats) = file.stats {
        match stats {
            git::Stats::Text { added, removed } => {
                for (value, positive) in
                    [(format!("−{removed}"), false), (format!("+{added}"), true)]
                {
                    let ink = compare::change_colors(p, positive).0;
                    d::set_font(Font::HelveticaBold, 12);
                    let width = d::width(&value).ceil() as i32 + 2;
                    right -= width;
                    text(
                        &value,
                        (right, y, width, h),
                        Font::HelveticaBold,
                        12,
                        appearance::legible(ink, background),
                    );
                    right -= 10;
                }
            }
            git::Stats::Binary => {
                right -= 45;
                text(
                    "Binary",
                    (right, y, 45, h),
                    Font::Helvetica,
                    12,
                    appearance::legible(p.muted, background),
                );
                right -= 10;
            }
        }
    }
    if file.stats.is_none() || file.status != 'M' {
        let (ink, tint) = if file.status == 'D' {
            compare::change_colors(p, false)
        } else if file.staged || file.status == 'A' {
            compare::change_colors(p, true)
        } else {
            (p.accent, Color::color_average(p.paper, p.accent, 0.87))
        };
        right -= 21;
        d::set_draw_color(tint);
        appearance::fill_rounded(right, y + h / 2 - 9, 21, 18, 4);
        d::set_draw_color(appearance::legible(ink, tint));
        d::set_font(Font::HelveticaBold, 12);
        d::draw_text2(&file.status.to_string(), right, y, 21, h, Align::Center);
        right -= 7;
    }
    right
}

// Keep the folder visible even when the ordinary optional path column
// has no room. A short filename can still be ambiguous.
fn distinct_title(
    file: &git::File,
    name: &str,
    difference: usize,
    width: i32,
    measure: impl Fn(&str) -> f64,
) -> Option<String> {
    if difference >= name.len() + " · ".len() {
        Some(ui::titles::fit(
            &git::qualified(file),
            difference,
            width,
            measure,
        ))
    } else if difference > 0 && measure(name) > f64::from(width) {
        Some(ui::titles::fit(name, difference, width, measure))
    } else {
        None
    }
}

pub(super) fn file(file: &git::File, difference: usize, p: Palette, rect: Rect, selected: bool) {
    let (x, y, _, h) = rect;
    let bg = row_surface(rect, selected, p);
    let right = stat_width(file, rect, bg, p);
    let name = file
        .path
        .file_name()
        .unwrap_or(file.path.as_os_str())
        .to_string_lossy();
    FileIcon::for_name(&name).draw((x + 24, y + h / 2), Size::Compact, p.theme, bg);
    let left = x + 39;
    let width = right - left;
    d::set_font(Font::Helvetica, 13);
    if width > 10
        && let Some(label) = distinct_title(file, &name, difference, width - 1, d::width)
    {
        text(&label, (left, y, width, h), Font::Helvetica, 13, p.ink);
        return;
    }
    caption(
        &name,
        (left, y, right - left, h),
        Font::Helvetica,
        13,
        p.ink,
    );
    d::set_font(Font::Helvetica, 13);
    let suffix = left + d::width(&name).ceil() as i32 + 10;
    if right - suffix >= 72
        && let Some(dir) = file.path.parent().filter(|p| !p.as_os_str().is_empty())
    {
        caption(
            &dir.to_string_lossy(),
            (suffix, y, right - suffix, h),
            Font::Helvetica,
            12,
            appearance::legible(p.muted, bg),
        );
    }
}

pub(super) fn path(frame: &mut Frame, colors: &Colors, bold: bool) {
    frame.super_draw(false);
    let palette = colors.clone();
    frame.draw(move |frame| {
        let p = palette.get();
        let (x, y, w, h) = (frame.x(), frame.y(), frame.w(), frame.h());
        d::set_draw_color(p.chrome);
        d::draw_rectf(x, y, w, h);
        d::set_draw_color(p.line);
        d::draw_rectf(x, y + h - 1, w, 1);
        let label = frame.label();
        let path = std::path::Path::new(&label);
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        if path
            .parent()
            .is_none_or(|parent| parent.as_os_str().is_empty())
            && !label.contains('.')
        {
            caption(
                &label,
                (x + 12, y, w - 20, h),
                Font::HelveticaBold,
                13,
                p.ink,
            );
            return;
        }
        FileIcon::for_name(&file).draw((x + 21, y + h / 2), Size::Compact, p.theme, p.chrome);
        let font = if bold {
            Font::HelveticaBold
        } else {
            Font::Helvetica
        };
        let width = w - 48;
        d::set_font(font, 13);
        let name_width = (d::width(&file).ceil() as i32 + 2).min(width);
        let parent = path
            .parent()
            .unwrap_or_else(|| std::path::Path::new(""))
            .to_string_lossy();
        let mut left = x + 36;
        if !parent.is_empty() && width - name_width > 60 {
            let prefix = format!("{parent} / ");
            d::set_font(Font::Helvetica, 12);
            let budget = (width - name_width - 4).max(1);
            let fitted = ui::compact_name(&prefix, budget as f64, d::width);
            let shift = d::width(&fitted).ceil() as i32;
            text(&fitted, (left, y, budget, h), Font::Helvetica, 12, p.muted);
            left += shift + 2;
        }
        caption(
            &file,
            (left, y, width.min(x + w - left - 7), h),
            font,
            13,
            p.ink,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_file_rows_distinguish_short_and_long_duplicate_names() {
        let measure = |s: &str| s.chars().count() as f64;
        for name in [
            "Pricing.java",
            "InternationalPricingRulesForRestrictedRoutes.java",
        ] {
            let files = ["east", "west"].map(|region| git::File {
                path: format!("src/{region}/{name}").into(),
                status: 'M',
                staged: false,
                stats: None,
            });
            let offsets = ui::titles::differences(&files.each_ref().map(git::qualified));
            for (i, region) in ["east", "west"].iter().enumerate() {
                for width in [18, 30] {
                    let label =
                        distinct_title(&files[i], name, offsets[i], width, measure).unwrap();
                    assert!(label.contains(region), "{label}");
                    assert!(measure(&label) <= f64::from(width));
                }
                assert_eq!(distinct_title(&files[i], name, 1, 90, measure), None);
            }
        }
    }
}
