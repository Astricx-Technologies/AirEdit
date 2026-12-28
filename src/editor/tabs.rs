use super::*;
use crate::actions::TabCommand;
use crate::{
    icons::{Control, FileIcon, PaletteIcon},
    ui::popup::{self, Item},
};

pub(super) fn document_icon(doc: &Document) -> PaletteIcon {
    if doc.private {
        PaletteIcon::Control(Control::Lock)
    } else {
        PaletteIcon::File(FileIcon::for_name(&doc.name))
    }
}

pub(super) const RECENT_LIMIT: usize = 40;

pub(super) fn remember(list: &mut Vec<PathBuf>, path: PathBuf) {
    list.retain(|old| old != &path);
    list.insert(0, path);
    list.truncate(RECENT_LIMIT);
}

// Rank exact filenames first. Folder and filename fragments may appear
// in either order, matching the way people identify duplicate tabs.
pub(super) fn match_score(
    name: &str,
    path: Option<&std::path::Path>,
    query: &str,
) -> Option<usize> {
    if query.is_empty() {
        return Some(0);
    }
    let file = name.to_lowercase();
    if query == file {
        return Some(0);
    }
    if let Some(score) = crate::workspace::fuzzy_score(&file, query) {
        return Some(1 + score);
    }
    let path = path?.to_string_lossy().replace('\\', "/").to_lowercase();
    let query = query.replace('\\', "/");
    // Never join unrelated letters across a long absolute path. A folder
    // qualifier is literal, while a filename may still be abbreviated.
    query.split_whitespace().try_fold(4000, |total, part| {
        path.find(part)
            .or_else(|| crate::workspace::fuzzy_score(&file, part))
            .map(|score| total + score)
    })
}

pub(super) use crate::workspace::labels;

#[test]
fn tab_search_matches_folder_qualifiers_but_not_scattered_path_letters() {
    use std::path::Path;
    let path = Some(Path::new("Montréal/web/src/Orders.java"));
    for query in [
        "orders web",
        "web orders",
        "montréal ordrs",
        r"web\src\orders",
    ] {
        assert!(match_score("Orders.java", path, query).is_some(), "{query}");
    }
    assert!(match_score("Orders.java", None, "orders web").is_none());
    assert!(
        match_score(
            "Other.java",
            Some(Path::new("old/repos/dev/example/resource/src/Other.java")),
            "orders"
        )
        .is_none()
    );
    assert_eq!(match_score("Orders.java", path, "orders.java"), Some(0));
}

#[cfg(test)]
#[test]
fn names_show_distinguishing_parent_without_disclosing_private_paths() {
    use std::path::Path;
    let paths = [
        "a/web/src/lib.rs",
        "b/web/src/lib.rs",
        "a/api/src/lib.rs",
        "secret/src/lib.rs",
        "src/main.rs",
    ];
    let names = labels(paths.iter().map(|p| {
        let path = Path::new(p);
        (
            path.file_name().unwrap().to_str().unwrap(),
            Some(path),
            p.starts_with("secret"),
        )
    }));
    assert_eq!(
        names[0],
        format!("lib.rs · a{}web", std::path::MAIN_SEPARATOR)
    );
    assert_eq!(
        names[1],
        format!("lib.rs · b{}web", std::path::MAIN_SEPARATOR)
    );
    assert_eq!(&names[2..], ["lib.rs · api", "Private · lib.rs", "main.rs"]);
}

impl Editor {
    pub(super) fn tab_index(&self, id: u64) -> Option<usize> {
        self.documents.iter().position(|doc| doc.id == id)
    }
    pub(super) fn remember_file(&mut self, path: &std::path::Path) {
        if self.is_state_path(path) {
            return;
        }
        remember(&mut self.recent_files, path.to_path_buf());
    }

