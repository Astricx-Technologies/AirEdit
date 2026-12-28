#[cfg(target_os = "macos")]
pub(crate) mod accessibility;
#[cfg(windows)]
#[path = "editor/windows_accessibility.rs"]
pub(crate) mod accessibility;
#[cfg(any(windows, test))]
mod accessible_text;
mod capture;
mod closing;
mod compare_jobs;
mod create;
mod daily;
mod data;
mod documents;
mod editing;
mod export_pdf;
mod file_menu;
mod find;
pub(crate) mod focus;
mod folder_replace;
mod folding;
mod hex;
mod large_file;
mod lens;
mod multi_edit;
mod palette;
mod reading;
mod recovery;
mod review;
mod save_all;
mod saving;
mod snapshots;
pub(crate) use palette::{ChangesResult, KeyResult, TimelineResult, TreeResult};
pub(crate) use saving::Written;
pub(crate) use watching::Report;
mod settings;
mod split;
mod tab_styles;
mod tabs;
mod updater;
mod utilities;
pub(crate) mod visual_qa;
mod watching;
mod workbench;
mod writing;
pub(crate) use editing::InputTarget;
pub use editing::SmartInput;
pub(crate) use folding::{Display as FoldDisplay, Region as FoldRegion, State as FoldState};

use crate::{
    actions::{Action, Message},
    buffer::Buffer,
    document::Document,
    session::{Session, Storage, Theme},
    syntax,
    ui::{EDITOR_FONT, EDITOR_SIZE, TabInfo, Ui},
    workspace::Index,
};
use find::Find;
use fltk::{
    app::{self, Sender},
    prelude::*,
};
use palette::PaletteState;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, atomic::AtomicU64},
};

pub struct Editor {
    pub ui: Ui,
    sender: Sender<Message>,
    documents: Vec<Document>,
    active: usize,
    next_id: u64,
    pending: HashMap<PathBuf, documents::Pending>,
    opening: documents::Opening,
    grids: HashMap<u64, crate::workbench::grid::Grid>,
    pages: HashMap<u64, crate::workbench::Page>,
    comparisons: compare_jobs::Queue,
    trusted_repositories: HashSet<PathBuf>,
    settings_overlay: Option<crate::workbench::Page>,
    settings_return: Option<fltk::widget::Widget>,
    settings_slide: crate::motion::Slide,
    preferences: crate::workbench::SettingsState,
    reduce_motion: bool,
    style_pending: bool,
    pdf_path: Option<PathBuf>,
    pending_line: Option<(PathBuf, i32, Option<crate::folder::Hit>)>,
    loader: crate::launch::Requests,
    root: Option<PathBuf>,
    index: Arc<Index>,
    index_generation: Arc<AtomicU64>,
    index_loading: bool,
    find: Find,
    palette: PaletteState,
    theme: Theme,
    custom_theme: Option<crate::theme::Custom>,
    other_themes: Vec<crate::theme::Custom>,
    editor_font: Option<String>,
    editor_size: i32,
    recent_files: Vec<PathBuf>,
    recently_closed: Vec<PathBuf>,
    groups: Vec<crate::session::Workspace>,
    restoring: Option<crate::session::Workspace>,
    page_edits: HashMap<u64, crate::large::Patch>,
    writing_page: Option<u64>,
    saves: HashMap<u64, saving::Job>,
    batch: save_all::Batch,
    recent_tabs: bool,
    language_rules: Vec<crate::languages::ProjectRule>,
    tab_history: Vec<u64>,
    tab_cycle: Vec<u64>,
    note_failures: HashSet<u64>,
    language_servers: HashMap<String, PathBuf>,
    requesting_language: bool,
    library: crate::recipe::Library,
    recorder: crate::recipe::Recorder,
    tool_running: bool,
    auto_indent: bool,
    pair_brackets: bool,
    disable_word_highlight: bool,
    disable_paste_hints: bool,
    lens: Option<lens::Lens>,
    lens_serial: u64,
    lens_busy: bool,
    snapshots: HashMap<u64, snapshots::Track>,
    word_wrap: bool,
    styles: Buffer,
    rendered_styles: Vec<u8>,
    highlighter: syntax::Queue,
    syntax_base: Option<(u64, String, u64, Vec<u8>)>,
    tab_styles: tab_styles::Recent,
    syntax_timer: bool,
    syntax_generation: u64,
    syntax_worker: bool,
    syntax_again: bool,
    last_position: Option<(u64, u64, i32)>,
    tab_dirty: bool,
    writing: writing::State,
    history_paused: bool,
    updater: updater::State,
    storage: Option<Storage>,
    secondary_store: Option<Storage>,
    pub exit_on_last_close: bool,
    capture: crate::capture::Capture,
    scratch_path: Option<PathBuf>,
    counts_pending: bool,
    selected: daily::Selected,
    review: review::State,
    pending_quit: Option<(u64, saving::QuitPlan)>,
    checkpoint_timer: bool,
    checkpoint_copy: Option<recovery::Batch>,
    checkpoint_generation: u64,
    checkpoint_writer: Option<std::thread::JoinHandle<std::io::Result<()>>>,
    checkpoint_error: bool,
    multi_state: multi_edit::State,
    folding: folding::View,
    parked_pane: Option<split::Parked>,
    large_state: large_file::State,
    folder_state: folder_replace::State,
    disk_watch: watching::Watch,
}

impl Editor {
    pub fn new(
        sender: Sender<Message>,
        startup: crate::session::Startup,
        reader: crate::launch::Reader,
    ) -> Self {
        use crate::session::Startup;
        let demo = matches!(startup, Startup::Demo);
        let mut warnings = Vec::new();
        let extra = matches!(startup, Startup::Extra { .. });
        let (mut storage, session) = startup.finish(&mut warnings);
        let secondary_store = if extra { storage.take() } else { None };
        crate::actions::shortcuts::restore(&session.view.shortcuts);
        crate::startup_mark("session");
        let mut ui = Ui::new(sender, session.view.theme, session.view.profile);
        ui.quick_actions = session.view.quick_actions.unwrap_or(cfg!(windows));
        ui.toolbar_pins = session.view.toolbar_pins;
        ui.restore_tools(&session.view.toolbar_order);
        crate::startup_mark("controls");
        let loader = reader.attach(sender);
        let (highlighter, syntax_jobs) = syntax::Queue::channel();
        std::thread::spawn(move || {
            let mut highlighter = syntax::Highlighter::default();
            for next in syntax_jobs {
                let (job, styles) = match highlighter.process(next) {
                    syntax::Outcome::Released => continue,
                    syntax::Outcome::Cancelled => {
                        sender.send(Message::HighlightCancelled);
                        continue;
                    }
                    syntax::Outcome::Ready(request, styles) => (request, styles),
                };
                // Fold discovery scans the same bounded snapshot as tokenization.
                // Both results must pass the same version check before display.
                let regions = folding::parse(&job.text, &job.language, Some(&styles));
                let outline = job
                    .map_tab_width
                    .map(|tab| crate::ui::Outline::read(&job.text, &styles, tab));
                sender.send(Message::HighlightReady(
                    job.id,
                    job.language,
                    job.revision,
                    styles,
                    regions,
                    outline,
                ));
            }
        });
        let mut state = Self {
            settings_overlay: None,
            settings_return: None,
            settings_slide: Default::default(),
            ui,
            sender,
            documents: Vec::new(),
            active: 0,
            next_id: 0,
            pending: HashMap::new(),
            opening: Default::default(),
            grids: HashMap::new(),
            pages: HashMap::new(),
            comparisons: Default::default(),
            trusted_repositories: HashSet::new(),
            preferences: Default::default(),
            reduce_motion: session.view.reduce_motion,
            style_pending: false,
            pdf_path: None,
            pending_line: None,
            loader,
            root: session.root.filter(|root| root.is_dir()),
            index: Arc::default(),
            index_generation: Arc::default(),
            index_loading: false,
            find: Find::default(),
            palette: PaletteState::default(),
            theme: session.view.theme,
            editor_size: session.view.code_size(),
            custom_theme: session.view.custom_theme,
            other_themes: session
                .view
                .other_themes
                .into_iter()
                .take(crate::theme::MAX_CUSTOM - 1)
                .collect(),
            editor_font: session.view.editor_font,
            groups: session.workspaces.into_iter().take(25).collect(),
            restoring: None,
            page_edits: HashMap::new(),
            writing_page: None,
            saves: HashMap::new(),
            batch: Default::default(),
            recent_tabs: session.view.recent_tabs,
            language_rules: session.language_rules.into_iter().take(128).collect(),
            tab_history: Vec::new(),
            tab_cycle: Vec::new(),
            note_failures: HashSet::new(),
            language_servers: HashMap::new(),
            requesting_language: false,
            library: session.library,
            recorder: Default::default(),
            tool_running: false,
            auto_indent: session.view.auto_indent.unwrap_or(true),
            pair_brackets: session.view.pair_brackets,
            disable_word_highlight: session.view.disable_word_highlight,
            disable_paste_hints: session.view.disable_paste_hints,
            lens: None,
            lens_serial: 0,
            lens_busy: false,
            snapshots: HashMap::new(),
            recent_files: session
                .recent_files
                .into_iter()
                .take(tabs::RECENT_LIMIT)
                .collect(),
            recently_closed: session
                .recently_closed
                .into_iter()
                .take(tabs::RECENT_LIMIT)
                .collect(),
            word_wrap: session.view.word_wrap,
            styles: Buffer::new("", false),
            rendered_styles: Vec::new(),
            highlighter,
            syntax_base: None,
            tab_styles: tab_styles::Recent::default(),
            syntax_timer: false,
            syntax_generation: 0,
            syntax_worker: false,
            syntax_again: false,
            last_position: None,
            tab_dirty: false,
            writing: writing::State::new(session.snippets),
            history_paused: session.history_paused,
            updater: updater::State::new(session.updates),
            capture: Default::default(),
            scratch_path: storage.as_ref().map(Storage::scratchpad),
            storage,
            secondary_store,
            exit_on_last_close: false,
            counts_pending: false,
            selected: Default::default(),
            review: review::State::default(),
            pending_quit: None,
            checkpoint_timer: false,
            checkpoint_copy: None,
            checkpoint_generation: 0,
            checkpoint_writer: None,
            checkpoint_error: false,
            multi_state: multi_edit::State::default(),
            folding: folding::View::new(),
            parked_pane: None,
            large_state: large_file::State::default(),
            folder_state: folder_replace::State::default(),
            disk_watch: watching::Watch::new(),
        };
        let mut recovered_sheets = Vec::new();
        for (index, mut draft) in session
            .tabs
            .into_iter()
            .take(documents::MAX_TABS)
            .enumerate()
        {
            let id = state.next_id();
            let sheet = draft
                .sheet
                .take()
                .filter(|_| draft.text.is_some() && draft.path.is_none());
            let clean = draft.sheet_clean;
            match Document::recover(id, draft) {
                Ok(mut document) => {
                    if index <= session.active {
                        state.active = state.documents.len();
                    }
                    if let Some(sheet) = sheet {
                        if clean {
                            document.mark_applied()
                        }
                        state.folder_state.sheets.insert(id, sheet.clone());
                        recovered_sheets.push((id, sheet));
                    }
                    state.documents.push(document);
                }
                Err(error) => {
                    warnings.push(format!("A session tab could not be reopened: {error}"))
                }
            }
        }
        crate::startup_mark("restored buffers");
        if !recovered_sheets.is_empty() {
            std::thread::spawn(move || {
                for (id, sheet) in recovered_sheets {
                    sender.send(Message::RecoveredSheet(id, sheet.check_sources()));
                }
            });
        }
        if demo {
            let id = state.next_id();
            state.documents.push(Document::untitled(
                id,
                "field-notes.md".into(),
                DEMO_NOTE,
                true,
            ));
            let id = state.next_id();
            state.documents.push(Document::untitled(
                id,
                "settings.json".into(),
                "{\n  \"theme\": \"White\",\n  \"word_wrap\": false\n}\n",
                false,
            ));
            let id = state.next_id();
            state.documents.push(Document::untitled(
                id,
                "Untitled".into(),
                "A new draft\n",
                true,
            ));
        }
        if state.documents.is_empty() {
            let id = state.next_id();
            state
                .documents
                .push(Document::untitled(id, "Untitled".into(), "", false));
        }
        state.ui.restore_project_preferences(
            session.view.project_width,
            session.view.follow_active_file,
        );
        state.preferences.compact.set(session.view.compact);
        state
            .preferences
            .reduce_motion
            .set(session.view.reduce_motion);
        state
            .preferences
            .ligatures
            .set(session.view.ligatures.unwrap_or_default());
        state
            .preferences
            .spacing
            .set(session.view.line_spacing.clamp(0, 9));
        state.preferences.recover_json.set(session.recover_json);
        state
            .preferences
            .ask_before_quit
            .set(session.ask_before_quit);
        state.preferences.clip_history = state.ui.clips.setting();
        state.preferences.minimap.set(session.view.minimap);
        state.ui.set_minimap(session.view.minimap);
        state.preferences.accent.set(session.view.accent);
        crate::motion::reduce_motion(session.view.reduce_motion);
        state.ui.set_density(session.view.compact);
        state.ui.set_split(session.split_editor);
        state.bind_active();
        crate::startup_mark("attached document");
        state
            .ui
            .set_display_marks(session.view.show_whitespace, session.view.indent_guides);
        crate::fonts::apply_code_font(
            state.editor_font.as_deref(),
            state.preferences.ligatures.get(),
        );
        crate::startup_mark("editor font");
        state.ui.set_editor_size(state.editor_size);
        state
            .ui
            .set_editing_options(state.auto_indent, state.pair_brackets);
        state.ui.update_shortcuts();
        state.set_theme(session.view.theme);
        if state.root.is_some() {
            state.start_index();
        }
        if !demo && state.recovery_store().is_none() {
            state.ui.warn_no_recovery();
        }
        if let Some(key) = session.capture_key
            && crate::capture::KEYS.contains(&key)
            && let Err(e) = state.capture.configure(sender, Some(key))
        {
            state.capture.unavailable = Some(key);
            warnings.push(format!(
                "Scratchpad shortcut unavailable. Retry in Settings. {e}"
            ));
        }
        if let Some(warning) = warnings.last() {
            state.ui.notice(warning);
        }
        state
    }

