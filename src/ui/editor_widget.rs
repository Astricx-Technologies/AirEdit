use super::*;
use crate::buffer::Buffer;
use crate::multicursor::Origin;
use fltk::text::{Cursor, PositionType};
use popup::EditCommand;

// Side and byte position only. No typed content survives event dispatch.
pub(super) type Typing = Rc<Cell<Option<(bool, i32)>>>;

pub(super) type InputTargets = Rc<[RefCell<Option<crate::editor::InputTarget>>; 2]>;

#[derive(Clone)]
pub(super) struct RenderOptions {
    pub active_pane: Rc<Cell<bool>>,
    pub match_end: Rc<Cell<Option<i32>>>,
    pub input_targets: InputTargets,
    pub clips: Rc<crate::clipboard::History>,
    pub typing: Typing,
    pub colors: Colors,
    pub profile: Rc<Cell<Profile>>,
    pub read_only: Rc<Cell<bool>>,
    pub multi: Rc<RefCell<Vec<CursorMark>>>,
    pub editing_options: Rc<Cell<(bool, bool)>>,
    pub indents: Rc<[Cell<crate::indent::Indent>; 2]>,
    pub display_marks: Rc<Cell<(bool, bool)>>,
    pub line_spacing: Rc<Cell<i32>>,
    pub folds: Rc<RefCell<crate::editor::FoldDisplay>>,
}

fn copies_selection(key: Key, state: fltk::enums::Shortcut, readonly: bool) -> bool {
    use fltk::enums::Shortcut;
    let modifiers = state & (Shortcut::Shift | Shortcut::Ctrl | Shortcut::Alt | Shortcut::Meta);
    let standard = modifiers == Shortcut::Command;
    if readonly {
        return standard && key == Key::from_char('c');
    }
    ((standard || modifiers == Shortcut::Ctrl)
        && (key == Key::from_char('c') || key == Key::from_char('x')))
        || (modifiers == Shortcut::Ctrl && key == Key::Insert)
        || (modifiers == Shortcut::Shift && key == Key::Delete)
}

#[test]
fn history_only_observes_native_clipboard_keys() {
    use fltk::enums::Shortcut;
    let c = Key::from_char('c');
    let x = Key::from_char('x');
    assert!(copies_selection(c, Shortcut::Command, true));
    assert!(!copies_selection(x, Shortcut::Command, true));
    assert!(copies_selection(x, Shortcut::Command, false));
    assert!(copies_selection(Key::Insert, Shortcut::Ctrl, false));
    assert!(!copies_selection(Key::Delete, Shortcut::Shift, true));
    assert!(copies_selection(Key::Delete, Shortcut::Shift, false));
    assert!(!copies_selection(c, Shortcut::Ctrl | Shortcut::Alt, false));
    assert!(!copies_selection(
        c,
        Shortcut::Command | Shortcut::Shift,
        false
    ));
    assert!(!copies_selection(
        Key::from_char('v'),
        Shortcut::Command,
        false
    ));
}

