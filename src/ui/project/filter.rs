//! Filter the in-memory navigator, keeping matching files in their real folders.
//! One worker at a time. Rapid edits replace the pending search, not the index.
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod checks;
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

pub(crate) enum FilterEvent {
    Edited,
    Blur,
    Clear,
    Open,
    Browse,
    Finished(u64, Option<Box<Matches>>),
}

#[derive(Default)]
pub(crate) struct Matches {
    rows: Vec<usize>,
    widths: labels::Widths,
    files: usize,
    first: Option<usize>,
}

fn search(items: &[Item], query: &str, current: impl Fn() -> bool) -> Option<Box<Matches>> {
    let query = query.replace('\\', "/").to_lowercase();
    let words: Vec<_> = query.split_whitespace().collect();
    let mut result = Box::<Matches>::default();
    let mut parents = Vec::new();
    let mut path = String::new();
    // Build the lower-case workspace-relative path once per component.
    // Matching a directory includes its files without duplicating the parent.
    for (i, item) in items.iter().enumerate() {
        if i % 128 == 0 && !current() {
            return None;
        }
        parents.truncate(item.depth as usize);
        path.truncate(parents.last().map_or(0, |&(_, end): &(usize, usize)| end));
        if item.depth > 0 {
            if !path.is_empty() {
                path.push('/');
            }
            if item.label.is_ascii() {
                let start = path.len();
                path.push_str(&item.label);
                path[start..].make_ascii_lowercase();
            } else {
                path.push_str(&item.label.to_lowercase());
            }
        }
        if item.folder {
            parents.push((i, path.len()));
        } else if words.iter().all(|part| path.contains(part)) {
            for &(parent, _) in &parents {
                if result.rows.last().is_none_or(|&prev| parent > prev) {
                    result.rows.push(parent);
                    result.widths.include(&items[parent]);
                }
            }
            result.files += 1;
            result.first.get_or_insert(result.rows.len());
            result.rows.push(i);
            result.widths.include(item);
        }
    }
    current().then_some(result)
}

struct Before {
    closed: HashSet<PathBuf>,
    visible: Vec<usize>,
    widths: labels::Widths,
    visible_folds: usize,
    cursor: usize,
    selected: Option<PathBuf>,
    scroll: [f64; 2],
}

impl Before {
    fn save(data: &mut Entries, table: &Table) -> Self {
        Self {
            closed: std::mem::take(&mut data.closed),
            visible: std::mem::take(&mut data.visible),
            widths: std::mem::take(&mut data.widths),
            visible_folds: data.visible_folds,
            cursor: data.cursor,
            selected: data.selected.clone(),
            scroll: [table.scrollbar().value(), table.hscrollbar().value()],
        }
    }

    fn restore(self, data: &mut Entries, table: &mut Table) {
        data.closed = self.closed;
        data.visible = self.visible;
        data.widths = self.widths;
        data.visible_folds = self.visible_folds;
        data.cursor = self.cursor;
        data.moving = 0..0;
        data.subset = None;
        let target = if data.follow && data.selected != self.selected {
            data.reveal()
        } else {
            None
        };
        sync_table(table, data, target);
        if target.is_none() {
            for (mut bar, position) in [table.scrollbar(), table.hscrollbar()]
                .into_iter()
                .zip(self.scroll)
            {
                let next = position.clamp(0., bar.maximum().max(0.));
                if next != bar.value() {
                    bar.set_value(next);
                    bar.do_callback();
                }
            }
        }
    }
}

pub(super) struct Filter {
    pub(super) field: Input,
    bar: Frame,
    clear: Button,
    empty: Frame,
    query: String,
    generation: Arc<AtomicU64>,
    running: bool,
    before: Option<Before>,
    pub(super) after: Option<FilterEvent>,
    count: Rc<Cell<Option<usize>>>,
    pub(super) focus_on_open: bool,
}

impl Drop for Filter {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }
}