    pub fn show(&mut self) {
        self.ui.window.show();
        crate::startup_mark("window shown");
        crate::theme::apply_window(&self.ui.window, self.ui.colors.get().theme);
        crate::startup_mark("native appearance");
        self.schedule_update_check();
        let _ = self.ui.editor.take_focus();
    }

    pub fn page_loaded(&self) -> bool {
        self.document().large.is_some() && self.document().buffer.len() > 0
    }

    pub fn open_stdin(&mut self, text: &str) -> bool {
        if self.documents.len() == 1 && self.saves.is_empty() && self.document().is_placeholder() {
            self.ui.bind_buffer(None);
            self.documents[0] = Document::untitled(self.next_id(), "stdin".into(), text, true);
            self.bind_active();
            self.schedule_checkpoint();
            true
        } else {
            self.open_draft("stdin".into(), text)
        }
    }

    pub fn open(&mut self, path: PathBuf) {
        self.start_open(path, None);
    }

    pub fn handle(&mut self, message: Message) {
        self.sync_folds();
        match message {
            Message::UtilityTick(id) => self.reading_tick(id),
            Message::InspectLog(id) => self.inspect_log(id),
            Message::LogRead(id, result) => self.log_ready(id, result),
            Message::CompareLog(id) => self.compare_log(id),
            Message::CopyNewMatches(id) => self.copy_new_matches(id),
            Message::PinLog(id) => self.pin_log(id),
            Message::UpdateTick => self.update_tick(),
            Message::UpdateDone(outcome) => self.update_done(outcome),
            Message::ReviewUpdate => self.review_update(),
            Message::Pasted(origin, start) => self.suggest_paste(origin, start),
            Message::Lens(token, request) => self.lens_request(token, request),
            Message::LensReady(token, result) => self.finish_lens(token, result),
            Message::VisualTick => (),
            Message::SettingsFrame => self.settings_frame(),
            Message::DismissSettings => self.dismiss_settings(true),
            Message::SearchSettings => {
                self.dismiss_settings(false);
                self.search_settings();
            }
            Message::TabFrame => self.ui.tab_frame(),
            Message::TreeReady(result) => self.finish_tree(*result),
            Message::SpellingReady(generation, tab, path, language) => {
                self.spelling_ready(generation, tab, &path, language)
            }
            Message::PdfReady(result) => self.pdf_ready(result),
            Message::ProjectStyleReady(preview) => self.project_style_ready(*preview),
            Message::ProjectIndentReady(result) => self.project_indent_ready(*result),
            Message::ProjectFrame => self.ui.project_frame(),
            Message::MoveInspector(back) => self.ui.move_inspector_focus(back),
            Message::ProjectFilter(event) => self.ui.filter_project(event),
            Message::ResizeProject => {
                if let Some((width, finish)) = self.ui.take_project_drag() {
                    self.resize_project(Some(width), finish);
                }
            }
            Message::RememberProject => self.schedule_checkpoint(),
            Message::FitProject => self.resize_project(Some(self.ui.project_fit_width()), true),
            Message::ResetProjectWidth => self.resize_project(None, true),
            Message::RefreshProject => self.start_index(),
            Message::BrowseFolder(path) => self.browse_folder(path),
            Message::FolderMenu(path, x, y) => self.project_folder_menu(path, x, y),
            Message::CreateIn(path, kind) => self.begin_create(Some(path), kind),
            Message::CreateCancel(id) => {
                self.ui.end_name(id, None);
            }
            Message::CreateSubmit(id) => self.submit_create(id),
            Message::Created(id, path, kind, result) => self.finish_create(id, path, kind, result),
            Message::SearchFolder(path, replace) => self.search_in_folder(path, replace),
            Message::FileMenu(path, x, y) => self.project_menu(path, x, y),
            Message::FileHistory(path) => self.open_file_history(path),
            Message::OpenHex(path) => self.open_hex(path),
            Message::Inspect(id, event) => self.hex_event(id, event),
            Message::FileCompare(path, id) => self.compare_project_file(path, id),
            Message::CopyPath(path) => app::copy(&file_menu::display_path(&path)),
            Message::RevealPath(path) => {
                if let Err(error) = file_menu::reveal(&path) {
                    self.error("Could not show the file", error);
                }
            }
            Message::SelectComparison(path) => self.select_comparison(path),
            Message::FileTarget(path, intent) => self.file_target(path, intent),
            Message::Do(action) => self.action(action),
            Message::OpenPath(path) => self.open(path),
            Message::InitialTurn(resume) => {
                app::add_timeout3(0.001, move |_| {
                    let _ = resume.send(());
                });
            }
            Message::InitialTab(path) => {
                self.arrival(|editor, focus| editor.open_resolved(path, None, None, focus));
                crate::startup_mark("existing tab handled");
            }
            Message::InitialFolder(path) => {
                self.arrival(|editor, focus| editor.initial_folder(path, focus))
            }
            Message::InitialFile(path, result) => {
                self.arrival(|editor, focus| editor.open_resolved(path, None, Some(result), focus));
                crate::startup_mark("initial file handled");
            }
            Message::FullText(id, path, follow_up, result) => {
                self.finish_entire(id, path, follow_up, result)
            }
            Message::Capture(id) => self.capture_text(id),
            Message::EndCapture => self.end_capture(),
            Message::LoadFinished(path, loaded) => {
                self.finish_open(path.clone(), loaded);
                self.finish_workspace();
                if self
                    .pending_line
                    .as_ref()
                    .is_some_and(|(target, ..)| *target == path)
                {
                    let (_, line, hit) = self.pending_line.take().expect("requested location");
                    if self.document().path.as_ref() == Some(&path) {
                        self.jump_to_result(line, hit);
                    }
                }
            }
            Message::ScrollTabs(steps) => self.ui.scroll_tabs(steps),
            Message::PanTabs(points) => self.ui.pan_tabs(points),
            Message::Tab(id) => {
                if let Some(index) = self.tab_index(id) {
                    self.activate(index)
                }
            }
            Message::TabClose(id) => {
                if let Some(index) = self.tab_index(id) {
                    self.close(index)
                }
            }
            Message::TabCommand(id, pick) => self.tab_command(id, pick),
            Message::TabMenu(id) => {
                if let Some(index) = self.tab_index(id) {
                    self.tab_menu(index)
                }
            }
            Message::TabReorder(id, target, after) => self.drop_tab(id, target, after),
            Message::TabEdge => self.ui.tab_edge(),
            Message::FindChanged(generation) => {
                if generation == self.ui.find_generation() {
                    self.schedule_find(true);
                }
            }
            Message::ReplacementChanged(generation) => {
                if generation == self.ui.find_generation() {
                    self.cancel_replacement();
                }
            }
            Message::RefreshFind => self.find_timer(),
            Message::PumpFind => self.pump_find(),
            Message::FindSide(side) => self.choose_find_side(side),
            Message::EndTabCycle => self.tab_cycle.clear(),
            Message::MeasureSelection => {
                self.selected.pending = false;
                if self.selected.advance(
                    self.document().id,
                    self.document().buffer.clone(),
                    self.sender,
                ) {
                    self.update_status();
                }
            }
            Message::TextCounts(id, revision, selection, counts) => {
                self.counts_pending = false;
                if self.document().id == id
                    && self.document().buffer.revision() == revision
                    && self.selection() == selection
                {
                    self.ui.notice(&counts);
                }
            }
            Message::Resolve(id, choice) => self.resolve(id, choice),
            Message::RefreshReview => {
                self.review.scheduled = false;
                self.refresh_review();
            }
            Message::CopyReview => self.copy_review(),
            Message::DiskReview(id, revision, result) => {
                self.show_disk_review(id, revision, result)
            }
            Message::QuickReady(id, entries) => self.quick_ready(id, entries),
            Message::SearchStart(id) => self.begin_search(id),
            Message::SearchRead(id, index, from, reply) => self.search_read(id, index, from, reply),
            Message::SearchLocal(id, hits, grant) => self.search_local(id, hits, grant),
            Message::SearchReveal(id) => self.search_reveal(id),
            Message::SearchProgress(id) => self.search_progress(id),
            Message::SearchDone(id, hits) => self.search_done(id, hits),
            Message::PaletteChanged => self.refresh_palette(true),
            Message::PalettePick(index) => self.pick_palette(index),
            Message::PaletteMove(delta) => self.move_palette(delta),
            Message::JsonBranch(forward) => self.step_json_branch(forward),
            Message::PaletteClose => self.close_palette(),
            Message::WorkspaceReady(generation, index, tree) => {
                self.finish_index(generation, index, tree)
            }
            Message::Highlight(generation) => {
                if self.syntax_timer && generation == self.syntax_generation {
                    self.start_highlight();
                }
            }
            Message::HighlightCancelled => self.finish_highlight(),
            Message::HighlightReady(id, language, revision, styles, regions, outline) => {
                let document = self.document();
                if document.id == id
                    && document.buffer.revision() == revision
                    && document.language() == language
                {
                    let parsed = (id, language, revision, styles);
                    if !document.private && document.large.is_none() {
                        self.tab_styles.remember(&parsed);
                    }
                    self.syntax_base = Some(parsed);
                    self.update_regions(regions);
                    if self.preferences.minimap.get() && !self.ui.split() {
                        if let Some(outline) = outline.filter(|map| {
                            map.tab_width() == self.document().buffer.indent().tab_width
                        }) {
                            self.ui.minimap_outline(Some((id, revision, outline)));
                        } else {
                            // The preference or tab stops changed while parsing.
                            self.refresh_minimap();
                        }
                    }
                    self.paint_editor();
                } else {
                    self.style_other_pane(id, language, revision, styles, regions);
                }
                self.finish_highlight();
            }
            Message::SaveMore(id, token) => self.send_save_blocks(id, token),
            Message::StreamSaved(id, result) => self.finish_stream_save(id, result),
            Message::CopyCheckpoint => self.continue_checkpoint(),
            Message::CheckpointWritten(generation) => {
                if self.checkpoint_generation == generation && self.checkpoint_writer.is_some() {
                    let saved = self.finish_checkpoint();
                    self.after_checkpoint(generation, saved);
                }
            }
            Message::Checkpoint => {
                self.checkpoint_timer = false;
                if self.pending_quit.is_none() {
                    self.save_scratchpad();
                    self.background_checkpoint();
                }
            }
            Message::ThemeRefresh if self.theme == Theme::System => {
                let theme = crate::theme::system();
                if self.ui.colors.get().theme != theme {
                    self.set_theme(Theme::System);
                }
            }
            Message::ThemeRefresh => {}
            Message::FilesChanged => self.schedule_disk_check(),
            Message::CheckFileChanges => self.check_disk_changes(),
            Message::DiskChecked(report) => self.finish_disk_check(report),
            Message::InputNotice(reason) => self.ui.notice(reason),
            Message::CompareAction(page, source, action) => {
                if page == self.document().id {
                    self.comparison_action_for(action, Some(source));
                }
            }
            Message::SmartInput(origin, input) => {
                if origin == Buffer::attachment(&self.ui.editor) {
                    self.smart_input(input);
                }
            }
            Message::ColumnSelect(origin, start, end) => {
                if self.accepts_cursor_input(origin) {
                    self.column_selection(start, end);
                }
            }
            Message::FocusContent => self.focus_content(),
            Message::FocusPane(right) => self.focus_pane(right),
            Message::ClosePane(right) => {
                if self.ui.split() && !self.pages.contains_key(&self.document().id) {
                    self.focus_pane(!right);
                    self.close_split();
                }
            }
            Message::ReviewFoldBoundary {
                origin,
                caret,
                boundary,
            } => self.review_fold_boundary(origin, caret, boundary),
            Message::ReviewFoldEdit(origin, selection) => self.review_fold_edit(origin, selection),
            Message::FoldClipboard {
                origin,
                selection,
                cut,
            } => {
                self.fold_clipboard(origin, selection, cut);
            }
            Message::ToggleFold(right, header) => {
                self.focus_pane(right);
                self.toggle_gutter(header);
            }
            Message::ReadingLayout => self.show_active_page(),
            Message::ResizePanes(None) => self.ui.resize_split(),
            Message::ResizePanes(Some(id)) => {
                if let Some(page) = self.pages.get_mut(&id) {
                    if let Some(view) = page.comparison.as_mut() {
                        view.resize_panes();
                    } else if let Some(json) = page.json_pad.as_mut() {
                        json.resize_panes();
                    }
                }
            }
            Message::ChromeFrame => self.ui.chrome_frame(),
            Message::JumpLine(id, revision, line) => {
                if self.document().id == id && self.document().buffer.revision() == revision {
                    self.jump_to_line(line)
                }
            }
            Message::SwapSides(id) => self.swap_sides(id),
            Message::PasteOptions(id, rev, cursor, selection, text) => {
                self.paste_choices(id, rev, cursor, selection, text)
            }
            Message::JsonChanges(result) => self.json_changes_ready(*result),
            Message::SuggestKeys(id) => {
                if self.document().id == id {
                    self.suggest_keys();
                }
            }
            Message::KeyOptions(result) => self.key_choices(*result),
            Message::ClipboardSource(id, text) => self.compare_fragment(id, "Clipboard", text),
            Message::Rescan(id) => self.rescan_comparison(id),
            Message::Rediff(id) => self.refresh_comparison(id),
            Message::CompareCopy => self.copy_comparison(),
            Message::TableView(id, mode) => {
                use crate::workbench::grid::View;
                if self.document().id == id {
                    let query = if mode == View::Filter {
                        let Some(q) =
                            self.ui
                                .prompt("Filter selected column", "Contains text", "", "Filter")
                        else {
                            return;
                        };
                        q
                    } else {
                        String::new()
                    };
                    if let Some(grid) = self.grids.get_mut(&id)
                        && let Err(e) = grid.view(id, mode, query, self.sender)
                    {
                        self.ui.notice(e);
                    }
                    if mode == View::Reset {
                        self.update_status();
                    }
                }
            }
            Message::TableRows(id, projection) => {
                if let Some(grid) = self.grids.get_mut(&id) {
                    grid.project(*projection);
                    if self.document().id == id {
                        self.update_status();
                    }
                }
            }
            Message::DragTool(index, x, y) => {
                if self.ui.reorder_tool(index, x, y) {
                    self.schedule_checkpoint();
                }
            }
            Message::SetDelimiter(id, sep) => {
                if self.document().id == id
                    && let Some(grid) = self.grids.get_mut(&id)
                    && grid.change_separator(sep)
                {
                    self.refresh_grid(id);
                }
            }
            Message::ExportJson(id) => {
                if id == self.document().id
                    && let Some(pad) = self.pages.get(&id).and_then(|p| p.json_pad.as_ref())
                {
                    if pad.can_export_output()
                        && pad.pane(1).take_focus().is_ok()
                        && pad.selected() == 1
                    {
                        self.save(self.active, true);
                    } else {
                        self.ui
                            .notice("Format valid JSON before exporting the output.");
                    }
                }
            }
            Message::CopyCells(id) => self.copy_cells(id),
            Message::PasteCells(id) => self.paste_cells(id, None),
            Message::TableIndexed(id, result) => self.finish_table_index(id, *result),
            Message::CellsPrepared(id, prepared) => self.finish_cell_paste(id, *prepared),
            Message::EditCell(id, r, c) => self.edit_cell(id, r, c, None),
            Message::Transfer(request) => self.transfer(request, None),
            Message::TransferReady(request, prepared) => {
                self.comparisons.preparing_transfer = false;
                match prepared {
                    Ok(bytes) => self.transfer(request, Some(bytes)),
                    Err(reason) => self.ui.notice(reason),
                }
            }
            Message::ComparisonReady(result) => self.comparison_ready(*result),
            Message::GitOpen(history, path, repo) => self.finish_open_git(history, path, repo),
            Message::GitDetected(root, repo) => self.set_repository(root, repo),
            Message::GitEvent(id, event) => self.git_event(id, event),
            Message::GitReady(id, serial, result) => self.git_ready(id, serial, result),
            Message::ToolReady(id, revision, target, result) => {
                self.finish_tool(id, revision, target, result)
            }
            Message::MultiClick(origin, position) => {
                if self.accepts_cursor_input(origin) {
                    self.add_cursor_at(self.source_position(position));
                }
            }
            Message::HighlightWord(origin) => {
                if !self.disable_word_highlight
                    && origin
                        == crate::multicursor::Origin::new(
                            &self.ui.editor,
                            self.ui.active_on_right(),
                        )
                    && !self.pages.contains_key(&self.document().id)
                    && self.multi_state.count() < 2
                {
                    self.document().buffer.pick_word(self.selection());
                    self.paint_editor();
                    self.ui.redraw_editor();
                }
            }
            Message::MultiClear(origin) => {
                if self.accepts_cursor_input(origin) {
                    self.clear_multicursor();
                }
            }
            Message::MultiEdit(origin, edit) => {
                if origin == Buffer::attachment(&self.ui.editor) && self.multi_state.count() > 0 {
                    self.edit_cursors(edit);
                }
            }
            Message::LargePage(id, request, result) => self.finish_large_page(id, request, result),
            Message::LargeResults(id, request, result) => {
                self.finish_large_search(id, request, result)
            }
            Message::Folder(event) => self.folder_event(event),
            Message::FolderFilters(ticket, result) => self.finish_filters(ticket, result),
            Message::FolderPreview(generation, result) => {
                self.finish_folder_preview(generation, result)
            }
            Message::PageWriteProgress(id, percent, seconds) => {
                if self.writing_page == Some(id) && self.document().id == id {
                    if percent == 100 {
                        self.ui.notice("Finishing the new copy…");
                    } else {
                        self.ui.notice(&format!(
                            "Copying file · {percent}% · about {seconds}s left"
                        ));
                    }
                }
            }
            Message::PageWritten(id, patch, outcome) => self.page_saved(id, patch, outcome),
            Message::LanguageReply(id, rev, result) => self.language_reply(id, rev, result),
            Message::Report(name, result) => self.report_tab(name, result),
            Message::FolderDiff(result) => self.show_directory_changes(result),
            Message::DiffPair(result) => self.show_directory_pair(result),
            Message::HistoryList(id, path, result) => {
                if self.document().id == id && self.document().path.as_ref() == Some(&path) {
                    match result {
                        Ok(items) if items.is_empty() => self.ui.notice("No local versions yet. Save an existing file to capture its previous contents."),
                        Ok(items) => self.history_picker(items),
                        Err(e)=> self.error("Could not read local history",e),
                    }
                }
            }
            Message::HistoryStep(page, at) => self.choose_snapshot(page, at),
            Message::HistoryLoaded(page, left, seq, at, text) => {
                self.load_snapshot(page, left, seq, at, text)
            }
            Message::HistoryText(id, path, name, result, list, at) => {
                if self.document().id == id && self.document().path.as_ref() == Some(&path) {
                    match result {
                        Ok(text) => {
                            let before = self.documents.len();
                            self.compare_fragment(id, &name, text);
                            if self.documents.len() > before && at < list.len() {
                                let snapshot = self.documents[before].id;
                                self.snapshots.insert(
                                    snapshot,
                                    snapshots::Track {
                                        reading: false,
                                        queued: None,
                                        list,
                                        at,
                                        seq: 0,
                                        live: id,
                                    },
                                );
                            }
                        }
                        Err(e) => self.error("Could not open local version", e),
                    }
                }
            }
            Message::RecoveredSheet(id, result) => {
                if self.folder_state.sheets.contains_key(&id)
                    && let Some(doc) = self.documents.iter_mut().find(|doc| doc.id == id)
                {
                    match result {
                        Err(error) => {
                            if !doc.name.starts_with("Stale · ") {
                                doc.name = format!("Stale · {}", doc.name);
                            }
                            self.ui.notice(&error.to_string());
                            self.refresh_tabs();
                        }
                        Ok(()) if id == self.document().id => self.ui.notice(
                            "Recovered results · Save to review edits against the source files.",
                        ),
                        _ => {}
                    }
                }
            }
            Message::SheetReady(generation, result) => self.show_sheet(generation, result),
            Message::TimelineReady(result) => self.finish_timeline(*result),
            Message::TimelineRemaining(generation, result) => {
                self.finish_timeline_refresh(generation, result)
            }
            Message::UndoPreview(backup, result) => self.show_undo(backup, result),
            Message::SheetReview(id, revision, result) => self.show_review(id, revision, result),
            Message::FolderApplied(result) => self.finish_folder_apply(result),
        }
        if !self.tab_cycle.is_empty() && !app::event_state().contains(fltk::enums::Shortcut::Ctrl) {
            self.tab_cycle.clear();
        }
        self.check_capture_owner();
    }