pub(super) fn editor_widget(
    sender: Sender<Message>,
    options: RenderOptions,
    right: bool,
) -> TextEditor {
    let RenderOptions {
        active_pane,
        match_end,
        input_targets,
        clips,
        typing,
        colors,
        profile,
        read_only,
        multi,
        editing_options,
        indents,
        display_marks,
        line_spacing,
        folds,
    } = options;
    let mut editor = crate::motion::editor();
    editor.set_frame(FrameType::FlatBox);
    editor.maintain_absolute_top_line_number(true);
    editor.set_text_font(EDITOR_FONT);
    editor.set_text_size(EDITOR_SIZE);
    editor.set_linenumber_font(EDITOR_FONT);
    editor.set_linenumber_size(12);
    editor.set_linenumber_width(53);
    editor.set_linenumber_align(Align::Right);
    editor.set_linenumber_format("%d  ");
    editor.set_cursor_style(Cursor::Simple);
    editor.set_scrollbar_size(10);
    let editing_cursors = multi.clone();
    let viewing = read_only.clone();
    let active_options = editing_options.clone();
    let gutter_pointer = Rc::new(RefCell::new(FoldLane::default()));
    let hovered_gutter = gutter_pointer.clone();
    let mut column_start = None;
    let mut drop_pending = false;
    // Consume multi-cursor and read-only events before FLTK can edit the primary selection.
    editor.super_handle_first(false);
    let menu_colors = colors.clone();
    #[cfg(pixel_scroll)]
    let visible_marks = display_marks.clone();
    let input_targets_for_copy = input_targets.clone();
    // FLTK may delete the selection on keydown, then insert on a later
    // Paste event. Consume the original command before either half runs.
    let selection_folds = folds.clone();
    let review_edit = move |widget: &TextEditor, key: Option<Key>| {
        let display = selection_folds.borrow();
        if !display.collapsed() {
            return false;
        }
        if let Some(selection) = Buffer::attached_selection(widget) {
            if !display.crosses_fold(&selection) {
                return false;
            }
            sender.send(Message::ReviewFoldEdit(
                Origin::new(widget, right),
                selection,
            ));
        } else {
            let caret = widget.insert_position();
            let boundary = caret + i32::from(key == Some(Key::Delete));
            if !display.fold_at(boundary)
                || (!matches!(key, Some(Key::Delete | Key::BackSpace))
                    && widget.buffer().is_none_or(|b| caret != b.length()))
            {
                return false;
            }
            sender.send(Message::ReviewFoldBoundary {
                origin: Origin::new(widget, right),
                caret,
                boundary,
            });
        }
        true
    };
    let review_menu_edit = review_edit.clone();
    let clipboard_folds = folds.clone();
    let menu_cursors = editing_cursors.clone();
    let before_edit = move |widget: &mut TextEditor, command: EditCommand| {
        // A context menu must leave all selections intact until an action
        // is chosen. Escape returns to the same carets.
        if !menu_cursors.borrow().is_empty() {
            use crate::multicursor::Edit;
            let edit = match command {
                EditCommand::Copy => Edit::Copy,
                EditCommand::Cut => Edit::Cut,
                EditCommand::Paste => {
                    app::paste_text(widget);
                    return true;
                }
                EditCommand::SelectAll => {
                    menu_cursors.borrow_mut().clear();
                    sender.send(Message::MultiClear(Origin::new(widget, right)));
                    return false;
                }
            };
            sender.send(Message::MultiEdit(Buffer::attachment(widget), edit));
            return true;
        }
        if command == EditCommand::Paste {
            return review_menu_edit(widget, None);
        }
        if !matches!(command, EditCommand::Copy | EditCommand::Cut) {
            return false;
        }
        let cut = command == EditCommand::Cut;
        if clipboard_folds.borrow().collapsed() {
            if let Some(selection) = Buffer::attached_selection(widget) {
                sender.send(Message::FoldClipboard {
                    origin: Origin::new(widget, right),
                    selection,
                    cut,
                });
            }
            return true;
        }
        if let Some(target) = input_targets_for_copy[right as usize].borrow().as_ref() {
            target.capture_selection(widget, &clips);
        }
        false
    };
    let key_folds = folds.clone();
    let mut wheel = crate::motion::Wheel::default();
    let wheel_spacing = line_spacing.clone();
    #[cfg(indexed_binding)]
    let visible_targets = input_targets.clone();
    editor.handle(move |widget, event| {
        if matches!(
            event,
            Event::Push | Event::Unfocus | Event::Hide | Event::DndEnter
        ) {
            column_start = None;
        }
        if wheel.handle(widget, event, wheel_spacing.get()) {
            return true;
        }
        if popup::is_code_menu(event) {
            let _ = widget.take_focus();
            let Some(context) = popup::code_context(widget, event) else {
                return false;
            };
            let items = if !viewing.get() && Buffer::attached_selection(widget).is_some() {
                vec![
                    popup::Item::command("Data Lens · Preview Selection…", Control::Search)
                        .with_shortcut(Action::DataLens.hint(profile.get())),
                ]
            } else {
                Vec::new()
            };
            popup::code_menu(
                widget,
                context,
                &menu_colors,
                viewing.get(),
                items,
                move |_| sender.send(Message::Do(Action::DataLens)),
                before_edit.clone(),
            );
            return true;
        }
        if matches!(
            event,
            Event::Move | Event::Enter | Event::Leave | Event::Unfocus
        ) {
            let (x, y) = app::event_coords();
            let edge = widget.x() + widget.linenumber_width();
            let target = if matches!(event, Event::Move | Event::Enter)
                && (edge - FOLD_LANE..edge).contains(&x)
            {
                Some((x, y))
            } else {
                None
            };
            if let Some(dirty) = hovered_gutter.borrow_mut().move_to(target) {
                widget.set_damage_area(
                    fltk::enums::Damage::Expose,
                    edge - FOLD_LANE,
                    dirty.start,
                    FOLD_LANE,
                    dirty.end - dirty.start,
                );
            }
        }
        if event == Event::Focus {
            sender.send(Message::FocusPane(right));
        }
        match event {
            Event::DndEnter | Event::DndDrag => return true,
            Event::DndRelease => {
                drop_pending = true;
                return true;
            }
            Event::DndLeave => drop_pending = false,
            Event::Paste if std::mem::take(&mut drop_pending) => {
                let paths = dropped_paths(&app::event_text());
                if !paths.is_empty() {
                    for path in paths {
                        sender.send(Message::OpenPath(path));
                    }
                    return true;
                }
            }
            _ => {}
        }
        let primary = if cfg!(target_os = "macos") {
            app::is_event_command()
        } else {
            app::is_event_ctrl()
        };
        let key =
            char::from_u32(app::event_key().bits() as u32).map(|key| key.to_ascii_lowercase());
        if event == Event::Push && app::event_mouse_button() == app::MouseButton::Left {
            let edge = widget.x() + widget.linenumber_width();
            let (x, y) = (app::event_x(), app::event_y());
            if (edge - FOLD_LANE..edge).contains(&x)
                && let Some((_, header)) = hovered_gutter.borrow().hit(y)
            {
                sender.send(Message::ToggleFold(right, *header));
                return true;
            }
        }
        // Resolve AirEdit commands before FLTK's editor bindings (Ctrl+/
        // defaults to Undo there). Other keys stay with the focused widget.
        if event == Event::KeyDown
            && let Some(action) = actions::shortcuts::event_action(profile.get())
            && action != Action::HideFind
        {
            sender.send(Message::Do(action));
            return true;
        }
        if event == Event::KeyDown {
            use fltk::enums::Shortcut;
            let state = app::event_state();
            let modifiers =
                state & (Shortcut::Shift | Shortcut::Ctrl | Shortcut::Alt | Shortcut::Meta);
            let command = if copies_selection(app::event_key(), state, viewing.get()) {
                Some(if key == Some('x') || app::event_key() == Key::Delete {
                    EditCommand::Cut
                } else {
                    EditCommand::Copy
                })
            } else if !viewing.get()
                && (!editing_cursors.borrow().is_empty() || key_folds.borrow().collapsed())
            {
                match key {
                    Some('a')
                        if modifiers == Shortcut::Command
                            && !editing_cursors.borrow().is_empty() =>
                    {
                        Some(EditCommand::SelectAll)
                    }
                    Some('v') if modifiers == Shortcut::Command || modifiers == Shortcut::Ctrl => {
                        Some(EditCommand::Paste)
                    }
                    _ if modifiers == Shortcut::Shift && app::event_key() == Key::Insert => {
                        Some(EditCommand::Paste)
                    }
                    _ => None,
                }
            } else {
                None
            };
            if let Some(command) = command
                && before_edit(widget, command)
            {
                return true;
            }
        }
        if viewing.get() {
            if Buffer::wide_pointer(widget, event).is_some() {
                return true;
            }
            return match event {
                Event::Paste | Event::DndEnter | Event::DndDrag | Event::DndRelease => true,
                Event::Push => app::event_mouse_button() != app::MouseButton::Left,
                Event::KeyDown => {
                    if matches!(app::event_key(), Key::Left | Key::Right)
                        && Buffer::handle_cluster_key(widget, true)
                    {
                        return true;
                    }
                    let navigation = matches!(
                        app::event_key(),
                        Key::Left
                            | Key::Right
                            | Key::Up
                            | Key::Down
                            | Key::PageUp
                            | Key::PageDown
                            | Key::Home
                            | Key::End
                            | Key::Escape
                    );
                    !(navigation || (primary && matches!(key, Some('a' | 'c'))))
                }
                _ => false,
            };
        }
        #[cfg(target_os = "macos")]
        if crate::ui::composition::handle_guarded(
            widget,
            event,
            (!editing_cursors.borrow().is_empty()).then_some(sender),
            |pane| review_edit(pane, None),
        ) {
            return true;
        }
        if matches!(event, Event::Paste | Event::KeyDown)
            && key_folds.borrow().collapsed()
            && editing_cursors.borrow().is_empty()
            && (event == Event::Paste
                || matches!(
                    app::event_key(),
                    Key::Delete | Key::BackSpace | Key::Enter | Key::KPEnter | Key::Tab
                )
                || (!primary
                    && !app::is_event_ctrl()
                    && app::event_text().chars().any(|c| !c.is_control())))
            && review_edit(widget, (event == Event::KeyDown).then(app::event_key))
        {
            return true;
        }
        if event == Event::Push && app::event_mouse_button() == app::MouseButton::Left {
            if app::is_event_alt() {
                // The modified click is consumed here, before the toolkit
                // can run its normal focus transfer between split panes.
                let _ = widget.take_focus();
                let origin = Origin::new(widget, right);
                let position = Buffer::hit(
                    widget,
                    app::event_x(),
                    app::event_y(),
                    fltk::text::PositionType::Cursor,
                );
                if app::is_event_shift() {
                    column_start = Some((origin, position));
                    sender.send(Message::ColumnSelect(origin, position, position));
                } else {
                    sender.send(Message::MultiClick(origin, position));
                }
                return true;
            }
            if !editing_cursors.borrow().is_empty() {
                sender.send(Message::MultiClear(Origin::new(widget, right)));
            }
            if app::event_clicks() && !app::is_event_shift() && !primary {
                // FLTK selects the word after this callback. Let it finish
                // before reading the actual selection on the message loop.
                sender.send(Message::HighlightWord(Origin::new(widget, right)));
            }
        }
        if let Some((origin, start)) = column_start {
            if event == Event::Drag {
                if origin != Origin::new(widget, right) {
                    column_start = None;
                    return true;
                }
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                crate::editor::visual_qa::native::use_test_point();
                let end = Buffer::hit(
                    widget,
                    app::event_x(),
                    app::event_y(),
                    fltk::text::PositionType::Cursor,
                );
                sender.send(Message::ColumnSelect(origin, start, end));
                return true;
            }
            if event == Event::Released {
                column_start = None;
                return true;
            }
        }
        if Buffer::wide_pointer(widget, event).is_some() {
            return true;
        }
        if matches!(event, Event::DndEnter | Event::Push)
            && !editing_cursors.borrow().is_empty()
            && (event == Event::DndEnter || app::event_mouse_button() != app::MouseButton::Left)
        {
            editing_cursors.borrow_mut().clear();
            sender.send(Message::MultiClear(Origin::new(widget, right)));
        }
        let typing_key =
            event == Event::KeyDown && !primary && !app::is_event_alt() && !app::is_event_ctrl();
        if typing_key && let Some(input) = crate::editor::SmartInput::from_key(active_options.get())
        {
            if editing_cursors.borrow().is_empty()
                && let Some(target) = input_targets[right as usize].borrow().clone()
            {
                match target.apply(widget, &input) {
                    Ok(true) => return true,
                    Err(error) => {
                        sender.send(Message::InputNotice(error));
                        return true;
                    }
                    Ok(false) => {} // A fold projection needs logical source offsets.
                }
            }
            sender.send(Message::SmartInput(Buffer::attachment(widget), input));
            return true;
        }
        if !editing_cursors.borrow().is_empty() {
            use crate::multicursor::{Direction, Edit};
            if typing_key
                && app::compose_state() == 0
                && let Some(direction) = Direction::from_key(app::event_key())
            {
                sender.send(Message::MultiEdit(
                    Buffer::attachment(widget),
                    Edit::Move(direction, app::is_event_shift()),
                ));
                return true;
            }
            let edit = match event {
                Event::Paste => Some(Edit::Insert(app::event_text(), 0)),
                Event::KeyDown if primary => None,
                Event::KeyDown => match app::event_key() {
                    Key::Escape => {
                        sender.send(Message::MultiClear(Origin::new(widget, right)));
                        return true;
                    }
                    Key::BackSpace => Some(Edit::Backspace),
                    Key::Delete => Some(Edit::Delete),
                    Key::Enter | Key::KPEnter => Some(Edit::Insert("\n".into(), 0)),
                    Key::Left
                    | Key::Right
                    | Key::Up
                    | Key::Down
                    | Key::Home
                    | Key::End
                    | Key::PageUp
                    | Key::PageDown => {
                        if !app::is_event_alt() {
                            sender.send(Message::MultiClear(Origin::new(widget, right)));
                        }
                        None
                    }
                    _ if !app::is_event_ctrl() => {
                        app::compose().map(|remove| Edit::Insert(app::event_text(), remove))
                    }
                    _ => None,
                },
                _ => None,
            };
            if let Some(edit) = edit {
                sender.send(Message::MultiEdit(Buffer::attachment(widget), edit));
                return true;
            }
        }
        // Observe only offsets. FLTK still performs the original paste and
        // owns normalization, IME integration and undo.
        if event == Event::Paste
            && (1..=crate::tools::MAX_BYTES as i32).contains(&app::event_length())
            && !key_folds.borrow().collapsed()
            && editing_cursors.borrow().is_empty()
        {
            let start = Buffer::attached_selection(widget)
                .map_or_else(|| widget.insert_position(), |r| r.start);
            sender.send(Message::Pasted(Origin::new(widget, right), start));
        }
        if typing_key && crate::buffer::Buffer::handle_cluster_key(widget, false) {
            return true;
        }
        if typing_key
            && widget.damage_type().is_empty()
            && app::compose_state() == 0
            && matches!(app::event_text().as_bytes(), [b' '..=b'~'])
        {
            #[cfg(pixel_scroll)]
            if app::event_key().bits() == 0
                && widget.has_focus()
                && visible_marks.get() == (false, false)
                && editing_cursors.borrow().is_empty()
                && let Some(target) = input_targets[right as usize].borrow().clone()
                && target.palette_key(widget)
            {
                return true;
            }
            typing.set(Some((right, widget.insert_position())));
        }
        false
    });
    let drawn_cursors = multi.clone();
    let cursor_colors = colors.clone();
    editor.draw(move |widget| {
        if !widget.has_buffer() {
            return;
        }
        let colors = cursor_colors.get();
        let content_height = appearance::clean_editor_rails(widget, colors.paper);
        d::push_clip(widget.x(), widget.y(), widget.w(), content_height);
        #[cfg(indexed_binding)]
        Buffer::paint_wide(widget);
        #[cfg(indexed_binding)]
        if let Ok(target) = visible_targets[right as usize].try_borrow()
            && let Some(input) = target.as_ref()
        {
            input.paint_viewport(widget, |_, _, _| {});
        }
        let folds = folds.borrow();
        let mut lane = gutter_pointer.borrow_mut();
        lane.rows.clear();
        let geometry = appearance::row_geometry(widget, line_spacing.get());
        if folds.enabled {
            draw_fold_gutter(
                widget,
                colors,
                &folds,
                geometry,
                &mut lane,
                active_pane.get().then(|| ActiveLine {
                    caret: widget.insert_position(),
                    match_end: match_end.get(),
                }),
                content_height,
            );
        }
        let gutter = widget.linenumber_width();
        d::push_clip(
            widget.x() + gutter,
            widget.y(),
            (widget.w() - gutter - 10).max(1),
            widget.h(),
        );
        let (whitespace, guides) = display_marks.get();
        if whitespace || guides {
            draw_marks(
                widget,
                colors,
                geometry,
                whitespace,
                guides,
                indents[right as usize].get(),
            );
        }
        let cursors = drawn_cursors.borrow();
        if cursors.iter().any(|m| m.head != m.underline_to) {
            draw_unstyled_selections(widget, colors, &cursors, geometry.0);
        }
        for mark in cursors.iter() {
            let (x, y) = widget.position_to_xy(mark.head);
            if x > 0 && y + geometry.0 > widget.y() && y < widget.y() + widget.h() {
                d::set_draw_color(colors.accent);
                d::draw_rectf(x, y + 1, 2, geometry.0 - 2);
            }
        }
        d::pop_clip();
        #[cfg(target_os = "macos")]
        crate::ui::composition::draw(widget, colors, geometry.1);
        d::pop_clip();
    });

    editor
}