    pub(super) fn tab_menu(&mut self, index: usize) {
        let Some(tab) = self.documents.get(index) else {
            return;
        };
        let id = tab.id;
        let profile = self.ui.profile.get();
        let hint = |action: Action| {
            if index == self.active {
                action.hint(profile)
            } else {
                ""
            }
        };
        let command = |kind| Message::TabCommand(id, kind);
        let mut rows = vec![
            (
                Item::command(
                    if tab.pinned { "Unpin Tab" } else { "Pin Tab" },
                    Control::Pin,
                ),
                command(TabCommand::Pin),
            ),
            (
                Item::command("Close Tab", Control::Close)
                    .section()
                    .with_shortcut(hint(Action::Close)),
                command(TabCommand::Close),
            ),
            (
                Item::command("Close Other Tabs", Control::Close),
                command(TabCommand::CloseOthers),
            ),
            (
                Item::command("Close Tabs to the Right", Control::Right),
                command(TabCommand::CloseRight),
            ),
            (
                Item::command("Restore Recently Closed Tab", Control::Undo)
                    .with_shortcut(Action::ReopenTab.hint(profile)),
                Message::Do(Action::ReopenTab),
            ),
        ];
        if !self.pages.contains_key(&tab.id) && tab.large.is_none() {
            rows.push((
                Item::command("File Inspector", Control::Sliders)
                    .section()
                    .with_shortcut(hint(Action::ToggleInspector)),
                command(TabCommand::Inspector),
            ));
        }
        if let Some(path) = tab.path.as_deref().filter(|_| !tab.private) {
            self.table_action(&mut rows, path);
            self.side_action(&mut rows, path);
            self.compare_actions(&mut rows, path, false);
            rows.push((
                Item::command("Git History", Control::Branch).section(),
                Message::FileHistory(path.to_owned()),
            ));
            rows.push((
                Item::command("Local History…", Control::History)
                    .with_shortcut(hint(Action::LocalHistory)),
                command(TabCommand::History),
            ));
            self.path_actions(&mut rows, path);
            rows.push((
                Item::command("Follow Log File", Control::Play).section(),
                command(TabCommand::Follow),
            ));
            rows.push((
                Item::command("Markdown Preview", Control::Document)
                    .with_shortcut(hint(Action::PreviewMarkdown)),
                command(TabCommand::Markdown),
            ));
        }
        self.show_file_menu(popup::at_pointer(), rows);
    }

    pub(super) fn tab_command(&mut self, id: u64, pick: TabCommand) {
        let Some(index) = self.tab_index(id) else {
            return;
        };
        match pick {
            TabCommand::Inspector => {
                let was_active = self.active == index;
                if !was_active {
                    self.activate(index);
                }
                if self.document().id == id && (was_active || !self.ui.inspector_open()) {
                    self.action(Action::ToggleInspector);
                }
            }
            TabCommand::Pin => self.toggle_pin(index),
            TabCommand::Close => self.close(index),
            TabCommand::CloseOthers => self.close_related(index, false),
            TabCommand::CloseRight => self.close_related(index, true),
            TabCommand::Follow => {
                if let Some(path) = self.documents[index].path.clone() {
                    self.follow_path(path);
                }
            }
            TabCommand::History | TabCommand::Markdown => {
                self.activate(index);
                if self.document().id == id {
                    if matches!(pick, TabCommand::History) {
                        self.local_history(false);
                    } else {
                        self.markdown_preview();
                    }
                }
            }
        }
    }

    pub(super) fn resize_project(&mut self, width: Option<i32>, remember: bool) {
        self.ui.resize_project(width);
        if remember {
            self.schedule_checkpoint();
        }
    }