    // The native resize callback only places controls. Keep edits, worker
    // completion and input routing in the normal message loop.
    pub(crate) fn layout_window(&mut self) {
        let resized = self.ui.resized();
        if resized {
            self.ui.layout();
            if self.settings_overlay.is_some() {
                self.layout_settings();
            }
        }
        if self.folder_state.view.is_some() {
            self.layout_folder();
        }
        // Sidebar and dock changes also affect the page without a window resize.
        if let Some(page) = self.pages.get_mut(&self.documents[self.active].id) {
            let bounds = self.ui.workbench_bounds();
            let g = &page.group;
            if (g.x(), g.y(), g.w(), g.h()) != bounds {
                let (x, y, w, h) = bounds;
                page.place(x, y, w, h);
            }
        }
        self.layout_lens();
        if resized {
            self.ui.window.redraw();
        }
    }

    pub fn update(&mut self) {
        self.check_capture_owner();
        let typing = self.ui.typing_start();
        self.sync_folds();
        self.ui.update_fold_hint(self.document().buffer.revision());
        if self.settings_overlay.is_some() {
            self.sync_preferences();
        }
        self.layout_window();
        let index = self.active;
        if self
            .grids
            .get(&self.document().id)
            .is_some_and(|g| !self.documents.iter().any(|d| d.id == g.source))
        {
            self.close(index);
            return;
        }
        if self.ui.find_open() && self.pages.contains_key(&self.document().id) {
            self.track_find_pane();
        }
        if let Some(page) = self.pages.get_mut(&self.documents[index].id) {
            if page.utility.is_some() {
                self.update_reading();
            } else if let Some(view) = &mut page.comparison {
                let ids = view.source().ids;
                let mut tabs_current = true;
                for (side, source_id) in ids.into_iter().enumerate() {
                    let Some((source_index, doc)) = self
                        .documents
                        .iter()
                        .enumerate()
                        .find(|(_, d)| d.id == source_id)
                    else {
                        self.close(index);
                        return;
                    };
                    if !view.matches(side, &doc.buffer) || doc.large.is_some() {
                        self.close(index);
                        return;
                    }
                    view.describe(side, doc.read_only, doc.dirty());
                    tabs_current &= self.ui.sync_tab_dirty(source_index, source_id, doc.dirty());
                }
                let page_id = self.documents[index].id;
                let edited = view.update(page_id, self.sender);
                self.ui.update_transfer_hint(view);
                let pos = if view.unified() {
                    let (generation, row) = view.unified_position();
                    (page_id, generation, row)
                } else {
                    let side = view.selected.get();
                    (
                        ids[side],
                        view.current()[side],
                        view.editor(side).insert_position(),
                    )
                };
                let changed = self.last_position != Some(pos);
                if !tabs_current {
                    self.refresh_tabs();
                }
                if edited {
                    self.schedule_checkpoint();
                }
                if changed {
                    self.last_position = Some(pos);
                    self.update_status();
                }
            } else if let Some(pad) = &mut page.json_pad {
                pad.refresh();
                let checkpoint = pad.take_input_change() && self.preferences.recover_json.get();
                let dirty = pad.dirty();
                let (_, cursor) = pad.active();
                let position = (self.documents[index].id, pad.pane_revision(), cursor);
                if checkpoint {
                    self.schedule_checkpoint();
                }
                self.sync_active_marker(dirty);
                if self.last_position != Some(position) {
                    self.last_position = Some(position);
                    self.update_status();
                }
            }
            return;
        }
        let revision = self.documents[index].buffer.revision();
        if self.documents[index].observed_revision != revision {
            self.documents[index].observed_revision = revision;
            self.ui.reveal_active_tab();
            if self.ui.wrap_modes()[0] != self.wrap_allowed(self.document()) {
                self.sync_word_wrap();
            }
            if self.documents[index].review.is_some()
                && !std::mem::replace(&mut self.review.scheduled, true)
            {
                let sender = self.sender;
                app::add_timeout3(0.15, move |_| sender.send(Message::RefreshReview));
            }
            self.sync_active_marker(self.documents[index].dirty());
            // This revision may already have been searched in the same
            // event batch. A redundant refresh cancels its queued Replace All.
            if !self.find.current_for(self.document()) {
                self.schedule_find(false);
            }
            self.schedule_highlight();
            self.schedule_checkpoint();
        }
        let position = self.cursor_position();
        let current_position = (self.documents[index].id, revision, position);
        if self.last_position != Some(current_position) || self.selected.range != self.selection() {
            // FLTK marks the widget for full layout even on a single typed
            // byte. Its edit callback also queues a precise redisplay range.
            // Keep the latter, expanded to the entire line for ligatures. A
            // scroll or geometry change during layout still forces repaint.
            if let Some(start) = typing
                && let Some((id, before, old_pos)) = self.last_position
                && id == self.document().id
                && old_pos == start
                && position == start + 1
                && std::ptr::eq(self.editor_buffer(), self.document().buffer.as_ref())
            {
                self.documents[index]
                    .buffer
                    .repaint_insertion(&mut self.ui.editor, before, start);
            }
            self.last_position = Some(current_position);
            if self.documents[index].review.is_some() {
                self.update_review_position(position);
            }
            let cursor_changed = self.documents[index].cursor != position;
            self.documents[index].cursor = position;
            self.update_status();
            self.paint_editor();
            if cursor_changed {
                self.schedule_checkpoint();
            }
        }
    }