// Draw only the portion on each visible display row. This also clips
// a selection that begins offscreen or crosses a soft wrap. Mapping the
// endpoints through FLTK preserves tabs and variable-width glyphs.
fn draw_unstyled_selections(
    widget: &TextEditor,
    palette: Palette,
    marks: &[CursorMark],
    height: i32,
) {
    let left = widget.x() + widget.linenumber_width() + 4;
    let right = widget.x() + widget.w() - 10;
    if right <= left || height < 1 {
        return;
    }
    d::set_draw_color(palette.accent);
    let bottom = widget.y() + widget.h();
    for y in (widget.y() + height / 2..bottom).step_by(height as usize) {
        let start = Buffer::hit(widget, left, y, PositionType::Cursor);
        let end = Buffer::hit(widget, right, y, PositionType::Cursor);
        for mark in marks {
            let a = mark.head.min(mark.underline_to).max(start);
            let b = mark.head.max(mark.underline_to).min(end);
            if b <= a {
                continue;
            }
            let (x, top) = widget.position_to_xy(a);
            if y < top || y >= top + height {
                continue;
            }
            let (x2, next_top) = widget.position_to_xy(b);
            let x2 = if next_top > top { right } else { x2 };
            if x2 > x {
                d::draw_rectf(x, top + height - 2, x2 - x, 1);
            }
        }
    }
}

