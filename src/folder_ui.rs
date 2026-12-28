mod keyboard;
const ROW_PAD: i32 = 3;
const ROW_H: i32 = 69;
// Compact header, selection, footer, complete before/after pair and scroll track.
pub(crate) const MIN_PANEL_HEIGHT: i32 = 92 + 23 + 32 + ROW_H + 10;
use crate::{
    actions::Message,
    appearance::{self, ButtonLook, Colors},
    folder,
    icons::{Control, FileIcon, Size},
    ui,
};
use fltk::{
    app::Sender,
    button::{Button, ButtonType},
    draw as d,
    enums::{Align, CallbackTrigger, Color, Event as UiEvent, Font, Key},
    frame::Frame,
    group::{Group, Scroll},
    input::Input,
    prelude::*,
    table::{Table, TableContext},
    window::Window,
};
use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
    sync::Arc,
};

#[derive(Clone, Copy)]
pub enum Event {
    Browse,
    Filters,
    Edit,
    Case,
    Regex,
    Preview,
    Close,
    Mode,
    FindMode,
    Skipped,
    Expand,
    Jump(usize, usize),
    Apply,
    Row(usize, usize),
    Select(usize, bool),
    ToggleAll,
    ToggleGroup(usize),
    FocusFiles,
    FocusDetails,
}

#[derive(Default)]
struct Rows {
    reveal: crate::motion::Feedback,
    revealed_file: Option<usize>,
    paths: Vec<FileRow>,
    included: Vec<bool>,
    lines: Vec<Vec<bool>>,
    selected: Option<usize>,
    cursor: usize,
    preview: Option<Arc<folder::Preview>>,
    find_rows: Vec<(usize, Option<usize>)>,
    closed: std::collections::HashSet<usize>,
    replace: bool,
}

impl Rows {
    fn group_matches(&mut self) {
        self.find_rows.clear();
        let Some(preview) = &self.preview else { return };
        for (file, entry) in preview.files.iter().enumerate() {
            self.find_rows.push((file, None));
            if !self.closed.contains(&file) {
                self.find_rows
                    .extend((0..entry.samples.len()).map(|line| (file, Some(line))));
            }
        }
    }
}

struct FileRow {
    review_width: std::cell::OnceCell<i32>,
    name: String,
    directory: String,
    count: usize,
    omitted: usize,
    icon: FileIcon,
}

pub struct View {
    pub group: Group,
    pub replace_mode: bool,
    pub reviewing: bool,
    pub query: Input,
    pub replacement: Input,
    pub include: Input,
    pub exclude: Input,
    pub filters: Button,
    pub depth: Button,
    pub skipped: Button,
    pub expand: Button,
    find_mode: Button,
    pub case: Button,
    pub regex: Button,
    pub scan: Button,
    pub apply: Button,
    pub browse: Button,
    pub status: Frame,
    pub footer: Frame,
    pub folder_path: Input,
    folder_field: (Frame, Frame),
    title: Frame,
    fields: [(Frame, Frame); 4],
    header: Frame,
    list_header: Frame,
    divider: Frame,
    table: Table,
    detail: Frame,
    detail_scroll: Scroll,
    detail_canvas: Frame,
    bottom: Frame,
    select_all: Button,
    mode: Button,
    close: Button,
    data: Rc<RefCell<Rows>>,
    detail_height: Rc<Cell<i32>>,
    detail_width: i32,
}

