use super::*;
use fltk::table::{Table, TableContext};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

mod create;
mod filter;
mod folders;
mod keyboard;
pub(crate) use filter::FilterEvent;
use std::sync::Arc;
mod labels;
mod tree;
mod width;
use keyboard::Navigation;
use tree::Item;
pub(crate) use tree::ProjectTree;

// Draw metrics are only available on the UI thread. The worker uses the
// table for large projects, avoiding an FLTK call per file on completion.
pub(crate) fn measure_letters() -> [f64; 128] {
    d::set_font(Font::Helvetica, 13);
    std::array::from_fn(|i| {
        if (32..127).contains(&i) {
            d::width(&(i as u8 as char).to_string())
        } else {
            14.
        }
    })
}

#[derive(Default)]
struct Entries {
    items: Arc<Vec<Item>>,
    subset: Option<Vec<usize>>,
    pending: bool,
    slots: Vec<usize>,
    visible_folds: usize,
    closed: HashSet<PathBuf>,
    visible: Vec<usize>,
    selected: Option<PathBuf>,
    compare_left: Option<PathBuf>,
    cursor: usize,
    widths: labels::Widths,
    follow: bool,
    highlight: crate::motion::Slide,
    rows: crate::motion::Slide,
    moving: std::ops::Range<usize>,
    closing: bool,
}

impl Item {
    fn context(&self, x: i32, y: i32) -> Message {
        if self.folder {
            Message::FolderMenu(self.path.clone(), x, y)
        } else {
            Message::FileMenu(self.path.clone(), x, y)
        }
    }
}

impl Entries {
    fn has_children(&self, index: usize) -> bool {
        self.items
            .get(index + 1)
            .is_some_and(|next| next.depth > self.items[index].depth)
    }

    fn active_rows(count: usize, subset: Option<&[usize]>) -> impl Iterator<Item = usize> + '_ {
        (0..subset.map_or(count, <[usize]>::len))
            .map(move |slot| subset.map_or(slot, |rows| rows[slot]))
    }

    fn reveal(&mut self) -> Option<usize> {
        let target = self.selected.clone()?;
        self.reveal_path(&target)
    }

    fn reveal_path(&mut self, target: &Path) -> Option<usize> {
        let index = self.index_of(target)?;
        let mut changed = false;
        for parent in target.ancestors().skip(1) {
            changed |= self.closed.remove(parent);
        }
        if changed {
            self.update();
        }
        let row = self.visible.binary_search(&index).ok()?;
        self.cursor = row;
        Some(row)
    }

    fn expandable(&self) -> bool {
        self.visible_folds != 0
    }

    fn fold_all(&mut self, collapse: bool) {
        self.closed = if collapse {
            Self::active_rows(self.items.len(), self.subset.as_deref())
                .filter(|&i| self.items[i].folder && self.has_children(i))
                .map(|i| &self.items[i])
                .map(|item| item.path.clone())
                .collect()
        } else {
            HashSet::new()
        };
        self.update();
    }
}

// Folder, selection and sidebar motion can overlap. Keep one outstanding
// timer for the whole tree, including when a transition reverses.
#[derive(Clone)]
struct FrameClock {
    queued: Rc<Cell<bool>>,
    sender: Sender<Message>,
}

impl FrameClock {
    fn schedule(&self) {
        if !self.queued.replace(true) {
            let sender = self.sender;
            app::add_timeout3(crate::motion::FRAME, move |_| {
                sender.send(Message::ProjectFrame)
            });
        }
    }
}

pub(super) struct Project {
    table: Table,
    filter: filter::Filter,
    pub(in crate::ui) name: create::NameBar,
    index_root: Option<PathBuf>,
    rails: [Frame; 2],
    divider: Frame,
    width: width::Width,
    captions: Rc<RefCell<labels::Labels>>,
    heading: Frame,
    folder_menu: Button,
    actions: Vec<Button>,
    clock: FrameClock,
    slide: crate::motion::Slide,
    entries: Rc<RefCell<Entries>>,
    align_on_open: bool,
    pub visible: bool,
}

impl Ui {
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_files_menu(&self) -> (i32, i32) {
        let button = &self.project.folder_menu;
        (button.x() + button.w() / 2, button.y() + button.h() / 2)
    }

    pub(crate) fn selected_for_compare(&self) -> Option<PathBuf> {
        self.project.entries.borrow().compare_left.clone()
    }

    pub(crate) fn mark_for_compare(&mut self, path: Option<PathBuf>) {
        self.project.entries.borrow_mut().compare_left = path;
        self.project.table.redraw();
    }
}