const FOLD_LANE: i32 = 18;

// Use the actual painted marker bounds. Blank rows and soft-wrapped
// continuations shouldn't click the closest block or redraw the whole file.
#[derive(Default)]
struct FoldLane {
    rows: Vec<(Range<i32>, i32)>,
    pointer: Option<(i32, i32)>,
}

impl FoldLane {
    fn hit(&self, y: i32) -> Option<&(Range<i32>, i32)> {
        self.rows.iter().find(|(range, _)| range.contains(&y))
    }

    fn move_to(&mut self, point: Option<(i32, i32)>) -> Option<Range<i32>> {
        let old = std::mem::replace(&mut self.pointer, point);
        let row = |(_, y)| self.hit(y).map(|(range, _)| range.clone());
        match (old.and_then(row), point.and_then(row)) {
            (a, b) if a == b => None,
            (Some(a), Some(b)) => Some(a.start.min(b.start)..a.end.max(b.end)),
            (a, b) => a.or(b),
        }
    }
}

#[test]
fn only_crossing_a_visible_fold_control_invalidates_the_gutter() {
    let mut lane = FoldLane {
        rows: vec![(10..30, 5), (50..70, 89)],
        ..FoldLane::default()
    };
    assert_eq!(lane.move_to(Some((1, 5))), None);
    assert_eq!(lane.move_to(Some((2, 10))), Some(10..30));
    assert_eq!(lane.move_to(Some((3, 29))), None);
    assert_eq!(lane.move_to(Some((2, 50))), Some(10..70));
    assert_eq!(lane.move_to(None), Some(50..70));
    assert_eq!(lane.hit(70), None);
    assert_eq!(lane.hit(30), None);
    assert_eq!(lane.hit(50).unwrap().1, 89);
}