    fn update_shortcuts(&mut self) {
        self.ui.update_shortcuts();
        if self.settings_overlay.is_some() {
            self.preferences
                .refresh_shortcuts(self.ui.profile.get(), &self.library);
            self.layout_settings();
            self.ui.window.redraw();
        }
        for view in self
            .pages
            .values_mut()
            .filter_map(|p| p.comparison.as_mut())
        {
            view.update_shortcuts();
        }
        for view in self.pages.values_mut().filter_map(|p| p.hex.as_mut()) {
            view.update_shortcuts();
        }
    }

    fn action(&mut self, action: Action) {
        if self.folder_state.applying {
            return;
        }
        if self.settings_overlay.is_some() && action == Action::Find {
            self.dismiss_settings(false);
            self.search_settings();
            return;
        }
        if matches!(
            action,
            Action::LogCounts | Action::ExplainChange | Action::RedactChange
        ) {
            self.evidence_action(action);
            return;
        }
        if self.document().private
            && matches!(
                action,
                Action::StartMacro
                    | Action::ImportRecipe
                    | Action::PreviewRecipe
                    | Action::ExportRecipe
                    | Action::Clip
                    | Action::SaveSnippet
                    | Action::Bookmark
                    | Action::Spelling
                    | Action::Summary
                    | Action::ProjectIndent
                    | Action::ProjectStyle
                    | Action::Print
                    | Action::ExportPdf
                    | Action::JsonTools
                    | Action::JsonTree
                    | Action::PreviewFormat
                    | Action::PreviewSvg
                    | Action::MaskConfig
                    | Action::XmlOutline
                    | Action::Table
                    | Action::CompareFile
                    | Action::PreviewMarkdown
                    | Action::Definition
                    | Action::Diagnostics
                    | Action::RenameSymbol
                    | Action::CompleteSymbol
            )
        {
            self.ui
                .notice("This command is unavailable in a private tab.");
            return;
        }
        if matches!(
            action,
            Action::NextPane | Action::PreviousPane | Action::Compare(_)
        ) && (self.settings_overlay.is_some() || self.ui.palette_input.visible_r())
        {
            return;
        }
        if (self.settings_overlay.is_none() && self.hex_action(action))
            || self.grid_action(action)
            || self.reading_action(action)
            || self.comparison_action(action)
            || (self.settings_overlay.is_none() && self.json_action(action))
        {
            return;
        }
        if self.settings_overlay.is_some() {
            if matches!(action, Action::Settings | Action::Close | Action::HideFind) {
                self.dismiss_settings(true);
                return;
            }
            if !matches!(
                action,
                Action::SelectFont
                    | Action::CaptureKey
                    | Action::Remap
                    | Action::SelectProfile
                    | Action::Profile(_)
                    | Action::ResetBindings
                    | Action::SelectTheme
                    | Action::ToggleWrap
                    | Action::ToggleIndent
                    | Action::CheckUpdates
                    | Action::ToggleUpdates
                    | Action::ToggleQuitPrompt
                    | Action::ToggleJsonRecovery
                    | Action::ToggleClipboardHistory
                    | Action::TogglePairing
                    | Action::ToggleGuides
                    | Action::TogglePasteHints
                    | Action::ToggleMatches
                    | Action::ToggleWhitespace
                    | Action::ToggleMinimap
                    | Action::ToggleLigatures
                    | Action::ToggleMotion
                    | Action::Theme(_)
                    | Action::Accent(_)
                    | Action::Density(_)
                    | Action::LineSpacing(_)
                    | Action::FontIncrease
                    | Action::FontDecrease
                    | Action::FontReset
            ) {
                self.dismiss_settings(false);
            }
        }
        if (self.document().large.is_some() || self.document().read_only)
            && !(action == Action::Tool(crate::tools::Tool::JsonValidate)
                && self.document().large.is_none()
                && !self.pages.contains_key(&self.document().id))
            && matches!(
                action,
                Action::Duplicate
                    | Action::Undo
                    | Action::Redo
                    | Action::AddNextCursor
                    | Action::AddAllCursors
                    | Action::AddCursorAbove
                    | Action::AddCursorBelow
                    | Action::SelectLanguage
                    | Action::SelectEncoding
                    | Action::SelectLineEnding
                    | Action::Encoding(_)
                    | Action::LineEnding(_)
                    | Action::RunMacro
                    | Action::FormatDocument
                    | Action::FormatSelection
                    | Action::Tool(_)
                    | Action::ToggleComment
                    | Action::MoveLineUp
                    | Action::MoveLineDown
            )
        {
            self.ui.notice("The document is read-only.");
            return;
        }
        match action {
            Action::Compare(command) => {
                let id = self.document().id;
                if !self
                    .pages
                    .get_mut(&id)
                    .and_then(|p| p.comparison.as_mut())
                    .is_some_and(|view| view.command(command))
                {
                    self.ui.notice("Focus a comparison pane first.");
                }
            }
            Action::New => self.new_tab(),
            Action::NewWindow | Action::RecoverWindow => {
                let view = self.window_settings();
                match std::env::current_exe().and_then(|exe| {
                    std::process::Command::new(exe)
                        .args(crate::session::is_portable().then_some("--portable"))
                        .args([
                            if action == Action::NewWindow {
                                "--new-window"
                            } else {
                                "--recover-window"
                            },
                            "--inherit-view",
                        ])
                        .stdin(std::process::Stdio::piped())
                        .spawn()
                }) {
                    Ok(mut child) => {
                        std::thread::spawn(move || {
                            if let Some(pipe) = child.stdin.take()
                                && let Err(err) = view.send(pipe)
                            {
                                eprintln!("Could not pass window preferences: {err}");
                            }
                            let _ = child.wait();
                        });
                    }
                    Err(e) => self.error("Cannot open window", e),
                }
            }
            Action::PasteSpecial => {
                if self.pages.contains_key(&self.document().id)
                    || self.document().read_only
                    || self.document().large.is_some()
                {
                    self.ui.notice("Choose an editable tab.");
                } else {
                    self.read_clipboard(true);
                }
            }
            Action::SuggestKeys => self.suggest_keys(),
            Action::ImportRecipe | Action::ExportRecipe | Action::PreviewRecipe => {
                self.recipe_action(action)
            }
            Action::WordDiff | Action::ListDiff => self.compare_text_report(action),
            Action::Bookmark => self.toggle_bookmark(),
            Action::Bookmarks => self.bookmarks(),
            Action::Forward | Action::Back => self.navigate(action == Action::Forward),
            Action::Snippets | Action::Templates | Action::Clips => self.saved_texts(action),
            Action::SaveSnippet | Action::Clip | Action::ClearClips => self.remember_text(action),
            Action::Summary => self.local_summary(),
            Action::Layout => self.layout_choices(),
            Action::Spelling => self.spelling_languages(),
            Action::ProjectStyle => self.apply_project_style(),
            Action::Print => self.print_document(false),
            Action::ExportPdf => self.print_document(true),
            Action::Table => self.open_grid(),
            Action::NewComparison => self.new_comparison(),
            Action::JsonChanges => self.compare_json_paths(),
            Action::JsonTree => self.json_tree(
                self.document().id,
                self.document().buffer.revision(),
                Vec::new(),
            ),
            Action::Hex => self.choose_hex(),
            Action::Writing => self.toggle_writing(),
            Action::Private => self.new_private(),
            Action::Counts => self.text_counts(),
            Action::ReviewDisk => self.review_disk(),
            Action::SearchAll => self.search_all(),
            Action::NewNote | Action::Notes => self.choose_note(action == Action::NewNote),
            Action::Open => self.choose_open(None),
            Action::OpenRecent => self.open_recent(),
            Action::OpenEncoded => self.choose_encoding(true),
            Action::OpenFolder => self.choose_folder(),
            Action::CloseFolder => self.close_folder(),
            Action::NewProjectFile => self.begin_create(None, crate::workspace::create::Kind::File),
            Action::NewProjectFolder => {
                self.begin_create(None, crate::workspace::create::Kind::Folder)
            }
            Action::SaveAll => self.save_all(),
            Action::Save | Action::SaveAs => {
                self.save(self.active, action == Action::SaveAs);
            }
            Action::ReloadFile => self.reload_file(),
            Action::Close => self.close(self.active),
            Action::Quit => self.quit(),
            Action::Find | Action::Replace => self.show_find(action == Action::Replace),
            Action::FolderFind | Action::FolderReplace => {
                self.open_folder_replace(action == Action::FolderReplace)
            }
            Action::HideFind => self.dismiss_find(),
            Action::NextMatch | Action::PreviousMatch => {
                self.step_match(action == Action::PreviousMatch)
            }
            Action::ReplaceOne | Action::ReplaceAll => {
                self.replace_matches(action == Action::ReplaceAll)
            }
            Action::MatchCase => {
                self.find.options.case_sensitive = !self.find.options.case_sensitive;
                self.refresh_find(true);
            }
            Action::Regex => {
                self.find.options.regex = !self.find.options.regex;
                self.refresh_find(true);
            }
            Action::QuickOpen => self.quick_open(),
            Action::BrowsePath => self.browse_path(),
            Action::Commands => self.command_palette(),
            Action::Tabs => self.tab_palette(),
            Action::TogglePin => self.toggle_pin(self.active),
            Action::CloseOthers => self.close_related(self.active, false),
            Action::CloseRight => self.close_related(self.active, true),
            Action::ReopenTab => self.reopen_tab(),
            Action::WidenPane | Action::NarrowPane | Action::BalancePanes => {
                if let Some(view) = self
                    .pages
                    .get(&self.document().id)
                    .and_then(|p| p.comparison.as_ref())
                    .filter(|v| !v.unified())
                {
                    view.adjust_panes(action);
                } else if let Some(json) = self
                    .pages
                    .get(&self.document().id)
                    .and_then(|p| p.json_pad.as_ref())
                {
                    json.adjust_panes(action);
                } else if self.ui.split() && !self.pages.contains_key(&self.document().id) {
                    self.ui.adjust_split(action);
                } else {
                    self.ui.notice(
                        "Open Split Editor, side-by-side Compare or JSON Tools to resize panes.",
                    );
                }
            }
            Action::NextPane | Action::PreviousPane => {
                self.cycle_panes(action == Action::PreviousPane)
            }
            Action::RecentTabs => {
                self.tab_cycle.clear();
                self.recent_tabs = !self.recent_tabs;
                self.ui.notice(if self.recent_tabs {
                    "Ctrl+Tab · Recent tabs first"
                } else {
                    "Ctrl+Tab · Tab order"
                });
                self.schedule_checkpoint();
            }
            Action::StepTab(reverse) if self.recent_tabs => {
                if self.tab_cycle.is_empty() {
                    self.tab_cycle
                        .extend(self.tab_history.iter().rev().copied());
                    for d in &self.documents {
                        if !self.tab_cycle.contains(&d.id) {
                            self.tab_cycle.push(d.id);
                        }
                    }
                }
                self.tab_cycle
                    .retain(|id| self.documents.iter().any(|d| d.id == *id));
                if let Some(current) = self
                    .tab_cycle
                    .iter()
                    .position(|id| *id == self.document().id)
                {
                    let count = self.tab_cycle.len();
                    let next = (current + if reverse { count - 1 } else { 1 }) % count;
                    if let Some(index) = self.tab_index(self.tab_cycle[next]) {
                        self.activate(index);
                    }
                }
            }
            Action::StepTab(_) | Action::NextTab | Action::PreviousTab => {
                let count = self.documents.len();
                self.activate(
                    if matches!(action, Action::NextTab | Action::StepTab(false)) {
                        (self.active + 1) % count
                    } else {
                        (self.active + count - 1) % count
                    },
                );
            }
            Action::GoToLine if self.document().large.is_some() => {
                self.large_page_action(Action::LargeJump)
            }
            Action::GoToLine => {
                self.clear_multicursor();
                self.go_to_line();
            }
            Action::Duplicate => {
                self.clear_multicursor();
                self.duplicate();
            }
            Action::AddNextCursor | Action::AddAllCursors => {
                self.add_occurrences(action == Action::AddAllCursors)
            }
            Action::AddCursorAbove | Action::AddCursorBelow => {
                self.add_vertical_cursor(action == Action::AddCursorAbove)
            }
            Action::EditLargeFile => self.load_entire(self.active, crate::actions::AfterLoad::Edit),
            Action::EditLargePage => self.edit_page(),
            Action::ApplyLargePage => self.commit_page(self.active),
            Action::LargePrevious
            | Action::LargeNext
            | Action::LargeJump
            | Action::LargeEnd
            | Action::LargeReload => self.large_page_action(action),
            Action::Undo | Action::Redo => {
                self.clear_multicursor();
                let anchor = if self.ui.can_repaint_line() && !self.ui.split() {
                    self.document().buffer.replay_anchor(&self.ui.editor)
                } else {
                    None
                };
                if let Some(position) = self
                    .document()
                    .buffer
                    .undo_in_view(action == Action::Redo, &self.ui.editor)
                {
                    self.documents[self.active].clean_after_undo();
                    self.unselect();
                    self.move_cursor(position);
                    if let Some(anchor) = anchor {
                        self.documents[self.active]
                            .buffer
                            .repaint_replay(&mut self.ui.editor, anchor);
                    }
                }
            }
            Action::ProjectLanguage => self.remember_language(),
            Action::CustomizeToolbar => {
                let rows = crate::ui::PINNABLE
                    .iter()
                    .enumerate()
                    .map(|(i, (label, _))| {
                        (
                            label.to_string(),
                            palette::Choice::Action(Action::ToggleToolbarPin(i)),
                        )
                    })
                    .collect();
                self.choices(crate::ui::TOOLBAR, rows);
            }
            Action::ToggleToolbarPin(i) => {
                if let Some(&(label, _)) = crate::ui::PINNABLE.get(i) {
                    self.ui.toolbar_pins ^= 1 << i;
                    let pinned = self.ui.toolbar_pins & (1 << i) != 0;
                    self.ui.quick_actions |= pinned;
                    self.ui.layout();
                    self.refresh_tabs();
                    self.schedule_checkpoint();
                    self.ui.notice(&format!(
                        "{label} · {}",
                        if pinned {
                            "Pinned to toolbar"
                        } else {
                            "Unpinned"
                        }
                    ));
                }
            }
            Action::QuickActions => {
                self.ui.quick_actions = !self.ui.quick_actions;
                self.ui.layout();
                self.refresh_tabs();
                self.schedule_checkpoint();
                self.ui.notice(if self.ui.quick_actions {
                    "File toolbar on · Shown when space permits"
                } else {
                    "File toolbar off"
                });
            }
            Action::LocateIssue(id, rev, line) => {
                if self.document().id == id && self.document().buffer.revision() == rev {
                    self.jump_to_line(line);
                } else {
                    self.ui.notice("Document changed · Run the command again.");
                }
            }
            Action::FileWrap => {
                let doc = &mut self.documents[self.active];
                doc.wrap = match doc.wrap {
                    None => Some(!self.word_wrap),
                    Some(b) if b != self.word_wrap => Some(self.word_wrap),
                    _ => None,
                };
                self.ui.notice(match doc.wrap {
                    None => "Word wrap · Follow editor setting",
                    Some(true) => "Word wrap · On for this file",
                    Some(false) => "Word wrap · Off for this file",
                });
                self.sync_word_wrap();
                self.update_status();
                self.schedule_checkpoint();
            }
            Action::ToggleWrap
                if self.settings_overlay.is_none() && self.document().wrap.is_some() =>
            {
                let doc = &mut self.documents[self.active];
                doc.wrap = doc.wrap.map(|v| !v);
                self.sync_word_wrap();
                self.update_status();
                self.schedule_checkpoint();
            }
            Action::ToggleWrap => {
                self.word_wrap = !self.word_wrap;
                self.sync_word_wrap();
                self.update_status();
                self.ui
                    .notice(if self.word_wrap && !self.ui.wrap_modes()[0] {
                        "Word wrap enabled for documents up to 32 MiB"
                    } else if self.word_wrap {
                        "Word wrap on"
                    } else {
                        "Word wrap off"
                    });
                self.schedule_checkpoint();
            }
            Action::ToggleIndent | Action::TogglePairing => self.toggle_editing_options(action),
            Action::DataLens => self.inspect_selection(),
            Action::TogglePasteHints => {
                self.disable_paste_hints = !self.disable_paste_hints;
                self.schedule_checkpoint();
            }
            Action::ToggleMatches => {
                self.disable_word_highlight = !self.disable_word_highlight;
                if self.disable_word_highlight {
                    for doc in &self.documents {
                        doc.buffer.pick_word(None);
                    }
                    self.paint_editor();
                    self.ui.redraw_editor();
                }
                self.schedule_checkpoint();
            }
            Action::ToggleWhitespace | Action::ToggleGuides => {
                let (whitespace, guides) = self.ui.display_marks();
                self.ui.set_display_marks(
                    whitespace ^ (action == Action::ToggleWhitespace),
                    guides ^ (action == Action::ToggleGuides),
                );
                self.schedule_checkpoint();
            }
            Action::ToggleSplit => {
                if self.ui.writing.get() {
                    self.toggle_writing();
                }
                self.toggle_split()
            }
            Action::ToggleInspector => {
                if self.ui.inspector_open() {
                    self.ui.set_inspector_open(false);
                } else if self.pages.contains_key(&self.document().id)
                    || self.document().large.is_some()
                {
                    self.ui.notice("File Inspector is available in text tabs.");
                    return;
                } else {
                    if self.ui.writing.get() {
                        self.toggle_writing();
                    }
                    self.ui.set_inspector_open(true);
                    self.update_status();
                }
                self.focus_content();
            }
            Action::ToggleProject | Action::FilterFiles => {
                if self.ui.writing.get() {
                    self.toggle_writing();
                }
                let filter = action == Action::FilterFiles;
                if self.root.is_some() && self.ui.window.w() < 774 {
                    self.quick_open();
                    return;
                }
                if self.root.is_none() {
                    self.choose_project_folder(filter);
                } else {
                    let open = filter || !self.ui.project_open();
                    if open && self.index.files.is_empty() && !self.index_loading {
                        self.start_index();
                    }
                    if !open && self.ui.project_target().is_some_and(|w| w.has_focus()) {
                        self.focus_content();
                    }
                    self.ui.set_project_open(open);
                    if filter {
                        self.ui.focus_file_filter();
                    }
                }
            }
            Action::CodeFolds | Action::FoldAll | Action::UnfoldAll => self.fold_action(action),
            Action::ToggleReadOnly => {
                if self.document().large.is_some() {
                    self.ui.notice("Large File Mode is read-only.");
                } else {
                    self.clear_multicursor();
                    self.documents[self.active].read_only = !self.document().read_only;
                    self.ui.set_pane_read_only(self.document().read_only);
                    self.refresh_find(false);
                    self.update_status();
                    self.schedule_checkpoint();
                }
            }
            Action::ToggleComment => self.toggle_comment(),
            Action::MoveLineUp | Action::MoveLineDown => {
                self.move_lines(action == Action::MoveLineUp)
            }
            Action::SelectTheme => self.choose_theme(),
            Action::ImportTheme => self.import_theme(),
            Action::ExportTheme => self.export_theme(),
            Action::RemoveTheme => self.remove_theme(),
            Action::SelectFont => self.choose_editor_font(),
            Action::FontIncrease => self.set_editor_size(self.editor_size + 1),
            Action::FontDecrease => self.set_editor_size(self.editor_size - 1),
            Action::FontReset => self.set_editor_size(EDITOR_SIZE),
            Action::Remap => self.choose_shortcut(),
            Action::ResetBindings => {
                if self.ui.confirm_change(
                    "Reset custom shortcuts?",
                    "Restore all keys to the current shortcut profile.",
                    "Reset",
                    false,
                ) {
                    crate::actions::shortcuts::restore(&[]);
                    self.update_shortcuts();
                    self.schedule_checkpoint();
                    self.ui.notice("Default shortcuts restored.");
                }
            }
            Action::SelectProfile => self.choose_profile(),
            Action::SelectLanguage => self.choose_language(),
            Action::SelectEncoding => self.choose_encoding(false),
            Action::SelectIndentation => self.choose_indentation(false),
            Action::SelectTabWidth => self.choose_indentation(true),
            Action::ProjectIndent => self.use_project_indent(),
            Action::SelectLineEnding => self.choose_line_endings(),
            Action::CheckUpdates => self.check_updates(true),
            Action::ToggleUpdates => self.toggle_updates(),
            Action::ToggleQuitPrompt => {
                let pref = &self.preferences.ask_before_quit;
                pref.set(!pref.get());
                if let Some(page) = &mut self.settings_overlay {
                    page.group.redraw();
                }
                self.schedule_checkpoint();
            }
            Action::ToggleJsonRecovery => self.toggle_json_recovery(),
            Action::ToggleClipboardHistory => self.toggle_clip_history(),
            Action::IconLicenses => self.ui.show_icon_licenses(),
            Action::StartMacro | Action::StopMacro | Action::RunMacro | Action::BatchMacro => {
                self.macro_action(action)
            }
            Action::PreviewSvg => self.preview_svg(),
            Action::ValidateConfig | Action::MaskConfig => self.inspect_configuration(action),
            Action::SqlDialect => {
                let doc = self.document();
                self.choices(
                    "SQL formatting · This document",
                    crate::tools::SqlDialect::ALL
                        .into_iter()
                        .map(|dialect| {
                            let suffix = if doc.sql_dialect == dialect {
                                " · Current"
                            } else {
                                ""
                            };
                            (
                                format!("{}{suffix}", dialect.name()),
                                palette::Choice::Action(Action::SetSqlDialect(doc.id, dialect)),
                            )
                        })
                        .collect(),
                );
            }
            Action::SetSqlDialect(id, dialect) => {
                if id == self.document().id {
                    self.documents[self.active].sql_dialect = dialect;
                    self.schedule_checkpoint();
                    self.ui.notice(&format!(
                        "{} · Use Preview Formatting to review changes",
                        dialect.name()
                    ));
                }
            }
            Action::XmlOutline => self.browse_xml(),
            Action::FormatDocument | Action::FormatSelection | Action::PreviewFormat => {
                self.format_code(action)
            }
            Action::Tool(tool) => self.run_tool(tool),
            Action::ExplainChange | Action::RedactChange | Action::LogCounts => {
                self.evidence_action(action)
            }
            Action::ConfigureServer
            | Action::Definition
            | Action::CompleteSymbol
            | Action::Diagnostics
            | Action::RenameSymbol => self.language_query(action),
            Action::EditResults => self.edit_results(),
            Action::ReviewResults => self.review_results(self.active),
            Action::Slot(slot) => {
                if let Some(i) = self.library.slot(slot) {
                    self.select_macro(i, Action::PlayMacro)
                } else {
                    self.ui
                        .notice("Use Assign Macro Shortcut to bind this key.")
                }
            }
            Action::SaveMacro | Action::SaveRule => self.save_named(action),
            Action::LoadMacro
            | Action::AppendMacro
            | Action::RenameMacro
            | Action::PlayMacro
            | Action::AssignMacro
            | Action::DeleteMacro
            | Action::Rules
            | Action::DeleteRule => self.named_choices(action),
            Action::Timeline => self.choose_timeline(),
            Action::UndoLines => self.review_undo(),
            Action::UndoBatch => self.undo_batch(),
            Action::ToggleHistory => {
                self.history_paused = !self.history_paused;
                if self.history_paused {
                    for job in self.saves.values_mut() {
                        job.pause_history();
                    }
                }
                self.schedule_checkpoint();
                self.ui.notice(if self.history_paused {
                    "Local history paused. Existing versions remain available."
                } else {
                    "Local history enabled for future saves."
                });
            }
            Action::LocalHistory | Action::ClearLocalHistory => {
                self.local_history(action == Action::ClearLocalHistory)
            }
            Action::SaveWorkspace | Action::OpenWorkspace | Action::DeleteWorkspace => {
                self.workspace_picker(action)
            }
            Action::CompareFolders => self.choose_directories(),
            Action::CompareFile => self.open_compare(),
            Action::Settings => self.open_settings(),
            Action::JsonTools => self.open_json_tools(),
            Action::PreviewMarkdown => self.markdown_preview(),
            Action::FollowLog => self.follow_log(),
            Action::CaptureKey => self.capture_choices(),
            Action::Scratchpad => self.scratchpad(),
            Action::GitHistory | Action::GitChanges => self.open_git(action == Action::GitHistory),
            Action::Density(compact) => {
                self.preferences.compact.set(compact);
                self.ui.set_density(compact);
                self.show_active_page();
                self.schedule_checkpoint();
            }
            Action::Accent(color) => {
                self.preferences
                    .accent
                    .set(if color == 0x007aff { None } else { Some(color) });
                self.set_theme(self.theme);
                self.schedule_checkpoint();
            }
            Action::ToggleMotion => {
                self.reduce_motion = !self.reduce_motion;
                crate::motion::reduce_motion(self.reduce_motion);
                self.preferences.reduce_motion.set(self.reduce_motion);
                self.ui.notice(if self.reduce_motion {
                    "Reduced motion on"
                } else {
                    "Use system motion setting"
                });
                self.schedule_checkpoint();
            }
            Action::ToggleLigatures => {
                let ligatures = !self.preferences.ligatures.get();
                self.preferences.ligatures.set(ligatures);
                if self.editor_font.is_none() {
                    self.refresh_code_font();
                } else {
                    self.ui
                        .notice("Ligature preference saved for the bundled font");
                }
                self.schedule_checkpoint();
            }
            Action::LineSpacing(delta) => {
                let next = (self.preferences.spacing.get() + delta).clamp(0, 9);
                if self.preferences.spacing.replace(next) != next {
                    self.ui.set_line_spacing(next);
                    self.refresh_code_metrics();
                    self.schedule_checkpoint();
                }
            }
            Action::ToggleMinimap => {
                let visible = !self.preferences.minimap.get();
                self.preferences.minimap.set(visible);
                self.ui.set_minimap(visible);
                self.refresh_minimap();
                self.schedule_checkpoint();
            }
            Action::TestRegex => {
                self.show_find(false);
                self.find.options.regex = true;
                self.refresh_find(true);
            }
            Action::Theme(theme) => {
                self.set_theme(theme);
                self.schedule_checkpoint();
            }
            Action::Profile(profile) => {
                self.ui.profile.set(profile);
                self.update_shortcuts();
                self.schedule_checkpoint();
            }
            Action::Encoding(encoding) => {
                if self.document().format.encoding != encoding
                    && !self.confirm_conversion(
                        "encoding",
                        self.document().format.encoding_label(),
                        encoding.label(),
                    )
                {
                    return;
                }
                let document = &mut self.documents[self.active];
                if document.format.encoding != encoding {
                    document.format.set_encoding(encoding);
                    document.mark_changed();
                    self.document_settings_changed();
                }
            }
            Action::LineEnding(line_ending) => {
                let current = self.document().format;
                if (current.line_ending != line_ending || current.mixed)
                    && !self.confirm_conversion(
                        "line endings",
                        if current.mixed {
                            "Mixed"
                        } else {
                            current.line_ending.label()
                        },
                        line_ending.label(),
                    )
                {
                    return;
                }
                let document = &mut self.documents[self.active];
                if document.format.line_ending != line_ending || document.format.mixed {
                    document.format.line_ending = line_ending;
                    document.format.mixed = false;
                    document.mark_changed();
                    self.document_settings_changed();
                }
            }
        }
    }

