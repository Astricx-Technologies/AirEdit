use super::*;
mod json_changes;
mod json_tree;
pub(crate) use json_changes::ChangesResult;
mod keys;
pub(crate) use keys::KeyResult;
mod search;
mod spelling;
mod timeline;
use crate::{
    files::{Encoding, LineEnding},
    icons::{Control, FileIcon, PaletteIcon},
    session::Profile,
    ui::{PALETTE_ROWS, Row, Sample},
    workspace::{self, Entry},
};
pub(crate) use json_tree::TreeResult;
use std::path::Path;
use std::sync::atomic::Ordering;
pub(crate) use timeline::TimelineResult;

#[derive(Clone)]
pub(super) enum Choice {
    SavedTheme(String, bool),
    MaskedKey(u64, u64, i32),
    LogLine(u64, u64, i32),
    InspectFile(PathBuf, super::documents::Inspect),
    Scope(crate::folder::scope::Pick, Option<bool>),
    Indent(u64, crate::indent::Indent),
    Layout(super::writing::Layout),
    Spell(String, bool),
    Capture(Option<char>),
    JsonChange(crate::workbench::json_diff::Target),
    JsonField(Arc<json_tree::Field>),
    Branch(u64, u64, Vec<usize>),
    SelectRange(u64, u64, std::ops::Range<i32>),
    Text(Action, usize),
    Paste(crate::paste::Kind, Arc<crate::paste::Input>),
    PasteTree(Arc<crate::paste::Input>, Vec<usize>),
    PasteMenu(Arc<crate::paste::Input>),
    Resolve(u64, crate::merge::Choice),
    Key(u64, u64, crate::workbench::keyed::Suggestion),
    Remap(Action),
    Bind(Action, Option<usize>),
    Macro(usize, Action),
    Binding(usize, Option<u8>),
    Rule(usize, bool),
    Path(PathBuf),
    Folder(PathBuf),
    Hit(crate::universal::Target, i32),
    FindPaged(u64, String),
    Filter(&'static str),
    Tab(u64),
    Action(Action),
    Language(Option<&'static crate::languages::Language>),
    OpenEncoded(Encoding, Option<PathBuf>),
    DefinitionLine(u64, u64, i32),
    Completion(u64, u64, std::ops::Range<i32>, String),
    Group(usize, bool),
    Pair(PathBuf, PathBuf),
    History(Arc<Vec<crate::history::Version>>, usize),
    Timeline(PathBuf),
    CompareTab(u64, bool),
    CompareMarked(PathBuf, bool),
    CompareSaved,
    CompareClipboard,
    CompareBrowse,
    Font(Option<String>, fltk::enums::Font),
}

#[derive(Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Closed,
    Files,
    Recent,
    Search,
    Tabs,
    Commands,
    PendingTree,
    Changes,
    PendingKeys,
    PendingSpelling,
    Timeline,
    Choices,
}

struct QuickQuery {
    index: Arc<Index>,
    folder: Option<PathBuf>,
    recent: Vec<Entry>,
    query: String,
    generation: u64,
}

#[derive(Default)]
pub(super) struct PaletteState {
    mode: Mode,
    generation: Arc<AtomicU64>,
    items: Vec<(String, Choice)>,
    results: Vec<Choice>,
    position: usize,
    quick_running: bool,
    quick_folder: Option<PathBuf>,
    quick_text: String,
    filtered_text: String,
    tree_running: bool,
    changes: Option<json_changes::Browser>,
    keys_running: bool,
    spelling_running: bool,
    timeline: timeline::Picker,
    quick_queue: Option<QuickQuery>,
    search: search::SearchState,
    search_workers: search::Workers,
    waiting: bool,
    enter_when_ready: bool,
    movement: i32,
}

impl Editor {
    pub(super) fn browse_path(&mut self) {
        let doc = self.document();
        let folders = self
            .root
            .as_deref()
            .zip(doc.path.as_deref())
            .filter(|(root, path)| !doc.private && path.starts_with(root))
            .map(|(root, path)| {
                path.ancestors()
                    .skip(1)
                    .take_while(|p| p.starts_with(root))
                    .take(500)
                    .map(|p| {
                        (
                            p.file_name()
                                .unwrap_or(p.as_os_str())
                                .to_string_lossy()
                                .into_owned(),
                            Choice::Folder(p.to_owned()),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if folders.is_empty() {
            self.ui
                .notice("Open a file in the current workspace to browse its path.");
            return;
        }
        if self.ui.find_open() {
            self.dismiss_find();
        }
        self.choices("Browse Current Path", folders);
    }

    pub(super) fn browse_folder(&mut self, folder: PathBuf) {
        if !self
            .root
            .as_deref()
            .is_some_and(|root| folder.starts_with(root))
        {
            self.ui
                .notice("This folder is outside the current workspace.");
            return;
        }
        self.open_picker(Some(folder));
    }

    pub(super) fn open_recent(&mut self) {
        if self.ui.find_open() {
            self.dismiss_find();
        }
        self.palette.mode = Mode::Recent;
        self.ui.show_palette("Open Recent");
        self.refresh_palette(true);
    }

    pub(super) fn quick_open(&mut self) {
        self.open_picker(None);
    }

    fn open_picker(&mut self, folder: Option<PathBuf>) {
        if self.ui.find_open() {
            self.dismiss_find();
        }
        if self.index.files.is_empty() && !self.index_loading && self.root.is_some() {
            self.start_index();
        }
        self.palette.mode = Mode::Files;
        if let Some(dir) = folder.as_deref() {
            let label = self
                .root
                .as_deref()
                .and_then(|root| dir.strip_prefix(root).ok())
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or_else(|| dir.file_name().map(Path::new).unwrap_or(dir));
            self.ui.show_folder_palette(label);
        } else {
            self.ui.show_palette("Open File");
        }
        self.palette.quick_folder = folder;
        self.refresh_palette(true);
    }

    pub(super) fn command_palette(&mut self) {
        self.palette.mode = Mode::Commands;
        self.ui.show_palette("Command Palette");
        self.refresh_palette(true);
    }

    pub(super) fn tab_palette(&mut self) {
        self.palette.mode = Mode::Tabs;
        self.ui.show_palette("Switch Tab");
        self.refresh_palette(true);
    }

    pub(super) fn close_folder(&mut self) {
        if self.folder_state.applying {
            self.ui
                .notice("Wait for the current folder edit to finish.");
            return;
        }
        let Some(root) = self.root.take() else {
            self.ui.notice("No folder is open.");
            return;
        };
        // Invalidate in-flight scans before releasing their backing data.
        // Documents have their own lifetime, including unsaved source tabs.
        self.index_generation.fetch_add(1, Ordering::Relaxed);
        self.index_loading = false;
        let previous = std::mem::take(&mut self.index);
        if !previous.files.is_empty() {
            std::thread::spawn(move || drop(previous));
        }
        self.close_palette();
        self.detach_folder_search(&root);
        self.ui.clear_project();
        self.show_document_status();
        self.focus_content();
        self.schedule_checkpoint();
        self.ui.notice("Folder closed. Open tabs are unchanged.");
    }

    pub(super) fn start_index(&mut self) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let generation = self.index_generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.update_repository(root.clone());
        let live = self.index_generation.clone();
        let sender = self.sender;
        self.index_loading = true;
        self.ui.begin_project_index(&root);
        let previous = std::mem::take(&mut self.index);
        let letters = crate::ui::measure_letters();
        std::thread::spawn(move || {
            // A previous index can own several hundred thousand strings.
            drop(previous);
            let current = || live.load(Ordering::Relaxed) == generation;
            let (index, folders) = workspace::scan(&root, current);
            if let Some(tree) =
                crate::ui::ProjectTree::with_folders(&root, &index, folders, &letters, current)
            {
                sender.send(Message::WorkspaceReady(generation, index, tree));
            }
        });
    }

    pub(super) fn finish_index(
        &mut self,
        generation: u64,
        index: Index,
        tree: crate::ui::ProjectTree,
    ) {
        if self.index_generation.load(Ordering::Relaxed) == generation {
            self.index_loading = false;
            if self.root.is_some() {
                self.ui.index_project(tree);
            }
            self.index = Arc::new(index);
            if self.palette.mode == Mode::Files {
                self.refresh_palette(false);
            }
        }
    }

    fn run_quick_query(&mut self, job: QuickQuery) {
        if self.palette.quick_running {
            self.palette.quick_queue = Some(job);
            return;
        }
        self.palette.quick_running = true;
        let sender = self.sender;
        let token = self.palette.generation.clone();
        std::thread::spawn(move || {
            let entries = workspace::find(
                &job.index,
                &job.recent,
                &job.query,
                job.folder.as_deref(),
                500,
                || token.load(Ordering::Relaxed) == job.generation,
            );
            // A cancelled job also returns its slot to the most recent request.
            sender.send(Message::QuickReady(job.generation, entries));
        });
    }

    pub(super) fn quick_ready(&mut self, id: u64, entries: Vec<Entry>) {
        self.palette.quick_running = false;
        if let Some(next) = self.palette.quick_queue.take() {
            self.run_quick_query(next);
        } else if self.palette.mode == Mode::Files
            && self.palette.generation.load(Ordering::Relaxed) == id
        {
            if self.palette.quick_text == self.ui.palette_input.value() {
                self.set_file_results(entries, false);
            } else {
                self.refresh_palette(true);
            }
        }
    }

    fn set_file_results(&mut self, entries: Vec<Entry>, offer_folder: bool) {
        let mut rows = Vec::with_capacity(entries.len());
        self.palette.results.clear();
        for entry in entries {
            rows.push(Row {
                sample: None,
                shortcut: "",
                icon: Some(PaletteIcon::File(FileIcon::for_name(&entry.name))),
                title: entry.name,
                detail: entry.location,
            });
            self.palette.results.push(Choice::Path(entry.path));
        }
        if offer_folder && rows.len() < PALETTE_ROWS {
            rows.push(Row {
                sample: None,
                shortcut: "",
                title: "Open Folder…".into(),
                detail: String::new(),
                icon: Some(PaletteIcon::Control(Control::OpenFolder)),
            });
            self.palette
                .results
                .push(Choice::Action(Action::OpenFolder));
        }
        let recent = self.palette.mode == Mode::Recent;
        let empty = if recent {
            if self.recent_files.is_empty() {
                "No recent files"
            } else {
                "No matching recent files"
            }
        } else if self.index_loading {
            "Scanning the folder…"
        } else if self.index.limited {
            "No match in the indexed portion of this folder"
        } else {
            "No matches"
        };
        self.palette.waiting = !recent && self.index_loading && rows.is_empty();
        self.palette.position = self.palette.position.min(rows.len().saturating_sub(1));
        self.ui.set_rows(rows, self.palette.position, empty);
        if !self.palette.waiting {
            let movement = std::mem::take(&mut self.palette.movement);
            if movement != 0 {
                self.move_palette(movement);
            }
            if std::mem::take(&mut self.palette.enter_when_ready) {
                self.pick_palette(usize::MAX);
            }
        }
    }

    // Both search surfaces use the live pane permissions. A prepared result
    // from the worker can arrive after a change of mode or document.
    fn offers_command(&self, action: Action) -> bool {
        let Action::Compare(command) = action else {
            return true;
        };
        self.pages
            .get(&self.document().id)
            .and_then(|page| page.comparison.as_ref())
            .is_some_and(|view| view.offers(command))
    }

    pub(super) fn refresh_palette(&mut self, reset: bool) {
        let query = self.ui.palette_input.value();
        let lower = query.trim().to_lowercase();
        if self.palette.mode != Mode::Changes {
            self.palette.changes = None;
        }
        let current_indent = if self.palette.mode == Mode::Choices {
            self.indent_target()
                .map(|(i, _)| self.documents[i].buffer.indent())
        } else {
            None
        };
        if reset {
            self.palette.enter_when_ready = false;
            self.palette.movement = 0;
            self.palette.position = 0;
        }
        self.palette.waiting = false;
        self.palette.quick_queue = None;
        self.palette.search = Default::default();
        let mut choices = Vec::new();
        let mut rows = Vec::new();
        match self.palette.mode {
            Mode::Closed => return,
            Mode::Search => {
                let id = self.palette.generation.fetch_add(1, Ordering::Relaxed) + 1;
                self.palette.results.clear();
                self.palette.search.query = query.clone();
                use crate::universal::Scope;
                let (scope, text) = Scope::parse(&query);
                if lower.is_empty() {
                    for &(_, prefix, name, icon) in Scope::FILTERS {
                        rows.push(Row {
                            sample: None,
                            shortcut: "",
                            title: name.into(),
                            detail: prefix.into(),
                            icon: Some(PaletteIcon::Control(icon)),
                        });
                        self.palette.results.push(Choice::Filter(prefix));
                    }
                    self.ui.set_rows(rows, 0, "");
                } else if text.is_empty() && !matches!(scope, Scope::Settings | Scope::Commands) {
                    self.ui
                        .set_rows(vec![], 0, "Type a search term after the filter");
                } else if text.len() > crate::universal::TERM_LIMIT {
                    self.ui
                        .set_rows(vec![], 0, "Use a search term of 256 bytes or fewer");
                } else {
                    self.palette.waiting = true;
                    self.ui.search_pending();
                    let sender = self.sender;
                    // Local lookups need less debounce than filesystem walks.
                    let delay = match scope {
                        Scope::Settings | Scope::Commands => 0.025,
                        Scope::Open => 0.060,
                        Scope::History => 0.120,
                        _ => 0.075,
                    };
                    app::add_timeout3(delay, move |_| sender.send(Message::SearchStart(id)));
                }
                return;
            }
            Mode::Recent => {
                // Only the bounded session list, even when a project is open.
                // An empty index keeps the picker independent of folder scans.
                self.palette.quick_text.clone_from(&query);
                let recent: Vec<_> = self
                    .recent_files
                    .iter()
                    .map(|path| Entry::new(path.clone(), None))
                    .collect();
                let entries = workspace::find(
                    &Default::default(),
                    &recent,
                    &query,
                    None,
                    tabs::RECENT_LIMIT,
                    || true,
                );
                self.set_file_results(entries, false);
                return;
            }
            Mode::Files => {
                let recent: Vec<_> = self
                    .documents
                    .iter()
                    .rev()
                    .filter(|doc| !doc.private)
                    .filter_map(|document| document.path.as_ref())
                    .chain(&self.recent_files)
                    .filter(|path| self.root.as_ref().is_none_or(|root| path.starts_with(root)))
                    .map(|path| Entry::new(path.clone(), self.root.as_deref()))
                    .collect();
                let generation = self.palette.generation.fetch_add(1, Ordering::Relaxed) + 1;
                self.palette.quick_text.clone_from(&query);
                let folder = self.palette.quick_folder.as_deref();
                // Even the empty query can traverse the entire index for a sparse folder.
                if self.index.files.len() > 512 && (!lower.is_empty() || folder.is_some()) {
                    self.palette.results.clear();
                    self.palette.waiting = true;
                    self.ui.search_pending();
                    self.run_quick_query(QuickQuery {
                        index: self.index.clone(),
                        folder: self.palette.quick_folder.clone(),
                        recent,
                        query,
                        generation,
                    });
                } else {
                    let entries =
                        workspace::find(&self.index, &recent, &query, folder, 500, || true);
                    self.set_file_results(entries, self.root.is_none() && query.is_empty());
                }
                return;
            }
            Mode::Tabs => {
                let mut matches = Vec::new();
                for (index, doc) in self.documents.iter().enumerate() {
                    let path = doc.path.as_deref().filter(|_| !doc.private);
                    let searchable = path.map(|p| {
                        self.root
                            .as_deref()
                            .and_then(|r| p.strip_prefix(r).ok())
                            .unwrap_or(p)
                    });
                    let Some(rank) = tabs::match_score(&doc.name, searchable, &lower) else {
                        continue;
                    };
                    let info = self.ui.tab_info(index, doc.id);
                    let mut details = Vec::new();
                    if self.active == index {
                        details.push("Current".to_owned());
                    }
                    if doc.pinned {
                        details.push("Pinned".to_owned());
                    }
                    if self.is_tab_dirty(doc) {
                        details.push("Unsaved".to_owned());
                    }
                    if doc.private {
                        details.push("No recovery or local history".into());
                    } else if let Some(parent) = searchable.and_then(Path::parent)
                        && !parent.as_os_str().is_empty()
                    {
                        details.insert(0, parent.display().to_string());
                    }
                    let row = Row {
                        sample: None,
                        shortcut: "",
                        title: info.map_or_else(|| doc.name.clone(), |t| t.label.clone()),
                        detail: details.join("  ·  "),
                        icon: Some(info.map_or_else(|| tabs::document_icon(doc), |t| t.icon)),
                    };
                    matches.push((rank, row, doc.id));
                }
                let recent = self.recent_tabs && lower.is_empty();
                if recent {
                    matches.sort_by_key(|x| {
                        self.tab_history
                            .iter()
                            .rev()
                            .position(|&id| id == x.2)
                            .unwrap_or(usize::MAX)
                    });
                } else {
                    matches.sort_by_key(|x| x.0);
                }
                for (_, row, id) in matches {
                    rows.push(row);
                    choices.push(Choice::Tab(id));
                }
                if reset && lower.is_empty() {
                    self.palette.position = if recent && choices.len() > 1 {
                        1
                    } else {
                        self.active
                    };
                }
            }
            Mode::Commands => {
                let mut commands: Vec<_> = Action::COMMANDS
                    .iter()
                    .filter_map(|&(action, label)| {
                        if !self.offers_command(action) {
                            return None;
                        }
                        let key = label.to_lowercase();
                        let score = lower.split_whitespace().try_fold(0, |score, part| {
                            workspace::fuzzy_score(&key, part).map(|rank| score + rank)
                        })?;
                        Some((score, action, label))
                    })
                    .collect();
                // A generic "format" query should be safe to accept with
                // Return. Leave explicit queries ("format xml") untouched.
                let doc = self.document();
                let active = crate::languages::named(doc.language())
                    .and_then(|lang| lang.formatter(&doc.name));
                let scope = if self
                    .selection()
                    .is_some_and(|selection| !selection.is_empty())
                {
                    Action::FormatSelection
                } else {
                    Action::FormatDocument
                };
                let contextual = lower.len() >= 3
                    && "format".starts_with(&lower)
                    && active.is_some()
                    && !doc.read_only
                    && !self.pages.contains_key(&doc.id);
                commands.sort_by_key(|&(score, action, _)| {
                    let priority = if contextual && action == scope {
                        0
                    } else if contextual
                        && matches!(action,Action::Tool(tool) if Some(tool)==active)
                    {
                        1
                    } else {
                        2
                    };
                    (priority, score)
                });
                if lower == "format" {
                    let indent = Action::SelectIndentation;
                    commands.push((0, indent, crate::actions::shortcuts::name(indent)));
                }
                for (_, action, label) in commands {
                    rows.push(Row {
                        sample: None,
                        shortcut: action.hint(self.ui.profile.get()),
                        title: label.into(),
                        detail: String::new(),
                        icon: Some(PaletteIcon::Control(crate::ui::action_icon(action))),
                    });
                    choices.push(Choice::Action(action));
                }
            }
            Mode::Timeline => {
                self.timeline_rows(query);
                return;
            }
            Mode::PendingSpelling => {
                self.palette.waiting = true;
                self.palette.results.clear();
                self.ui.set_rows(vec![], 0, "Reading project language…");
                return;
            }
            Mode::PendingKeys => {
                self.palette.waiting = true;
                self.palette.results.clear();
                self.ui
                    .set_rows(vec![], 0, "Checking unique values in both files…");
                return;
            }
            Mode::Changes => {
                self.filter_changes(query);
                return;
            }
            Mode::PendingTree => {
                self.palette.waiting = true;
                self.palette.results.clear();
                self.ui.set_rows(vec![], 0, "Reading JSON…");
                return;
            }
            Mode::Choices => {
                self.palette.filtered_text = query;
                for (label, choice) in self.palette.items.iter().filter(|(label, choice)| {
                    if let Choice::Bind(_, Some(index)) = choice {
                        return crate::actions::shortcuts::matches_key(*index, &lower)
                            || label.to_lowercase().contains(&lower);
                    }
                    if let Choice::Capture(Some(key)) = choice
                        && crate::capture::label(*key).to_lowercase().contains(&lower)
                    {
                        return true;
                    }
                    if let Choice::JsonField(field) = choice
                        && field.detail.to_lowercase().contains(&lower)
                    {
                        return true;
                    }
                    if let Choice::Spell(code, _) = choice
                        && code
                            .replace('_', "-")
                            .to_lowercase()
                            .contains(&lower.replace('_', "-"))
                    {
                        return true;
                    }
                    label.to_lowercase().contains(&lower)
                }) {
                    let profile = self.ui.profile.get();
                    let mut shortcut = "";
                    let mut title = label.as_str();
                    let (detail, icon) = match choice {
                        Choice::LogLine(..) => {
                            (String::new(), Some(PaletteIcon::Control(Control::Warning)))
                        }
                        Choice::MaskedKey(_, _, line) => (
                            format!("Value hidden, line {line}"),
                            Some(PaletteIcon::Control(Control::Lock)),
                        ),
                        Choice::InspectFile(path, action) => {
                            use super::documents::Inspect::*;
                            let icon = match action {
                                Preview => PaletteIcon::File(FileIcon::Image),
                                Hex => PaletteIcon::Control(Control::Binary),
                                Reveal => PaletteIcon::Control(Control::OpenFolder),
                                Source => PaletteIcon::Control(Control::Code),
                                #[cfg(target_os = "macos")]
                                QuickLook => PaletteIcon::Control(Control::Search),
                                External => {
                                    PaletteIcon::File(FileIcon::for_name(&path.to_string_lossy()))
                                }
                            };
                            (String::new(), Some(icon))
                        }
                        Choice::Scope(pick, checked) => {
                            use crate::folder::scope::Pick::*;
                            let (detail, icon) = match checked {
                                Some(true) => ("Included", Control::CheckedBox),
                                Some(false) if *pick == AllTypes => {
                                    ("Custom selection", Control::EmptyBox)
                                }
                                Some(false) => ("Excluded", Control::EmptyBox),
                                None => (
                                    "",
                                    match pick {
                                        Done => Control::Check,
                                        Reset => Control::Reload,
                                        Folders => Control::OpenFolder,
                                        Types => Control::Sliders,
                                        _ => Control::Forward,
                                    },
                                ),
                            };
                            (detail.into(), Some(PaletteIcon::Control(icon)))
                        }
                        Choice::CompareBrowse => (
                            String::new(),
                            Some(PaletteIcon::Control(Control::OpenFolder)),
                        ),
                        Choice::CompareSaved => {
                            (String::new(), Some(PaletteIcon::Control(Control::Save)))
                        }
                        Choice::CompareClipboard => (
                            String::new(),
                            Some(PaletteIcon::Control(Control::Clipboard)),
                        ),
                        Choice::CompareTab(_, edited) | Choice::CompareMarked(_, edited) => {
                            let path = Path::new(label);
                            title = path.file_name().and_then(|s| s.to_str()).unwrap_or(label);
                            let mut detail = path
                                .parent()
                                .and_then(Path::to_str)
                                .unwrap_or_default()
                                .to_owned();
                            for (shown, text) in [
                                (*edited, "Unsaved"),
                                (
                                    matches!(choice, Choice::CompareMarked(..)),
                                    "Selected for compare",
                                ),
                            ] {
                                if shown {
                                    if !detail.is_empty() {
                                        detail.push_str(" · ");
                                    }
                                    detail.push_str(text);
                                }
                            }
                            (detail, Some(PaletteIcon::File(FileIcon::for_name(title))))
                        }
                        Choice::Folder(path) => {
                            let detail = self
                                .root
                                .as_deref()
                                .and_then(|root| path.strip_prefix(root).ok())
                                .and_then(Path::parent)
                                .map_or_else(|| "Workspace".into(), |p| p.display().to_string());
                            (detail, Some(PaletteIcon::Control(Control::OpenFolder)))
                        }
                        Choice::Indent(_, rules) => {
                            let current = current_indent == Some(*rules);
                            (
                                if current {
                                    "Current".into()
                                } else {
                                    String::new()
                                },
                                Some(PaletteIcon::Control(Control::Indent)),
                            )
                        }
                        Choice::Action(Action::SelectTabWidth) => {
                            shortcut = Action::SelectTabWidth.hint(profile);
                            let detail = current_indent.map_or_else(String::new, |rules| {
                                if rules.tab_width == 1 {
                                    "1 column".to_owned()
                                } else {
                                    format!("{} columns", rules.tab_width)
                                }
                            });
                            (detail, Some(PaletteIcon::Control(Control::Sliders)))
                        }
                        Choice::SavedTheme(_, _) => (
                            "Imported".into(),
                            Some(PaletteIcon::Control(Control::Palette)),
                        ),
                        Choice::Action(Action::Theme(theme)) => (
                            if self.theme == *theme {
                                "Current".into()
                            } else {
                                String::new()
                            },
                            Some(PaletteIcon::Control(match theme {
                                Theme::System => Control::Window,
                                Theme::Custom => Control::Palette,
                                _ => Control::Appearance,
                            })),
                        ),
                        Choice::Action(Action::Profile(p)) => (
                            {
                                let next = |a: Action| a.hint(*p);
                                let mut details = vec![];
                                for (a, name) in [
                                    (Action::Duplicate, "Duplicate"),
                                    (Action::AddNextCursor, "Next match"),
                                    (Action::Print, "Print"),
                                    (Action::QuickOpen, "Quick Open"),
                                ] {
                                    let key = next(a);
                                    if !key.is_empty() && (*p == profile || key != a.hint(profile))
                                    {
                                        details.push(format!("{name} {key}"));
                                    }
                                }
                                if *p == profile {
                                    details.insert(0, "Current".to_string());
                                } else if details.is_empty() {
                                    details.push("Same active shortcuts".into());
                                }
                                details.join(" · ")
                            },
                            Some(PaletteIcon::Control(Control::Keyboard)),
                        ),
                        Choice::Action(Action::ToggleToolbarPin(i)) => {
                            let action = crate::ui::PINNABLE[*i].1;
                            title = crate::ui::PINNABLE[*i].0;
                            shortcut = action.hint(profile);
                            (
                                if self.ui.toolbar_pins & (1 << i) != 0 {
                                    "Pinned".into()
                                } else {
                                    "Not pinned".into()
                                },
                                Some(PaletteIcon::Control(crate::ui::action_icon(action))),
                            )
                        }
                        Choice::Action(action) => {
                            shortcut = action.hint(profile);
                            (
                                String::new(),
                                Some(PaletteIcon::Control(crate::ui::action_icon(*action))),
                            )
                        }
                        Choice::Paste(kind, _) => {
                            use crate::paste::Kind::*;
                            let icon = match kind {
                                Builtin(tool) => crate::ui::action_icon(Action::Tool(*tool)),
                                Local | Utc => Control::History,
                                Csv | CsvRecords => Control::Table,
                                Json | JsonRows => Control::Pairing,
                                Markdown => Control::Document,
                                Duplicates => Control::Copy,
                                Common => Control::Compare,
                                Difference => Control::Minus,
                                Errors => Control::Warning,
                                Groups => Control::Count,
                                Value(..) => Control::Clipboard,
                            };
                            let detail = match kind {
                                JsonRows => "Keep all rows",
                                Json => "First row as keys",
                                _ => "",
                            };
                            (detail.into(), Some(PaletteIcon::Control(icon)))
                        }
                        Choice::PasteTree(_, path) | Choice::Branch(_, _, path) => {
                            let icon = if path.is_empty() {
                                Control::Tree
                            } else if label.starts_with("Up ") {
                                Control::Up
                            } else if label.starts_with("Previous ") {
                                Control::Back
                            } else {
                                Control::Forward
                            };
                            (String::new(), Some(PaletteIcon::Control(icon)))
                        }
                        Choice::PasteMenu(_) => {
                            (String::new(), Some(PaletteIcon::Control(Control::Back)))
                        }
                        Choice::SelectRange(..) | Choice::DefinitionLine(..) => {
                            (String::new(), Some(PaletteIcon::Control(Control::Reveal)))
                        }
                        Choice::JsonField(field) => {
                            (field.detail.clone(), Some(PaletteIcon::Control(field.icon)))
                        }
                        Choice::JsonChange(_) => unreachable!(),
                        Choice::Resolve(_, choice) => {
                            (String::new(), Some(PaletteIcon::Control(choice.icon())))
                        }
                        Choice::Key(_, _, suggestion) => {
                            let icon = if suggestion.rule.ignore.is_empty() {
                                if suggestion.rule.delimiter.is_some() {
                                    Control::Table
                                } else {
                                    Control::Tree
                                }
                            } else {
                                Control::Sliders
                            };
                            (keys::coverage(suggestion), Some(PaletteIcon::Control(icon)))
                        }
                        Choice::Remap(action) => {
                            shortcut = action.hint(profile);
                            (
                                String::new(),
                                Some(PaletteIcon::Control(crate::ui::action_icon(*action))),
                            )
                        }
                        Choice::Bind(action, index) => {
                            use crate::actions::shortcuts;
                            if let Some(index) = *index {
                                shortcut = shortcuts::key_label(index);
                                let owner = shortcuts::key_owner(index);
                                let status = if shortcut == action.hint(profile) {
                                    "Current"
                                } else if owner == Some(*action) {
                                    "Default"
                                } else if owner.is_some() {
                                    "In use"
                                } else {
                                    "Available"
                                };
                                (
                                    status.into(),
                                    Some(PaletteIcon::Control(
                                        owner.map_or(Control::Keyboard, crate::ui::action_icon),
                                    )),
                                )
                            } else {
                                shortcut = action.default_hint(profile);
                                (
                                    String::new(),
                                    Some(PaletteIcon::Control(crate::ui::action_icon(*action))),
                                )
                            }
                        }
                        Choice::Capture(key) => {
                            shortcut = key.map_or("", crate::capture::label);
                            let detail = if key.is_some() && *key == self.capture.unavailable {
                                "Unavailable · retry"
                            } else if *key == self.capture.preferred() {
                                "Current"
                            } else if key.is_none() {
                                "Disable global capture"
                            } else {
                                ""
                            };
                            (
                                detail.into(),
                                Some(PaletteIcon::Control(if key.is_some() {
                                    Control::Note
                                } else {
                                    Control::Close
                                })),
                            )
                        }
                        Choice::Binding(_, slot) => {
                            if let Some(slot) = slot {
                                shortcut = Action::Slot(*slot).hint(profile);
                            }
                            (String::new(), Some(PaletteIcon::Control(Control::Keyboard)))
                        }
                        Choice::Macro(index, action) => {
                            let item = &self.library.macros[*index];
                            let detail = if let Some(slot) = item.shortcut
                                && matches!(action, Action::PlayMacro | Action::AssignMacro)
                            {
                                shortcut = Action::Slot(slot).hint(profile);
                                String::new()
                            } else if item.value.len() == 1 {
                                "1 step".into()
                            } else {
                                format!("{} steps", item.value.len())
                            };
                            (
                                detail,
                                Some(PaletteIcon::Control(crate::ui::action_icon(*action))),
                            )
                        }
                        Choice::Rule(index, _) => {
                            let rule = &self.library.rules[*index].value;
                            let format = match rule.delimiter {
                                None => "JSON",
                                Some(b',') => "CSV",
                                _ => "TSV",
                            };
                            (
                                format!("{format}  ·  {}", rule.key),
                                Some(PaletteIcon::Control(Control::Compare)),
                            )
                        }
                        Choice::Font(name, _) => {
                            let detail = if name == &self.editor_font {
                                "Current"
                            } else if name.is_none() {
                                "Default"
                            } else {
                                ""
                            };
                            (detail.into(), Some(PaletteIcon::Control(Control::Font)))
                        }
                        Choice::Spell(code, recommended) => {
                            let code = code.replace('_', "-");
                            (
                                if *recommended {
                                    format!("EditorConfig  ·  {code}")
                                } else {
                                    code
                                },
                                Some(PaletteIcon::Control(Control::Spelling)),
                            )
                        }
                        Choice::OpenEncoded(_, _) => {
                            (String::new(), Some(PaletteIcon::Control(Control::Binary)))
                        }
                        Choice::Language(language) => {
                            let current = self.document().language.as_deref();
                            let detected = self.document().language();
                            match language {
                                Some(language) => (
                                    if current == Some(language.name) {
                                        "Current".into()
                                    } else {
                                        String::new()
                                    },
                                    Some(PaletteIcon::File(language.icon)),
                                ),
                                None => {
                                    let detected = current.map_or(detected, |_| {
                                        crate::syntax::guess(self.document().path.as_deref())
                                    });
                                    (
                                        detected.to_owned(),
                                        Some(PaletteIcon::Control(Control::Gear)),
                                    )
                                }
                            }
                        }
                        Choice::Path(path) => {
                            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or(label);
                            (
                                String::new(),
                                Some(PaletteIcon::File(FileIcon::for_name(name))),
                            )
                        }
                        Choice::Text(action, _) => (
                            String::new(),
                            Some(PaletteIcon::Control(crate::ui::action_icon(*action))),
                        ),
                        Choice::Layout(layout) => {
                            use super::writing::Layout::*;
                            let icon = match layout {
                                Essential => Control::Focus,
                                Developer => Control::Code,
                                Data => Control::Table,
                            };
                            (String::new(), Some(PaletteIcon::Control(icon)))
                        }
                        Choice::Group(_, true) => {
                            (String::new(), Some(PaletteIcon::Control(Control::Delete)))
                        }
                        Choice::Group(_, false) | Choice::Tab(_) => {
                            (String::new(), Some(PaletteIcon::Control(Control::Tabs)))
                        }
                        Choice::History(..) | Choice::Timeline(_) => {
                            (String::new(), Some(PaletteIcon::Control(Control::History)))
                        }
                        Choice::Pair(..) => {
                            (String::new(), Some(PaletteIcon::Control(Control::Compare)))
                        }
                        Choice::Completion(..) => {
                            (String::new(), Some(PaletteIcon::Control(Control::Edit)))
                        }
                        Choice::Filter(_) | Choice::Hit(..) | Choice::FindPaged(..) => {
                            (String::new(), Some(PaletteIcon::Control(Control::Search)))
                        }
                    };
                    rows.push(Row {
                        sample: match choice {
                            Choice::MaskedKey(_, _, line) => Some(Sample::Masked(*line)),
                            Choice::Action(Action::ToggleToolbarPin(i)) => {
                                Some(Sample::Tool(self.ui.toolbar_pins & (1 << i) != 0))
                            }
                            Choice::Font(_, font) => Some(Sample::Font(*font)),
                            Choice::SavedTheme(name, _) => self
                                .custom_theme
                                .iter()
                                .chain(&self.other_themes)
                                .find(|c| &c.name == name)
                                .map(|c| {
                                    Sample::Theme(Box::new(crate::appearance::Palette::custom(c)))
                                }),
                            Choice::Action(Action::Theme(theme)) => {
                                use crate::appearance::Palette;
                                let preview = match theme {
                                    Theme::Custom => {
                                        self.custom_theme.as_ref().map(Palette::custom)
                                    }
                                    _ => Some(Palette::new(*theme)),
                                };
                                preview.map(|p| Sample::Theme(Box::new(p)))
                            }
                            _ => None,
                        },
                        shortcut,
                        title: title.to_owned(),
                        detail,
                        icon,
                    });
                    // Presentation details belong only to the filtered source rows.
                    choices.push(match choice {
                        Choice::JsonField(field) => field.target.clone(),
                        _ => choice.clone(),
                    });
                }
            }
        }
        self.palette.position = if reset && lower.is_empty() && self.palette.mode == Mode::Choices {
            choices
                .iter()
                .position(|c| match c {
                    Choice::Indent(_, rules) => current_indent == Some(*rules),
                    Choice::Font(name, _) => name == &self.editor_font,
                    Choice::Capture(key) => *key == self.capture.preferred(),
                    Choice::Bind(action, key) => {
                        *key == crate::actions::shortcuts::custom_key(*action)
                    }
                    Choice::Action(Action::Profile(p)) => *p == self.ui.profile.get(),
                    Choice::Action(Action::Theme(theme)) => *theme == self.theme,
                    _ => false,
                })
                .unwrap_or(0)
        } else {
            self.palette.position.min(choices.len().saturating_sub(1))
        };
        self.palette.results = choices;
        self.ui.set_rows(rows, self.palette.position, "No matches");
    }

    pub(super) fn move_palette(&mut self, delta: i32) {
        if self.palette.waiting {
            self.palette.movement = self.palette.movement.saturating_add(delta);
            return;
        }
        let count = self.palette.results.len();
        if count > 0 {
            self.palette.position = (self.palette.position as i32)
                .saturating_add(delta)
                .rem_euclid(count as i32) as usize;
            self.ui.palette_selection(self.palette.position);
        }
    }

    pub(super) fn selected_choice(&self) -> Option<&Choice> {
        self.palette.results.get(self.palette.position)
    }

    pub(super) fn pick_palette(&mut self, index: usize) {
        if (matches!(self.palette.mode, Mode::Choices | Mode::Changes)
            && self.ui.palette_input.value() != self.palette.filtered_text)
            || (matches!(self.palette.mode, Mode::Files | Mode::Recent)
                && self.ui.palette_input.value() != self.palette.quick_text)
            || (self.palette.mode == Mode::Search
                && self.ui.palette_input.value() != self.palette.search.query)
            || (self.palette.mode == Mode::Timeline
                && self.ui.palette_input.value() != self.palette.timeline.query)
        {
            self.refresh_palette(true);
            if index != usize::MAX {
                return;
            }
        }
        if self.palette.waiting {
            // A Return typed before a file lookup completes belongs to that
            // exact query. Pointer events on stale visible rows never apply.
            if index == usize::MAX
                && matches!(
                    self.palette.mode,
                    Mode::Files
                        | Mode::Search
                        | Mode::Timeline
                        | Mode::PendingSpelling
                        | Mode::Changes
                )
            {
                self.palette.enter_when_ready = true;
            }
            return;
        }
        let index = if index == usize::MAX {
            self.palette.position
        } else {
            index
        };
        let Some(choice) = self.palette.results.get(index).cloned() else {
            return;
        };
        if let Choice::Action(Action::ToggleToolbarPin(slot)) = choice {
            self.action(Action::ToggleToolbarPin(slot));
            self.palette.position = index;
            self.refresh_palette(false);
            return;
        }
        if let Choice::Filter(prefix) = choice {
            self.ui.palette_input.set_value(prefix);
            let _ = self.ui.palette_input.set_position(prefix.len() as i32);
            let _ = self.ui.palette_input.set_mark(prefix.len() as i32);
            let _ = self.ui.palette_input.take_focus();
            self.refresh_palette(true);
            return;
        }
        if let Choice::Capture(key) = choice
            && !self.bind_capture(key)
        {
            return;
        }
        if let Choice::Bind(action, key) = choice
            && let Err(owner) = crate::actions::shortcuts::bind(action, key)
        {
            self.palette.position = index;
            self.ui.palette_selection(index);
            self.ui.palette_conflict(owner);
            return;
        }
        if let Choice::JsonChange(target) = choice {
            self.pick_change(target);
            return;
        }
        if let Choice::Scope(pick, _) = choice {
            use crate::folder::scope::Pick;
            if pick == Pick::Done {
                self.close_palette();
                if let Some(v) = self.folder_state.view.as_mut() {
                    let _ = v.query.take_focus();
                }
            } else {
                if matches!(
                    pick,
                    Pick::Types | Pick::Folders | Pick::Page(_) | Pick::Reset
                ) {
                    self.ui.palette_input.set_value("");
                    self.palette.position = 0;
                } else {
                    self.palette.position = index;
                }
                self.pick_scope(Some(pick));
            }
            return;
        }
        if let Choice::Timeline(path) = choice {
            self.open_batch(path);
            return;
        }
        // Keep focus and the same animation when drilling into tab stops.
        if matches!(choice, Choice::Action(Action::SelectTabWidth))
            && self.palette.mode == Mode::Choices
        {
            self.choose_indentation(true);
            return;
        }
        if let Choice::Remap(action) = choice {
            self.choose_chord(action);
            return;
        }
        if let Choice::MaskedKey(id, rev, row) = &choice {
            let doc = self.document();
            if doc.id != *id || doc.buffer.revision() != *rev {
                self.close_palette();
                self.ui.notice("Source changed. Inspect again.");
                return;
            }
            let range = doc
                .buffer
                .line_range(doc.buffer.start_of_line(row.saturating_sub(1)));
            let line = if range.len() <= 4096 {
                doc.buffer.range(range)
            } else {
                "This line is too long to reveal here.".to_owned()
            };
            if !self.ui.masked_line(*row, &line) {
                return;
            }
        }
        // Keep focus and the original return target during clipboard drill-down.
        if !matches!(choice, Choice::PasteTree(..) | Choice::PasteMenu(_)) {
            self.close_palette();
        }
        match choice {
            Choice::Scope(..) | Choice::Filter(_) | Choice::JsonField(_) => unreachable!(),
            Choice::SavedTheme(name, true) => self.forget_theme(&name),
            Choice::SavedTheme(name, false) => {
                if let Some(c) = self.other_themes.iter().find(|c| c.name == name).cloned() {
                    self.use_custom_theme(c);
                }
            }
            Choice::LogLine(id, rev, line) => self.goto_log_line(id, rev, line),
            Choice::MaskedKey(id, revision, line) => {
                self.action(Action::LocateIssue(id, revision, line))
            }
            Choice::InspectFile(path, choice) => self.inspect_file(path, choice),
            Choice::FindPaged(id, term) => self.find_whole_log(id, &term),
            Choice::PasteTree(input, path) => self.browse_clipboard(input, path),
            Choice::PasteMenu(input) => self.paste_menu(input),
            Choice::Paste(kind, input) => self.paste_as(kind, input),
            Choice::Resolve(id, choice) => self.resolve(id, choice),
            Choice::Key(id, generation, suggestion) => {
                if self.document().id == id
                    && let Some(view) = self
                        .pages
                        .get_mut(&id)
                        .and_then(|page| page.comparison.as_mut())
                    && view.generation() == generation
                    && view.is_current()
                {
                    view.use_rule(&suggestion.rule);
                } else {
                    self.ui
                        .notice("Comparison changed. Request suggestions again.");
                }
            }
            Choice::Indent(id, rules) => self.change_indent(id, rules),
            Choice::Layout(layout) => self.use_layout(layout),
            Choice::Spell(lang, _) => self.check_spelling(lang),
            Choice::Capture(_) => {} // Registered before closing so errors stay in the picker.
            Choice::JsonChange(_) => unreachable!(),
            Choice::Branch(id, rev, path) => self.json_tree(id, rev, path),
            Choice::SelectRange(id, rev, span) => {
                if self.document().id == id
                    && let Some(pad) = self.pages.get(&id).and_then(|p| p.json_pad.as_ref())
                {
                    if pad.pane_revision() != rev {
                        self.ui
                            .notice("JSON changed. Reopen the tree to refresh it.");
                        return;
                    }
                    let mut pane = pad.pane(pad.selected());
                    pane.set_insert_position(span.start);
                    pad.active().0.select(span);
                    pane.show_insert_position();
                    let _ = pane.take_focus();
                } else if self.document().id == id && self.document().buffer.revision() == rev {
                    self.move_cursor(span.start);
                    self.select(span);
                } else if let Some(view) = self
                    .pages
                    .get(&self.document().id)
                    .and_then(|page| page.comparison.as_ref())
                    && let Some(side) = view.source().ids.iter().position(|doc| *doc == id)
                    && view.current()[side] == rev
                {
                    let mut pane = view.editor(side);
                    if let Some(mut buffer) = pane.buffer() {
                        buffer.select(span.start, span.end);
                    }
                    pane.set_insert_position(span.start);
                    pane.show_insert_position();
                    let _ = pane.take_focus();
                }
            }
            Choice::Text(action, i) => self.insert_text(action, i),
            Choice::Remap(_) => unreachable!("handled before closing the picker"),
            Choice::Bind(action, _) => {
                self.update_shortcuts();
                self.schedule_checkpoint();
                self.ui
                    .notice(&action.tooltip("Shortcut updated", self.ui.profile.get()));
            }
            Choice::Hit(target, line) => self.open_hit(target, line),
            Choice::Timeline(_) => unreachable!(),
            Choice::Path(path) => self.open(path),
            Choice::Folder(path) => self.browse_folder(path),
            Choice::Tab(id) => {
                if let Some(index) = self.tab_index(id) {
                    self.activate(index)
                }
            }
            Choice::Macro(i, action) => self.select_macro(i, action),
            Choice::Binding(i, slot) => self.assign_macro(i, slot),
            Choice::Rule(i, delete) => self.select_rule(i, delete),
            Choice::Action(action) => self.action(action),
            Choice::OpenEncoded(encoding, None) => self.choose_open(Some(encoding)),
            Choice::OpenEncoded(encoding, Some(path)) => self.start_open(path, Some(encoding)),
            Choice::DefinitionLine(id, rev, line) => {
                if self.document().id == id && self.document().buffer.revision() == rev {
                    self.jump_to_line(line)
                }
            }
            Choice::Completion(id, rev, range, text) => {
                let doc = self.document();
                if doc.id == id
                    && doc.buffer.revision() == rev
                    && !doc.read_only
                    && doc.large.is_none()
                    && doc.buffer.len() as usize + text.len()
                        <= crate::files::MAX_EDIT_BYTES as usize
                {
                    let cursor = range.start + text.len() as i32;
                    self.clear_multicursor();
                    self.document().buffer.replace(range, &text);
                    self.move_cursor(cursor);
                }
            }
            Choice::Group(index, delete) => self.choose_group(index, delete),
            Choice::Pair(left, right) => {
                let sender = self.sender;
                self.ui.notice("Opening both files…");
                std::thread::spawn(move || {
                    let result = (|| {
                        let left = crate::files::load_for_editing(
                            &left,
                            None,
                            crate::tools::DIFF_BYTES as u64,
                        )?;
                        let right = crate::files::load_for_editing(
                            &right,
                            None,
                            crate::tools::DIFF_BYTES as u64,
                        )?;
                        Ok(Box::new([left, right]))
                    })();
                    sender.send(Message::DiffPair(result));
                });
            }
            Choice::History(list, at) => {
                let version = list[at].clone();
                if let Some(path) = self.document().path.clone() {
                    let id = self.document().id;
                    let sender = self.sender;
                    let name = format!("Local history · {}", self.document().name);
                    std::thread::spawn(move || {
                        sender.send(Message::HistoryText(
                            id,
                            path,
                            name,
                            crate::history::read(&version),
                            list,
                            at,
                        ))
                    });
                }
            }
            Choice::CompareTab(id, _) => self.compare_document(id),
            Choice::CompareMarked(path, _) => {
                if self.ui.selected_for_compare().as_ref() == Some(&path) {
                    self.compare_selected(path, self.active);
                } else {
                    self.ui
                        .notice("Compare selection changed. Choose the pair again.");
                }
            }
            Choice::Font(name, _) => self.apply_font(name),
            Choice::CompareSaved => self.compare_saved(),
            Choice::CompareClipboard => self.compare_clipboard(),
            Choice::CompareBrowse => self.browse_compare_source(),
            Choice::Language(language) => {
                self.documents[self.active].language =
                    language.map(|language| language.name.into());
                self.ui.bind_input(self.document());
                if self.document().buffer.len() as usize > crate::syntax::MAX_STYLED_BYTES {
                    self.ui.redraw_editor();
                }
                self.syntax_base = None;
                self.paint_editor();
                self.highlight_visible_tab();
                self.update_status();
                self.schedule_checkpoint();
            }
        }
    }

    pub(super) fn close_palette(&mut self) {
        if self.palette.mode != Mode::Closed {
            self.palette.generation.fetch_add(1, Ordering::Relaxed);
            self.folder_state.inventory = None;
            self.palette.mode = Mode::Closed;
            self.palette.quick_queue = None;
            self.palette.quick_folder = None;
            self.palette.quick_text.clear();
            self.palette.timeline.dismiss();
            self.palette.changes = None;
            self.palette.search = Default::default();
            self.palette.waiting = false;
            self.palette.enter_when_ready = false;
            self.palette.movement = 0;
            self.palette.items.clear();
            self.palette.results.clear();
            self.palette.filtered_text.clear();
            self.ui.hide_palette();
        }
    }

    pub(super) fn language_query(&mut self, action: Action) {
        if self.requesting_language {
            self.ui.notice("A language request is running.");
            return;
        }
        let doc = self.document();
        let language = crate::languages::named(doc.language())
            .map(|lang| lang.server_id(&doc.name))
            .unwrap_or_else(|| doc.language().to_lowercase());
        if action == Action::CompleteSymbol && !self.language_servers.contains_key(&language) {
            let doc = self.document();
            if doc.large.is_some() || doc.read_only {
                return;
            }
            let cursor = doc
                .buffer
                .align(self.cursor_position().clamp(0, doc.buffer.len()));
            let from = doc.buffer.align((cursor - 512).max(0));
            let prefix = doc.buffer.range(from..cursor);
            let prefix = prefix
                .rsplit(crate::language_service::separator)
                .next()
                .unwrap_or_default();
            if prefix.is_empty() {
                self.ui.notice("Start typing an identifier first.");
                return;
            }
            let start = cursor - prefix.len() as i32;
            let window = doc.buffer.align((cursor - 256 * 1024).max(0))
                ..doc
                    .buffer
                    .align((cursor + 256 * 1024).min(doc.buffer.len()));
            let words = crate::language_service::local_words(&doc.buffer.range(window), prefix);
            if words.is_empty() {
                self.ui.notice(
                    "No local matches. Use Choose Language Server for project completions.",
                );
                return;
            }
            let (id, rev) = (doc.id, doc.buffer.revision());
            self.choices(
                "Complete from Document",
                words
                    .into_iter()
                    .map(|word| {
                        (
                            word.clone(),
                            Choice::Completion(id, rev, start..cursor, word),
                        )
                    })
                    .collect(),
            );
            return;
        }
        let Some(path) = self.document().path.clone().filter(|_| {
            self.document().large.is_none() && self.document().buffer.len() <= 8 * 1024 * 1024
        }) else {
            self.ui.notice("Choose a saved source file up to 8 MiB.");
            return;
        };
        let root = self
            .root
            .clone()
            .filter(|root| path.starts_with(root))
            .unwrap_or_else(|| path.parent().unwrap().to_owned());
        if action == Action::ConfigureServer || !self.language_servers.contains_key(&language) {
            use fltk::dialog::{FileDialog, FileDialogAction, FileDialogType};
            let mut picker = FileDialog::new(FileDialogType::BrowseFile);
            picker.set_title("Choose a trusted local language server executable");
            if !matches!(picker.try_show(), Ok(FileDialogAction::Success)) {
                return;
            }
            let Ok(server) = picker.filename().canonicalize() else {
                return;
            };
            if !server.is_file() {
                return;
            }
            self.language_servers.insert(language.clone(), server);
            if action == Action::ConfigureServer {
                self.ui
                    .notice("Server selected for this language for the current session.");
                return;
            }
        }
        let server = self.language_servers[&language].clone();
        let rename = if action == Action::RenameSymbol {
            let Some(name) = self
                .ui
                .prompt("Preview Rename", "New symbol name", "", "Preview")
            else {
                return;
            };
            if name.is_empty() || name.len() > 256 || name.contains(char::is_whitespace) {
                self.ui.notice("Enter a valid identifier.");
                return;
            }
            Some(name)
        } else {
            None
        };
        if !self.ui.confirm_change("Start language server?", &format!("{} can run code and read this project. Only continue for a trusted executable and project.\n{}",server.display(),root.display()),"Run",false){return}
        let doc = self.document();
        let (id, rev) = (doc.id, doc.buffer.revision());
        let cursor = doc
            .buffer
            .align(self.cursor_position().clamp(0, doc.buffer.len())) as usize;
        let query = crate::language_service::Query {
            server,
            path,
            language,
            root,
            source: doc.buffer.text(),
            cursor,
            action,
            rename,
        };
        self.requesting_language = true;
        self.ui.notice("Requesting language assistance…");
        let sender = self.sender;
        std::thread::spawn(move || {
            sender.send(Message::LanguageReply(
                id,
                rev,
                crate::language_service::run(query),
            ))
        });
    }

    pub(super) fn language_reply(
        &mut self,
        id: u64,
        rev: u64,
        result: std::io::Result<crate::language_service::Answer>,
    ) {
        use crate::language_service::Answer;
        self.requesting_language = false;
        self.ui.notice("");
        if self.document().id != id || self.document().buffer.revision() != rev {
            return;
        }
        match result {
            Err(e) => self.error("Language request failed", e),
            Ok(Answer::Location(path, line)) => self.open_location(path, line),
            Ok(Answer::Problems(rows)) => {
                if rows.is_empty() {
                    self.ui.notice("The server returned no diagnostics.");
                    return;
                }
                self.choices(
                    "Language diagnostics",
                    rows.into_iter()
                        .map(|(label, line)| (label, Choice::DefinitionLine(id, rev, line)))
                        .collect(),
                );
            }
            Ok(Answer::Completions(rows)) => {
                if rows.is_empty() {
                    self.ui.notice("No plain-text completions.");
                    return;
                }
                self.choices(
                    "Complete symbol",
                    rows.into_iter()
                        .map(|(label, span, value)| {
                            (label, Choice::Completion(id, rev, span, value))
                        })
                        .collect(),
                );
            }
            Ok(Answer::Rename(output)) => {
                if self.document().buffer.matches_text(&output) {
                    self.ui.notice("No rename changes.");
                    return;
                }
                if self.document().read_only
                    || self.documents.len() + self.pending.len() + 2 > documents::MAX_TABS
                    || self
                        .documents
                        .iter()
                        .map(|d| d.buffer.len() as usize)
                        .sum::<usize>()
                        + output.len()
                        > documents::MAX_OPEN_BYTES
                {
                    self.ui
                        .notice("Choose a writable file with room for comparison.");
                    return;
                }
                let new_id = self.next_id();
                let mut preview = Document::untitled(
                    new_id,
                    format!("Rename · {}", self.document().name),
                    &output,
                    false,
                );
                preview.read_only = true;
                self.documents.push(preview);
                self.compare_document(new_id);
            }
        }
    }

    pub(super) fn workspace_picker(&mut self, action: Action) {
        if action == Action::SaveWorkspace && self.storage.is_none() {
            self.ui.notice("Use the main session to save workspaces.");
            return;
        }
        if action == Action::SaveWorkspace {
            let selected_file = |id| {
                self.documents
                    .iter()
                    .find(|d| d.id == id && !d.private)?
                    .path
                    .clone()
            };
            let (selected, comparison) = if let Some(view) = self
                .pages
                .get(&self.document().id)
                .and_then(|p| p.comparison.as_ref())
            {
                let [left, right] = view.source().ids;
                (selected_file(right), selected_file(left))
            } else {
                (selected_file(self.document().id), None)
            };
            let Some(selected) = selected else {
                self.ui
                    .notice("Select a named file or compare two saved files first.");
                return;
            };
            let Some(name) = self.ui.prompt(
                "Save Workspace",
                "Save file tabs, positions, layout and the active comparison",
                "",
                "Save",
            ) else {
                return;
            };
            let name = name.trim();
            if name.is_empty() || name.len() > 100 {
                self.ui.notice("Choose a name up to 100 bytes.");
                return;
            }
            if self.groups.iter().any(|group| group.name == name) {
                if !self
                    .ui
                    .confirm_change("Replace saved workspace?", name, "Replace", false)
                {
                    return;
                }
                self.groups.retain(|g| g.name != name);
            }
            if self.groups.len() >= 25 {
                self.ui.notice("Delete a saved workspace first (limit 25).");
                return;
            }
            let paths = self
                .documents
                .iter()
                .filter(|doc| !doc.private)
                .filter_map(|doc| {
                    let cursor = if doc.id == self.document().id {
                        self.cursor_position()
                    } else {
                        doc.cursor
                    };
                    Some((doc.path.clone()?, cursor))
                })
                .collect();
            let split = self.parked_pane.as_ref().and_then(|other| {
                self.documents
                    .iter()
                    .find(|d| d.id == other.id && !d.private)?
                    .path
                    .clone()
            });
            let find = if self.ui.find_open()
                && !self.document().private
                && !self.documents.iter().any(|d| d.private)
            {
                let query = self.ui.find.value();
                (!query.is_empty() && query.len() <= 512 && self.ui.confirm_change(
                    "Include the current Find text?",
                    "This stores the search as plain text in your local workspace. Skip it for sensitive searches.",
                    "Include",false)).then_some(query)
            } else {
                None
            };
            let layout = crate::session::WorkspaceLayout {
                explorer: self.ui.project_open(),
                inspector: self.ui.inspector_open(),
                compact: self.preferences.compact.get(),
                minimap: self.preferences.minimap.get(),
                quick_actions: self.ui.quick_actions,
                pins: self.ui.toolbar_pins,
                order: self.ui.toolbar_order.clone(),
                comparison,
                find,
            };
            self.groups.push(crate::session::Workspace {
                layout: Some(layout),
                name: name.into(),
                paths,
                selected,
                split,
                root: self.root.clone(),
            });
            self.schedule_checkpoint();
            self.ui.notice("Workspace saved locally.");
            return;
        }
        if self.groups.is_empty() {
            self.ui
                .notice("Use Save Named Workspace to save your open file tabs.");
            return;
        }
        let delete = action == Action::DeleteWorkspace;
        let entries = self
            .groups
            .iter()
            .enumerate()
            .map(|(i, g)| {
                (
                    format!("{}   ·   {} files", g.name, g.paths.len()),
                    Choice::Group(i, delete),
                )
            })
            .collect();
        self.choices(
            if delete {
                "Delete named workspace"
            } else {
                "Open named workspace"
            },
            entries,
        );
    }

    fn choose_group(&mut self, index: usize, delete: bool) {
        let Some(group) = self.groups.get(index).cloned() else {
            return;
        };
        if delete {
            if self.ui.confirm_change(
                "Delete workspace?",
                &format!("Remove the saved tab list for {}?", group.name),
                "Remove",
                true,
            ) {
                self.groups.remove(index);
                self.schedule_checkpoint();
            }
            return;
        }
        if self.ui.split() {
            self.close_split()
        }
        if let Some(root) = group.root.as_ref().filter(|dir| dir.is_dir()) {
            self.root = Some(root.clone());
            self.ui.set_project_open(true);
            self.start_index();
        }
        for (path, _) in group.paths.iter().take(documents::MAX_TABS) {
            if path.is_file() && !self.documents.iter().any(|d| d.path.as_ref() == Some(path)) {
                self.open(path.clone())
            }
        }
        self.restoring = Some(group);
        self.finish_workspace();
    }

    pub(super) fn restore_query(&mut self, query: &str) {
        self.show_find(false);
        self.ui.find.set_value(query);
        self.refresh_find(true);
    }
    pub(super) fn finish_workspace(&mut self) {
        let Some(group) = self.restoring.as_ref() else {
            return;
        };
        if group
            .paths
            .iter()
            .any(|(path, _)| self.pending.contains_key(path))
        {
            return;
        }
        let group = self.restoring.take().unwrap();
        let mut found = 0;
        for (path, cursor) in &group.paths {
            if let Some(doc) = self
                .documents
                .iter_mut()
                .find(|doc| !doc.private && doc.path.as_ref() == Some(path))
            {
                found += 1;
                if !doc.dirty() {
                    doc.cursor = doc.buffer.align((*cursor).clamp(0, doc.buffer.len()));
                }
            }
        }
        if let Some(index) = self
            .documents
            .iter()
            .position(|doc| !doc.private && doc.path.as_ref() == Some(&group.selected))
        {
            let cursor = self.documents[index].cursor;
            self.activate(index);
            if self.document().large.is_none() && !self.document().dirty() {
                self.move_cursor(cursor)
            }
            if let Some(layout) = group.layout {
                if self.ui.writing.get() {
                    self.toggle_writing();
                }
                if self.ui.find_open() {
                    self.dismiss_find();
                }
                self.ui.quick_actions = layout.quick_actions;
                self.ui.toolbar_pins = layout.pins;
                self.ui.restore_tools(&layout.order);
                self.ui
                    .set_project_open(layout.explorer && self.root.is_some());
                self.ui
                    .set_inspector_open(layout.inspector && self.document().large.is_none());
                if self.preferences.minimap.get() != layout.minimap {
                    self.action(Action::ToggleMinimap);
                }
                self.action(Action::Density(layout.compact));
                let find = layout
                    .find
                    .filter(|s| !s.is_empty() && s.len() <= 512 && !s.contains('\0'));
                if let Some(left) = layout.comparison.and_then(|path| {
                    self.documents
                        .iter()
                        .find(|d| {
                            !d.private
                                && d.path.as_ref() == Some(&path)
                                && d.id != self.document().id
                        })
                        .map(|d| d.id)
                }) {
                    let pair = [left, self.document().id];
                    self.compare_document(left);
                    if let Some(find) = find {
                        self.comparisons.restore_find(pair, find);
                    }
                } else if let Some(find) = find {
                    self.restore_query(&find);
                }
            }
            if let Some(path) = group.split
                && let Some(other) = self
                    .documents
                    .iter()
                    .position(|doc| !doc.private && doc.path.as_ref() == Some(&path))
                && other != index
            {
                self.ui.set_split(true);
                self.open_other(other);
                self.pane_names();
            }
        }
        self.ui.notice(&format!(
            "{}  ·  {found} of {} files available",
            group.name,
            group.paths.len()
        ));
        self.schedule_checkpoint();
    }

    pub(super) fn show_directory_changes(
        &mut self,
        result: std::io::Result<crate::directory_diff::Listing>,
    ) {
        let data = match result {
            Ok(list) => list,
            Err(e) => {
                self.error("Cannot compare folders", e);
                return;
            }
        };
        let count = data.items.len();
        let summary = format!("{count} differences · {} unchecked", data.skipped);
        self.ui.notice(&summary);
        if count == 0 {
            return;
        }
        let entries = data
            .items
            .into_iter()
            .map(|(label, left, right)| {
                let choice = match right {
                    Some(other) => Choice::Pair(left, other),
                    None => Choice::Path(left),
                };
                (label, choice)
            })
            .collect();
        self.choices(&format!("Compare folders · {summary}"), entries);
    }

    pub(super) fn show_directory_pair(
        &mut self,
        result: std::io::Result<Box<[crate::files::Loaded; 2]>>,
    ) {
        let pair = match result {
            Ok(data) => *data,
            Err(e) => {
                self.error("Could not compare files", e);
                return;
            }
        };
        let extra = pair
            .iter()
            .filter(|item| {
                !self
                    .documents
                    .iter()
                    .any(|d| d.path.as_ref() == Some(&item.path))
            })
            .map(|f| f.text.len())
            .sum::<usize>();
        if self.documents.len() + self.pending.len() + 3 > documents::MAX_TABS
            || self
                .documents
                .iter()
                .map(|d| d.buffer.len() as usize)
                .sum::<usize>()
                + extra
                > documents::MAX_OPEN_BYTES
        {
            self.ui.notice("Close some tabs to compare these files.");
            return;
        }
        if pair[0].path == pair[1].path
            || pair.iter().any(|f| {
                self.pending.contains_key(&f.path)
                    || self.documents.iter().any(|d| {
                        d.path.as_ref() == Some(&f.path)
                            && (d.dirty()
                                || d.large.is_some()
                                || d.stamp.as_ref() != Some(&f.stamp))
                    })
            })
        {
            self.ui
                .notice("Save edits and reload both files before comparing them.");
            return;
        }
        let [left, right] = pair.map(|file| {
            if let Some(index) = self
                .documents
                .iter()
                .position(|d| d.path.as_ref() == Some(&file.path))
            {
                return index;
            }
            let id = self.next_id();
            self.documents.push(Document::loaded(id, file));
            self.documents.len() - 1
        });
        self.activate(right);
        if self.active == right {
            self.compare_document(self.documents[left].id);
        }
    }

    pub(super) fn local_history(&mut self, clear: bool) {
        let (Some(storage), Some(path)) = (&self.storage, self.document().path.clone()) else {
            self.ui
                .notice("Open a saved file in the main session to use local history.");
            return;
        };
        let folder = storage.history_dir();
        if self.saving_to(&path) {
            self.ui
                .notice("Wait for this save before opening local history.");
            return;
        }
        if clear {
            if self.ui.confirm_change(
                "Clear local history?",
                &format!("Permanently delete local versions of {}?", path.display()),
                "Clear History",
                true,
            ) {
                match crate::history::clear(&folder, &path) {
                    Ok(()) => self.ui.notice("Local versions cleared."),
                    Err(e) => self.error("Cannot clear local history", e),
                }
            }
            return;
        }
        let id = self.document().id;
        let sender = self.sender;
        std::thread::spawn(move || {
            let result = crate::history::versions(&folder, &path);
            sender.send(Message::HistoryList(id, path, result));
        });
    }

    pub(super) fn history_picker(&mut self, versions: Vec<crate::history::Version>) {
        let versions = Arc::new(versions);
        let items = versions
            .iter()
            .enumerate()
            .map(|(at, v)| (v.label.clone(), Choice::History(versions.clone(), at)))
            .collect();
        let file = self
            .document()
            .path
            .as_deref()
            .and_then(|p| {
                p.parent()
                    .and_then(|folder| folder.file_name())
                    .zip(p.file_name())
            })
            .map(|(folder, name)| {
                format!("{} / {}", folder.to_string_lossy(), name.to_string_lossy())
            })
            .unwrap_or_else(|| self.document().name.clone());
        self.choices(&format!("Local History · {file}"), items);
    }

    pub(super) fn choose_compare_source(&mut self) {
        let active = self.document().id;
        let display_path = |path: &Path| {
            self.root
                .as_deref()
                .and_then(|root| path.strip_prefix(root).ok())
                .unwrap_or(path)
                .to_string_lossy()
                .replace(char::is_control, " ")
        };
        let marked = self
            .ui
            .selected_for_compare()
            .filter(|path| Some(path) != self.document().path.as_ref());
        let mut entries = Vec::new();
        if let Some(path) = &marked {
            let open = self
                .documents
                .iter()
                .find(|doc| doc.path.as_ref() == Some(path));
            if open.is_none_or(|doc| !doc.private && !self.pages.contains_key(&doc.id)) {
                entries.push((
                    display_path(path),
                    Choice::CompareMarked(path.clone(), open.is_some_and(|doc| doc.dirty())),
                ));
            }
        }
        entries.push(("Browse for a file…".into(), Choice::CompareBrowse));
        entries.push((
            "Compare Folders…".into(),
            Choice::Action(Action::CompareFolders),
        ));
        if self.document().path.is_some() {
            entries.push(("Last saved version".into(), Choice::CompareSaved));
            entries.push((
                "Local History…".into(),
                Choice::Action(Action::LocalHistory),
            ));
        }
        entries.push(("Clipboard text".into(), Choice::CompareClipboard));
        entries.extend(
            self.documents
                .iter()
                .filter(|doc| {
                    !doc.private
                        && doc.id != active
                        && (marked.is_none() || doc.path != marked)
                        && !self.pages.contains_key(&doc.id)
                        && (doc.large.is_none()
                            || doc
                                .stamp
                                .as_ref()
                                .is_some_and(|stamp| stamp.len() <= crate::files::MAX_EDIT_BYTES))
                        && doc.buffer.len() as usize <= crate::tools::DIFF_BYTES
                })
                .map(|doc| {
                    let label = doc
                        .path
                        .as_deref()
                        .map_or_else(|| doc.name.clone(), display_path);
                    (label, Choice::CompareTab(doc.id, doc.dirty()))
                }),
        );
        self.choices("Choose left side", entries);
    }

    pub(super) fn choose_editor_font(&mut self) {
        let ligatures = self.preferences.ligatures.get();
        let default = crate::fonts::bundled_name(ligatures);
        let (sample, fonts) = crate::fonts::choices(ligatures);
        let mut items = vec![(default.into(), Choice::Font(None, sample))];
        items.extend(
            fonts
                .into_iter()
                .map(|(name, face)| (name.trim().to_owned(), Choice::Font(Some(name), face))),
        );
        self.choices("Editor Font", items);
    }

    pub(super) fn refresh_scope(&mut self, title: &str, rows: Vec<(String, Choice)>) {
        self.palette.items = rows;
        self.ui.palette_caption(title);
        self.refresh_palette(false);
    }
    pub(super) fn choices(&mut self, title: &str, entries: Vec<(String, Choice)>) {
        self.palette.mode = Mode::Choices;
        self.palette.items = entries;
        self.ui.show_palette(title);
        self.refresh_palette(true);
    }

    pub(super) fn choose_theme(&mut self) {
        let mut items: Vec<_> = Theme::ALL
            .into_iter()
            .filter_map(|theme| {
                let name = if theme == Theme::Custom {
                    self.custom_theme.as_ref()?.name.clone()
                } else {
                    theme.label().into()
                };
                Some((name, Choice::Action(Action::Theme(theme))))
            })
            .collect();
        items.extend(
            self.other_themes
                .iter()
                .map(|t| (t.name.clone(), Choice::SavedTheme(t.name.clone(), false))),
        );
        items.push((
            "Import Custom Theme…".into(),
            Choice::Action(Action::ImportTheme),
        ));
        items.push((
            "Export Current Theme…".into(),
            Choice::Action(Action::ExportTheme),
        ));
        if self.custom_theme.is_some() {
            items.push((
                "Remove Imported Theme…".into(),
                Choice::Action(Action::RemoveTheme),
            ));
        }
        self.choices("Theme", items);
    }

    pub(super) fn choose_shortcut(&mut self) {
        self.choices(
            "Remap Shortcut",
            crate::actions::shortcuts::commands()
                .map(|(action, name)| (name.into(), Choice::Remap(action)))
                .collect(),
        );
    }

    fn choose_chord(&mut self, action: Action) {
        use crate::actions::shortcuts;
        let mut choices = vec![("Use profile default".into(), Choice::Bind(action, None))];
        for (index, _, owner) in shortcuts::options() {
            let title = owner.map_or_else(|| shortcuts::key_name(index), str::to_owned);
            choices.push((title, Choice::Bind(action, Some(index))));
        }
        self.choices(
            &format!("Set shortcut for {}", shortcuts::name(action)),
            choices,
        );
    }

    pub(super) fn choose_profile(&mut self) {
        self.choices(
            "Shortcut Profile",
            Profile::ALL
                .into_iter()
                .map(|profile| {
                    (
                        profile.label().into(),
                        Choice::Action(Action::Profile(profile)),
                    )
                })
                .collect(),
        );
    }

    pub(super) fn remember_language(&mut self) {
        let d = self.document();
        let Some((path, root)) = d
            .path
            .as_ref()
            .zip(self.root.as_ref())
            .filter(|(p, root)| !d.private && p.starts_with(root) && d.large.is_none())
        else {
            self.ui
                .notice("Open a file inside the active project first.");
            return;
        };
        let Some(ext) = path
            .extension()
            .and_then(|v| v.to_str())
            .filter(|v| !v.is_empty())
        else {
            self.ui.notice("Choose a file with an extension.");
            return;
        };
        let existing = self
            .language_rules
            .iter()
            .position(|rule| &rule.root == root && rule.extension.eq_ignore_ascii_case(ext));
        let language = d.language().to_owned();
        let clear = existing.is_some_and(|i| self.language_rules[i].language == language);
        if !clear && existing.is_none() && self.language_rules.len() >= 128 {
            self.ui
                .notice("Reset another extension first · 128 saved rules.");
            return;
        }
        let title = if clear {
            format!("Reset *.{ext} to automatic detection?")
        } else {
            format!("Use {language} for *.{ext}?")
        };
        if !self.ui.confirm_change(
            &title,
            &format!(
                "Applies inside {} and its subfolders. Individual tab overrides take precedence.",
                root.display()
            ),
            if clear { "Reset" } else { "Remember" },
            false,
        ) {
            return;
        }
        let rule = crate::languages::ProjectRule {
            root: root.clone(),
            extension: ext.to_ascii_lowercase(),
            language,
        };
        if let Some(index) = existing {
            self.language_rules.remove(index);
        }
        if !clear {
            self.language_rules.push(rule);
        }
        self.documents[self.active].language = None;
        for doc in &mut self.documents {
            doc.project_language = doc
                .path
                .as_deref()
                .filter(|_| !doc.private)
                .and_then(|p| crate::languages::mapped(&self.language_rules, p));
        }
        self.ui.bind_input(self.document());
        self.syntax_base = None;
        self.paint_editor();
        self.highlight_visible_tab();
        self.update_status();
        self.schedule_checkpoint();
    }
    pub(super) fn choose_language(&mut self) {
        let mut languages = vec![("Automatic".into(), Choice::Language(None))];
        languages.extend(
            crate::languages::ALL
                .iter()
                .map(|language| (language.name.into(), Choice::Language(Some(language)))),
        );
        self.choices("Syntax Language", languages);
    }

    pub(super) fn choose_encoding(&mut self, open: bool) {
        if open {
            self.encoding_choices("Open with Encoding", |e| Choice::OpenEncoded(e, None))
        } else {
            self.encoding_choices("Save Encoding", |e| Choice::Action(Action::Encoding(e)))
        }
    }

    pub(super) fn retry_encoding(&mut self, path: PathBuf) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.encoding_choices(&format!("Open with Encoding · {name}"), |e| {
            Choice::OpenEncoded(e, Some(path.clone()))
        });
    }

    fn encoding_choices(&mut self, title: &str, select: impl Fn(Encoding) -> Choice) {
        let encodings = [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
            Encoding::Windows1252,
            Encoding::Latin1,
            Encoding::ShiftJis,
        ];
        self.choices(
            title,
            encodings
                .into_iter()
                .map(|encoding| (encoding.label().into(), select(encoding)))
                .collect(),
        );
    }

    pub(super) fn choose_indentation(&mut self, width_only: bool) {
        use crate::indent::{Indent, Style};
        let Some((index, _)) = self.indent_target() else {
            self.ui.notice("Choose an editable document first.");
            return;
        };
        let doc = &self.documents[index];
        let current = doc.buffer.indent();
        let mut rows = Vec::new();
        let title = if width_only {
            for width in 1..=16 {
                let label = if width == 1 {
                    "1 column".into()
                } else {
                    format!("{width} columns")
                };
                rows.push((
                    label,
                    Choice::Indent(
                        doc.id,
                        Indent {
                            tab_width: width,
                            ..current
                        },
                    ),
                ));
            }
            "Change Tab Width"
        } else {
            let command = |a| (crate::actions::shortcuts::name(a).into(), Choice::Action(a));
            rows.push(command(Action::SelectTabWidth));
            if doc.path.is_some() && !doc.private {
                rows.push(command(Action::ProjectIndent));
            }
            rows.push((
                "Automatic · Language defaults".into(),
                Choice::Indent(doc.id, Indent::default()),
            ));
            if current != Indent::default() && current.style == Style::Automatic {
                rows.push((
                    format!("{} · Tab width {}", current.label(), current.tab_width),
                    Choice::Indent(doc.id, current),
                ));
            }
            for step in [2, 4, 8, 3, 1, 5, 6, 7, 9, 10, 11, 12, 13, 14, 15, 16] {
                // Keep an independent tab stop when changing the step. Offer each
                // size once so that choosing the current row cannot reset it.
                let width = if current.step == current.tab_width {
                    step
                } else {
                    current.tab_width
                };
                for style in [Style::Spaces, Style::Tabs] {
                    let rules = Indent::new(style, step, width);
                    let label = if rules == current && width != step {
                        format!("{} · Tab width {width}", rules.label())
                    } else {
                        rules.label()
                    };
                    rows.push((label, Choice::Indent(doc.id, rules)));
                }
            }
            "Change Indentation"
        };
        self.choices(title, rows);
    }

    pub(super) fn choose_line_endings(&mut self) {
        self.choices(
            "Line Endings",
            [
                ("LF (Unix and macOS)", LineEnding::Lf),
                ("CRLF (Windows)", LineEnding::CrLf),
                ("CR (Classic Mac)", LineEnding::Cr),
            ]
            .into_iter()
            .map(|(label, eol)| (label.into(), Choice::Action(Action::LineEnding(eol))))
            .collect(),
        );
    }
}

impl Editor {
    pub(super) fn save_named(&mut self, action: Action) {
        if self.storage.is_none() {
            self.ui
                .notice("Use the main session to save macros and rules.");
            return;
        }
        if action == Action::SaveRule {
            let Some(view) = self
                .pages
                .get(&self.document().id)
                .and_then(|page| page.comparison.as_ref())
            else {
                self.ui
                    .notice("Open a comparison and select JSON, CSV or TSV by key.");
                return;
            };
            let Some(rule) = view
                .options()
                .filter(|rule| !rule.key.trim().is_empty() && view.is_current())
            else {
                self.ui
                    .notice("Compare by key and wait for a valid result first.");
                return;
            };
            Self::store_named(
                &mut self.ui,
                &mut self.library.rules,
                "Comparison Rule",
                rule,
            );
        } else {
            if self.recorder.active || self.tool_running || self.recorder.steps.is_empty() {
                self.ui.notice("Finish recording at least one edit first.");
                return;
            }
            Self::store_named(
                &mut self.ui,
                &mut self.library.macros,
                "Macro",
                self.recorder.steps.clone(),
            );
        }
        self.schedule_checkpoint();
    }

    fn store_named<T: serde::Serialize>(
        ui: &mut crate::ui::Ui,
        items: &mut Vec<crate::recipe::Named<T>>,
        kind: &str,
        value: T,
    ) {
        if serde_json::to_vec(&value).map_or(true, |bytes| bytes.len() > 65536) {
            ui.notice("Saved items can use up to 64 KiB each.");
            return;
        }
        let Some(raw) = ui.prompt(&format!("Save {kind}"), "Name", "", "Save") else {
            return;
        };
        let name = raw.trim().to_owned();
        if name.is_empty() || name.len() > 80 || name.contains(char::is_control) {
            ui.notice("Choose a single-line name up to 80 bytes.");
            return;
        }
        if let Some(existing) = items.iter_mut().find(|item| item.name == name) {
            if !ui.confirm_change(&format!("Replace saved {kind}?"), &name, "Replace", false) {
                return;
            }
            existing.value = value;
        } else {
            if items.len() >= 32 {
                ui.notice("Delete an entry before saving another. Limit 32.");
                return;
            }
            items.push(crate::recipe::Named {
                name: name.clone(),
                value,
                shortcut: None,
            });
            items.sort_by(|a, b| a.name.cmp(&b.name));
        }
        ui.notice(&format!("Saved {name}"));
    }

    pub(super) fn named_choices(&mut self, action: Action) {
        if matches!(action, Action::Rules | Action::DeleteRule) {
            let mut items = Vec::new();
            if action == Action::Rules {
                if self
                    .pages
                    .get(&self.document().id)
                    .and_then(|page| page.comparison.as_ref())
                    .is_none()
                {
                    self.ui.notice("Open a comparison to apply a rule.");
                    return;
                }
                items.push((
                    "Save Current Rule…".into(),
                    Choice::Action(Action::SaveRule),
                ));
                if !self.library.rules.is_empty() {
                    items.push(("Delete Rule…".into(), Choice::Action(Action::DeleteRule)))
                }
            }
            items.extend(self.library.rules.iter().enumerate().map(|(i, item)| {
                (
                    item.name.clone(),
                    Choice::Rule(i, action == Action::DeleteRule),
                )
            }));
            if items.is_empty() {
                self.ui.notice("No saved rules yet.");
                return;
            }
            self.choices(
                if action == Action::Rules {
                    "Comparison Rules"
                } else {
                    "Delete Comparison Rule"
                },
                items,
            );
            return;
        }
        if self.library.macros.is_empty() {
            self.ui
                .notice("Record some edits and use Save Recorded Macro first.");
            return;
        }
        let title = match action {
            Action::AppendMacro => "Append Macro",
            Action::RenameMacro => "Rename Macro",
            Action::LoadMacro => "Load Macro",
            Action::AssignMacro => "Assign Shortcut",
            Action::DeleteMacro => "Delete Macro",
            _ => "Run Macro",
        };
        self.choices(
            title,
            self.library
                .macros
                .iter()
                .enumerate()
                .map(|(i, item)| (item.name.clone(), Choice::Macro(i, action)))
                .collect(),
        );
    }

    pub(super) fn select_rule(&mut self, i: usize, delete: bool) {
        let id = self.document().id;
        let Some(item) = self.library.rules.get(i) else {
            return;
        };
        if delete {
            if self
                .ui
                .confirm_change("Delete comparison rule?", &item.name, "Delete", true)
            {
                self.library.rules.remove(i);
                self.schedule_checkpoint();
            }
        } else if let Some(view) = self
            .pages
            .get_mut(&id)
            .and_then(|page| page.comparison.as_mut())
        {
            view.use_rule(&item.value);
        }
    }

    pub(super) fn select_macro(&mut self, i: usize, action: Action) {
        let Some(item) = self.library.macros.get(i) else {
            return;
        };
        if action == Action::RenameMacro {
            let Some(raw) = self.ui.prompt("Rename Macro", "Name", &item.name, "Rename") else {
                return;
            };
            let name = raw.trim();
            if name.is_empty()
                || name.len() > 80
                || name.contains(char::is_control)
                || self
                    .library
                    .macros
                    .iter()
                    .enumerate()
                    .any(|(index, m)| index != i && m.name == name)
            {
                self.ui
                    .notice("Use a unique single-line name of up to 80 bytes.");
                return;
            }
            self.library.macros[i].name = name.into();
            self.library.macros.sort_by(|a, b| a.name.cmp(&b.name));
            self.schedule_checkpoint();
        } else if action == Action::AppendMacro {
            match self.recorder.append(&item.value) {
                Ok(()) => self.ui.notice(&format!(
                    "{} steps ready to replay or save.",
                    self.recorder.steps.len()
                )),
                Err(problem) => self.ui.notice(problem),
            }
        } else if action == Action::DeleteMacro {
            if self
                .ui
                .confirm_change("Delete saved macro?", &item.name, "Delete", true)
            {
                self.library.macros.remove(i);
                self.schedule_checkpoint();
            }
        } else if action == Action::AssignMacro {
            let mut items = vec![("No shortcut".into(), Choice::Binding(i, None))];
            for slot in 1..=9 {
                let name = self
                    .library
                    .slot(slot)
                    .map(|index| format!("    ·    {}", self.library.macros[index].name))
                    .unwrap_or_default();
                items.push((format!("Slot {slot}{name}"), Choice::Binding(i, Some(slot))));
            }
            self.choices(&format!("Shortcut for {}", item.name), items);
        } else if self.recorder.active || self.tool_running {
            self.ui
                .notice("Finish the current recording or command first.");
        } else {
            self.recorder.steps = item.value.clone();
            if action == Action::PlayMacro {
                self.action(Action::RunMacro)
            } else {
                self.ui.notice(&format!(
                    "Loaded {} · Replay or review in a folder.",
                    item.name
                ))
            }
        }
    }

    pub(super) fn assign_macro(&mut self, i: usize, slot: Option<u8>) {
        if i >= self.library.macros.len() {
            return;
        }
        if let Some(previous) = slot.and_then(|n| self.library.slot(n))
            && previous != i
            && !self.ui.confirm_change(
                "Reassign shortcut?",
                &self.library.macros[previous].name,
                "Reassign",
                false,
            )
        {
            return;
        }
        self.library.assign(i, slot);
        self.schedule_checkpoint();
        self.ui.notice("Macro shortcut updated.");
    }
}

impl Editor {
    pub(super) fn choose_note(&mut self, create: bool) {
        let Some(base) = self.scratch_path.as_ref().and_then(|p| p.parent()) else {
            self.ui.notice("Scratchpads require a writable session.");
            return;
        };
        if !create {
            let items = crate::session::notes(base)
                .into_iter()
                .filter(|p| p.is_file() && !p.is_symlink())
                .map(|p| {
                    (
                        p.file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                        Choice::Path(p),
                    )
                })
                .collect::<Vec<_>>();
            if items.is_empty() {
                self.scratchpad()
            } else {
                self.choices("Scratchpads", items)
            }
            return;
        }
        let Some(name) = self
            .ui
            .prompt("New Scratchpad", "Local note name", "", "Create")
        else {
            return;
        };
        let name = name.trim();
        if name.is_empty()
            || name.len() > 80
            || name.starts_with('.')
            || name.contains(['/', ':', '\\'])
            || name.chars().any(char::is_control)
        {
            self.ui
                .notice("Use a short file name without path separators.");
            return;
        }
        let folder = base.join("Scratchpads");
        if folder.is_symlink() || std::fs::create_dir_all(&folder).is_err() {
            self.ui.notice("Cannot access scratchpad storage.");
            return;
        }
        let path = folder.join(format!("{name}.md"));
        if path.is_symlink() {
            self.ui.notice("Cannot follow a link.");
            return;
        }
        if !path.exists()
            && let Err(err) = crate::files::write_checked(&path, None, b"", true)
        {
            self.error("Could not create note", err);
            return;
        }
        self.open(path);
    }
}

impl Editor {
    pub(super) fn paste_choices(
        &mut self,
        id: u64,
        revision: u64,
        pos: i32,
        selection: Option<std::ops::Range<i32>>,
        text: String,
    ) {
        use crate::paste;
        let doc = self.document();
        if doc.id != id || doc.buffer.revision() != revision || doc.read_only || doc.large.is_some()
        {
            return;
        }
        let range = selection.unwrap_or(pos..pos);
        if text.is_empty()
            || text.len() > crate::tools::MAX_BYTES
            || range.len() > crate::tools::MAX_BYTES
            || text.contains('\0')
        {
            self.ui.notice("Use text and a selection up to 2 MiB.");
            return;
        }
        let input = Arc::new(paste::Input {
            id,
            revision,
            range,
            text: if text.contains('\r') {
                text.replace("\r\n", "\n").replace('\r', "\n")
            } else {
                text
            },
            tree: Default::default(),
        });
        if !self.ui.palette_input.visible_r() && self.settings_overlay.is_none() {
            self.paste_menu(input);
        }
    }

    fn paste_menu(&mut self, input: Arc<crate::paste::Input>) {
        if !self.paste_target(&input) {
            self.close_palette();
            self.ui
                .notice("Paste destination changed. Use Paste Special again.");
            return;
        }
        let selection = !input.range.is_empty();
        let mut entries = Vec::new();
        for (name, kind) in crate::paste::kinds(&input.text, selection) {
            entries.push((name.to_owned(), Choice::Paste(kind, input.clone())));
            if matches!(
                kind,
                crate::paste::Kind::Builtin(crate::tools::Tool::JsonFormat)
            ) {
                entries.push((
                    "Browse JSON to paste a value…".into(),
                    Choice::PasteTree(input.clone(), Vec::new()),
                ));
            }
        }
        self.choices(
            if selection {
                "Paste Special · Replace selection"
            } else {
                "Paste Special"
            },
            entries,
        );
    }
}