struct ActiveLine {
    caret: i32,
    match_end: Option<i32>,
}

impl ActiveLine {
    fn extend_after_match(
        &self,
        widget: &TextEditor,
        row: &Range<i32>,
        top: i32,
        pitch: i32,
        color: Color,
    ) {
        if self.match_end != Some(row.end) {
            return;
        }
        let right = widget.x() + widget.w() - 3;
        // Avoid measuring an offscreen prefix of a very long log or JSON line.
        if row.len() > 4096
            && Buffer::viewport_hit(widget, right, top + pitch / 2, PositionType::Cursor)
                != Some(row.end)
        {
            return;
        }
        let (x, y) = widget.position_to_xy(row.end);
        if (x, y) == (0, 0) {
            return;
        }
        let right = right
            - appearance::text_scrollbars(widget)
                .filter(|bars| bars[1].visible())
                .map_or(0, |bars| bars[1].w());
        // Keep the two-point Simple cursor intact when it follows the match.
        let start = x + if self.caret == row.end && widget.has_focus() {
            2
        } else {
            0
        };
        let start = start.max(widget.x() + widget.linenumber_width() + 3);
        if start < right {
            d::set_draw_color(color);
            d::draw_rectf(start, y, right - start, pitch);
        }
    }
}

fn draw_fold_gutter(
    widget: &TextEditor,
    palette: Palette,
    folds: &crate::editor::FoldDisplay,
    (line_height, text_top): (i32, i32),
    targets: &mut FoldLane,
    current: Option<ActiveLine>,
    content_height: i32,
) {
    let (x, y) = (widget.x(), widget.y());
    let gutter = widget.linenumber_width();
    let bottom = y + content_height;
    let left = x + gutter + 5;
    let (number, rows) = Buffer::display_lines(widget);
    d::set_draw_color(palette.paper);
    // FLTK leaves a three-point margin before the first glyph. Cover it
    // on both paints so the line tint meets the text and clears on movement.
    let gutter_band = gutter + 3;
    d::draw_rectf(x, y, gutter_band, widget.h());

    for (index, row) in rows.iter().enumerate() {
        let (row_x, row_y) = widget.position_to_xy(row.start);
        if (row_x == 0 && row_y == 0) || row_y + line_height <= y || row_y >= bottom {
            continue;
        }
        // The line tint in the text buffer persists while focus moves to
        // Find, the palette or another window. Keep the gutter in sync.
        let active = current
            .as_ref()
            .filter(|line| (row.start..=row.end).contains(&line.caret));
        if let Some(line) = active {
            d::set_draw_color(palette.highlight);
            d::draw_rectf(x, row_y, gutter_band, line_height);
            line.extend_after_match(widget, row, row_y, line_height, palette.highlight);
        }
        let label = folds
            .line_number(row.start, number + index as i32)
            .to_string();
        d::set_draw_color(if active.is_some() {
            palette.ink
        } else {
            palette.muted
        });
        d::set_font(widget.text_font(), 12);
        d::draw_text2(
            &label,
            x + 5,
            row_y + text_top,
            gutter - FOLD_LANE - 7,
            line_height - text_top,
            Align::Right,
        );
        if let Ok(index) = folds
            .markers
            .binary_search_by_key(&row.start, |marker| marker.view)
        {
            let marker = &folds.markers[index];
            let closed = marker.hidden_lines > 0;
            let lane = x + gutter - FOLD_LANE;
            targets
                .rows
                .push((row_y..row_y + line_height, marker.header));
            let hot = targets.pointer.is_some_and(|(x, y)| {
                (lane..lane + FOLD_LANE).contains(&x) && (row_y..row_y + line_height).contains(&y)
            });
            if hot {
                d::set_draw_color(palette.highlight);
                d::draw_rounded_rectf(lane, row_y + 1, FOLD_LANE - 2, line_height - 2, 4);
            }
            let glyph = if closed {
                Control::Right
            } else {
                Control::Down
            };
            glyph.draw(
                (lane + 8, row_y + (line_height + text_top) / 2),
                Size::Indicator,
                palette.theme,
                if hot || closed {
                    palette.ink
                } else {
                    palette.muted
                },
                false,
            );
            if closed {
                let (end_x, end_y) = widget.position_to_xy(row.end);
                let label = format!("…  {}", marker.hidden_lines);
                d::set_font(Font::Helvetica, 11);
                let width = d::width(&label).ceil() as i32 + 13;
                if end_x >= left && end_x + width + 12 < x + widget.w() && end_y + line_height > y {
                    d::set_draw_color(palette.chrome);
                    d::draw_rounded_rectf(end_x + 8, end_y + 1, width, line_height - 2, 4);
                    d::set_draw_color(palette.muted);
                    d::draw_text2(&label, end_x + 8, end_y, width, line_height, Align::Center);
                }
            }
        }
    }
}