    fn confirm_conversion(&self, field: &str, from: &str, to: &str) -> bool {
        let doc = self.document();
        if doc.path.is_none() || doc.buffer.len() == 0 {
            return true;
        }
        let script = matches!(
            doc.language(),
            "Batch" | "Bash" | "Makefile" | "PowerShell" | "Dockerfile" | "Gradle" | "Python"
        ) || doc
            .buffer
            .range(0..doc.buffer.align(doc.buffer.len().min(2)))
            == "#!";
        if !script && !doc.format.mixed {
            return true;
        }
        self.ui.confirm_change(&format!("Change {field}?"), &format!("{from} → {to}\n\nThis affects the entire file on the next save. Some tools depend on the original format."), "Change",false)
    }

    fn document(&self) -> &Document {
        &self.documents[self.active]
    }
    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn wrap_allowed(&self, document: &Document) -> bool {
        (document.wrap.unwrap_or(self.word_wrap)
            || self.ui.writing.get()
            || (self.ui.lens_bounds.is_some()
                && self
                    .lens
                    .as_ref()
                    .is_some_and(|l| l.for_document(document.id))
                && document.buffer.len() <= 32 * 1024))
            && document.large.is_none()
            && document.buffer.len() as u64 <= crate::large::AUTO_PAGE_BYTES
    }