impl Project {
    pub fn new(sender: Sender<Message>, colors: &Colors, profile: Rc<Cell<Profile>>) -> Self {
        let entries = Rc::new(RefCell::new(Entries {
            follow: true,
            ..Entries::default()
        }));
        let mut heading = panel(colors, true, false);
        heading.set_label("Files");
        let header_colors = colors.clone();
        heading.draw(move |header| {
            let p = header_colors.get();
            let (x, y, w, h) = (header.x(), header.y(), header.w(), header.h());
            d::set_draw_color(p.chrome);
            d::draw_rectf(x, y, w, h);
            d::set_draw_color(p.line);
            d::draw_line(x, y + h - 1, x + w, y + h - 1);
        });
        heading.hide();
        let mut folder_menu = appearance::button("Files", None, ButtonLook::Quiet, colors);
        folder_menu.set_tooltip("Open or close a folder");
        let palette = colors.clone();
        folder_menu.draw(move |b| {
            let p = palette.get();
            d::set_draw_color(p.chrome);
            d::draw_rectf(b.x(), b.y(), b.w(), b.h());
            if b.value() || appearance::hovered(b) {
                d::set_draw_color(p.line);
                d::draw_rounded_rectf(b.x(), b.y(), b.w(), b.h(), 5);
            }
            d::set_font(Font::HelveticaBold, 13);
            d::set_draw_color(p.ink);
            d::draw_text2(
                "Files",
                b.x() + 5,
                b.y(),
                b.w() - 16,
                b.h(),
                Align::Inside | Align::Left | Align::Clip,
            );
            Control::Down.draw(
                (b.x() + b.w() - 9, b.y() + b.h() / 2),
                Size::Small,
                p.theme,
                p.muted,
                false,
            );
        });
        let menu_colors = colors.clone();
        folder_menu.set_callback(move |button| {
            let Some(win) = button.window() else {
                return;
            };
            let entries = [
                ("Open File…", Control::Document, Action::Open),
                ("Open Recent…", Control::History, Action::OpenRecent),
                ("Save", Control::Save, Action::Save),
                ("Save As…", Control::Save, Action::SaveAs),
                ("Open Folder…", Control::OpenFolder, Action::OpenFolder),
                ("Close Folder", Control::Close, Action::CloseFolder),
            ];
            let items = entries
                .iter()
                .map(|(name, icon, action)| {
                    popup::Item::command(name, *icon).with_shortcut(action.hint(profile.get()))
                })
                .collect();
            popup::show(
                popup::Anchor::Control(
                    win.x_root() + button.x(),
                    win.y_root() + button.y(),
                    button.w(),
                    button.h(),
                ),
                items,
                None,
                &menu_colors,
                move |pick| {
                    if let Some((_, _, action)) = entries.get(pick) {
                        sender.send(Message::Do(*action));
                    }
                },
            );
        });
        folder_menu.hide();
        let mut actions = Vec::new();
        for index in 0..2 {
            let mut button = appearance::button("", None, ButtonLook::Quiet, colors);
            let data = entries.clone();
            let palette = colors.clone();
            button.draw(move |b| {
                let data = data.borrow();
                let p = palette.get();
                let pin = index == 1 && data.follow;
                let glyph = match index {
                    0 if data.expandable() => Control::ExpandAll,
                    0 => Control::CollapseAll,
                    _ => Control::Reveal,
                };
                if pin || appearance::hovered(b) || b.value() {
                    d::set_draw_color(if pin { p.focus } else { p.line });
                    d::draw_rounded_rectf(b.x(), b.y(), b.w(), b.h(), 5);
                }
                glyph.draw(
                    (b.x() + b.w() / 2, b.y() + b.h() / 2),
                    Size::Standard,
                    p.theme,
                    if pin { p.accent } else { p.ink },
                    pin,
                );
            });
            button.hide();
            actions.push(button);
        }
        let mut reload = appearance::button("", Some(Control::Reload), ButtonLook::Quiet, colors);
        name_icon_button(&mut reload, "Refresh files", "Refresh files and Quick Open");
        reload.hide();
        actions.push(reload);
        let mut close = appearance::button("", Some(Control::Close), ButtonLook::Quiet, colors);
        name_icon_button(&mut close, "Hide sidebar", "Hide sidebar");
        close.hide();
        actions.push(close);
        let mut table = Table::new(0, 0, 0, 0, None);
        table.end();
        table.set_cols(1);
        table.set_row_height_all(25);
        table.set_scrollbar_size(13);
        table.set_frame(FrameType::FlatBox);
        let name = create::NameBar::new(sender, colors);
        let filter = filter::Filter::new(sender, colors, table.clone());
        let filter_field = filter.field.clone();
        let data = entries.clone();
        let palette = colors.clone();
        let captions = Rc::new(RefCell::new(labels::Labels::default()));
        let labels = captions.clone();
        table.draw_cell(move |table, context, row, _, x, y, w, h| {
            if context != TableContext::Cell {
                return;
            }
            let data = data.borrow();
            let Some(item) = data
                .visible
                .get(row as usize)
                .and_then(|&index| data.items.get(index))
            else {
                return;
            };
            let p = palette.get();
            let selected = data.selected.as_ref() == Some(&item.path);
            let focused_folder = item.folder && data.cursor == row as usize && table.has_focus();
            let surface = if selected {
                Color::color_average(p.focus, p.chrome, 0.4 + 0.6 * data.highlight.fraction)
            } else if focused_folder {
                Color::color_average(p.muted, p.chrome, 0.13)
            } else {
                p.chrome
            };
            let shift = if data.moving.contains(&(row as usize)) {
                (7. * (1. - data.rows.fraction)).round() as i32
            } else {
                0
            };
            let indent = data.widths.indent(item, table.w());
            let left = x + 10 + indent + if data.closing { 0 } else { shift };
            d::push_clip(x, y, w, h);
            d::set_draw_color(p.chrome);
            d::draw_rectf(x, y, w, h);
            let y = y + if data.closing { shift } else { 0 };
            if selected || focused_folder {
                d::set_draw_color(surface);
                d::draw_rounded_rectf(x + 5, y + 1, w - 10, h - 2, 4);
            }
            if data.cursor == row as usize
                && (appearance::focused(table)
                    || (filter_field.has_focus() && data.subset.is_some() && !data.pending))
            {
                d::set_draw_color(p.accent);
                let left = table.x().max(x) + 4;
                let right = (table.x() + table.w()
                    - if table.scrollbar().visible() { 13 } else { 0 })
                .min(x + w)
                    - 5;
                if right > left {
                    d::draw_rounded_rect(left, y + 1, right - left, h - 3, 4);
                }
            }
            if item.folder {
                if data.has_children(data.visible[row as usize]) {
                    let direction = if data.closed.contains(&item.path) {
                        Control::Right
                    } else {
                        Control::Down
                    };
                    direction.draw(
                        (left + 5, y + h / 2),
                        Size::Indicator,
                        p.theme,
                        p.muted,
                        false,
                    );
                }
                Control::OpenFolder.draw(
                    (left + 21, y + h / 2),
                    Size::Compact,
                    p.theme,
                    p.accent,
                    false,
                );
            } else {
                if data.compare_left.as_ref() == Some(&item.path) {
                    Control::Compare.draw(
                        (left + 4, y + h / 2),
                        Size::Compact,
                        p.theme,
                        p.accent,
                        false,
                    );
                }
                FileIcon::for_name(&item.label).draw(
                    (left + 21, y + h / 2),
                    Size::Compact,
                    p.theme,
                    surface,
                );
            }
            d::set_font(
                if item.depth == 0 {
                    Font::HelveticaBold
                } else {
                    Font::Helvetica
                },
                13,
            );
            d::set_draw_color(p.ink);
            let viewport = table.w()
                - if table.scrollbar().visible() {
                    labels::RAIL
                } else {
                    0
                };
            let across = table.hscrollbar().value() > 0.;
            let available = (if across { w } else { viewport } - labels::PADDING - indent).max(1);
            let mut cache = labels.borrow_mut();
            let caption = cache.caption(data.visible[row as usize], &data.items, available, across);
            d::draw_text2(
                caption,
                left + 34,
                y,
                available,
                h,
                Align::Left | Align::Inside | Align::Clip,
            );
            d::pop_clip();
        });
        table.super_handle_first(false);
        let mut fold = actions[0].clone();
        let rails = std::array::from_fn(|_| Frame::new(0, 0, 0, 0, None));
        for (index, rail) in rails.iter().enumerate() {
            scroll_rail(
                rail.clone(),
                rails[1 - index].clone(),
                &table,
                index == 0,
                colors,
            );
        }
        let mut scroll_widgets = rails.clone();
        let data = entries.clone();
        let clock = FrameClock {
            queued: Rc::default(),
            sender,
        };
        let row_clock = clock.clone();
        let mut wheel = crate::motion::PixelWheel::default();
        let mut type_filter = filter.field.clone();
        table.handle(move |table, event| {
            if wheel.table(table, event) {
                for rail in &mut scroll_widgets {
                    rail.redraw();
                }
                return true;
            }
            let nav = match event {
                Event::Focus => {
                    // FLTK probes for focus synchronously while hiding a rail
                    // or resizing rows. A refresh must not steal input focus.
                    let Ok(data) = data.try_borrow() else {
                        return false;
                    };
                    if data.visible.is_empty() {
                        return false;
                    }
                    if appearance::keyboard_focus() {
                        data.scroll_to_cursor(table, true);
                    } else {
                        table.redraw();
                    }
                    place_rails(table, &mut scroll_widgets);
                    return true;
                }
                Event::Unfocus => {
                    redraw_tree(table, &mut scroll_widgets);
                    return true;
                }
                Event::KeyDown => {
                    let key = app::event_key();
                    let state = app::event_state();
                    use fltk::enums::Shortcut;
                    if state.intersects(Shortcut::Ctrl | Shortcut::Alt | Shortcut::Meta) {
                        return false;
                    }
                    if key == Key::Escape {
                        sender.send(if type_filter.value().is_empty() {
                            Message::FocusContent
                        } else {
                            Message::ProjectFilter(FilterEvent::Clear)
                        });
                        return true;
                    }
                    // Hand off the original event before the next keystroke.
                    // FLTK's input retains its native editing and composition.
                    if type_filter.visible_r() && keyboard::starts_filter(key, &app::event_text()) {
                        appearance::reveal_focus();
                        if type_filter.take_focus().is_ok() {
                            let _ = type_filter.set_position(type_filter.value().len() as i32);
                            let _ = type_filter.set_mark(0);
                            type_filter.handle_event(event);
                        }
                        return true;
                    }
                    if data.borrow().pending {
                        return true;
                    }
                    let page = ((table.h() - 13) / 25).max(1) as usize;
                    let mut data = data.borrow_mut();
                    let Some(nav) = data.navigate(key, state.contains(Shortcut::Shift), page)
                    else {
                        return false;
                    };
                    appearance::reveal_focus();
                    data.scroll_to_cursor(table, nav == Navigation::Move);
                    place_rails(table, &mut scroll_widgets);
                    if nav == Navigation::Menu {
                        if let Some(item) = data.current() {
                            let (x, y) =
                                table.window().map_or((0, 0), |w| (w.x_root(), w.y_root()));
                            let top = data.cursor as i32 * 25 - table.scrollbar().value() as i32;
                            sender.send(item.context(x + table.x() + 38, y + table.y() + top + 23));
                        }
                        return true;
                    }
                    nav
                }
                Event::Push => {
                    let context = popup::is_context(event);
                    if !context && app::event_mouse_button() != app::MouseButton::Left {
                        return false;
                    }
                    let Some((TableContext::Cell, row, _, _)) = table.cursor2rowcol() else {
                        return false;
                    };
                    let mut data = data.borrow_mut();
                    if data.pending {
                        return true;
                    }
                    if row < 0 || row as usize >= data.visible.len() {
                        return false;
                    }
                    data.cursor = row as usize;
                    if context {
                        if let Some(item) = data.current() {
                            sender.send(item.context(app::event_x_root(), app::event_y_root()));
                        }
                        return true;
                    }
                    let folder = data.current().is_some_and(|item| item.folder);
                    drop(data);
                    if folder && !table.has_focus() {
                        let _ = table.take_focus();
                    }
                    Navigation::Activate
                }
                _ => return false,
            };
            if nav != Navigation::Activate {
                return true;
            }
            let mut data = data.borrow_mut();
            let Some(item) = data.current() else {
                return false;
            };
            let row = data.cursor;
            if item.folder {
                if !data.has_children(data.visible[row]) {
                    table.redraw();
                    return true;
                }
                data.toggle_current_folder();
                data.rows.fraction = 0.;
                if data.rows.start(true) {
                    row_clock.schedule();
                }
                // Preserve the viewport when the user toggles a folder in place.
                sync_table(table, &data, None);
                update_hint(&mut fold, 0, &data);
                place_rails(table, &mut scroll_widgets);
            } else {
                sender.send(Message::OpenPath(item.path.clone()));
            }
            true
        });
        let fold_button = actions[0].clone();
        for (index, button) in actions.iter_mut().enumerate() {
            let entries = entries.clone();
            let mut table = table.clone();
            let mut fold = fold_button.clone();
            let mut scroll_widgets = rails.clone();
            button.set_callback(move |button| {
                let mut data = entries.borrow_mut();
                match index {
                    0 => {
                        let collapse = !data.expandable();
                        data.fold_all(collapse);
                        table.set_row_position(0);
                        let mut horizontal = table.hscrollbar();
                        horizontal.set_value(0.);
                        horizontal.do_callback();
                        let target = if !collapse && data.follow {
                            data.reveal()
                        } else {
                            None
                        };
                        sync_table(&mut table, &data, target);
                        update_hint(button, index, &data);
                    }
                    1 => {
                        data.follow = !data.follow;
                        if data.follow {
                            let target = data.reveal();
                            sync_table(&mut table, &data, target);
                            update_hint(&mut fold, 0, &data);
                        }
                        update_hint(button, index, &data);
                        sender.send(Message::RememberProject);
                    }
                    2 => sender.send(Message::RefreshProject),
                    _ => sender.send(Message::Do(Action::ToggleProject)),
                }
                place_rails(&table, &mut scroll_widgets);
            });
        }
        let width = width::Width::default();
        let divider = width.divider(sender, colors);
        table.hide();
        Self {
            table,
            filter,
            name,
            index_root: None,
            rails,
            divider,
            captions,
            width,
            heading,
            folder_menu,
            actions,
            clock,
            slide: Default::default(),
            entries,
            align_on_open: false,
            visible: false,
        }
    }

