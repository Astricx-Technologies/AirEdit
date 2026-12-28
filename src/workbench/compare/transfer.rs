//! Transfer targets belong to the pane they modify. In particular, a right
//! arrow must never be hit-tested against the left file's line numbers.
use super::*;

pub(super) const WIDTH: i32 = 56;
const COLUMN: i32 = WIDTH / 2;
const HALF: i32 = COLUMN / 2;

#[derive(Copy, Clone, Debug, PartialEq)]
struct Target {
    index: usize,
    y: i32,
}

/// Several fields of the same JSON object or CSV record may occupy one
/// physical line. Only the explicitly selected field has an unambiguous
/// target there. Clicking unchanged text must not choose a different field.
fn row_targets(
    changes: impl Iterator<Item = (Option<usize>, usize)>,
    selected: Option<usize>,
    mut position: impl FnMut(usize) -> Option<i32>,
) -> Vec<Target> {
    let mut targets = Vec::new();
    let mut rows = changes.peekable();
    while let Some((first, line)) = rows.next() {
        let mut candidate = first;
        while let Some((other, _)) = rows.next_if(|&(_, next)| next == line) {
            if candidate != selected {
                candidate = other.filter(|&i| Some(i) == selected);
            }
        }
        if let Some(index) = candidate
            && let Some(y) = position(line)
        {
            targets.push(Target { index, y });
        }
    }
    targets
}

fn anchors(model: &Model, side: usize) -> Vec<Target> {
    let data = model.data.borrow();
    let editor = &model.editors[side];
    let (height, text_top) = appearance::row_geometry(editor, model.spacing.get());
    let rows = viewport::transfer_rows(
        editor.get_absolute_top_line_number().max(1) as usize - 1,
        editor.h(),
        height,
        text_top,
        crate::motion::offset(editor),
    );
    if rows.is_empty() {
        return Vec::new();
    }
    let (top, bottom) = (rows.start, rows.end - 1);
    let selected = model.cursor.get();
    let changes = data
        .visible_groups(side, top, bottom, selected)
        .map(|group| {
            let line = data.alignment.hunks.at(group.index)[side].start.max(top);
            let eligible = !group.shared || selected == Some(group.index);
            (eligible.then_some(group.index), line)
        });
    row_targets(changes, model.cursor.get(), |line| {
        let offset = data.offsets(side).get(line)?;
        let (_, y) = editor.position_to_xy(offset as i32);
        let center = y + (height + text_top) / 2;
        (center >= editor.y() && center < editor.y() + editor.h() - 9).then_some(center)
    })
}