impl View {
    pub fn new(sender: Sender<Message>, colors: &Colors, window: &Window) -> Self {
        window.begin();
        let mut group = Group::new(0, 0, 0, 0, None);
        let header = ui::panel(colors, false, false);
        let mut title = ui::label("Find in Files");
        title.set_label_font(Font::HelveticaBold);
        title.set_label_size(14);
        let (mut folder_path, folder_field) = field("Folder", sender, colors);
        folder_path.set_tooltip("Folder to search");
        let mut browse = button(
            ("", Some(Control::OpenFolder)),
            Event::Browse,
            ButtonLook::Quiet,
            sender,
            colors,
        );
        ui::name_icon_button(&mut browse, "Choose search folder", "Choose search folder");
        let (mut query, query_field) = field("Find", sender, colors);
        let (mut replacement, replacement_field) = field("Replace", sender, colors);
        let (include, include_field) = field("Include", sender, colors);
        let (mut exclude, exclude_field) = field("Exclude", sender, colors);
        exclude.set_tooltip("Skip patterns separated by commas, e.g. *.tmp, vendor/**");
        let mut include = include;
        include.set_tooltip("File patterns separated by commas, e.g. *.csv, *.tsv");
        for entry in [&mut query, &mut replacement] {
            entry.set_type(fltk::input::InputType::Multiline);
            entry.set_tooltip(&format!(
                "{} for a new line, {} to search",
                crate::actions::shortcuts::SHIFT_ENTER,
                crate::actions::shortcuts::ENTER
            ));
        }
        let mut filters = button(
            ("", Some(Control::Sliders)),
            Event::Filters,
            ButtonLook::Outline,
            sender,
            colors,
        );
        filters.set_type(ButtonType::Toggle);
        ui::name_icon_button(
            &mut filters,
            "File filters",
            "Choose file types and folders",
        );
        let mut depth = button(
            ("Subfolders", None),
            Event::Edit,
            ButtonLook::Outline,
            sender,
            colors,
        );
        depth.set_type(ButtonType::Toggle);
        depth.set_value(true);
        depth.set_tooltip("Include subfolders");
        let mut find_mode = button(
            ("Find", None),
            Event::FindMode,
            ButtonLook::Outline,
            sender,
            colors,
        );
        find_mode.set_type(ButtonType::Toggle);
        let mut case = button(
            ("Match case", Some(Control::Case)),
            Event::Case,
            ButtonLook::Outline,
            sender,
            colors,
        );
        case.set_type(ButtonType::Toggle);
        ui::name_icon_button(&mut case, "Match case", "Match case");
        let mut regex = button(
            ("Regex", Some(Control::Regex)),
            Event::Regex,
            ButtonLook::Outline,
            sender,
            colors,
        );
        regex.set_type(ButtonType::Toggle);
        ui::name_icon_button(&mut regex, "Regex", "Regular expression");
        let scan = button(
            ("Preview", None),
            Event::Preview,
            ButtonLook::Primary,
            sender,
            colors,
        );
        let list_header = ui::label("Files");
        let status = ui::label("Enter text and a folder");
        let select_all = button(
            ("Select All", None),
            Event::ToggleAll,
            ButtonLook::Quiet,
            sender,
            colors,
        );
        let data = Rc::new(RefCell::new(Rows::default()));
        let mut divider = Frame::new(0, 0, 0, 0, None);
        let divider_colors = colors.clone();
        divider.draw(move |widget| {
            d::set_draw_color(divider_colors.get().line);
            d::draw_line(widget.x(), widget.y(), widget.x(), widget.y() + widget.h());
        });
        let mut table = Table::new(0, 0, 0, 0, None);
        table.set_rows(0);
        table.set_cols(2);
        table.set_row_height_all(44);
        table.set_scrollbar_size(9);
        table.end();
        table.super_handle_first(false);
        let keyboard_data = data.clone();
        let mut wheel = crate::motion::PixelWheel::default();
        table.handle(move |widget, event| {
            if wheel.table(widget, event) {
                return true;
            }
            if event == UiEvent::Push
                && fltk::app::event_mouse_button() == fltk::app::MouseButton::Left
                && let Some((TableContext::Cell, row, col, _)) = widget.cursor2rowcol()
                && row >= 0
            {
                let _ = widget.take_focus();
                sender.send(Message::Folder(Event::Select(row as usize, col == 0)));
                return true;
            }
            if event == UiEvent::KeyDown {
                let rows = keyboard_data.borrow();
                let key = fltk::app::event_key();
                if let Some(index) = rows.selected {
                    if key == Key::Right && rows.lines.get(index).is_some_and(|v| !v.is_empty()) {
                        sender.send(Message::Folder(Event::FocusDetails));
                        return true;
                    }
                    let action = match key {
                        Key::Down => {
                            Some((index.saturating_add(1).min(rows.paths.len() - 1), false))
                        }
                        Key::Up => Some((index.saturating_sub(1), false)),
                        Key::Enter | Key::KPEnter => Some((index, true)),
                        _ if key == Key::from_char(' ') => Some((index, true)),
                        _ => None,
                    };
                    if let Some((next, toggle)) = action {
                        let (top, bottom, _, _) = widget.visible_cells();
                        if (next as i32) < top || (next as i32) > bottom {
                            widget.set_row_position(next as i32);
                        }
                        sender.send(Message::Folder(Event::Select(next, toggle)));
                        return true;
                    }
                }
            }
            false
        });
        let drawn = data.clone();
        let palette = colors.clone();
        appearance::table_cells(&mut table, move |_, context, row, col, x, y, w, h| {
            if context != TableContext::Cell {
                return;
            }
            let data = drawn.borrow();
            let Some(file) = data.paths.get(row as usize) else {
                return;
            };
            let theme = palette.get();
            d::push_clip(x, y, w, h);
            let background = if data.selected == Some(row as usize) {
                theme.highlight
            } else {
                theme.paper
            };
            d::set_draw_color(background);
            d::draw_rectf(x, y, w, h);
            d::set_draw_color(theme.line);
            d::draw_line(x, y + h - 1, x + w, y + h - 1);
            if col == 0 {
                let checked = data.included[row as usize];
                if checked && data.lines[row as usize].contains(&false) {
                    d::set_draw_color(theme.accent);
                    d::draw_rectf(x + w / 2 - 5, y + h / 2 - 1, 10, 2);
                    d::pop_clip();
                    return;
                }
                Control::Checkbox.draw(
                    (x + w / 2, y + h / 2),
                    Size::Standard,
                    theme.theme,
                    if checked { theme.accent } else { theme.muted },
                    checked,
                );
            } else {
                file.icon
                    .draw((x + 12, y + h / 2), Size::Standard, theme.theme, background);
                let count = file.count.to_string();
                d::set_font(Font::Helvetica, 12);
                let count_width = d::width(&count).ceil() as i32 + 8;
                let width = (w - 41 - count_width).max(1);
                d::set_font(Font::HelveticaBold, 13);
                let name = ui::compact_name(&file.name, f64::from(width - 6), d::width);
                text(
                    &name,
                    (x + 27, y + 5, width, 17),
                    Font::HelveticaBold,
                    13,
                    theme.ink,
                );
                d::set_font(Font::Helvetica, 11);
                let directory = ui::compact_name(&file.directory, f64::from(width - 6), d::width);
                text(
                    &directory,
                    (x + 27, y + 22, width, 16),
                    Font::Helvetica,
                    11,
                    theme.muted,
                );
                text(
                    &count,
                    (x + w - 8 - count_width, y + 6, count_width, 31),
                    Font::Helvetica,
                    12,
                    theme.accent,
                );
            }
            d::pop_clip();
        });
        let mut detail = ui::label("Replacement Preview");
        detail.set_label_size(14);
        detail.set_label_font(Font::HelveticaBold);
        let mut detail_scroll = Scroll::new(0, 0, 0, 0, None);
        detail_scroll.set_type(fltk::group::ScrollType::Both);
        detail_scroll.set_scrollbar_size(9);
        crate::motion::PixelWheel::bind(&mut detail_scroll);
        let mut detail_canvas = Frame::new(0, 0, 0, 0, None);
        let hits = data.clone();
        let height = Rc::new(Cell::new(0));
        detail_canvas.super_handle_first(false);
        let mut click_scroll = detail_scroll.clone();
        detail_canvas.handle(move |canvas, event| {
            match event {
                UiEvent::Focus => {
                    let mut rows = hits.borrow_mut();
                    let cursor = rows.cursor;
                    return rows.focus_row(&mut click_scroll, cursor);
                }
                UiEvent::Unfocus => {
                    canvas.redraw();
                    return true;
                }
                UiEvent::KeyDown => {
                    return hits.borrow_mut().key(
                        fltk::app::event_key(),
                        &mut click_scroll,
                        sender,
                    );
                }
                _ => {}
            }
            if event != UiEvent::Push
                || fltk::app::event_mouse_button() != fltk::app::MouseButton::Left
            {
                return false;
            }
            let mut rows = hits.borrow_mut();
            if rows.replace {
                let offset = fltk::app::event_y() - canvas.y() - ROW_PAD;
                if offset >= 0
                    && offset % ROW_H < 65
                    && let Some(index) = rows.selected
                    && let Some(flags) = rows.lines.get(index)
                    && ((offset / ROW_H) as usize) < flags.len()
                {
                    rows.cursor = (offset / ROW_H) as usize;
                    sender.send(Message::Folder(Event::Row(index, rows.cursor)));
                    drop(rows);
                    let _ = canvas.take_focus();
                    canvas.redraw();
                    return true;
                }
                return false;
            }
            let row = (fltk::app::event_y() - canvas.y() - 3).max(0) / 24;
            let Some((file, sample)) = rows.find_rows.get(row as usize).copied() else {
                return false;
            };
            rows.cursor = row as usize;
            drop(rows);
            if let Some(sample) = sample {
                sender.send(Message::Folder(Event::Jump(file, sample)));
            } else {
                let _ = canvas.take_focus();
                sender.send(Message::Folder(Event::ToggleGroup(file)));
            }
            true
        });
        let drawn = data.clone();
        let palette = colors.clone();
        let viewport = detail_scroll.clone();
        detail_canvas.draw(move |widget| {
            let data = drawn.borrow();
            let theme = palette.get();
            let (x, y, w, h) = (widget.x(), widget.y(), widget.w(), widget.h());
            d::set_draw_color(theme.paper);
            d::draw_rectf(x, y, w, h);
            if !data.replace {
                if widget.has_focus() && !data.find_rows.is_empty() {
                    d::set_draw_color(theme.highlight);
                    d::draw_rounded_rectf(x + 6, y + 3 + data.cursor as i32 * 24, w - 12, 24, 5);
                }
                draw_matches(&data, theme, x, y, w, &viewport);
                return;
            }
            let Some(file) = data
                .selected
                .and_then(|index| data.preview.as_ref()?.files.get(index))
            else {
                text(
                    "Select a file to review its replacements.",
                    (x + 19, y + 19, w - 38, 24),
                    Font::Helvetica,
                    13,
                    theme.muted,
                );
                return;
            };
            let visible = visible_rows(&viewport, ROW_PAD, ROW_H);
            for (index, sample) in file
                .samples
                .iter()
                .enumerate()
                .take(visible.end)
                .skip(visible.start)
            {
                let y = y + ROW_PAD + index as i32 * ROW_H;
                if !d::not_clipped(x, y, w, 67) {
                    continue;
                }
                let included = data
                    .selected
                    .and_then(|i| data.lines.get(i))
                    .and_then(|flags| flags.get(index))
                    .copied();
                if widget.has_focus() && data.cursor == index {
                    d::set_draw_color(theme.accent);
                    d::draw_rounded_rectf(x + 4, y, 3, 63, 1);
                }
                if let Some(enabled) = included {
                    Control::Checkbox.draw(
                        (x + 20, y + 8),
                        Size::Compact,
                        theme.theme,
                        if enabled { theme.accent } else { theme.muted },
                        enabled,
                    );
                }
                text(
                    &review_heading(sample),
                    (x + if included.is_some() { 35 } else { 14 }, y, w - 46, 17),
                    Font::Helvetica,
                    11,
                    theme.muted,
                );
                for (offset, sign, value, color) in [
                    (19, Control::Minus, &sample.before, theme.removed),
                    (42, Control::Plus, &sample.after, theme.accent),
                ] {
                    d::set_draw_color(Color::color_average(theme.paper, color, 0.9));
                    d::draw_rounded_rectf(x + 11, y + offset, w - 24, 21, 4);
                    sign.draw(
                        (x + 23, y + offset + 10),
                        Size::Compact,
                        theme.theme,
                        color,
                        false,
                    );
                    text(
                        &review_text(value),
                        (x + 42, y + offset, w - 61, 21),
                        ui::EDITOR_FONT,
                        12,
                        theme.ink,
                    );
                }
            }
            let omitted = data.paths[data.selected.unwrap()].omitted;
            if omitted > 0 {
                let y = y + ROW_PAD + file.samples.len() as i32 * ROW_H;
                text(
                    &format!("{omitted} more changes in this file"),
                    (x + 14, y, w - 24, 23),
                    Font::Helvetica,
                    12,
                    theme.muted,
                );
            }
        });
        detail_scroll.end();
        let bottom = ui::panel(colors, false, true);
        let footer = ui::label("");
        let mut close = button(
            ("", Some(Control::Close)),
            Event::Close,
            ButtonLook::Quiet,
            sender,
            colors,
        );
        ui::name_icon_button(
            &mut close,
            "Close Find in Files",
            "Close Find in Files (Esc)",
        );
        let apply = button(
            ("Save changes", None),
            Event::Apply,
            ButtonLook::Primary,
            sender,
            colors,
        );
        let mut expand = button(
            ("Expand", None),
            Event::Expand,
            ButtonLook::Quiet,
            sender,
            colors,
        );
        expand.set_tooltip("Expand or reduce the results panel");
        let mut skipped = button(
            ("Skipped", None),
            Event::Skipped,
            ButtonLook::Quiet,
            sender,
            colors,
        );
        skipped.hide();
        let mut mode = button(
            ("Replace", None),
            Event::Mode,
            ButtonLook::Outline,
            sender,
            colors,
        );
        mode.set_type(ButtonType::Toggle);
        mode.set_tooltip("Show replacement preview controls");
        group.end();
        window.end();
        group.super_handle_first(false);
        group.handle(move |_, event| {
            if event == UiEvent::KeyDown && fltk::app::event_key() == Key::Escape {
                sender.send(Message::Folder(Event::Close));
                return true;
            }
            false
        });
        let mut view = Self {
            group,
            replace_mode: false,
            reviewing: false,
            query,
            exclude,
            filters,
            depth,
            skipped,
            expand,
            find_mode,
            replacement,
            include,
            case,
            regex,
            scan,
            apply,
            browse,
            status,
            footer,
            folder_path,
            folder_field,
            title,
            fields: [query_field, replacement_field, include_field, exclude_field],
            header,
            list_header,
            divider,
            table,
            detail,
            detail_scroll,
            detail_canvas,
            bottom,
            select_all,
            mode,
            close,
            data,
            detail_height: height,
            detail_width: 0,
        };
        let theme = colors.get();
        view.apply_theme(theme);
        view.set_mode(false);
        view.apply.deactivate();
        view
    }