impl Filter {
    pub(super) fn new(sender: Sender<Message>, colors: &Colors, mut table: Table) -> Self {
        let mut bar = Frame::new(0, 0, 0, 0, None);
        let mut field = input();
        let mut clear = appearance::button("", Some(Control::Close), ButtonLook::Quiet, colors);
        name_icon_button(&mut clear, "Clear file filter", "Clear file filter");
        clear.set_callback(move |_| sender.send(Message::ProjectFilter(FilterEvent::Clear)));
        field.set_text_size(13);
        field.set_maximum_size(256);
        field.set_trigger(CallbackTrigger::Changed);
        field.set_callback(move |_| sender.send(Message::ProjectFilter(FilterEvent::Edited)));
        input_hint(&mut field, "Filter files", false, colors);
        let palette = colors.clone();
        let mut bg = bar.clone();
        field.handle(move |field, event| {
            if event == Event::Unfocus {
                sender.send(Message::ProjectFilter(FilterEvent::Blur));
            }
            if matches!(event, Event::Focus | Event::Unfocus) {
                bg.redraw();
                field.redraw();
                table.redraw();
            }
            if event == Event::KeyDown {
                let action = match app::event_key() {
                    Key::Escape if field.value().is_empty() => Some(Message::FocusContent),
                    Key::Escape => Some(Message::ProjectFilter(FilterEvent::Clear)),
                    Key::Enter | Key::KPEnter => Some(Message::ProjectFilter(FilterEvent::Open)),
                    Key::Down => Some(Message::ProjectFilter(FilterEvent::Browse)),
                    _ => None,
                };
                if let Some(msg) = action {
                    sender.send(msg);
                    return true;
                }
            }
            popup::field(field, event, &palette)
        });
        let palette = colors.clone();
        let input = field.clone();
        let count = Rc::new(Cell::new(None::<usize>));
        let displayed = count.clone();
        bar.draw(move |bar| {
            let p = palette.get();
            let (x, y, w, h) = (bar.x(), bar.y(), bar.w(), bar.h());
            d::set_draw_color(p.chrome);
            d::draw_rectf(x, y, w, h);
            d::set_draw_color(p.line);
            d::draw_line(x, y, x + w - 1, y);
            d::set_draw_color(p.paper);
            appearance::fill_rounded(x + 7, y + 6, w - 14, 26, 6);
            d::set_draw_color(if input.has_focus() { p.accent } else { p.line });
            d::draw_rounded_rect(x + 7, y + 6, w - 14, 26, 6);
            Control::Search.draw((x + 21, y + 19), Size::Compact, p.theme, p.muted, false);
            if let Some(n) = displayed.get() {
                d::set_draw_color(p.muted);
                d::set_font(Font::Helvetica, 11);
                d::draw_text2(
                    &n.to_string(),
                    x + w - 81,
                    y + 7,
                    46,
                    24,
                    Align::Inside | Align::Right,
                );
            }
        });
        let mut target = field.clone();
        bar.handle(move |_, event| {
            if event == Event::Push {
                let _ = target.take_focus();
                return true;
            }
            false
        });
        let mut empty = Frame::new(0, 0, 0, 0, None);
        empty.set_label("No matching files");
        empty.set_label_size(13);
        empty.hide();
        field.hide();
        bar.hide();
        clear.hide();
        Self {
            field,
            bar,
            clear,
            empty,
            count,
            query: String::new(),
            generation: Arc::default(),
            running: false,
            before: None,
            after: None,
            focus_on_open: false,
        }
    }

    pub(super) fn shortcut(&mut self, profile: Profile) {
        self.field
            .set_tooltip(&Action::FilterFiles.tooltip("Filter files by name or path", profile));
    }

    pub(super) fn place(&mut self, x: i32, top: i32, y: i32, width: i32, p: Palette, shown: bool) {
        self.empty.resize(x, top + 12, width, 24);
        apply_input_theme(&mut self.field, p);
        self.empty.set_label_color(p.muted);
        self.bar.resize(x, y, width, 38);
        set_visible(&mut self.bar, shown);
        set_visible(&mut self.field, shown);
        self.position();
    }

    fn position(&mut self) {
        let (x, y, w) = (self.bar.x(), self.bar.y(), self.bar.w());
        let count = self.count.get();
        let clear = !self.field.value().is_empty();
        let padding = if clear { 34 } else { 12 };
        let number = count.map_or(0, |n| 9 + 7 * n.to_string().len() as i32);
        self.field
            .resize(x + 31, y + 9, (w - 31 - padding - number).max(1), 20);
        self.clear.resize(x + w - 31, y + 9, 20, 20);
        set_visible(&mut self.clear, self.bar.visible() && clear);
        set_visible(&mut self.empty, self.bar.visible() && count == Some(0));
        self.bar.redraw();
        self.field.redraw();
        self.clear.redraw();
    }

    fn invalidate(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.after = None;
        self.count.set(None);
    }