pub(super) fn visible(model: &Model) -> usize {
    anchors(model, 0).len() + anchors(model, 1).len()
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
pub(super) fn first(model: &Model, side: usize) -> Option<(i32, i32)> {
    let y = anchors(model, side)
        .into_iter()
        .find(|target| target.index == 0)?
        .y;
    Some((model.transfer.x() + HALF + side as i32 * COLUMN, y))
}

// Paint and pointer input use one snapshot. The change id, horizontal
// column and comparison generation all travel with the painted arrow.
#[derive(Default)]
struct Painted {
    columns: [Vec<Target>; 2],
    generation: u64,
    selected: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Arrow {
    index: usize,
    side: usize,
    y: i32,
    generation: u64,
    selected: Option<usize>,
}

impl Painted {
    fn hit(&self, side: usize, y: i32) -> Option<Target> {
        self.columns[side]
            .iter()
            .copied()
            .min_by_key(|t| (t.y - y).abs())
            .filter(|t| (t.y - y).abs() <= 9)
    }
}

// A short curved band joins the two physical rows without adding synthetic
// newlines to either document. Reordered records may cross, so connect only
// the selected or hovered record in a keyed comparison.
fn connect(x: i32, left: i32, right: i32, color: Color) {
    if left == right {
        return;
    }
    let a = f64::from(x + HALF);
    let b = f64::from(x + HALF + COLUMN);
    let (l, r) = (f64::from(left), f64::from(right));
    let middle = (a + b) / 2.;
    d::set_draw_color(color);
    d::begin_polygon();
    d::draw_curve(
        d::Coord(a, l - 6.),
        d::Coord(middle, l - 6.),
        d::Coord(middle, r - 6.),
        d::Coord(b, r - 6.),
    );
    d::draw_curve(
        d::Coord(b, r + 6.),
        d::Coord(middle, r + 6.),
        d::Coord(middle, l + 6.),
        d::Coord(a, l + 6.),
    );
    d::end_polygon();
}

// Never materialize an entire row for a tooltip. Fields use the transfer
// spans (including generated inserts), not the row at the same height.
fn short(value: &str) -> String {
    let mut chars = value.chars().map(|c| if c.is_control() { ' ' } else { c });
    let mut s: String = chars.by_ref().take(40).collect();
    if chars.next().is_some() {
        s.push('…');
    }
    if s.is_empty() { "∅".to_owned() } else { s }
}

fn destination(data: &PreparedComparison, side: usize) -> String {
    short([&data.source.original, &data.source.modified][side])
}

fn field_change(data: &PreparedComparison, item: &keyed::Change, side: usize) -> Option<String> {
    let sources = [data.source.before.flat()?, data.source.after.flat()?];
    let other = 1 - side;
    let (target, insert) = item.transfer(side);
    let old = short(sources[side].get(target)?);
    let new = short(if let Some(value) = insert {
        value.as_str()
    } else {
        sources[other].get(item.spans[other].clone())?
    });
    Some(format!("{old} → {new}"))
}

fn preview(data: &PreparedComparison, index: usize, side: usize) -> Option<String> {
    let file = destination(data, side);
    if let Some(item) = data.records.as_ref().ok()?.get(index) {
        let change = field_change(data, item, side)?;
        return Some(format!("{file} · {} · {change}", short(&item.label)));
    }
    let hunk = data.alignment.hunks.get(index)?;
    let target = &hunk[side];
    Some(format!(
        "{file} · line {} · replace {} lines with {}",
        target.start + 1,
        target.len(),
        hunk[1 - side].len()
    ))
}

pub(super) fn selection_summary(data: &PreparedComparison, index: usize) -> String {
    let Ok(items) = &data.records else {
        return String::new();
    };
    let Some(item) = items.get(index) else {
        return String::new();
    };
    let label = short(&item.label);
    let summary = |side| {
        let file = destination(data, side);
        let change = field_change(data, item, side).unwrap_or_default();
        format!("{file}  {change}")
    };
    let [left, right] = [CompareCommand::CopyLeft, CompareCommand::CopyRight].map(|c| c.hint());
    format!(
        "{label}  ·  {left}  {}    {right}  {}",
        summary(0),
        summary(1)
    )
}

pub(super) fn hunk_controls(model: &Model, colors: &Colors) -> Frame {
    let mut strip = model.transfer.clone();
    strip.super_draw(false);
    let mut hit_model = model.clone();
    let paint_model = model.clone();
    let theme = colors.clone();
    let hover = Rc::new(Cell::new(None::<Arrow>));
    let mut pressed = None;
    let paint_hover = hover.clone();
    let painted = Rc::new(RefCell::new(Painted::default()));
    let latest = painted.clone();
    strip.draw(move |strip| {
        let p = theme.get();
        d::set_draw_color(p.chrome);
        d::draw_rectf(strip.x(), strip.y(), strip.w(), strip.h());
        d::set_draw_color(p.line);
        d::draw_line(strip.x(), strip.y(), strip.x(), strip.y() + strip.h());
        d::draw_line(
            strip.x() + strip.w() - 1,
            strip.y(),
            strip.x() + strip.w() - 1,
            strip.y() + strip.h(),
        );
        let mut frame = painted.borrow_mut();
        if !strip.active() {
            *frame = Painted::default();
            return;
        }
        let data = paint_model.data.borrow();
        frame.generation = data.generation;
        frame.selected = paint_model.cursor.get();
        frame.columns = std::array::from_fn(|side| anchors(&paint_model, side));
        let over = paint_hover.get().filter(|a| {
            a.generation == frame.generation
                && a.selected == frame.selected
                && app::event_inside_widget(strip)
                && !paint_model.readonly[a.side].get()
                && frame.columns[a.side].contains(&Target {
                    index: a.index,
                    y: a.y,
                })
        });
        paint_hover.set(over);
        let emphasized = over.map(|a| a.index).or(frame.selected);
        let tint = Color::color_average(p.accent, p.chrome, 0.13);
        let neutral = Color::color_average(p.muted, p.chrome, 0.15);
        let keyed = data.source.keyed.is_some();
        let top = paint_model.editors[0].y();
        d::push_clip(
            strip.x() + 1,
            top,
            strip.w() - 2,
            paint_model.editors[0].h() - 9,
        );
        for target in &frame.columns[0] {
            let active = emphasized == Some(target.index);
            if keyed && !active {
                continue;
            }
            let right = &frame.columns[1];
            let peer = if keyed {
                right.iter().find(|row| row.index == target.index)
            } else {
                right
                    .binary_search_by_key(&target.index, |row| row.index)
                    .ok()
                    .map(|i| &right[i])
            };
            if let Some(other) = peer {
                connect(
                    strip.x(),
                    target.y,
                    other.y,
                    if active { tint } else { neutral },
                );
            }
        }
        for (side, icon) in [Control::Back, Control::Forward].into_iter().enumerate() {
            if paint_model.readonly[side].get() {
                frame.columns[side].clear();
                continue;
            }
            let x = strip.x() + HALF + side as i32 * COLUMN;
            for &Target { index, y } in &frame.columns[side] {
                let hovered = over.is_some_and(|a| a.side == side && a.index == index);
                let active = emphasized == Some(index);
                let bg = if hovered {
                    p.accent
                } else if active {
                    p.focus
                } else {
                    p.paper
                };
                d::set_draw_color(if hovered { p.accent } else { p.line });
                appearance::fill_rounded(x - 13, y - 9, 26, 18, 6);
                d::set_draw_color(bg);
                appearance::fill_rounded(x - 12, y - 8, 24, 16, 5);
                icon.draw(
                    (x, y),
                    crate::icons::Size::Compact,
                    p.theme,
                    if hovered {
                        appearance::legible(Color::White, bg)
                    } else if active {
                        appearance::legible(p.accent, bg)
                    } else {
                        p.muted
                    },
                    hovered,
                );
            }
        }
        d::pop_clip();
    });
    strip.handle(move |strip, event| {
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(event, Event::Drag | Event::Released) {
            crate::editor::visual_qa::native::use_test_point();
        }
        if matches!(
            event,
            Event::Leave | Event::Hide | Event::Deactivate | Event::MouseWheel
        ) {
            pressed = None;
            if hover.take().is_some() {
                strip.set_tooltip("");
                strip.redraw();
            }
            if event != Event::MouseWheel {
                return event == Event::Leave;
            }
        }
        if !strip.active() {
            return false;
        }
        let side = usize::from(app::event_x() >= strip.x() + strip.w() / 2);
        if event == Event::MouseWheel {
            // Let the destination pane keep its fractional wheel state.
            // Default group dispatch otherwise picks the last editor even
            // over the left transfer column.
            return app::event_inside_widget(strip)
                && !app::is_event_ctrl()
                && !app::is_event_command()
                && hit_model.editors[side].handle_event(event);
        }
        if !matches!(
            event,
            Event::Enter | Event::Move | Event::Push | Event::Drag | Event::Released
        ) {
            return false;
        }
        let target = {
            let frame = latest.borrow();
            let pane = &hit_model.editors[0];
            if app::event_inside_widget(strip)
                && (pane.y()..pane.y() + pane.h() - 9).contains(&app::event_y())
                && !hit_model.readonly[side].get()
                && frame.generation == hit_model.data.borrow().generation
                && frame.selected == hit_model.cursor.get()
            {
                frame
                    .hit(side, app::event_y())
                    .map(|Target { index, y }| Arrow {
                        index,
                        side,
                        y,
                        generation: frame.generation,
                        selected: frame.selected,
                    })
            } else {
                None
            }
        };
        // Like a button, only commit on release over the same painted
        // control. A drag into a pane or over the opposite arrow cancels.
        let hovered = match event {
            Event::Push => {
                pressed = target.filter(|_| {
                    app::event_mouse_button() == app::MouseButton::Left
                        && !ui::popup::is_context(event)
                });
                None
            }
            Event::Drag | Event::Released => None,
            _ => target,
        };
        if hover.replace(hovered) != hovered {
            if let Some(Arrow { index, side, .. }) = hovered {
                let key = crate::actions::shortcuts::transfer_hint(side);
                let hint = key.to_string_lossy();
                if hit_model.inputs_current()
                    && let Some(text) = preview(&hit_model.data.borrow(), index, side)
                {
                    strip.set_tooltip(&format!("{text}  ·  {hint}"));
                } else {
                    strip.set_tooltip(&hint);
                }
            } else {
                strip.set_tooltip("");
            }
            strip.redraw();
        }
        if event == Event::Released
            && pressed.take() == target
            && app::event_mouse_button() == app::MouseButton::Left
            && let Some(Arrow { index, side, .. }) = target
        {
            // An explicit click can start in Find or the project tree.
            // Establish pane focus before queuing the guarded transfer.
            if !hit_model.focused() && hit_model.editors[side].take_focus().is_err() {
                return true;
            }
            hit_model.select(Some(index), false);
            hit_model.sender.send(hit_model.copy_request(side));
        }
        true
    });
    strip
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_pointer_height_targets_the_destination_column() {
        let rows = |indices: [usize; 2]| {
            row_targets(
                indices.into_iter().enumerate().map(|(i, v)| (Some(v), i)),
                None,
                |line| Some(40 + line as i32 * 20),
            )
        };
        let arrows = Painted {
            columns: [rows([1, 2]), rows([2, 1])],
            ..Painted::default()
        };
        assert_eq!(arrows.hit(0, 42).unwrap().index, 1);
        assert_eq!(arrows.hit(1, 42).unwrap().index, 2);
        assert_eq!(arrows.hit(1, 59).unwrap().index, 1);
        assert!(arrows.hit(0, 50).is_none());
    }

    #[test]
    fn clipped_rows_share_an_arrow_only_for_the_active_field() {
        let targets = |selected| {
            row_targets(
                [(Some(8), 4), (Some(2), 4), (None, 4), (Some(3), 5)].into_iter(),
                selected,
                |row| Some(row as i32 * 20),
            )
        };
        let unique = Target { index: 3, y: 100 };
        for index in [8, 2] {
            assert_eq!(targets(Some(index)), [Target { index, y: 80 }, unique]);
        }
        assert_eq!(targets(None), [unique]);
        assert_eq!(targets(Some(3)), [unique]);
    }
}

#[test]
fn reordered_field_preview_matches_the_destination_in_each_direction() {
    let snapshot = Comparison {
        ids: [1, 2],
        revisions: [0, 0],
        page: None,
        ignore: false,
        original: "store.csv".to_owned(),
        modified: "studio.csv".to_owned(),
        before: String::from("id,Copies\nP104,2\nP9,4\n").into(),
        after: String::from("id,Copies\nP9,4\nP104,20\n").into(),
        keyed: Some(keyed::Options {
            delimiter: Some(b','),
            key: "id".into(),
            path: String::new(),
            ignore: String::new(),
        }),
    }
    .prepare_checked()
    .unwrap();
    for (side, file, values) in [(0, "store.csv", "2 → 20"), (1, "studio.csv", "20 → 2")] {
        let text = preview(&snapshot, 0, side).unwrap();
        assert!(selection_summary(&snapshot, 0).contains(&format!("{file}  {values}")));
        for part in [file, "P104", "Copies", values] {
            assert!(text.contains(part), "{text}");
        }
    }
}