    pub(super) fn clear_folder(&mut self) {
        self.index_root = None;
        self.entries.borrow_mut().compare_left = None;
        self.name.reset();
        self.name.reveal = None;
        self.filter.field.set_value("");
        self.filter.after = None;
        let _ = self.load(ProjectTree::default());
    }

    pub(super) fn begin_index(&mut self, root: &Path) {
        if self.index_root.as_deref() == Some(root) {
            return;
        }
        // A folder switch may precede the previous scan result.
        if self.index_root.is_some() || !self.entries.borrow().items.is_empty() {
            self.clear_folder();
        }
        self.index_root = Some(root.to_owned());
    }

    /// Return the new path if it was excluded by the workspace scan.
    pub fn load(&mut self, mut tree: ProjectTree) -> Option<PathBuf> {
        self.captions.borrow_mut().clear();
        let mut data = self.entries.borrow_mut();
        let same_root =
            data.items.first().map(|old| &old.path) == tree.items.first().map(|i| &i.path);
        let deferred = self.filter.before_load(&mut data, same_root);
        data.pending = false;
        // A refresh should not undo a deliberate collapse. A newly added
        // file still needs its first reveal when indexing finishes.
        let hidden = same_root
            && data.selected.as_deref().is_some_and(|path| {
                data.index_of(path)
                    .is_some_and(|i| data.visible.binary_search(&i).is_err())
            });
        if !same_root {
            data.closed.clear();
        }
        let focused = self
            .table
            .has_focus()
            .then(|| data.current().map(|item| item.path.clone()))
            .flatten();
        data.cursor = 0;
        data.slots = tree.slots;
        let exact = if tree.items.len() <= 512 {
            tree.items.len()
        } else {
            1
        };
        for (n, item) in tree.items.iter_mut().take(exact).enumerate() {
            match n {
                0 => d::set_font(Font::HelveticaBold, 13),
                1 => d::set_font(Font::Helvetica, 13),
                _ => {}
            }
            item.width = d::width(&item.label).ceil() as i32 + item.inset();
        }
        let old = std::mem::replace(&mut data.items, Arc::new(tree.items));
        if old.len() > 4096 {
            std::thread::spawn(move || drop(old));
        }
        data.update();
        let created = self.name.reveal.take();
        let excluded = created
            .as_ref()
            .is_some_and(|path| data.index_of(path).is_none());
        let target = if let Some(path) = created.as_deref() {
            data.reveal_path(path)
        } else if let Some(row) = focused.as_deref().and_then(|path| data.row_for(path)) {
            data.cursor = row;
            Some(row)
        } else if data.follow && !hidden {
            data.reveal()
        } else {
            None
        };
        update_hint(&mut self.actions[0], 0, &data);
        update_hint(&mut self.actions[1], 1, &data);
        sync_table(&mut self.table, &data, target);
        place_rails(&self.table, &mut self.rails);
        drop(data);
        self.edit_filter();
        if let Some(key) = deferred
            && self.filter.field.has_focus()
        {
            self.filter_event(key);
        }
        created.filter(|_| excluded)
    }