    pub(super) fn before_load(
        &mut self,
        data: &mut Entries,
        same_root: bool,
    ) -> Option<FilterEvent> {
        // A user can type and press Return before the first index arrives.
        let deferred = self.after.take().filter(|_| {
            (same_root || data.items.is_empty()) && self.query == self.field.value().trim()
        });
        self.invalidate();
        if let Some(saved) = self.before.take() {
            data.closed = saved.closed;
            data.visible = saved.visible;
            data.subset = None;
            data.cursor = saved.cursor;
        }
        if !same_root && !data.items.is_empty() {
            self.field.set_value("");
        }
        self.query.clear();
        deferred
    }
}

impl Project {
    pub(in crate::ui) fn filter_input(&self) -> Input {
        self.filter.field.clone()
    }
    pub(in crate::ui) fn focus_filter(&mut self) {
        if !self.filter.field.visible() {
            self.filter.focus_on_open = true;
            return;
        }
        self.filter.focus_on_open = false;
        let input = &mut self.filter.field;
        let _ = input.take_focus();
        let _ = input.set_position(input.value().len() as i32);
        let _ = input.set_mark(0);
        input.redraw();
    }

    pub(in crate::ui) fn filter_event(&mut self, event: FilterEvent) {
        use FilterEvent::*;
        match event {
            Edited => self.edit_filter(),
            Blur => self.filter.after = None,
            Clear => {
                self.filter.field.set_value("");
                self.edit_filter();
                if self.visible {
                    self.focus_filter();
                }
            }
            Finished(ticket, matches) => {
                self.filter.running = false;
                if self.filter.generation.load(Ordering::Relaxed) != ticket {
                    if !self.filter.query.is_empty() {
                        self.run_filter();
                    }
                } else if let Some(result) = matches {
                    self.show_filtered(*result);
                }
            }
            Open | Browse => {
                if !self.visible || !self.filter.field.has_focus() {
                    return;
                }
                self.edit_filter();
                if self.entries.borrow().pending {
                    self.filter.after = Some(event);
                } else {
                    self.finish_filter_key(event);
                }
            }
        }
    }

    pub(super) fn edit_filter(&mut self) {
        let text = self.filter.field.value();
        let query = text.trim();
        if self.filter.query == query {
            self.filter.position();
            return;
        }
        self.filter.invalidate();
        self.filter.query = query.to_owned();
        if query.is_empty() {
            let mut data = self.entries.borrow_mut();
            data.pending = false;
            if let Some(saved) = self.filter.before.take() {
                saved.restore(&mut data, &mut self.table);
                update_hint(&mut self.actions[0], 0, &data);
                place_rails(&self.table, &mut self.rails);
            }
            drop(data);
            self.filter.position();
        } else {
            self.entries.borrow_mut().pending = true;
            if !self.filter.running {
                self.run_filter();
            }
        }
    }

    fn run_filter(&mut self) {
        let items = self.entries.borrow().items.clone();
        if items.is_empty() {
            // The workspace worker has not returned the first index yet.
            self.filter.position();
            return;
        }
        if items.len() <= 512 {
            if let Some(result) = search(&items, &self.filter.query, || true) {
                self.show_filtered(*result);
            }
            return;
        }
        self.filter.running = true;
        self.filter.position();
        let generation = self.filter.generation.clone();
        let ticket = generation.load(Ordering::Relaxed);
        let query = self.filter.query.clone();
        let sender = self.clock.sender;
        std::thread::spawn(move || {
            let found = search(&items, &query, || {
                generation.load(Ordering::Relaxed) == ticket
            });
            sender.send(Message::ProjectFilter(FilterEvent::Finished(ticket, found)));
        });
    }

    fn show_filtered(&mut self, result: Matches) {
        if self.filter.query != self.filter.field.value().trim() {
            self.edit_filter();
            return;
        }
        let mut data = self.entries.borrow_mut();
        self.filter
            .before
            .get_or_insert_with(|| Before::save(&mut data, &self.table));
        data.closed.clear();
        data.visible_folds = 0;
        data.pending = false;
        data.visible = result.rows.clone();
        data.widths = result.widths;
        data.subset = Some(result.rows);
        data.cursor = result.first.unwrap_or(0);
        data.moving = 0..0;
        sync_table(&mut self.table, &data, Some(0));
        data.scroll_to_cursor(&mut self.table, true);
        update_hint(&mut self.actions[0], 0, &data);
        place_rails(&self.table, &mut self.rails);
        drop(data);
        self.filter.count.set(Some(result.files));
        self.filter.position();
        if let Some(event) = self.filter.after.take()
            && self.filter.field.has_focus()
            && self.visible
        {
            self.finish_filter_key(event);
        }
    }