    pub fn apply_theme(&mut self, theme: crate::appearance::Palette) {
        self.group.set_color(theme.paper);
        self.table.set_color(theme.paper);
        self.detail_scroll.set_color(theme.paper);
        appearance::scrollbars(
            [self.table.scrollbar(), self.table.hscrollbar()],
            theme.paper,
            theme,
        );
        appearance::scrollbars(
            [
                self.detail_scroll.scrollbar(),
                self.detail_scroll.hscrollbar(),
            ],
            theme.paper,
            theme,
        );
        for input in [
            &mut self.query,
            &mut self.replacement,
            &mut self.include,
            &mut self.exclude,
            &mut self.folder_path,
        ] {
            ui::apply_input_theme(input, theme);
        }
        for label in [
            &mut self.title,
            &mut self.status,
            &mut self.list_header,
            &mut self.detail,
            &mut self.footer,
        ] {
            label.set_label_color(theme.ink);
        }
        for (label, _) in &mut self.fields {
            label.set_label_color(theme.muted);
        }
        self.folder_field.0.set_label_color(theme.muted);
        self.group.redraw();
    }

    pub fn root(&mut self, root: Option<&Path>) {
        self.folder_path
            .set_value(&root.map_or_else(String::new, |path| path.display().to_string()));
    }