    pub(super) fn qa_toggle_controls(&mut self) -> bool {
        if self.entries.borrow().items.len() < 2 {
            return false;
        }
        let count = self.entries.borrow().visible.len();
        self.actions[0].do_callback();
        if self.entries.borrow().visible.len() >= count || !self.entries.borrow().expandable() {
            return false;
        }
        self.actions[0].do_callback();
        if self.entries.borrow().visible.len() != count {
            return false;
        }
        self.actions[1].do_callback();
        if self.entries.borrow().follow {
            return false;
        }
        self.actions[1].do_callback();
        let data = self.entries.borrow();
        data.follow
            && data
                .visible
                .iter()
                .any(|&i| Some(&data.items[i].path) == data.selected.as_ref())
    }

    pub(super) fn qa_scroll_long_path(&mut self) -> bool {
        if !self
            .rails
            .iter()
            .all(|rail| rail.visible() && rail.w() > 0 && rail.h() > 0)
        {
            return false;
        }
        let mut vertical = self.table.scrollbar();
        vertical.set_value(vertical.maximum());
        vertical.do_callback();
        if vertical.value() <= 0. {
            return false;
        }
        self.table.set_row_position(0);
        let mut bar = self.table.hscrollbar();

        if !bar.visible() || bar.maximum() <= bar.minimum() {
            return false;
        }
        bar.set_value(bar.maximum());
        bar.do_callback();
        let moved = bar.value() > bar.minimum();
        self.rails[0].redraw();
        moved
    }

