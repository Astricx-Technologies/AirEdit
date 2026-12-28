//! A single row for menus, tabs and tools. All menu paths share the
//! application command list and get fresh shortcut hints when opened.
use super::*;
use popup::{Anchor, Item};

#[cfg(target_os = "macos")]
use crate::actions::menu::layout::{DIVIDERS, ITEMS};
#[cfg(not(target_os = "macos"))]
use crate::actions::menu_layout::{DIVIDERS, ITEMS};

const HEADINGS: [(&str, i32); 6] = [
    ("File", 42),
    ("Edit", 44),
    ("Find", 63),
    ("View", 50),
    ("Tools", 53),
    ("Help", 50),
];

fn promoted(path: &str) -> bool {
    matches!(path, "Find" | "Tools")
}
fn title(path: &str) -> &str {
    if path == "Find" { "Search" } else { path }
}
const MORE: &[(&str, Action)] = &[
    ("New Tab", Action::New),
    ("Open File…", Action::Open),
    ("Save", Action::Save),
    ("Save All", Action::SaveAll),
    ("Quick Open", Action::QuickOpen),
    ("Command Palette", Action::Commands),
    ("Change Encoding…", Action::SelectEncoding),
    ("Line Endings…", Action::SelectLineEnding),
    ("Indentation…", Action::SelectIndentation),
    ("Settings", Action::Settings),
];

#[derive(Clone)]
enum Entry {
    Command(Action),
    Group(String),
    Parent(String),
}

fn entries(path: &str, profile: Profile, wide: bool) -> Vec<(Item, Entry)> {
    let command = |label: &str, action: Action| {
        (
            Item::command(label, action_icon(action)).with_shortcut(action.hint(profile)),
            Entry::Command(action),
        )
    };
    if path.is_empty() {
        return MORE
            .iter()
            .map(|&(name, action)| command(name, action))
            .collect();
    }
    let prefix = format!("{path}/");
    let mut rows = Vec::new();
    if !HEADINGS
        .iter()
        .any(|&(root, _)| root == path && (wide || !promoted(root)))
    {
        let parent = path.rsplit_once('/').map_or("Edit", |(p, _)| p);
        let label = title(parent.rsplit('/').next().unwrap_or(parent));
        rows.push((
            Item::back(&format!("Back to {label}")),
            Entry::Parent(parent.to_owned()),
        ));
    }
    let mut previous = String::new();
    for &(full, action) in ITEMS {
        let Some(child) = full.strip_prefix(&prefix) else {
            continue;
        };
        let name = child.split('/').next().unwrap();
        let item_path = format!("{prefix}{name}");
        if previous == item_path {
            continue;
        }
        let (mut item, entry) = if child == name {
            command(name, action)
        } else {
            (
                Item::command(name, action_icon(action)).submenu(),
                Entry::Group(item_path.clone()),
            )
        };
        if DIVIDERS.contains(&previous.as_str())
            || matches!(rows.last(), Some((_, Entry::Parent(_))))
        {
            item = item.section();
        }
        rows.push((item, entry));
        previous = item_path;
    }
    if path == "File" {
        rows.push(command("Exit", Action::Quit));
    }
    if path == "Edit" {
        for name in ["Find", "Compare", "Tools", "Language", "Version Control"] {
            if wide && promoted(name) {
                continue;
            }
            let icon = match name {
                "Find" => Control::Search,
                "Compare" => Control::Compare,
                "Tools" => Control::Sliders,
                "Language" => Control::Languages,
                _ => Control::Branch,
            };
            let mut item = Item::command(title(name), icon).submenu();
            if name == if wide { "Compare" } else { "Find" } {
                item = item.section();
            }
            rows.push((item, Entry::Group(name.to_owned())));
        }
    }
    rows
}