    pub fn undo_review(&mut self) {
        self.title.set_label("Review Undo");
        self.status.set_label("Choose which changes to restore");
        self.scan.hide();
        self.mode.hide();
        ui::name_icon_button(&mut self.close, "Close review", "Close review (Esc)");
        self.apply.set_tooltip("Restore checked changes only");
        self.apply.set_label("Undo selected");
    }

    pub fn updating_review(&mut self, updating: bool) {
        if updating {
            self.status.set_label("Checking remaining changes…");
            self.footer.set_label("");
            self.footer.set_tooltip("");
            self.apply.deactivate();
            self.select_all.deactivate();
        } else {
            self.select_all.activate();
        }
    }

    pub fn review(&mut self, back_to_sheet: bool) {
        self.reviewing = true;
        self.title.set_label("Review Changes");
        self.status
            .set_label("Select files or individual lines to apply");
        self.scan.hide();
        ui::name_icon_button(&mut self.close, "Close review", "Close review (Esc)");
        self.mode.set_value(false);
        self.mode.set_label("Back to edits");
        self.mode.set_tooltip("Return to the editable results tab");
        visibility(&mut self.mode, back_to_sheet);
        self.browse.hide();
        self.folder_path.hide();
        self.folder_field.0.hide();
        self.folder_field.1.hide();
        self.case.hide();
        self.regex.hide();
        for (label, border) in &mut self.fields {
            label.hide();
            border.hide()
        }
        self.query.hide();
        self.replacement.hide();
        self.include.hide();
        self.exclude.hide();
        self.find_mode.hide();
        self.filters.hide();
        self.depth.hide();
        self.title.show();
        self.layout();
    }

    pub fn set_mode(&mut self, replace: bool) {
        if self.reviewing {
            self.updating_review(false);
            self.reviewing = false;
            self.status.set_tooltip("");
            self.scan.show();
            self.mode.set_label("Replace");
            self.mode.set_tooltip("Toggle replacement preview");
            ui::name_icon_button(
                &mut self.close,
                "Close Find in Files",
                "Close Find in Files (Esc)",
            );
            self.mode.show();
            self.browse.show();
            self.folder_path.show();
            self.folder_field.0.show();
            self.folder_field.1.show();
            self.case.show();
            self.regex.show();
            self.fields[0].1.show();
            self.query.show();
        }
        self.title.hide();
        self.find_mode.show();
        self.find_mode.set_value(!replace);
        self.filters.show();
        self.depth.show();
        self.exclude.show();
        self.include.show();
        self.replace_mode = replace;
        self.mode.set_value(replace);
        let command = if replace {
            "Preview replacements"
        } else {
            "Find in files"
        };
        self.scan
            .set_tooltip(&format!("{command} ({})", crate::actions::shortcuts::ENTER));
        self.scan
            .set_label(if replace { "Preview" } else { "Find" });
        self.title.set_label(if replace {
            "Replace in Files"
        } else {
            "Find in Files"
        });
        self.data.borrow_mut().replace = replace;
        for (label, border) in &mut self.fields[2..] {
            label.show();
            border.show();
        }
        for (label, border) in &mut self.fields[1..2] {
            visibility(label, replace);
            visibility(border, replace);
        }
        visibility(&mut self.list_header, replace);
        visibility(&mut self.detail, replace);
        visibility(&mut self.table, replace);
        visibility(&mut self.divider, replace);
        if replace {
            self.replacement.show();
            self.include.show();
            self.apply.set_label("Save changes");
            self.select_all.show();
        } else {
            self.replacement.hide();
            self.apply.set_label("Edit Results");
            self.select_all.hide();
        }
        self.apply.show();
        self.layout();
    }