    pub fn select(&mut self, path: Option<&Path>) {
        let mut data = self.entries.borrow_mut();
        if data.selected.as_deref() == path {
            return;
        }
        data.selected = path.map(Path::to_owned);
        data.highlight = Default::default();
        if self.visible && data.highlight.start(true) {
            self.clock.schedule()
        } else {
            data.highlight.fraction = 1.
        }
        let target = if data.follow { data.reveal() } else { None };
        update_hint(&mut self.actions[0], 0, &data);
        update_hint(&mut self.actions[1], 1, &data);
        sync_table(&mut self.table, &data, target);
        place_rails(&self.table, &mut self.rails);
    }

    pub fn toggle(&mut self, open: bool, animate: bool) -> bool {
        if self.visible == open {
            return false;
        }
        self.visible = open;
        if !open {
            self.filter.focus_on_open = false;
            self.filter.after = None;
        }
        self.align_on_open = open;
        if !animate {
            // On the first paint the file tree and text share one settled
            // layout. Sliding from an unseen frame shifts every line of code.
            self.slide.settle(open);
        } else if self.slide.start(open) {
            self.clock.schedule();
        }
        true
    }

    pub(super) fn request_frame(&self) {
        self.clock.schedule()
    }

    pub fn advance(&mut self, window: i32) -> bool {
        self.clock.queued.set(false);
        let mut tree = self.entries.borrow_mut();
        let prior = (tree.highlight.fraction, tree.rows.fraction);
        let running = tree.highlight.advance() | tree.rows.advance();
        if prior != (tree.highlight.fraction, tree.rows.fraction) {
            redraw_tree(&mut self.table, &mut self.rails);
        }
        drop(tree);
        let old = self.inset(window);
        if self.slide.advance() || running {
            self.clock.schedule();
        }
        old != self.inset(window)
    }