    fn sync_word_wrap(&mut self) {
        let active = self.wrap_allowed(self.document());
        let other = self.ui.split()
            && self.parked_pane.as_ref().map_or(active, |pane| {
                self.documents
                    .iter()
                    .find(|d| d.id == pane.id)
                    .is_some_and(|d| self.wrap_allowed(d))
            });
        self.ui.set_word_wrap([active, other]);
    }

    fn bind_active(&mut self) {
        let current = &mut self.documents[self.active];
        current.project_language = current
            .path
            .as_deref()
            .filter(|_| !current.private)
            .and_then(|path| crate::languages::mapped(&self.language_rules, path));

        if self.ui.writing.get() {
            self.toggle_writing();
        }
        if self.ui.find_open()
            && (self.find.in_tool() || self.pages.contains_key(&self.document().id))
        {
            self.ui.hide_find();
            self.find.clear();
        }
        self.sync_find_privacy();
        self.ui
            .set_workbench_active(self.pages.contains_key(&self.document().id));
        self.multi_state = multi_edit::State::default();
        self.ui.set_multicursors(Vec::new());
        self.reset_large_find();
        self.styles.set_text("");
        self.rendered_styles.clear();
        let doc = &self.documents[self.active];
        self.syntax_base = if doc.private || doc.large.is_some() {
            None
        } else {
            self.tab_styles.lookup(
                doc.id,
                doc.language(),
                doc.buffer.revision(),
                doc.buffer.len() as usize,
            )
        };
        // Disable wrapping before attaching a large buffer. Enable it only
        // after detaching the previous, potentially much larger, document.
        if !self.wrap_allowed(self.document()) {
            self.sync_word_wrap();
        }
        self.ui
            .bind_buffer(Some(&self.documents[self.active].buffer));
        let large = self.document().large.is_some();
        self.ui
            .set_pane_read_only(large || self.document().read_only);
        self.ui.set_line_number_width(if large { 16 } else { 72 });
        self.ui.set_line_spacing(self.preferences.spacing.get());
        self.reset_fold_view();
        self.bind_editor_styles();
        self.sync_word_wrap();
        self.show_document_status();
        self.update_status();
        self.ui
            .select_project_path(self.documents[self.active].path.as_deref());
        let cursor = self.document().cursor;
        if let Some((row, column)) = self.document().viewport.filter(|_| !large) {
            self.ui
                .editor
                .set_insert_position(self.view_position(cursor));
            self.ui.editor.scroll(row, column);
        } else {
            self.ui.editor.scroll(1, 0);
            self.move_cursor(cursor);
        }
        self.refresh_review();
        self.last_position = None;
        self.find.clear();
        if self.ui.find_open() {
            self.refresh_find(false);
        }
        self.refresh_tabs();
        self.refresh_minimap();
        if self.document().path.is_some() {
            self.schedule_disk_check();
        }
        if !self.pages.is_empty() {
            self.show_active_page();
        }
        if self.syntax_base.is_some() {
            self.syntax_timer = false;
            self.syntax_again = false;
            self.paint_editor();
            self.highlight_other_pane();
        } else {
            self.highlight_visible_tab();
        }
    }