    fn finish_filter_key(&mut self, event: FilterEvent) {
        let data = self.entries.borrow();
        let Some(item) = data.current() else {
            return;
        };
        if matches!(event, FilterEvent::Open) && !item.folder {
            self.clock.sender.send(Message::OpenPath(item.path.clone()));
        } else {
            drop(data);
            appearance::reveal_focus();
            let _ = self.table.take_focus();
            self.table.redraw();
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub(in crate::ui) fn focused_filter(&self) -> Option<(&Input, String)> {
        let input = &self.filter.field;
        if !self.visible || !input.has_focus() || !crate::editor::focus::in_focus_order(input) {
            return None;
        }
        let mut label = "Filter files by name or path".to_owned();
        if let Some(n) = self.filter.count.get() {
            label.push_str(&format!(", {n} matching files"));
            if let Some(item) = self.entries.borrow().current() {
                label.push_str(&format!(", {}", item.label));
            }
        }
        Some((input, label))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{Entry, Index};
    fn sample(names: &[&str]) -> Vec<Item> {
        let root = Path::new("work");
        let index = Index {
            files: names
                .iter()
                .map(|s| Entry::new(root.join(s), Some(root)))
                .collect(),
            limited: false,
        };
        ProjectTree::prepare(root, &index, &[7.; 128], || true)
            .unwrap()
            .items
    }
    #[test]
    fn matching_uses_workspace_relative_terms_without_duplicate_folders() {
        let items = sample(&[
            "lib/util/Rate.java",
            "lib/util/TEST.java",
            "lib/Rate.sql",
            "top/Rate.java",
            "lib/नाम.json",
        ]);
        let files = |query: &str| {
            let view = search(&items, query, || true).unwrap();
            assert!(view.rows.windows(2).all(|w| w[0] < w[1]));
            assert_eq!(
                view.files,
                view.rows.iter().filter(|&&i| !items[i].folder).count()
            );
            assert_eq!(view.first, view.rows.iter().position(|&i| !items[i].folder));
            view.rows
                .iter()
                .map(|&i| items[i].label.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            files("jaVa  lib"),
            ["work", "lib", "util", "Rate.java", "TEST.java"]
        );
        assert_eq!(files("LIB\\utIl/tes"), ["work", "lib", "util", "TEST.java"]);
        assert_eq!(files("  नाम  "), ["work", "lib", "नाम.json"]);
        assert_eq!(
            files("rate"),
            [
                "work",
                "lib",
                "util",
                "Rate.java",
                "Rate.sql",
                "top",
                "Rate.java"
            ]
        );
        assert!(files("work").is_empty());
        assert!(files("top lib").is_empty());
    }

    #[test]
    fn expanding_a_filtered_subtree_does_not_reintroduce_other_files() {
        let items = sample(&[
            "a/nested/rate.sql",
            "a/nested/tax.txt",
            "b/rate.sql",
            "c/other.log",
        ]);
        let view = search(&items, ".sql", || true).unwrap();
        let mut data = Entries {
            items: Arc::new(items),
            subset: Some(view.rows.clone()),
            ..Default::default()
        };
        data.update();
        assert_eq!(data.visible, view.rows);
        data.closed.insert("work/a".into());
        data.update();
        assert_eq!(
            data.visible
                .iter()
                .map(|&i| data.items[i].label.as_str())
                .collect::<Vec<_>>(),
            ["work", "a", "b", "rate.sql"]
        );
        data.fold_all(true);
        assert!(!data.closed.contains(Path::new("work/c")));
        assert_eq!(data.visible, [0]);
        data.fold_all(false);
        assert_eq!(data.visible, view.rows);
    }

    #[test]
    fn large_filter_can_be_cancelled_and_reaches_the_final_file() {
        let root = Path::new("workspace");
        let files = (0..100_000)
            .map(|i| {
                Entry::new(
                    root.join(format!("src/{:03}/cost_{i:05}.csv", i / 100)),
                    Some(root),
                )
            })
            .collect();
        let tree = ProjectTree::prepare(
            root,
            &Index {
                files,
                limited: false,
            },
            &[7.; 128],
            || true,
        )
        .unwrap();
        let n = Cell::new(0);
        assert!(
            search(&tree.items, ".csv", || {
                n.set(n.get() + 1);
                n.get() < 4
            })
            .is_none()
        );
        assert_eq!(n.get(), 4);
        let start = std::time::Instant::now();
        let view = search(&tree.items, "src/999 cost_99999", || true).unwrap();
        eprintln!(
            "100k sidebar filter on worker data in {:?}",
            start.elapsed()
        );
        assert_eq!(view.files, 1);
        assert_eq!(view.rows.last(), Some(&(tree.items.len() - 1)));
    }
}