    pub(super) fn update_shortcuts(&mut self, profile: Profile) {
        self.filter.shortcut(profile);

        name_icon_button(
            &mut self.actions[3],
            "Hide sidebar",
            &Action::ToggleProject.tooltip("Hide sidebar", profile),
        );
    }

    pub fn inset(&self, width: i32) -> i32 {
        // Preserve the open state and preferred width when unsnapping.
        if width < 774 {
            return 0;
        }
        // Keep the filter attached to the window from the first animation
        // frame so immediately typed keys cannot reach the document.
        ((self.width.limit(width) as f32 * self.slide.fraction).round() as i32)
            .max(i32::from(self.visible))
    }

    pub fn place(&mut self, header: i32, w: i32, h: i32, window_width: i32, p: Palette) {
        let shown = w > 0;
        for widget in [&mut self.heading, &mut self.divider] {
            set_visible(widget, shown);
        }
        set_visible(&mut self.table, shown);
        set_visible(&mut self.folder_menu, shown);
        if !shown {
            for rail in &mut self.rails {
                rail.hide()
            }
        }
        for button in &mut self.actions {
            set_visible(button, shown);
        }
        if !shown {
            self.name.place(0, 0, 180, p, false);
            self.filter.place(0, 0, 0, 180, p, false);
            return;
        }
        let width = self.width.limit(window_width) - width::DIVIDER;
        let w = w - width::DIVIDER;
        let x = w - width;
        self.heading.resize(x, 0, width, header);
        self.folder_menu.resize(x + 4, (header - 24) / 2, 54, 24);
        for (i, button) in self.actions.iter_mut().enumerate() {
            button.resize(w - 113 + i as i32 * 28, (header - 24) / 2, 25, 24);
        }
        self.table.set_color(p.chrome);
        appearance::scrollbars(
            [self.table.scrollbar(), self.table.hscrollbar()],
            p.chrome,
            p,
        );
        for mut rail in [self.table.scrollbar(), self.table.hscrollbar()] {
            rail.set_selection_color(p.muted);
            rail.set_color(Color::color_average(p.line, p.chrome, 0.34));
            rail.set_label_color(p.muted);
        }
        // FLTK clamps the offset once during resize and again when the
        // adaptive indentation changes. Resolve it against the final width.
        let mut bar = self.table.hscrollbar();
        let offset = bar.value();
        let at_end = offset > 0. && offset == bar.maximum();
        let header = header + self.name.place(x, header, width, p, true);
        let bar_height = if h - header >= 100 { 38 } else { 0 };
        self.filter
            .place(x, header + bar_height, header, width, p, bar_height > 0);
        self.table.resize(
            x,
            header + bar_height,
            width,
            (h - header - bar_height).max(1),
        );
        if self.visible && self.filter.focus_on_open && bar_height > 0 {
            self.focus_filter();
        }
        let mut data = self.entries.borrow_mut();
        // The table already has its final size. Only its x position slides.
        // Reveal once on the first frame, before the user can scroll. Later
        // frames and resizes must preserve both offsets and closed folders.
        if std::mem::take(&mut self.align_on_open)
            && data.follow
            && !self.table.has_focus()
            && !self.filter.field.has_focus()
            && self.filter.field.value().is_empty()
        {
            let target = data.reveal();
            update_hint(&mut self.actions[0], 0, &data);
            sync_table(&mut self.table, &data, target);
        } else {
            fit_columns(&mut self.table, &data);
            let end = bar.maximum().max(0.);
            let next = if at_end { end } else { offset.clamp(0., end) };
            if next != bar.value() {
                bar.set_value(next);
                bar.do_callback();
            }
        }
        place_rails(&self.table, &mut self.rails);
        self.divider.resize(w, 0, width::DIVIDER, h);
    }
}

