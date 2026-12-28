//! A single row for menus, tabs and tools. All menu paths share the
//! application command list and get fresh shortcut hints when opened.
use super::*;
use popup::{Anchor, Item};

#[cfg(target_os = "macos")]
use crate::actions::menu::layout::{DIVIDERS, ITEMS};
#[cfg(not(target_os = "macos"))]
use crate::actions::menu_layout::{DIVIDERS, ITEMS};

const HEADINGS: [(&str, i32); 4] = [("File", 42), ("Edit", 44), ("View", 50), ("Help", 50)];
const MORE: &[(&str, Action)] = &[
    ("New Tab", Action::New),
    ("Open File…", Action::Open),
    ("Save", Action::Save),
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
}

fn entries(path: &str, profile: Profile) -> Vec<(Item, Entry)> {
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
                Item::command(name, action_icon(action)).with_shortcut("›"),
                Entry::Group(item_path.clone()),
            )
        };
        if DIVIDERS.contains(&previous.as_str()) {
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
            rows.push((
                Item::option(name.to_owned()).with_shortcut("›"),
                Entry::Group(name.to_owned()),
            ));
        }
    }
    rows
}

fn open(path: &str, anchor: Anchor, colors: &Colors, sender: Sender<Message>, profile: Profile) {
    let (items, actions): (Vec<_>, Vec<_>) = entries(path, profile).into_iter().unzip();
    let palette = colors.clone();
    popup::show_focused(
        anchor,
        items,
        None,
        Some(0),
        colors,
        move |pick| match actions.get(pick) {
            Some(Entry::Command(action)) => sender.send(Message::Do(*action)),
            Some(Entry::Group(next)) => open(next, anchor, &palette, sender, profile),
            None => {}
        },
    );
}

pub(super) struct Menus {
    headings: Vec<Button>,
    more: Button,
}

impl Menus {
    pub fn new(colors: &Colors, sender: Sender<Message>, profile: Rc<Cell<Profile>>) -> Self {
        let create = |label: &'static str| {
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
                if let Some(w) = b.window() {
                    open(
                        label,
                        Anchor::Control(w.x_root() + b.x(), w.y_root() + b.y(), b.w(), b.h()),
                        &palette,
                        sender,
                        profile.get(),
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
        for (b, (_, w)) in self.headings.iter_mut().zip(HEADINGS) {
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
    let file = entries("File", profile);
    for action in [
        Action::Open,
        Action::OpenRecent,
        Action::Save,
        Action::SaveAs,
        Action::Print,
        Action::ExportPdf,
    ] {
        assert!(
            file.iter()
                .any(|(_, item)| matches!(item, Entry::Command(a) if *a == action))
        );
    }
    for (root, _) in HEADINGS {
        for (_, item) in entries(root, profile) {
            if let Entry::Group(sub) = item {
                assert!(!entries(&sub, profile).is_empty());
            }
        }
    }
}