    fn move_cursor(&mut self, cursor: i32) {
        self.sync_folds();
        let position = self.document().buffer.align(cursor);
        self.reveal_folds(position..position);
        self.ui
            .editor
            .set_insert_position(self.view_position(position));
        self.ui.editor.show_insert_position();
        self.ui.redraw_editor();
    }

    fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.preferences.theme.set(theme);
        self.preferences.size.set(self.editor_size);
        *self.preferences.font.borrow_mut() = self
            .editor_font
            .clone()
            .unwrap_or_else(|| crate::fonts::bundled_name(self.preferences.ligatures.get()).into());
        let (mut palette, label) = if theme == Theme::Custom
            && let Some(custom) = &self.custom_theme
        {
            (
                crate::appearance::Palette::custom(custom),
                custom.name.as_str(),
            )
        } else {
            (crate::appearance::Palette::new(theme), theme.label())
        };
        if let Some(accent) = self.preferences.accent.get()
            && theme != Theme::HighContrast
            && theme != Theme::Custom
        {
            use fltk::enums::Color;
            palette.accent = Color::from_hex(accent);
            palette.focus = Color::color_average(palette.paper, palette.accent, 0.81);
        }
        self.ui.set_line_spacing(self.preferences.spacing.get());
        self.ui.apply_theme(palette, label);
        self.layout_settings();
        self.theme_folder();
        self.bind_editor_styles();
        self.paint_editor();
        if !self.pages.is_empty() {
            self.show_active_page();
        }
    }

    fn is_tab_dirty(&self, doc: &Document) -> bool {
        self.pages
            .get(&doc.id)
            .and_then(|page| page.json_pad.as_ref())
            .map_or_else(|| doc.dirty(), |json| json.dirty())
    }

    fn tab_labels(&self) -> Vec<String> {
        tabs::labels(
            self.documents
                .iter()
                .map(|doc| (doc.name.as_str(), doc.path.as_deref(), doc.private)),
        )
    }

    // Typing or replaying an edit changes the marker and tooltip only.
    // Preserve the tab strip's scroll position and any running animation.
    fn sync_active_marker(&mut self, dirty: bool) {
        if self.tab_dirty == dirty {
            return;
        }
        if self
            .ui
            .sync_tab_dirty(self.active, self.documents[self.active].id, dirty)
        {
            self.tab_dirty = dirty;
            self.update_caption();
            self.pane_names();
        } else {
            self.refresh_tabs();
        }
    }

    fn update_caption(&mut self) {
        let id = self.documents[self.active].id;
        if self.tab_history.last() != Some(&id) {
            self.tab_history
                .retain(|old| *old != id && self.documents.iter().any(|d| d.id == *old));
            self.tab_history.push(id);
        }
        let doc = &self.documents[self.active];
        let name = if doc.private {
            "Private tab"
        } else {
            &doc.name
        };
        let caption = format!(
            "{}{} - AirEdit",
            if self.tab_dirty { "• " } else { "" },
            name
        );
        if self.ui.window.label() != caption {
            self.ui.window.set_label(&caption);
        }
        self.ui
            .recovered_draft(doc.recovered && !doc.private && self.tab_dirty);
    }

    fn refresh_tabs(&mut self) {
        self.sync_file_watches();
        self.tab_dirty = self.is_tab_dirty(self.document());
        self.update_caption();
        let labels = self.tab_labels();
        let differences = crate::ui::titles::differences(&labels);
        let tabs: Vec<_> = self
            .documents
            .iter()
            .zip(labels)
            .zip(differences)
            .map(|((document, label), difference)| TabInfo {
                difference,
                id: document.id,
                label,
                tooltip: if document.private {
                    crate::ui::PRIVATE_NOTICE.into()
                } else {
                    document
                        .path
                        .as_ref()
                        .map(|path| path.display().to_string())
                        .unwrap_or_else(|| document.name.clone())
                },
                dirty: self.is_tab_dirty(document),
                icon: self
                    .pages
                    .get(&document.id)
                    .map_or_else(|| tabs::document_icon(document), |page| page.icon),
                pinned: document.pinned,
            })
            .collect();
        if let Some(view) = self
            .pages
            .get_mut(&self.documents[self.active].id)
            .and_then(|page| page.comparison.as_mut())
        {
            let ids = view.source().ids;
            for (side, id) in ids.into_iter().enumerate() {
                if let Some(index) = tabs.iter().position(|tab| tab.id == id) {
                    let folder =
                        split::pane_directory(&self.documents[index], self.root.as_deref());
                    view.set_title(side, &tabs[index], folder);
                }
            }
        }
        self.ui.set_tabs(tabs, self.active);
        self.pane_names();
        self.sync_location_actions();
    }

    fn update_status(&mut self) {
        self.sync_location_actions();
        let indent = self
            .indent_target()
            .map(|(index, _)| self.documents[index].buffer.indent());
        self.ui.set_indent_status(indent);
        let doc = self.document();
        let wrapping = if let Some(page) = self.pages.get(&doc.id) {
            page.json_pad.as_ref().map(|pad| pad.wrapped())
        } else {
            (doc.large.is_none()
                && !self.ui.writing.get()
                && doc.buffer.len() as u64 <= crate::large::AUTO_PAGE_BYTES)
                .then_some(self.ui.wrap_modes()[0])
        };
        self.ui.set_wrap_status(wrapping);
        let document = &self.documents[self.active];
        let icon = document
            .language
            .as_deref()
            .and_then(crate::languages::named)
            .map_or_else(
                || crate::icons::FileIcon::for_name(&document.name),
                |language| language.icon,
            );
        if self.pages.contains_key(&document.id) {
            if let Some(view) = self.pages.get(&document.id).and_then(|p| p.hex.as_ref()) {
                self.ui.set_status(&view.status(), "", "", "");
            } else if let Some(g) = self.grids.get(&document.id)
                && let Some(source) = self.documents.iter().find(|d| d.id == g.source)
            {
                let (rows, cols, format) = g.summary();
                let icon = crate::icons::FileIcon::for_name(&source.name);
                self.ui.set_status(
                    &format!("{rows} rows · {cols} columns"),
                    source.format.encoding_label(),
                    source.format.line_ending.label(),
                    format,
                );
                self.ui.set_language_icon(icon);
            } else if let Some(page) = self.pages.get(&document.id)
                && let Some(view) = &page.comparison
            {
                let unified = view.unified().then(|| view.unified_status());
                let side = unified
                    .as_ref()
                    .map_or_else(|| view.selected.get(), |(side, _)| *side);
                let source_id = view.source().ids[side];
                if let Some(doc) = self.documents.iter().find(|d| d.id == source_id) {
                    let position = if let Some((_, label)) = unified {
                        label
                    } else {
                        let (ln, col) = doc
                            .buffer
                            .line_and_column(view.editor(side).insert_position());
                        format!("Ln {ln}, Col {col}")
                    };
                    let lang = doc.language().to_string();
                    let icon = crate::icons::FileIcon::for_name(&doc.name);
                    self.ui.set_status(
                        &position,
                        doc.format.encoding_label(),
                        doc.format.line_ending.label(),
                        &lang,
                    );
                    self.ui.set_language_icon(icon);
                }
            } else if let Some(pad) = self
                .pages
                .get(&document.id)
                .and_then(|page| page.json_pad.as_ref())
            {
                let (buffer, cursor) = pad.active();
                let (ln, col) = buffer.line_and_column(cursor);
                self.ui
                    .set_status(&format!("Ln {ln}, Col {col}"), "UTF-8", "LF", "JSON");
                self.ui
                    .set_language_icon(crate::icons::FileIcon::for_name("data.json"));
            } else {
                let title = document
                    .name
                    .split(['·', ':'])
                    .next()
                    .unwrap_or("View")
                    .trim()
                    .to_string();
                self.ui.set_status(&title, "", "", "");
                self.ui.set_language_icon(crate::icons::FileIcon::Document);
            }
            return;
        }
        let eol = if document.format.mixed {
            "Mixed"
        } else {
            document.format.line_ending.label()
        };
        if let Some(page) = &document.large {
            let position = format!(
                "Page {} of {}  ·  Byte {}",
                find::ordinal(page.index + 1),
                find::ordinal(page.last_index + 1),
                find::ordinal(page.disk_offset(self.cursor_position()))
            );
            self.ui.set_status(
                &position,
                document.format.encoding_label(),
                if page.has_newline { eol } else { "—" },
                "Large File",
            );
            self.ui.set_language_icon(icon);
            return;
        }
        let (line, column) = document.buffer.line_and_column(self.cursor_position());
        let count = self.multi_state.count();
        let selection = self.selection();
        let document = &self.documents[self.active];
        let measure = self
            .selected
            .start(document.id, &document.buffer, selection, self.sender);
        let position = if count > 1 {
            format!("{count} cursors · Ln {line}")
        } else if let Some(label) = measure {
            if self.ui.window.w() >= 830 {
                format!("Sel {label}  ·  Ln {line}, Col {column}")
            } else {
                format!("Sel {label}")
            }
        } else if document.read_only {
            format!("Read-only · Ln {line}, Col {column}")
        } else {
            format!("Ln {line}, Col {column}")
        };
        let encoding = document.format.encoding_label();
        let language = match crate::languages::dialect(document.language(), &document.name) {
            "Shell-Unix-Generic" => "Shell",
            other => other,
        }
        .to_owned();
        if self.ui.inspector_open() {
            self.ui
                .inspect_document(&self.documents[self.active], icon, &language);
        }
        self.ui.minimap_cursor(line);
        self.ui.set_status(&position, encoding, eol, &language);
        self.ui.set_language_icon(icon);
    }

    fn document_settings_changed(&mut self) {
        self.refresh_review();
        self.refresh_tabs();
        self.update_status();
        self.schedule_checkpoint();
    }

    // An uncached file or a language change has no colors to keep on
    // screen. Start its bounded background parse without the typing delay.
    fn highlight_visible_tab(&mut self) {
        if self.document().can_highlight() {
            self.start_highlight();
        } else {
            self.schedule_highlight();
        }
    }

    fn schedule_highlight(&mut self) {
        if !self.document().can_highlight() {
            // Binding and edits already refresh the visible styles in update().
            // Retire stale syntax immediately without scheduling a second paint.
            self.syntax_timer = false;
            self.syntax_again = false;
            self.highlighter.forget(self.document().id);
            self.syntax_base = None;
            self.update_regions(Vec::new());
            if self.preferences.minimap.get() {
                self.ui.minimap_outline(None);
            }
            self.highlight_other_pane();
            return;
        }
        if !self.syntax_timer && !self.syntax_again {
            // A previous tab's timer may still arrive after a switch. It
            // must not consume the new tab's pending typing interval.
            self.syntax_timer = true;
            self.syntax_generation = self.syntax_generation.wrapping_add(1);
            let generation = self.syntax_generation;
            let sender = self.sender;
            app::add_timeout3(0.16, move |_| sender.send(Message::Highlight(generation)));
        }
    }

    fn finish_highlight(&mut self) {
        self.syntax_worker = false;
        if self.syntax_again {
            self.start_highlight();
        } else {
            self.highlight_other_pane();
        }
    }

    fn start_highlight(&mut self) {
        self.syntax_timer = false;
        self.syntax_again = false;
        // A timer from another tab or an edit before Select All / Delete can
        // still fire. It has no work in the new buffer.
        if !self.document().can_highlight() {
            self.highlight_other_pane();
            return;
        }
        if self.syntax_worker {
            self.highlighter.interrupt();
            self.syntax_again = true;
            return;
        }
        let doc = &self.documents[self.active];
        self.syntax_worker = self.highlighter.send(syntax::Request {
            id: doc.id,
            language: doc.language().to_owned(),
            revision: doc.buffer.revision(),
            text: doc.buffer.text(),
            map_tab_width: (self.preferences.minimap.get() && !self.ui.split())
                .then(|| doc.buffer.indent().tab_width),
        });
    }

    fn syntax_styles(&mut self) -> Option<Vec<u8>> {
        let doc = &self.documents[self.active];
        let length = doc.buffer.len() as usize;
        if length > syntax::MAX_STYLED_BYTES && doc.large.is_none() {
            if self.styles.len() != 0 {
                self.styles.set_text("");
                self.ui.redraw_editor();
            }
            self.rendered_styles.clear();
            return None;
        }
        // The revision here tracks byte alignment. A new parse is still
        // scheduled independently on every edit and checked on delivery.
        if let Some((id, language, revision, bytes)) = &mut self.syntax_base {
            let current = doc.buffer.revision();
            if *id != doc.id
                || language != doc.language()
                || (*revision != current && !doc.buffer.rebase_styles(*revision, bytes))
                || bytes.len() != length
            {
                self.syntax_base = None;
            } else {
                *revision = current;
            }
        }
        Some(
            self.syntax_base
                .as_ref()
                .map(|(_, _, _, bytes)| bytes.clone())
                .unwrap_or_else(|| vec![syntax::NORMAL; length]),
        )
    }

    fn paint_editor(&mut self) {
        if self.document().buffer.check_word(self.selection())
            && self.document().buffer.len() as usize > syntax::MAX_STYLED_BYTES
        {
            self.ui.redraw_editor();
        }
        let Some(mut styles) = self.syntax_styles() else {
            self.ui.set_match_end(None);
            return;
        };
        let doc = &self.documents[self.active];
        let line = doc.buffer.line_range(self.cursor_position());
        let end = (line.end as usize + 1).min(styles.len());
        for style in &mut styles[line.start as usize..end] {
            *style += 8;
        }
        if !self.find.current_for(doc) && doc.review.is_none() {
            doc.buffer.mark_word(&mut styles);
        }
        self.mark_brackets(&mut styles);
        if doc.review.is_some() {
            self.paint_review(&mut styles);
        }
        if self.find.current_for(doc) {
            self.find.hits.highlight(&mut styles, self.find.active);
        }
        self.paint_large_hits(&mut styles);
        for caret in self.multi_state.secondary() {
            let range = caret.range();
            if let Some(segment) = styles.get_mut(range.start as usize..range.end as usize) {
                segment.fill(syntax::CURSOR_SELECTION);
            }
        }
        // FLTK extends a line using its last glyph's style. A hit needs its
        // own fill on the glyphs only. Pass its projected end to the gutter.
        let match_end = (!line.is_empty()
            && doc.large.is_none()
            && doc.review.is_none()
            && matches!(
                styles[line.end as usize - 1],
                syntax::MATCH | syntax::CURRENT_MATCH
            )
            && !doc
                .buffer
                .selection()
                .is_some_and(|range| range.contains(&line.end)))
        .then(|| self.view_position(line.end));
        self.ui.set_match_end(match_end);
        if let Some(page) = &doc.large {
            page.split_draw_runs(&mut styles);
        }
        self.update_rendered_styles(self.fold_styles(styles));
    }

    fn update_rendered_styles(&mut self, styles: Vec<u8>) {
        let old = &self.rendered_styles;
        let (leading, trailing) = syntax::unchanged_edges(old, &styles);
        let end = styles.len() - trailing;
        let old_end = old.len() - trailing;
        if leading != end || leading != old_end {
            self.styles.replace(
                leading as i32..old_end as i32,
                std::str::from_utf8(&styles[leading..end]).expect("style codes are ASCII"),
            );
            // The style diff can end inside a multibyte character. FLTK
            // expects boundaries in the displayed (possibly folded) text.
            let buffer = self.editor_buffer();
            let start = buffer.align(leading as i32);
            let stop = buffer.next_character(buffer.align(end as i32));
            self.ui.redraw_styles(start, stop);
        }
        self.rendered_styles = styles;
    }

    // On tab changes and explicit settings changes, use the bounded cached
    // styles when available. Typing feeds the map through the syntax worker.
    fn refresh_minimap(&mut self) {
        if !self.preferences.minimap.get() {
            return;
        }
        let doc = self.document();
        if self.ui.split() || !doc.can_highlight() || self.pages.contains_key(&doc.id) {
            self.ui.minimap_outline(None);
            return;
        }
        let revision = doc.buffer.revision();
        let colors = self
            .syntax_base
            .as_ref()
            .filter(|(id, lang, rev, _)| {
                *id == doc.id && *rev == revision && lang == doc.language()
            })
            .map_or(&[][..], |(_, _, _, bytes)| bytes.as_slice());
        let map =
            crate::ui::Outline::read(&doc.buffer.text(), colors, doc.buffer.indent().tab_width);
        let line = doc.buffer.line_and_column(self.cursor_position()).0;
        self.ui.minimap_outline(Some((doc.id, revision, map)));
        self.ui.minimap_cursor(line);
    }

    fn recovery_store(&self) -> Option<&Storage> {
        self.storage.as_ref().or(self.secondary_store.as_ref())
    }
    fn schedule_checkpoint(&mut self) {
        // New session state, including a settings change, supersedes Quit.
        if self.pending_quit.take().is_some() {
            self.ui.notice("Quit cancelled · your workspace changed.");
        }
        if (self.recovery_store().is_some() || self.scratch_path.is_some())
            && !std::mem::replace(&mut self.checkpoint_timer, true)
        {
            let sender = self.sender;
            app::add_timeout3(0.85, move |_| sender.send(Message::Checkpoint));
        }
    }

    fn recovery_snapshot(&self) -> Session {
        self.session_with(|_, buffer| buffer.text())
    }

    fn session_with<T>(&self, mut text: impl FnMut(u64, &Buffer) -> T) -> Session<T> {
        let mut tabs = Vec::new();
        let mut active = 0;
        for (index, doc) in self.documents.iter().enumerate() {
            if index == self.active {
                active = tabs.len();
            }
            if !self.in_session(doc) {
                continue;
            }
            let input = self
                .checkpoint_buffer(doc)
                .map(|buffer| text(doc.id, buffer));
            let mut draft = doc.snapshot_with_text(input);
            if let Some(pad) = self
                .pages
                .get(&doc.id)
                .and_then(|page| page.json_pad.as_ref())
            {
                // Keep incomplete JSON verbatim. The recovered tab is a new,
                // editable draft, never a write back to the source document.
                draft.name = "Recovered input.json".into();
                draft.language = Some("JSON".into());
                draft.read_only = false;
                draft.cursor = pad.input_cursor();
                draft.indent = pad.input.indent();
            } else if let Some(sheet) = self.folder_state.sheets.get(&doc.id) {
                draft.sheet = Some(sheet.clone());
                draft.sheet_clean = !doc.dirty();
            }
            tabs.push(draft);
        }
        Session {
            view: self.window_settings(),
            library: self.library.clone(),
            history_paused: self.history_paused,
            recover_json: self.preferences.recover_json.get(),
            ask_before_quit: self.preferences.ask_before_quit.get(),
            updates: self.updater.preferences,
            workspaces: self.groups.clone(),
            recent_files: self.recent_files.clone(),
            recently_closed: self.recently_closed.clone(),
            split_editor: self.ui.split(),
            capture_key: self.capture.preferred(),
            snippets: self.writing.snippets.clone(),
            language_rules: self.language_rules.clone(),
            root: self.root.clone(),
            active: active.min(tabs.len().saturating_sub(1)),
            tabs,
        }
    }

    fn window_settings(&self) -> crate::session::WindowSettings {
        let (project_width, follow) = self.ui.project_preferences();
        crate::session::WindowSettings {
            project_width,
            follow_active_file: Some(follow),
            theme: self.theme,
            custom_theme: self.custom_theme.clone(),
            other_themes: self.other_themes.clone(),
            editor_font: self.editor_font.clone(),
            editor_size: Some(self.editor_size),
            compact: self.preferences.compact.get(),
            accent: self.preferences.accent.get(),
            reduce_motion: self.reduce_motion,
            ligatures: Some(self.preferences.ligatures.get()),
            line_spacing: self.preferences.spacing.get(),
            minimap: self.preferences.minimap.get(),
            auto_indent: Some(self.auto_indent),
            pair_brackets: self.pair_brackets,
            disable_word_highlight: self.disable_word_highlight,
            disable_paste_hints: self.disable_paste_hints,
            show_whitespace: self.ui.display_marks().0,
            indent_guides: self.ui.display_marks().1,
            profile: self.ui.profile.get(),
            shortcuts: crate::actions::shortcuts::saved(),
            word_wrap: self.word_wrap,
            recent_tabs: self.recent_tabs,
            quick_actions: Some(self.ui.quick_actions),
            toolbar_pins: self.ui.toolbar_pins,
            toolbar_order: self.ui.toolbar_order.clone(),
        }
    }

    fn background_checkpoint(&mut self) {
        if let Some(job) = &self.checkpoint_writer {
            if !job.is_finished() {
                self.schedule_checkpoint();
                return;
            }
            self.finish_checkpoint();
        }
        if self.recovery_store().is_some() && self.checkpoint_copy.is_none() {
            self.checkpoint_copy = Some(recovery::Batch::default());
            self.continue_checkpoint();
        }
    }

    fn continue_checkpoint(&mut self) {
        let (Some(mut batch), Some(storage)) =
            (self.checkpoint_copy.take(), self.recovery_store().cloned())
        else {
            return;
        };
        let sender = self.sender;
        let snapshot = match batch.advance(self) {
            Ok(Some(snapshot)) => snapshot,
            Ok(None) => {
                self.checkpoint_copy = Some(batch);
                app::add_timeout3(0.004, move |_| sender.send(Message::CopyCheckpoint));
                return;
            }
            Err(error) => {
                self.report_checkpoint(Err(error));
                self.finish_pending_quit(false);
                return;
            }
        };
        // An older completion may still be queued after reaping a finished job.
        self.checkpoint_generation = self.checkpoint_generation.wrapping_add(1);
        let generation = self.checkpoint_generation;
        match std::thread::Builder::new()
            .name("session-save".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(|| storage.checkpoint(snapshot))
                    .unwrap_or_else(|_| Err(std::io::Error::other("Session writer stopped.")));
                sender.send(Message::CheckpointWritten(generation));
                result
            }) {
            Ok(job) => self.checkpoint_writer = Some(job),
            Err(error) => {
                self.report_checkpoint(Err(error));
                self.finish_pending_quit(false);
            }
        }
    }

    fn finish_checkpoint(&mut self) -> bool {
        if let Some(job) = self.checkpoint_writer.take() {
            let result = job
                .join()
                .unwrap_or_else(|_| Err(std::io::Error::other("Session writer stopped.")));
            self.report_checkpoint(result)
        } else {
            false
        }
    }

    fn checkpoint(&mut self) -> bool {
        self.checkpoint_copy = None;
        // Synchronous barrier for fixtures that immediately reopen the session.
        self.finish_checkpoint();
        let Some(storage) = self.recovery_store() else {
            return false;
        };
        let result = storage.checkpoint(self.recovery_snapshot());
        self.report_checkpoint(result)
    }

    fn report_checkpoint(&mut self, result: std::io::Result<()>) -> bool {
        if let Err(error) = result {
            if crate::PROFILE_START.get().is_some() {
                eprintln!(
                    "airedit checkpoint failed: {:?} {:?}",
                    error.kind(),
                    error.raw_os_error()
                );
            }
            self.ui
                .notice(&format!("Session recovery unavailable: {error}"));
            self.checkpoint_error = true;
            false
        } else {
            if std::mem::take(&mut self.checkpoint_error) {
                self.ui.notice("");
            }
            true
        }
    }

    fn error(&self, title: &str, error: impl std::fmt::Display) {
        self.ui.show_error(title, &error.to_string());
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.ui.bind_buffer(None);
        self.ui.bind_other_pane(None);
        for (_, page) in self.pages.drain() {
            page.close(&mut self.ui.window);
        }
    }
}

const DEMO_NOTE: &str = "# Field notes\n\n## Saturday\n\nWalk the river trail before the paths get busy.\nBring a light jacket and the small camera.\n\n## To pack\n- [x] Water bottle\n- [ ] Spare battery\n- [ ] Notebook\n\n## Next time\nTry the east trail just after sunrise.\n";