fn update_hint(button: &mut Button, index: usize, data: &Entries) {
    let title = match index {
        0 if data.expandable() => "Expand all folders",
        0 => "Collapse all folders",
        _ if data.follow => "Stop following active file",
        _ => "Reveal and follow active file",
    };
    name_icon_button(button, title, title);
    button.redraw();
}

fn fit_columns(table: &mut Table, data: &Entries) {
    let vertical = data.visible.len() as i32 * 25 > table.h();
    let available = (table.w() - i32::from(vertical) * 13).max(1);
    let width = data.widths.content(table.w()).max(available);
    if table.col_width(0) != width {
        table.set_col_width(0, width)
    }
    for mut bar in [table.hscrollbar(), table.scrollbar()] {
        let next = bar.value().clamp(0., bar.maximum().max(0.));
        if next != bar.value() {
            bar.set_value(next);
            bar.do_callback()
        }
    }
}

fn sync_table(table: &mut Table, data: &Entries, target: Option<usize>) {
    if table.rows() != data.visible.len() as i32 {
        table.set_rows(data.visible.len() as i32);
        table.set_row_height_all(25);
    }
    fit_columns(table, data);
    if let Some(index) = target {
        let span = ((table.h() - 13) / 25).max(1);
        let row = index as i32;
        let top = table.row_position();
        if row < span && top > 0 {
            table.set_row_position(0);
        } else if row < top || row >= top + span {
            table.set_row_position((row - span / 2).max(0));
        }
        let mut bar = table.hscrollbar();
        if bar.value() != 0. {
            bar.set_value(0.);
            bar.do_callback();
        }
    }
    table.redraw();
}

fn place_rails(table: &Table, rails: &mut [Frame; 2]) {
    let (x, y, w, h) = (table.x(), table.y(), table.w(), table.h());
    let v = table.scrollbar();
    let hbar = table.hscrollbar();
    let horizontal = hbar.visible() && hbar.maximum() > 0.;
    let vertical = v.visible() && v.maximum() > 0.;
    rails[0].resize(x, y + h - 13, w - i32::from(vertical) * 13, 13);
    rails[1].resize(x + w - 13, y, 13, h - i32::from(horizontal) * 13);
    set_visible(&mut rails[0], horizontal);
    set_visible(&mut rails[1], vertical);
    for rail in rails {
        rail.redraw()
    }
}

// The table paints its own scrollbars underneath these two sibling frames.
// Include both overlays whenever a partial update redraws the table.
fn redraw_tree(table: &mut Table, rails: &mut [Frame; 2]) {
    table.redraw();
    for rail in rails {
        if rail.visible() {
            rail.redraw();
        }
    }
}