    pub fn set_preview(
        &mut self,
        root: &Path,
        preview: Option<Arc<folder::Preview>>,
        selected: &[bool],
    ) {
        let mut data = self.data.borrow_mut();
        data.cursor = 0;
        data.paths.clear();
        data.included = selected.to_vec();
        data.selected = None;
        data.lines = preview
            .iter()
            .flat_map(|p| &p.files)
            .map(|f| {
                if f.by_line() {
                    vec![true; f.samples.len()]
                } else {
                    Vec::new()
                }
            })
            .collect();
        visibility(
            &mut self.skipped,
            preview.as_ref().is_some_and(|p| !p.omissions.is_empty()),
        );
        data.preview = preview;
        data.closed.clear();
        data.revealed_file = None;
        if !data.replace && data.preview.is_some() {
            data.reveal
                .play(&self.detail_scroll, |viewport| viewport.redraw());
        }
        if data.replace {
            data.find_rows.clear();
        } else {
            data.group_matches();
        }
        if let Some(preview) = &data.preview {
            data.paths = preview
                .files
                .iter()
                .enumerate()
                .map(|(i, file)| {
                    let relative = file.path.strip_prefix(root).unwrap_or(&file.path);
                    let name = relative
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    let directory = relative
                        .parent()
                        .filter(|path| !path.as_os_str().is_empty())
                        .map(|path| path.display().to_string())
                        .unwrap_or_else(|| "Folder root".into());
                    let directory = if preview.live.contains_key(&i) {
                        format!("Unsaved · {directory}")
                    } else if preview.relocated.contains(&i) {
                        format!("Moved lines · {directory}")
                    } else {
                        directory
                    };
                    FileRow {
                        review_width: Default::default(),
                        icon: FileIcon::for_name(&name),
                        name,
                        directory,
                        count: file.matches,
                        omitted: file
                            .matches
                            .saturating_sub(file.samples.iter().map(|r| r.changes).sum()),
                    }
                })
                .collect();
        }
        let count = data.paths.len();
        if !self.replace_mode {
            d::set_font(ui::EDITOR_FONT, 13);
            let source_width = data
                .preview
                .iter()
                .flat_map(|preview| &preview.files)
                .flat_map(|entry| &entry.samples)
                .map(|sample| d::width(sample.find_line().0).ceil() as i32 + 106)
                .max()
                .unwrap_or(0);
            d::set_font(Font::HelveticaBold, 13);
            let heading_width = data
                .paths
                .iter()
                .map(|row| (d::width(&row.name) + d::width(&row.directory)).ceil() as i32 + 170)
                .max()
                .unwrap_or(0);
            self.detail_width = source_width.max(heading_width);
        }
        drop(data);
        self.table.set_rows(count as i32);
        self.table.set_row_height_all(44);
        self.table.set_row_position(0);
        self.selection((count > 0).then_some(0), selected);
        if count > 0 && self.replace_mode && !self.reviewing {
            let _ = self.table.take_focus();
        }
    }

    pub fn set_rows(&mut self, rows: &[Vec<bool>]) {
        self.data.borrow_mut().lines = rows.to_vec();
        self.detail_canvas.redraw();
    }

    pub fn selection(&mut self, index: Option<usize>, included: &[bool]) {
        let mut data = self.data.borrow_mut();
        let changed = data.selected != index;
        if changed {
            data.cursor = 0;
        }
        data.selected = index;
        data.included = included.to_vec();
        let detail = index.and_then(|index| data.preview.as_ref()?.files.get(index));
        let height = if self.replace_mode {
            if changed || index.is_none() {
                self.detail_width = detail.zip(index).map_or(0, |(file, i)| {
                    *data.paths[i]
                        .review_width
                        .get_or_init(|| review_width(file))
                });
            }
            detail.map_or(0, |file| {
                file.samples.len() as i32 * ROW_H
                    + ROW_PAD
                    + if data.paths[index.unwrap()].omitted > 0 {
                        27
                    } else {
                        0
                    }
            })
        } else {
            6 + data.find_rows.len() as i32 * 24
        };
        if let Some(FileRow { name, count, .. }) = index.and_then(|index| data.paths.get(index)) {
            let changes = if *count == 1 { "change" } else { "changes" };
            let flags = &data.lines[index.unwrap()];
            let label = if flags.is_empty() {
                format!("{count} {changes}")
            } else {
                format!(
                    "{} of {} {}",
                    flags.iter().filter(|yes| **yes).count(),
                    flags.len(),
                    if detail.is_some_and(|file| file
                        .samples
                        .windows(2)
                        .any(|pair| pair[0].line == pair[1].line))
                    {
                        "matches"
                    } else if detail.is_some_and(folder::FilePreview::has_blocks) {
                        if flags.len() == 1 { "block" } else { "blocks" }
                    } else if flags.len() == 1 {
                        "line"
                    } else {
                        "lines"
                    }
                )
            };
            self.detail.set_label(&format!("{name}    ·    {label}"));
        } else {
            self.detail.set_label("Replacement Preview");
        }
        let count = included.iter().filter(|&&flag| flag).count();
        self.select_all.set_label(
            if count != 0 && count == included.len() && data.lines.iter().flatten().all(|yes| *yes)
            {
                "Deselect All"
            } else {
                "Select All"
            },
        );
        drop(data);
        if changed {
            if let Some(row) = index.filter(|_| self.replace_mode) {
                let (first, last, _, _) = self.table.visible_cells();
                if (row as i32) < first || (row as i32) > last {
                    self.table.set_row_position(row as i32);
                }
            }
            self.detail_scroll.scroll_to(0, 0);
        }
        self.detail_height.set(height);
        self.layout();
        self.group.redraw();
    }

    pub(super) fn block_apply(&mut self, title: &str, detail: &str) {
        self.status.set_label(title);
        self.status.set_tooltip(detail);
        self.footer.set_label(detail);
        self.footer.set_tooltip(detail);
    }