fn open(
    path: &str,
    anchor: Anchor,
    colors: &Colors,
    sender: Sender<Message>,
    profile: Profile,
    wide: bool,
    returning_from: Option<&str>,
) {
    let (items, actions): (Vec<_>, Vec<_>) = entries(path, profile, wide).into_iter().unzip();
    let palette = colors.clone();
    let initial = returning_from
        .and_then(|child| {
            actions
                .iter()
                .position(|entry| matches!(entry, Entry::Group(group) if group == child))
        })
        .or_else(|| {
            actions
                .iter()
                .position(|entry| !matches!(entry, Entry::Parent(_)))
        });
    let current = path.to_owned();
    popup::show_focused(anchor, items, None, initial, colors, move |pick| match pick
        .and_then(|index| actions.get(index))
    {
        Some(Entry::Command(action)) => sender.send(Message::Do(*action)),
        Some(Entry::Group(next)) => open(next, anchor, &palette, sender, profile, wide, None),
        Some(Entry::Parent(previous)) => open(
            previous,
            anchor,
            &palette,
            sender,
            profile,
            wide,
            Some(&current),
        ),
        None => {}
    });
}

pub(super) struct Menus {
    wide: Rc<Cell<bool>>,
    headings: Vec<Button>,
    more: Button,
}

impl Menus {
    pub fn new(colors: &Colors, sender: Sender<Message>, profile: Rc<Cell<Profile>>) -> Self {
        let wide = Rc::new(Cell::new(false));
        let create = |path: &'static str| {
            let expanded = wide.clone();
            let label = title(path);
            let mut button = appearance::button(
                label,
                label.is_empty().then_some(Control::Commands),
                ButtonLook::Quiet,
                colors,
            );
            if label.is_empty() {
                name_icon_button(&mut button, "More actions", "More actions");
            } else {
                let access = label.chars().next().unwrap();
                button.set_tooltip(&format!("{label} menu   Alt+{access}"));
                button.set_shortcut(fltk::enums::Shortcut::Alt | access.to_ascii_lowercase());
            }
            let palette = colors.clone();
            let profile = profile.clone();
            button.set_callback(move |b| {
                if let Some(anchor) = Anchor::for_widget(b) {
                    open(
                        path,
                        anchor,
                        &palette,
                        sender,
                        profile.get(),
                        expanded.get(),
                        None,
                    );
                }
            });
            button
        };
        let headings = if cfg!(target_os = "macos") {
            vec![]
        } else {
            HEADINGS.iter().map(|&(name, _)| create(name)).collect()
        };
        Self {
            headings,
            more: create(""),
            wide,
        }
    }

    pub fn place(
        &mut self,
        left: i32,
        right: i32,
        size: i32,
        y: i32,
        show: bool,
        narrow: bool,
    ) -> i32 {
        let mut x = left;
        self.wide.set(!narrow && right - left >= 1040);
        for (b, (path, w)) in self.headings.iter_mut().zip(HEADINGS) {
            if promoted(path) && !self.wide.get() {
                set_visible(b, false);
                continue;
            }
            set_visible(b, show);
            b.resize(x, y, w, size);
            x += w;
        }
        set_visible(&mut self.more, show && narrow);
        self.more.resize(right - size, y, size, size);
        x
    }
}

#[test]
fn menus_keep_document_actions_reachable_and_groups_nonempty() {
    let profile = Profile::Native;
    let file = entries("File", profile, false);
    for action in [
        Action::Open,
        Action::OpenRecent,
        Action::Save,
        Action::SaveAs,
        Action::SaveAll,
        Action::Print,
        Action::ExportPdf,
    ] {
        assert!(
            file.iter()
                .any(|(_, item)| matches!(item, Entry::Command(a) if *a == action))
        );
    }
    for wide in [false, true] {
        let edit = entries("Edit", profile, wide);
        for (root, _) in HEADINGS {
            if promoted(root) {
                assert_eq!(
                    edit.iter()
                        .any(|(_, item)| matches!(item, Entry::Group(name) if name==root)),
                    !wide
                );
                if !wide {
                    continue;
                }
            }
            for (_, item) in entries(root, profile, wide) {
                if let Entry::Group(sub) = item {
                    let group = entries(&sub, profile, wide);
                    assert!(group.len() > 1, "{sub} has no commands");
                    assert!(matches!(&group[0].1, Entry::Parent(name) if name == root));
                }
            }
        }
    }
}