fn draw_marks(
    widget: &TextEditor,
    palette: Palette,
    (height, text_top): (i32, i32),
    whitespace: bool,
    guides: bool,
    rules: crate::indent::Indent,
) {
    let (first, text) = Buffer::visible_text(widget);
    let tab_width = rules.tab_width;
    let mut offset = first;
    for line in text.split_inclusive('\n') {
        let mut indent = true;
        let mut columns = 0;
        for (index, character) in line.char_indices() {
            if !matches!(character, ' ' | '\t') {
                indent = false;
                if !whitespace {
                    break;
                }
                continue;
            }
            if !whitespace && !indent {
                break;
            }
            let (x, y) = widget.position_to_xy(offset + index as i32);
            if x > 0 && y + height > widget.y() {
                if guides && indent && columns % rules.step == 0 && columns != 0 {
                    d::set_draw_color(palette.line);
                    d::draw_line(x, y, x, y + height - 1);
                }
                if whitespace {
                    d::set_draw_color(palette.muted);
                    let center = y + (height + text_top) / 2;
                    if character == '\t' {
                        d::draw_line(x + 2, center, x + 6, center);
                    } else {
                        d::draw_point(x + 4, center);
                    }
                }
            }
            columns += if character == '\t' {
                tab_width - columns % tab_width
            } else {
                1
            };
        }
        offset += line.len() as i32;
    }
}

fn dropped_paths(text: &str) -> Vec<std::path::PathBuf> {
    text.lines()
        .take(128)
        .filter_map(|line| {
            let line = line.trim_end_matches('\r');
            let path = if let Some(uri) = line.strip_prefix("file://") {
                let local = uri
                    .strip_prefix("localhost/")
                    .map(|path| format!("/{path}"));
                let uri = local.as_deref().unwrap_or(uri);
                if !uri.starts_with('/') {
                    return None;
                }
                let decoded = crate::tools::url_decode(uri).ok()?;
                #[cfg(target_os = "windows")]
                let decoded = decoded.strip_prefix('/').unwrap_or(&decoded).to_owned();
                std::path::PathBuf::from(decoded)
            } else {
                std::path::PathBuf::from(line)
            };
            (path.is_absolute() && (path.is_file() || path.is_dir())).then_some(path)
        })
        .collect()
}