    pub(crate) fn qa_check_header(&self) -> Result<(), String> {
        d::set_font(self.status.label_font(), self.status.label_size());
        if d::width(&self.status.label()).ceil() as i32 + 8 > self.status.w()
            || self.status.y() + self.status.h() > self.query.y()
            || self.query.w() < 120
            || self.detail_scroll.h() < ROW_H
        {
            return Err("Folder count, search field or preview is clipped".into());
        }
        if !self.replace_mode {
            let data = self.data.borrow();
            let query = self.query.value();
            let preview = data
                .preview
                .as_ref()
                .ok_or("Missing Find in Files results")?;
            let mut count = 0;
            for file in &preview.files {
                for sample in &file.samples {
                    let (line, marks) = sample.find_line();
                    for mark in marks {
                        if !line[mark].eq_ignore_ascii_case(&query) {
                            return Err("Folder highlight missed the matched text".into());
                        }
                        count += 1;
                    }
                }
            }
            if count == 0 || count != preview.files.iter().map(|file| file.matches).sum::<usize>() {
                return Err("Missing highlights in the folder search fixture".into());
            }
            eprintln!("PASS source highlights cover every folder match");
        }
        eprintln!("PASS folder count, query and full preview row fit");
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_find_key(&mut self, key: Key, sender: Sender<Message>) -> Result<(), String> {
        if self.query.has_focus()
            && let Some(action) = field_action(key)
        {
            sender.send(Message::Folder(action));
            return Ok(());
        }
        if self.detail_canvas.has_focus()
            && self
                .data
                .borrow_mut()
                .key(key, &mut self.detail_scroll, sender)
        {
            return Ok(());
        }
        Err(format!("Folder key {key:?} had no focused handler"))
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_find_group(&self, closed: bool) -> Result<(), String> {
        let data = self.data.borrow();
        if !self.detail_canvas.has_focus() || data.closed.contains(&0) != closed || data.cursor != 0
        {
            return Err(format!(
                "Expected focus on group 0 (collapsed {closed}), got focus {} query {} row {} groups {:?}",
                self.detail_canvas.has_focus(),
                self.query.has_focus(),
                data.cursor,
                data.closed
            ));
        }
        Ok(())
    }

    pub(crate) fn qa_scroll_long_result(&mut self) -> bool {
        let bar = self.detail_scroll.hscrollbar();
        let range = bar.maximum() - bar.minimum();
        if range <= 0.0 || !bar.visible() {
            return false;
        }
        self.detail_scroll.scroll_to(range as i32, 0);
        self.detail_scroll.xposition() > 0
    }

    pub fn place(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.group.resize(x, y, w, h);
        self.layout();
    }

    pub(crate) fn layout(&self) {
        self.layout_parts().place(
            self.group.x(),
            self.group.y(),
            self.group.w(),
            self.group.h(),
            self.replace_mode,
        );
    }

    fn layout_parts(&self) -> Layout {
        Layout {
            reviewing: self.reviewing,
            header: self.header.clone(),
            title: self.title.clone(),
            browse: self.browse.clone(),
            folder_path: self.folder_path.clone(),
            folder_field: self.folder_field.clone(),
            fields: self.fields.clone(),
            inputs: [
                self.query.clone(),
                self.replacement.clone(),
                self.include.clone(),
                self.exclude.clone(),
            ],
            find_mode: self.find_mode.clone(),
            filters: self.filters.clone(),
            depth: self.depth.clone(),
            skipped: self.skipped.clone(),
            expand: self.expand.clone(),
            case: self.case.clone(),
            regex: self.regex.clone(),
            scan: self.scan.clone(),
            status: self.status.clone(),
            list_header: self.list_header.clone(),
            divider: self.divider.clone(),
            select_all: self.select_all.clone(),
            table: self.table.clone(),
            detail: self.detail.clone(),
            scroll: self.detail_scroll.clone(),
            canvas: self.detail_canvas.clone(),
            bottom: self.bottom.clone(),
            footer: self.footer.clone(),
            mode: self.mode.clone(),
            close: self.close.clone(),
            apply: self.apply.clone(),
            detail_height: self.detail_height.get(),
            detail_width: self.detail_width,
        }
    }
}

struct Layout {
    reviewing: bool,
    header: Frame,
    title: Frame,
    browse: Button,
    folder_path: Input,
    folder_field: (Frame, Frame),
    fields: [(Frame, Frame); 4],
    inputs: [Input; 4],
    filters: Button,
    depth: Button,
    skipped: Button,
    expand: Button,
    find_mode: Button,
    case: Button,
    regex: Button,
    scan: Button,
    status: Frame,
    list_header: Frame,
    divider: Frame,
    select_all: Button,
    table: Table,
    detail: Frame,
    scroll: Scroll,
    canvas: Frame,
    bottom: Frame,
    footer: Frame,
    mode: Button,
    close: Button,
    apply: Button,
    detail_height: i32,
    detail_width: i32,
}

impl Layout {
    fn place(&mut self, x: i32, y: i32, w: i32, h: i32, replace: bool) {
        let narrow = w < 800;
        let multi = h >= if narrow { 288 } else { 264 }
            && (self.inputs[0].value().contains('\n')
                || (replace && self.inputs[1].value().contains('\n')));
        let extra = if multi { 32 } else { 0 };
        let head = if self.reviewing {
            34
        } else {
            92 + extra + if narrow { 29 } else { 0 }
        };
        let foot = 32;
        let left = (w * 31 / 100).clamp(190, 350);
        self.header.resize(x, y, w, head);
        self.find_mode.resize(x + 10, y + 3, 52, 26);
        self.mode.resize(x + 64, y + 3, 80, 26);
        let (cw, rw) = if w >= 840 { (117, 85) } else { (27, 27) };
        self.status.resize(x + 155, y + 2, w - 293 - cw - rw, 27);
        self.case.resize(x + w - 133 - cw - rw, y + 3, cw, 26);
        self.regex.resize(x + w - 130 - rw, y + 3, rw, 26);
        self.scan.resize(x + w - 126, y + 3, 82, 26);
        self.close.resize(x + w - 39, y + 3, 28, 26);
        let field = (w - 30) / 2;
        self.fields[0].0.hide();
        for i in 0..4 {
            let ((label, border), input) = (&mut self.fields[i], &mut self.inputs[i]);
            let (sx, sy, width, h) = match i {
                0 => (
                    x + 10,
                    y + 33,
                    if replace { field } else { w - 20 },
                    25 + extra,
                ),
                1 => (x + 20 + field, y + 33, field, 25 + extra),
                _ if narrow => (
                    x + 10 + (i as i32 - 2) * (field + 10),
                    y + 91 + extra,
                    field,
                    24,
                ),
                _ => {
                    let col = (w - 160) * 28 / 100;
                    (
                        x + w - 142 - (4 - i as i32) * col,
                        y + 62 + extra,
                        col - 6,
                        24,
                    )
                }
            };
            let pad = if i == 0 { 0 } else { 56 };
            label.resize(sx, sy, pad, h);
            border.resize(sx + pad, sy, width - pad, h);
            input.resize(sx + pad + 5, sy + 2, width - pad - 10, h - 4);
        }
        let path_width = if narrow {
            w - 206
        } else {
            w - 216 - 2 * ((w - 160) * 28 / 100)
        };
        self.folder_field.0.resize(x + 10, y + 62 + extra, 50, 24);
        self.folder_field
            .1
            .resize(x + 60, y + 62 + extra, path_width, 24);
        self.folder_path
            .resize(x + 65, y + 64 + extra, path_width - 34, 20);
        self.browse
            .resize(x + 32 + path_width, y + 63 + extra, 26, 22);
        self.filters.resize(x + w - 140, y + 62 + extra, 28, 24);
        self.depth.resize(x + w - 106, y + 62 + extra, 96, 24);
        if self.reviewing {
            self.title.resize(x + 12, y + 2, 144, 28);
            self.status.resize(x + 164, y + 2, w - 348, 28);
            self.mode.resize(x + w - 166, y + 3, 120, 27);
            if !self.mode.visible() {
                self.status.resize(x + 164, y + 2, w - 210, 28);
            }
        }
        let content_y = y + head;
        let content_h = (h - head - foot).max(1);
        self.list_header.resize(x + 12, content_y, left - 105, 23);
        self.select_all.resize(x + left - 103, content_y, 94, 22);
        self.divider.resize(x + left, content_y, 1, content_h);
        self.table.resize(
            x + 4,
            content_y + i32::from(replace) * 23,
            left - 4,
            (content_h - 23 * i32::from(replace)).max(1),
        );
        self.table.set_col_width(0, if replace { 29 } else { 1 });
        self.table
            .set_col_width(1, left - if replace { 46 } else { 18 });
        self.detail
            .resize(x + left + 12, content_y, w - left - 24, 23);
        let scroll_top = content_y + i32::from(replace) * 23;
        let scroll_h = (content_h - i32::from(replace) * 23).max(1);
        let left = if replace { left } else { 0 };
        self.scroll
            .resize(x + left + 1, scroll_top, w - left - 1, scroll_h);
        let viewport_w = (self.scroll.w() - 9).max(1);
        let canvas_w = self.detail_width.max(viewport_w);
        let viewport_h = (scroll_h
            - if canvas_w > self.scroll.w()
                || (self.detail_height > scroll_h && canvas_w > viewport_w)
            {
                9
            } else {
                0
            })
        .max(1);
        let canvas_h = self.detail_height.max(viewport_h);
        let old_x = self.scroll.xposition();
        let old_y = self.scroll.yposition();
        self.canvas.resize(
            self.scroll.x() - old_x,
            scroll_top - old_y,
            canvas_w,
            canvas_h,
        );
        self.scroll.scroll_to(
            old_x.min(canvas_w - viewport_w),
            old_y.min(canvas_h - viewport_h),
        );
        self.bottom.resize(x, y + h - foot, w, foot);
        let action = if replace {
            (w / 3).clamp(164, 244)
        } else {
            120
        };
        let skipped = if self.skipped.visible() { 76 } else { 0 };
        self.expand.resize(x + 5, y + h - 29, 68, 26);
        self.skipped.resize(x + 75, y + h - 29, skipped, 26);
        self.footer.resize(
            x + 82 + skipped,
            y + h - foot + 1,
            (w - action - 100 - skipped).max(1),
            foot - 2,
        );
        self.apply
            .resize(x + w - action - 9, y + h - 29, action, 26);
    }
}

fn visibility(widget: &mut impl WidgetExt, visible: bool) {
    if visible {
        widget.show();
    } else {
        widget.hide();
    }
}

fn visible_rows(scroll: &Scroll, padding: i32, height: i32) -> std::ops::Range<usize> {
    let top = scroll.yposition().max(0);
    let first = (top - padding).max(0) / height;
    let last = (top + scroll.h()).max(0) / height + 1;
    first as usize..last as usize
}

fn draw_matches(
    data: &Rows,
    p: crate::appearance::Palette,
    x: i32,
    y: i32,
    w: i32,
    viewport: &Scroll,
) {
    let visible = visible_rows(viewport, 3, 24);
    let inset = (6. * (1. - data.reveal.progress())).round() as i32;
    let Some(preview) = &data.preview else {
        return;
    };
    for (index, &(file, sample)) in data
        .find_rows
        .iter()
        .enumerate()
        .take(visible.end)
        .skip(visible.start)
    {
        let row_y = y + index as i32 * 24 + 3;
        if !d::not_clipped(x, row_y, w, 24) {
            continue;
        }
        let row = &data.paths[file];
        if let Some(sample) = sample {
            let slide = if data.revealed_file.is_none_or(|f| f == file) {
                inset
            } else {
                0
            };
            let (x, w) = (x + slide, w - slide);
            let hit = &preview.files[file].samples[sample];
            text(
                &hit.line.to_string(),
                (x + 42, row_y, 44, 24),
                Font::Helvetica,
                12,
                p.muted,
            );
            let (source, marks) = hit.find_line();
            d::set_font(ui::EDITOR_FONT, 13);
            let left = x + 92;
            d::push_clip(left, row_y, (w - 99).max(1), 24);
            d::set_draw_color(p.find);
            for matched in marks {
                let start = d::width(&source[..matched.start]) as i32;
                let stop = d::width(&source[..matched.end]) as i32;
                d::draw_rectf(left + start, row_y + 4, (stop - start).max(2), 16);
            }
            text(
                source,
                (left, row_y, w - 99, 24),
                ui::EDITOR_FONT,
                13,
                p.ink,
            );
            d::pop_clip();
        } else {
            // A single long excerpt can widen the canvas. Keep the
            // per-file count in view while the source scrolls beneath it.
            let w = w.min(viewport.w() + viewport.xposition() - 14);
            let glyph = if data.closed.contains(&file) {
                Control::Right
            } else {
                Control::Down
            };
            glyph.draw((x + 18, row_y + 12), Size::Compact, p.theme, p.muted, false);
            row.icon
                .draw((x + 40, row_y + 12), Size::Compact, p.theme, p.paper);
            let title = format!("{}   {}", row.name, row.directory);
            text(
                &title,
                (x + 54, row_y, w - 150, 24),
                Font::HelveticaBold,
                13,
                p.ink,
            );
            text(
                &match_count(row.count),
                (x + w - 94, row_y, 89, 24),
                Font::Helvetica,
                12,
                p.muted,
            );
        }
    }
}

fn match_count(n: usize) -> String {
    format!("{n} {}", if n == 1 { "match" } else { "matches" })
}

fn field_action(key: Key) -> Option<Event> {
    match key {
        Key::Down => Some(Event::FocusFiles),
        Key::Enter | Key::KPEnter => Some(Event::Preview),
        _ => None,
    }
}

fn field(name: &str, sender: Sender<Message>, colors: &Colors) -> (Input, (Frame, Frame)) {
    let label = ui::label(name);
    let mut border = Frame::new(0, 0, 0, 0, None);
    let mut input = ui::input();
    ui::input_border(&mut border, &input, colors);
    let theme = colors.clone();
    input.super_handle_first(false);
    input.handle(move |field, event| {
        if event == UiEvent::KeyDown
            && fltk::app::event_key() == Key::Down
            && field.value().contains('\n')
        {
            return false;
        }
        if event == UiEvent::KeyDown
            && !fltk::app::event_state().intersects(
                fltk::enums::Shortcut::Ctrl
                    | fltk::enums::Shortcut::Meta
                    | fltk::enums::Shortcut::Alt
                    | fltk::enums::Shortcut::Shift,
            )
            && let Some(action) = field_action(fltk::app::event_key())
        {
            sender.send(Message::Folder(action));
            return true;
        }
        ui::popup::field(field, event, &theme)
    });
    input.set_trigger(CallbackTrigger::Changed);
    input.set_callback(move |_| sender.send(Message::Folder(Event::Edit)));
    (input, (label, border))
}

fn button(
    (label, icon): (&str, Option<Control>),
    event: Event,
    look: ButtonLook,
    sender: Sender<Message>,
    colors: &Colors,
) -> Button {
    let mut button = appearance::button(label, icon, look, colors);
    button.set_callback(move |_| sender.send(Message::Folder(event)));
    button
}

// The review dock spans the window. Even at the minimum width of 790,
// the preview has 536 points after the file list and scrollbar. Short
// rows cannot require horizontal scrolling. Avoid shaping every string in
// large batches, but measure wider lines and block previews in their font.
fn review_width(file: &folder::FilePreview) -> i32 {
    const FIT: i32 = 520;
    let mut width = FIT;
    d::set_font(ui::EDITOR_FONT, 12);
    let mut previous = [None, None];
    for sample in &file.samples {
        for (last, text) in previous.iter_mut().zip([&sample.before, &sample.after]) {
            if *last == Some(text) {
                continue;
            }
            *last = Some(text);
            if text.len() <= 32 && memchr::memchr2(b'\n', b'\t', text.as_bytes()).is_none() {
                continue;
            }
            width = width.max(d::width(&review_text(text)).ceil() as i32 + 67);
        }
    }
    d::set_font(Font::Helvetica, 11);
    let prefix = d::width("Line 8888888  ·  ").ceil() as i32 + 55;
    let moved = prefix + d::width("From line ").ceil() as i32;
    for sample in &file.samples {
        let Some(hint) = &sample.review_hint else {
            continue;
        };
        if !sample.before.contains('\n') && !sample.after.contains('\n') {
            // Account for the fixed words once, then allow a full em for
            // each remaining character and half an em for spaces.
            let (base, suffix) = hint
                .strip_prefix("From line ")
                .map_or((prefix, hint.as_ref()), |rest| (moved, rest));
            let bound = base + 12 * suffix.chars().count() as i32;
            if bound <= width
                || bound - 6 * memchr::memchr_iter(b' ', suffix.as_bytes()).count() as i32 <= width
            {
                continue;
            }
        }
        width = width.max(d::width(&review_heading(sample)).ceil() as i32 + 55);
    }
    width
}

fn review_heading(sample: &folder::Sample) -> String {
    let location = review_location(sample);
    match &sample.review_hint {
        Some(hint) => format!("{location}  ·  {hint}"),
        None => location,
    }
}

fn review_location(sample: &folder::Sample) -> String {
    if !sample.before.contains('\n') && !sample.after.contains('\n') {
        return format!("Line {}", sample.line);
    }
    let count = |s: &str| {
        memchr::memchr_iter(b'\n', s.as_bytes()).count()
            + usize::from(!s.is_empty() && !s.ends_with('\n'))
    };
    let from = count(&sample.before);
    let to = count(&sample.after);
    let number = if to == 1 {
        "1 line".to_string()
    } else {
        format!("{to} lines")
    };
    if from == 0 {
        return format!("Insert {number} at line {}", sample.line);
    }
    let location = if from == 1 {
        format!("Line {}", sample.line)
    } else {
        format!("Lines {}–{}", sample.line, sample.line + from - 1)
    };
    if to == 0 {
        format!("{location}  ·  Remove")
    } else {
        format!("{location}  ·  Restore {number}")
    }
}

// Keep a whole block on one horizontally scrollable row. Bound measurement
// and drawing on very long lines without changing the actual inverse edits.
fn review_text(value: &str) -> std::borrow::Cow<'_, str> {
    const LIMIT: usize = 4096;
    if value.len() <= LIMIT && !value.contains('\n') {
        return value.into();
    }
    let end = if value.len() <= LIMIT {
        value.len()
    } else {
        (LIMIT - 3..=LIMIT)
            .rev()
            .find(|&n| value.is_char_boundary(n))
            .unwrap()
    };
    let mut out = value[..end].replace('\n', " ↵ ");
    if end < value.len() {
        out.push('…');
    }
    out.into()
}

fn text(value: &str, rect: (i32, i32, i32, i32), font: Font, size: i32, color: Color) {
    let (x, y, w, h) = rect;
    d::push_clip(x, y, w, h);
    d::set_draw_color(color);
    d::set_font(font, size);
    d::draw_text2(value, x, y, w, h, Align::Inside | Align::Left | Align::Clip);
    d::pop_clip();
}