fn scroll_rail(mut rail: Frame, mut peer: Frame, table: &Table, horizontal: bool, colors: &Colors) {
    rail.hide();
    let mut bar = if horizontal {
        table.hscrollbar()
    } else {
        table.scrollbar()
    };
    let palette = colors.clone();
    let source = bar.clone();
    let geometry = move |length: i32| {
        let length = (length - 4).max(1);
        let range = source.maximum().max(1.);
        let size = (length as f32 * source.slider_size()).round() as i32;
        let size = size.clamp(27.min(length), length);
        let track = length - size;
        let start = 2 + (source.value() / range * track as f64).round() as i32;
        (start, size, track)
    };
    let bounds = geometry.clone();
    rail.draw(move |r| {
        let p = palette.get();
        let (x, y, w, h) = (r.x(), r.y(), r.w(), r.h());
        let (start, size, _) = bounds(if horizontal { w } else { h });
        d::set_draw_color(Color::color_average(p.line, p.chrome, 0.36));
        d::draw_rectf(x, y, w, h);
        d::set_draw_color(Color::color_average(
            p.muted,
            p.chrome,
            if app::event_inside_widget(r) {
                1.0
            } else {
                0.74
            },
        ));
        if horizontal {
            d::draw_rounded_rectf(x + start, y + 3, size, 7, 4)
        } else {
            d::draw_rounded_rectf(x + 3, y + start, 7, size, 4)
        }
    });
    let mut drag = 0;
    let mut list = table.clone();
    let mut rail_wheel = crate::motion::Steps::default();
    rail.handle(move |r, event| {
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(event, Event::Drag | Event::Released) {
            crate::editor::visual_qa::native::use_test_point();
        }
        let cursor = if horizontal {
            app::event_x() - r.x()
        } else {
            app::event_y() - r.y()
        };
        let (start, size, track) = geometry(if horizontal { r.w() } else { r.h() });
        let range = bar.maximum().max(0.);
        let value = match event {
            Event::Enter | Event::Leave => {
                r.redraw();
                return true;
            }
            Event::Push | Event::Drag if track > 0 => {
                if event == Event::Push {
                    drag = if (start..start + size).contains(&cursor) {
                        cursor - start
                    } else {
                        size / 2
                    };
                }
                f64::from(cursor - 2 - drag) * range / f64::from(track)
            }
            Event::MouseWheel => {
                bar.value()
                    + f64::from(rail_wheel.advance(
                        crate::motion::precise_scroll_points().map_or_else(
                            || 25. * f64::from(app::event_dy_value() + app::event_dx_value()),
                            |(x, y)| x + y,
                        ),
                        1,
                    ))
            }
            Event::Released => return true,
            _ => return false,
        };
        let value = value.clamp(0., range);
        if value == bar.value() {
            return true;
        }
        bar.set_value(value);
        bar.do_callback();
        list.redraw();
        r.redraw();
        if peer.visible() {
            peer.redraw();
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{Entry, Index};

    #[test]
    fn tree_cursor_moves_only_among_visible_rows_and_leaves_active_file_untouched() {
        let root = Path::new("app");
        let index = Index {
            files: ["a/b/c.txt", "a/b/e.txt", "d.rs"]
                .map(|name| Entry::new(root.join(name), Some(root)))
                .into(),
            limited: false,
        };
        let tree = ProjectTree::prepare(root, &index, &[7.; 128], || true).unwrap();
        let active = root.join("a/b/c.txt");
        let mut data = Entries {
            selected: Some(active.clone()),
            slots: tree.slots,
            items: Arc::new(tree.items),
            ..Entries::default()
        };
        assert_eq!(data.navigate(Key::End, false, 2), None);
        data.update();
        data.reveal().unwrap();
        for (key, expected) in [
            (Key::Left, "b"),
            (Key::Right, "c.txt"),
            (Key::PageDown, "d.rs"),
            (Key::Down, "d.rs"),
            (Key::PageUp, "c.txt"),
            (Key::Home, "app"),
            (Key::Up, "app"),
            (Key::End, "d.rs"),
            (Key::Left, "app"),
        ] {
            assert_eq!(data.navigate(key, false, 2), Some(Navigation::Move));
            assert_eq!(data.current().unwrap().label, expected);
        }
        data.fold_all(true);
        assert_eq!(
            data.navigate(Key::Right, false, 1),
            Some(Navigation::Activate)
        );
        assert_eq!(data.navigate(Key::Down, false, 1), Some(Navigation::Move));
        assert_eq!(data.cursor, 0);
        assert_eq!(data.row_for(&active), None);
        assert_eq!(data.selected.as_ref(), Some(&active));
        assert_eq!(data.navigate(Key::F10, false, 1), None);
        assert_eq!(data.navigate(Key::F10, true, 1), Some(Navigation::Menu));
        assert_eq!(data.navigate(Key::Menu, false, 1), Some(Navigation::Menu));
    }

    #[test]
    fn navigator_reveals_ancestors_and_preserves_unrelated_folds() {
        let root = Path::new("app");
        let index = Index {
            files: [
                "z.md",
                "c/test.rs",
                "b/a.rs",
                "b/child/नमस्ते.rs",
                "b/child/z.rs",
            ]
            .into_iter()
            .map(|path| Entry::new(root.join(path), Some(root)))
            .collect(),
            limited: false,
        };
        let letters = [7.; 128];
        let make = |current| ProjectTree::prepare(root, &index, &letters, move || current);
        assert!(make(false).is_none());
        let tree = make(true).unwrap();
        let mut data = Entries {
            items: Arc::new(tree.items),
            slots: tree.slots,
            ..Entries::default()
        };
        data.fold_all(true);
        assert_eq!(data.visible.len(), 1);
        data.selected = Some(root.join("missing"));
        assert_eq!(data.reveal(), None);
        assert_eq!(data.visible.len(), 1);
        data.selected = Some(root.join("b/child/नमस्ते.rs"));
        let row = data.reveal().unwrap();
        assert_eq!(data.items[data.visible[row]].label, "नमस्ते.rs");
        assert!(data.items[data.visible[row]].width > 100);
        assert!(data.expandable());
        assert!(data.closed.contains(&root.join("c")));
        data.fold_all(false);
        assert!(!data.expandable());
        assert_eq!(data.visible.len(), 9);
        assert_eq!(data.items.last().unwrap().label, "z.md");
    }
}