    pub(super) fn project_folder_menu(&self, path: PathBuf, x: i32, y: i32) {
        use crate::workspace::create::Kind;
        let profile = self.ui.profile.get();
        let mut rows = vec![
            (
                Item::command("New File…", Control::NewFile)
                    .with_shortcut(Action::NewProjectFile.hint(profile)),
                Message::CreateIn(path.clone(), Kind::File),
            ),
            (
                Item::command("New Folder…", Control::OpenFolder)
                    .with_shortcut(Action::NewProjectFolder.hint(profile)),
                Message::CreateIn(path.clone(), Kind::Folder),
            ),
            (
                Item::command("Find in Folder…", Control::SearchFolder).section(),
                Message::SearchFolder(path.clone(), false),
            ),
            (
                Item::command("Replace in Folder…", Control::Replace),
                Message::SearchFolder(path.clone(), true),
            ),
            (
                Item::command("Quick Open Here…", Control::OpenFolder),
                Message::BrowseFolder(path.clone()),
            ),
        ];
        if self.root.as_ref() == Some(&path) {
            rows.push((
                Item::command("Close Folder", Control::Close)
                    .section()
                    .with_shortcut(Action::CloseFolder.hint(profile)),
                Message::Do(Action::CloseFolder),
            ));
        }
        self.path_actions(&mut rows, &path);
        rows.extend([
            (
                Item::command("Refresh Files", Control::Reload).section(),
                Message::RefreshProject,
            ),
            (
                Item::command("Fit Sidebar to Contents", Control::ExpandAll),
                Message::FitProject,
            ),
            (
                Item::command("Reset Sidebar Width", Control::Undo),
                Message::ResetProjectWidth,
            ),
            (
                Item::command("Filter Files in Sidebar", Control::SearchFolder)
                    .with_shortcut(Action::FilterFiles.hint(profile)),
                Message::Do(Action::FilterFiles),
            ),
        ]);
        self.show_file_menu(popup::Anchor::Pointer(x, y), rows);
    }

    pub(super) fn toggle_pin(&mut self, index: usize) {
        let Some(tab) = self.documents.get_mut(index) else {
            return;
        };
        tab.pinned = !tab.pinned;
        let pinned = tab.pinned;
        let count = self.documents.iter().filter(|tab| tab.pinned).count();
        let destination = if pinned { count - 1 } else { count };
        self.move_tab(index, destination);
    }

    pub(super) fn drop_tab(&mut self, id: u64, target: u64, after: bool) {
        let (Some(source), Some(anchor)) = (self.tab_index(id), self.tab_index(target)) else {
            return;
        };
        if source == anchor || self.documents[source].pinned != self.documents[anchor].pinned {
            return;
        }
        let destination = anchor + usize::from(after) - usize::from(source < anchor);
        if destination != source {
            let background = source != self.active;
            let first = self.ui.tab_offset;
            self.reorder_tab(source, destination);
            if background {
                self.ui.reveal_drop(first, destination);
            }
        }
    }

    pub(super) fn reorder_tab(&mut self, source: usize, destination: usize) {
        if let (Some(source_tab), Some(destination_tab)) =
            (self.documents.get(source), self.documents.get(destination))
            && source_tab.pinned == destination_tab.pinned
        {
            self.move_tab(source, destination);
        }
    }

    fn move_tab(&mut self, source: usize, destination: usize) {
        let active = self.document().id;
        if source != destination {
            let tab = self.documents.remove(source);
            self.documents.insert(destination, tab);
            self.active = self
                .documents
                .iter()
                .position(|tab| tab.id == active)
                .expect("active tab");
        }
        self.refresh_tabs();
        self.schedule_checkpoint();
    }

    pub(super) fn close_related(&mut self, index: usize, right_only: bool) {
        if index >= self.documents.len() {
            return;
        }
        let ids = self
            .documents
            .iter()
            .enumerate()
            .filter(|(candidate, tab)| {
                *candidate != index && (!right_only || *candidate > index) && !tab.pinned
            })
            .map(|(_, tab)| tab.id)
            .collect();
        self.close_tabs(ids);
    }

    pub(super) fn reopen_tab(&mut self) {
        if self.documents.len() + self.pending.len() >= documents::MAX_TABS {
            self.ui.notice("Close a tab before restoring another.");
            return;
        }
        let Some(path) = self.recently_closed.first().cloned() else {
            self.ui.notice("No recently closed files.");
            return;
        };
        if path.is_file() {
            self.recently_closed.remove(0);
            self.start_open(path, None);
            self.schedule_checkpoint();
        } else {
            self.recently_closed.remove(0);
            self.ui
                .notice("The recently closed file was moved or deleted.");
            self.schedule_checkpoint();
        }
    }
}
