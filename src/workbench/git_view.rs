mod change_filter;
mod drawing;
mod graph;
mod groups;
mod hunks;
mod keyboard;
mod paging;
use super::*;
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Copy)]
pub enum Event {
    CursorMoved(usize),
    Refresh,
    Page(bool),
    EditingFilter,
    Filter,
    BrowseMatches,
    Pick(usize),
    File(usize),
    StageAll,
    StageFile,
    ToggleFiles,
    HunkAt(u64, usize),
    Commit,
    Previous,
    Next,
}

#[derive(Default)]
struct ViewData {
    overview: git::Overview,
    graph: graph::Graph,
    commit: Option<usize>,
    files: Vec<git::File>,
    differences: Vec<usize>,
    change_rows: Vec<Option<usize>>,
    staged: usize,
    collapsed: [bool; 2],
    files_hidden: bool,
    filtering: bool,
    file: Option<usize>,
    patch: Arc<git::Patch>,
    hunk: usize,
    revision: u64,
    hover: Option<hunks::Target>,
    pressed: Option<hunks::Target>,
    patch_columns: usize,
    cursor: [usize; 3],
}

const COMMIT_ROW: i32 = 48;
const CHANGE_ROW: i32 = 28;
const PATCH_ROW: i32 = 20;

use crate::actions::shortcuts::{ENTER, ESC};
static OPEN_HINT: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| format!("Press {ENTER} to open the focused item."));

impl ViewData {
    fn copy_commit_id(&self, row: usize, sender: app::Sender<Message>) {
        if let Some(commit) = self.overview.commits.get(row) {
            app::copy(&commit.id);
            sender.send(Message::InputNotice("Commit ID copied"));
        }
    }

    fn active_file(&self) -> Option<&git::File> {
        if self.filtering {
            return None;
        }
        let target = (*self.change_rows.get(self.cursor[0])?)?;
        if self.file == Some(target) {
            self.files.get(target)
        } else {
            None
        }
    }
}

pub struct GitView {
    pub repo: git::Repo,
    pub busy: bool,
    loading_history: bool,
    last_change: Option<git::File>,
    pending_filter: bool,
    browse_matches: bool,
    pager: paging::Pager,
    pub history: bool,
    pub serial: u64,
    data: Rc<RefCell<ViewData>>,
    branch: Choice,
    query: fltk::input::Input,
    scope: Choice,
    scope_path: Option<PathBuf>,
    list: Table,
    files: Table,
    patch: Table,
    changed_heading: Button,
    patch_heading: Frame,
    title: Frame,
    context: Frame,
    copy_id: Button,
    label: Frame,
    commit: fltk::input::MultilineInput,
    stage: Button,
    stage_all: Button,
    submit: Button,
    status: Frame,
    submitted: Option<String>,
}

impl GitView {
    pub(crate) fn has_loaded_content(&self) -> bool {
        let data = self.data.borrow();
        !self.busy
            && !data.patch.lines.is_empty()
            && matches!(self.status.label().as_str(), label if label.is_empty() || label == OPEN_HINT.as_str())
    }

    pub(crate) fn qa_branch(&mut self, select: bool) -> bool {
        let data = self.data.borrow();
        if select {
            let Some(index) = data
                .overview
                .branches
                .iter()
                .position(|name| name != &self.repo.branch)
            else {
                return false;
            };
            drop(data);
            self.branch.set_value(index as i32);
            self.branch.do_callback();
            true
        } else {
            data.overview.revision != self.repo.branch && !data.overview.commits.is_empty()
        }
    }

    pub fn history_title(&self) -> Option<String> {
        if !self.history {
            return None;
        }
        let file = if self.scope.value() == 1 {
            self.scope_path.as_ref().and_then(|path| path.file_name())
        } else {
            None
        };
        let data = self.data.borrow();
        let name = file
            .and_then(|path| path.to_str())
            .unwrap_or(&data.overview.revision);
        Some(format!("History · {name}"))
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_compact(&self, end: i32) -> Result<(), String> {
        if self.patch.h() < 41
            || self.patch.y() + self.patch.h() > self.status.y()
            || self.status.y() + self.status.h() > end
            || self.list.h() < self.list.row_height(0).max(1) * 2
            || self.list.h() % self.list.row_height(0).max(1) != 0
            || (self.history
                && (self.files.h() < 25 || self.files.y() + self.files.h() > self.patch.y()))
            || (!self.history
                && (self.list.y() + self.list.h() > self.commit.y()
                    || (self.commit.x() + self.commit.w() > self.submit.x()
                        && self.commit.y() + self.commit.h() > self.submit.y())))
        {
            return Err(format!(
                "Git list {}, patch {}, status at {}, available to {end}",
                self.list.h(),
                self.patch.h(),
                self.status.y()
            ));
        }
        eprintln!(
            "PASS compact Git list has {} complete rows",
            self.list.h() / self.list.row_height(0).max(1)
        );
        Ok(())
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_second_commit(&self) -> Result<(i32, i32), String> {
        if self.list.rows() < 2 {
            return Err("The test repository needs two commits".into());
        }
        Ok((
            self.list.x() + self.list.width() / 2,
            self.list.y() + self.list.row_height(0) + self.list.row_height(1) / 2,
        ))
    }

    pub(crate) fn qa_commit(&self) -> Option<usize> {
        self.data.borrow().commit
    }

    pub fn matches_scope(&self, scoped: bool, path: Option<&std::path::Path>) -> bool {
        (self.scope.value() == 1) == scoped && (!scoped || self.scope_path.as_deref() == path)
    }

    pub(crate) fn review_path(&self) -> Option<PathBuf> {
        if self.history {
            self.scope_path.clone()
        } else {
            self.data
                .borrow()
                .active_file()
                .map(|file| file.path.clone())
        }
    }

    pub fn set_file_scope(&mut self, scoped: bool, file: Option<PathBuf>) {
        if !self.history {
            return;
        }
        self.scope_path = file;
        if let Some(path) = &self.scope_path {
            self.scope.activate();
            self.scope
                .set_tooltip(&format!("Current file · {}", path.display()));
        } else {
            self.scope.deactivate();
            self.scope
                .set_tooltip("Open History from a file to filter its commits.");
        }
        self.scope
            .set_value(i32::from(scoped && self.scope_path.is_some()));
    }

    pub fn request(&mut self, event: Event) -> Option<git::Request> {
        if !self.history {
            self.sync_filter();
            if matches!(
                event,
                Event::EditingFilter | Event::Filter | Event::BrowseMatches
            ) {
                return self.apply_filter(event);
            }
            if self.data.borrow().filtering
                && !matches!(event, Event::CursorMoved(_) | Event::Refresh)
            {
                return None;
            }
        }
        if self.busy
            && !matches!(event, Event::CursorMoved(_))
            && !(self.history
                && (matches!(event, Event::Refresh)
                    || (!self.loading_history && matches!(event, Event::Pick(_)))))
        {
            return None;
        }
        let mut data = self.data.borrow_mut();
        match event {
            Event::CursorMoved(pane) => {
                if pane == 2 && !data.patch.positions.is_empty() {
                    data.hunk = data
                        .patch
                        .positions
                        .partition_point(|&start| start <= data.cursor[2])
                        .saturating_sub(1);
                    self.label.set_label(&format!(
                        "{} of {}",
                        data.hunk + 1,
                        data.patch.positions.len()
                    ));
                }
                if !self.history {
                    if pane == 0 {
                        self.patch.redraw();
                    }
                    self.refresh_buttons(&data);
                }
                None
            }
            Event::Previous | Event::Next => {
                let count = data.patch.positions.len();
                if count != 0 {
                    data.hunk = (data.hunk
                        + if matches!(event, Event::Next) {
                            1
                        } else {
                            count - 1
                        })
                        % count;
                    data.cursor[2] = data.patch.positions[data.hunk];
                    self.patch.set_row_position(data.cursor[2] as i32);
                    self.label
                        .set_label(&format!("{} of {}", data.hunk + 1, count));
                    self.patch.redraw();
                }
                None
            }
            Event::EditingFilter | Event::Filter | Event::BrowseMatches => None,
            Event::Refresh if !self.history => {
                let preferred = data.file.and_then(|index| data.files.get(index)).cloned();
                Some(data.overview.changes.as_ref()?.refresh(preferred))
            }
            Event::Page(forward) if !self.history => {
                data.overview.changes.as_ref()?.adjacent(forward)
            }
            Event::Page(older) => {
                let page = data.overview.page.as_ref()?;
                if self.query.value() != page.query() {
                    self.status.set_label(&format!(
                        "Press {ENTER} to apply the search before changing pages."
                    ));
                    return None;
                }
                let next = page.adjacent(older)?;
                self.loading_history = true;
                Some(git::Request::HistoryPage(next))
            }
            Event::Refresh => {
                self.loading_history = true;
                Some(git::Request::History {
                    branch: data
                        .overview
                        .branches
                        .get(self.branch.value().max(0) as usize)
                        .cloned()
                        .unwrap_or_else(|| self.repo.branch.clone()),
                    query: self.query.value(),
                    path: if self.scope.value() == 1 {
                        self.scope_path.clone()
                    } else {
                        None
                    },
                })
            }
            Event::Pick(index) if self.history => Some(git::Request::CommitDetail(
                data.overview.commits.get(index)?.id.clone(),
                data.overview.page.as_ref().and_then(|page| page.path()),
            )),
            Event::Pick(index) | Event::File(index) => {
                let index = if self.history {
                    index
                } else {
                    data.change_rows.get(index).and_then(|row| *row)?
                };
                let file = data.files.get(index)?.clone();
                let commit = data
                    .commit
                    .and_then(|index| data.overview.commits.get(index))
                    .map(|commit| commit.id.clone());
                Some(git::Request::Patch { file, commit })
            }
            Event::StageAll => data
                .overview
                .changes
                .as_ref()?
                .can_stage_all()
                .then_some(git::Request::StageAll),
            Event::StageFile => data.active_file().cloned().map(git::Request::StageFile),
            Event::ToggleFiles => {
                if self.history && !data.files.is_empty() {
                    data.files_hidden = !data.files_hidden;
                    self.changed_heading.redraw();
                    let (x, y, w) = (self.files.x(), self.files.y(), self.files.w());
                    history_diff_layout(
                        &mut self.files,
                        &mut self.patch_heading,
                        &mut self.patch,
                        (x, y, w, self.status.y()),
                        data.patch_columns,
                        data.files_hidden,
                    );
                    if !data.files_hidden {
                        keyboard::reveal(&mut self.files, data.cursor[1]);
                    }
                }
                None
            }
            Event::HunkAt(rev, hunk) if !self.history => data.hunk_request(rev, hunk),
            Event::HunkAt(..) => None,
            Event::Commit => {
                if !data.overview.changes.as_ref()?.can_commit() {
                    return None;
                }
                let message = self.commit.value();
                self.submitted = Some(message.clone());
                Some(git::Request::Commit(message))
            }
        }
    }

    pub fn result(&mut self, result: Result<git::ResultData, String>) -> Option<Event> {
        self.busy = false;
        self.loading_history = false;
        if let Some(sent) = self.submitted.take()
            && matches!(&result, Ok(git::ResultData::Changed))
            && self.commit.value() == sent
        {
            self.commit.set_value("");
        }
        // A filter typed during a Git operation supersedes its snapshot,
        // but a completed write must always refresh from the index first.
        // Never paint a slow filter response over a newer query. A full
        // refresh carries fresh status, so always keep that snapshot.
        if let Ok(git::ResultData::Overview(overview)) = &result
            && let Some(page) = &overview.changes
            && page.filter != self.query.value()
            && self
                .data
                .borrow()
                .overview
                .changes
                .as_ref()
                .is_some_and(|old| page.same_snapshot(old))
        {
            self.pending_filter = false;
            return Some(Event::Filter);
        }
        let changed = matches!(&result, Ok(git::ResultData::Changed));
        let next = self.install_result(result);
        if !changed && std::mem::take(&mut self.pending_filter) {
            return Some(Event::Filter);
        }
        next
    }

    fn install_result(&mut self, result: Result<git::ResultData, String>) -> Option<Event> {
        let model = self.data.clone();
        let mut data = model.borrow_mut();
        match result {
            Ok(git::ResultData::Overview(mut overview)) => {
                let desired = overview.revision.clone();
                if self.history {
                    if overview.branches.is_empty() {
                        overview.branches = std::mem::take(&mut data.overview.branches);
                    } else {
                        self.branch.clear();
                        for name in &overview.branches {
                            self.branch.add(
                                &name.replace('/', "\\/"),
                                fltk::enums::Shortcut::None,
                                MenuFlag::Normal,
                                |_| {},
                            );
                        }
                    }
                    let branch = overview
                        .branches
                        .iter()
                        .position(|branch| branch == &desired)
                        .or_else(|| {
                            overview
                                .branches
                                .iter()
                                .position(|branch| branch == &self.repo.branch)
                        })
                        .unwrap_or(0);
                    self.branch.set_value(branch as i32);
                    data.graph = graph::Graph::layout(&overview.commits);
                }
                let selection = std::mem::take(&mut overview.selection);
                data.overview = overview;
                data.filtering = data
                    .overview
                    .changes
                    .as_ref()
                    .is_some_and(|page| page.filter != self.query.value());
                data.commit = (!data.overview.commits.is_empty()).then_some(0);
                self.present_selection(&mut data, selection);
                // Disabling a focused pager button can hand focus to the
                // list synchronously. Publish the new cursor first.
                drop(data);
                self.pager.update(&model.borrow().overview);
                if !self.history
                    && !model.borrow().filtering
                    && std::mem::take(&mut self.browse_matches)
                    && self.query.has_focus()
                {
                    self.focus_list();
                }
                None
            }
            Ok(git::ResultData::CommitDetail(id, selection)) => {
                data.commit = data
                    .overview
                    .commits
                    .iter()
                    .position(|commit| commit.id == id);
                self.present_selection(&mut data, selection);
                None
            }
            Ok(git::ResultData::Patch(file, patch)) => {
                data.file = data.files.iter().position(|candidate| *candidate == file);
                self.present_patch(&mut data, Ok(patch));
                None
            }
            Ok(git::ResultData::Changed) => Some(Event::Refresh),
            Err(error) => {
                if self.history
                    && let Some(page) = &data.overview.page
                {
                    if let Some(index) = data
                        .overview
                        .branches
                        .iter()
                        .position(|b| *b == data.overview.revision)
                    {
                        self.branch.set_value(index as i32);
                    }
                    self.scope.set_value(i32::from(page.path().is_some()));
                }
                self.status.set_label(&error.replace('\n', " "));
                self.status.set_tooltip(&error);
                self.refresh_buttons(&data);
                None
            }
        }
    }

    fn present_selection(&mut self, data: &mut ViewData, selection: git::FileSelection) {
        data.files = selection.files;
        data.differences = selection.differences;
        if self.history {
            if let Some(commit) = data
                .commit
                .and_then(|index| data.overview.commits.get(index))
            {
                self.title.set_label(&commit.subject);
                self.title.set_tooltip(&commit.subject);
                self.copy_id.set_label(&commit.id[..8]);
                self.copy_id.set_tooltip(&format!(
                    "Copy full commit ID   {}\n{}",
                    crate::actions::shortcuts::CLIPBOARD[0].1,
                    commit.id
                ));
                self.copy_id.activate();
                ui::set_visible(&mut self.copy_id, self.context.visible());
                let meta = format!(
                    "{}   ·   {}   ·   {}",
                    commit.author, commit.date, commit.day
                );
                self.context.set_label(&meta);
                self.context.set_tooltip(&meta);
            } else {
                self.title.set_label("No matching commits");
                self.title.set_tooltip("");
                self.copy_id.deactivate();
                self.copy_id.hide();
                self.context.set_label("");
                self.context.set_tooltip("");
            }
            if data.files.is_empty() {
                self.changed_heading.deactivate();
            } else {
                self.changed_heading.activate();
            }
            let rows = data.overview.commits.len() as i32;
            if self.list.rows() != rows {
                self.list.set_rows(rows);
                self.list.set_row_height_all(COMMIT_ROW);
            }
            self.files.set_rows(data.files.len() as i32);
            self.files.set_row_height_all(25);
            let merge = data
                .commit
                .and_then(|i| data.overview.commits.get(i))
                .is_some_and(|commit| commit.parents.len() > 1);
            let base = if merge { "  ·  vs first parent" } else { "" };
            self.changed_heading
                .set_label(&format!("Changed files ({}){base}", data.files.len()));
            let (x, y, w) = (self.files.x(), self.files.y(), self.files.w());
            history_diff_layout(
                &mut self.files,
                &mut self.patch_heading,
                &mut self.patch,
                (x, y, w, self.status.y()),
                data.patch_columns,
                data.files_hidden && self.changed_heading.visible(),
            );
        } else {
            if let Some(file) = selection
                .initial
                .as_ref()
                .and_then(|(i, _)| data.files.get(*i))
            {
                data.collapsed[usize::from(!file.staged)] = false;
            }
            data.rebuild();
            self.list.set_rows(data.change_rows.len() as i32);
            self.list.set_row_height_all(CHANGE_ROW);
            self.title.set_label(
                if data
                    .overview
                    .changes
                    .as_ref()
                    .is_some_and(|p| !p.filter.is_empty())
                {
                    "No files match this filter"
                } else {
                    "No working tree changes"
                },
            );
            self.title.set_tooltip("");
        }
        data.file = selection.initial.as_ref().map(|(index, _)| *index);
        let patch = selection
            .initial
            .map_or_else(|| Ok(git::Patch::default()), |(_, patch)| patch);
        self.present_patch(data, patch);
    }

    fn present_patch(&mut self, data: &mut ViewData, patch: Result<git::Patch, String>) {
        let file = data.file.and_then(|index| data.files.get(index));
        let path = file.map_or_else(String::new, |file| file.path.display().to_string());
        self.status.set_label("");
        self.status.set_tooltip("");
        if let Some(page) = &data.overview.changes {
            let message = change_filter::scope_hint(page, data.files.len());
            self.status.set_label(message);
            self.status.set_tooltip(message);
        }
        if self.history {
            self.patch_heading
                .set_label(if path.is_empty() { "Diff" } else { &path });
            self.patch_heading.set_tooltip(&path);
        } else if !path.is_empty() {
            self.last_change = file.cloned();
            self.title.set_label(&path);
            self.title.set_tooltip(&path);
        }
        data.revision = data.revision.wrapping_add(1);
        data.pressed = None;
        data.hover = None;
        data.patch = Arc::new(match patch {
            Ok(patch) => patch,
            Err(error) => {
                self.status.set_label(&error.replace('\n', " "));
                self.status.set_tooltip(&error);
                git::Patch::default()
            }
        });
        let reserve = if !self.history
            && data
                .file
                .and_then(|i| data.files.get(i))
                .is_some_and(|f| f.status == 'M')
        {
            hunks::action_columns()
        } else {
            0
        };
        data.patch_columns = data
            .patch
            .lines
            .iter()
            .map(|line| {
                columns(&line.text)
                    + if matches!(line.mark, Mark::Header) {
                        reserve
                    } else {
                        0
                    }
            })
            .max()
            .unwrap_or(0);
        data.cursor = [
            if self.history {
                data.commit.unwrap_or(0)
            } else {
                data.change_rows
                    .iter()
                    .position(|row| row.is_some() && row == &data.file)
                    .unwrap_or(0)
            },
            data.file.unwrap_or(0),
            0,
        ];
        data.hunk = 0;
        let count = data.patch.positions.len();
        self.label.set_label(&if count == 0 {
            String::new()
        } else {
            format!("1 of {count}")
        });
        self.patch.set_rows(data.patch.lines.len() as i32);
        self.patch.set_row_height_all(PATCH_ROW);
        self.patch.set_row_position(0);
        let mut bar = self.patch.hscrollbar();
        if bar.value() != 0. {
            bar.set_value(0.);
            bar.do_callback();
        }
        keyboard::reveal(&mut self.list, data.cursor[0]);
        if self.history {
            keyboard::reveal(&mut self.files, data.cursor[1]);
        }
        fit_patch_width(&mut self.patch, data.patch_columns);
        self.patch.redraw();
        self.list.redraw();
        self.files.redraw();
        if self.history && data.overview.commits.is_empty() {
            self.status.set_label(
                if self.query.value().is_empty() && self.scope.value() == 0 {
                    "This branch has no commits yet."
                } else {
                    "No matching commits. Clear the search or change the file scope."
                },
            );
        }
        self.refresh_buttons(data);
    }

    fn refresh_buttons(&self, data: &ViewData) {
        if self.history {
            return;
        }
        let mut stage = self.stage.clone();
        let target = data.active_file();
        let scope = data
            .overview
            .changes
            .as_deref()
            .map_or("", |page| change_filter::scope_hint(page, data.files.len()));
        let current = self.status.label();
        if current == scope || current == OPEN_HINT.as_str() {
            let hint = if !data.filtering && target.is_none() && data.file.is_some() {
                OPEN_HINT.as_str()
            } else {
                scope
            };
            if current != hint {
                let mut status = self.status.clone();
                status.set_label(hint);
                status.set_tooltip(hint);
            }
        }
        if let Some(file) = target {
            stage.set_label(if file.staged {
                "Unstage File"
            } else {
                "Stage File"
            });
            stage.activate();
        } else {
            stage.deactivate();
        }
        if let Some(page) = data.overview.changes.as_ref() {
            for (mut button, allowed) in [
                (self.stage_all.clone(), page.can_stage_all()),
                (self.submit.clone(), page.can_commit()),
            ] {
                if !data.filtering && allowed {
                    button.activate();
                } else {
                    button.deactivate();
                }
            }
        }
    }
}

fn history_diff_layout(
    files: &mut Table,
    heading: &mut Frame,
    patch: &mut Table,
    bounds: (i32, i32, i32, i32),
    patch_columns: usize,
    collapsed: bool,
) {
    let (x, y, w, bottom) = bounds;
    // A short pane still needs a file row and enough room to read the
    // selected patch. Let the table scroll before it covers the diff.
    let available = bottom - y;
    let compact = available < 110;
    let gap = if compact { 4 } else { 40 };
    let rows = ((available - gap - 44) / 25).clamp(1, 4);
    let height = if collapsed && available >= 110 {
        0
    } else {
        files.rows().min(rows) * 25
    };
    files.resize(x, y, w, height.max(1));
    files.set_col_width(0, (w - 9).max(1));
    if height == 0 {
        files.hide();
    } else {
        files.show();
    }
    let top = y + height;
    ui::set_visible(heading, !compact);
    heading.resize(x, top + 8, w, 28);
    let start = top + gap - 4;
    patch.resize(x, start, w, (bottom - start - 4).max(1));
    fit_patch_width(patch, patch_columns);
}

fn fit_patch_width(patch: &mut Table, longest: usize) {
    let width = (patch.w() - 9).max(code_width(longest) + 90);
    patch.set_col_width(0, width);
}

impl Page {
    pub fn git(
        window: &Window,
        colors: &Colors,
        sender: app::Sender<Message>,
        id: u64,
        repo: git::Repo,
        history: bool,
    ) -> Self {
        let (mut group, mut paper) = start(window);
        surface(&mut paper, colors);
        let mut header = ui::panel(colors, true, false);
        let mut branch = Choice::new(0, 0, 0, 0, None);
        select::style_with_icon(&mut branch, colors, &[], Some(Control::Branch));
        branch.add(
            &repo.branch.replace('/', "\\/"),
            fltk::enums::Shortcut::None,
            MenuFlag::Normal,
            |_| {},
        );
        branch.set_value(0);
        branch.set_tooltip("Review a branch without checking it out");
        let mut query_border = Frame::new(0, 0, 0, 0, None);
        let mut query = ui::input();
        ui::input_border(&mut query_border, &query, colors);
        let mut filter = if history {
            ui::input_hint(&mut query, "Search history…", false, colors);
            query.set_tooltip(&format!("Search commit messages, then press {ENTER}"));
            query.set_trigger(fltk::enums::CallbackTrigger::EnterKeyAlways);
            query.set_callback(move |_| sender.send(Message::GitEvent(id, Event::Refresh)));
            None
        } else {
            Some(change_filter::Field::new(&mut query, colors, sender, id))
        };
        let mut scope = picker(
            ["All files", "Current file"].into_iter(),
            &[
                ("All files", Control::Document),
                ("Current file", Control::Focus),
            ],
            colors,
        );
        let mut load = button(
            if history { "Search" } else { "Refresh" },
            Some(if history {
                Control::Search
            } else {
                Control::Reload
            }),
            ButtonLook::Quiet,
            colors,
        );
        load.set_tooltip(if history {
            "Search history with the selected branch and file scope"
        } else {
            "Refresh changes"
        });
        let mut all = button("Stage All", None, ButtonLook::Outline, colors);
        all.set_tooltip("Stage every change in this repository, including files outside the list");
        let mut stage = button("Stage File", None, ButtonLook::Quiet, colors);
        let mut previous = button("", Some(Control::Up), ButtonLook::Quiet, colors);
        let mut next = button("", Some(Control::Down), ButtonLook::Quiet, colors);
        ui::name_icon_button(&mut previous, "Previous change", "Previous change");
        ui::name_icon_button(&mut next, "Next change", "Next change");
        let mut title = ui::label(if history {
            "Loading history…"
        } else {
            "Loading changes…"
        });
        if history {
            let colors = colors.clone();
            title.super_draw(false);
            title.draw(move |title| {
                let p = colors.get();
                text(
                    &title.label(),
                    (title.x(), title.y(), title.w(), title.h()),
                    Font::HelveticaBold,
                    18,
                    p.ink,
                );
            });
        } else {
            drawing::path(&mut title, colors, true);
        }
        let mut context = themed_label("", colors);
        let mut copy_id = button(
            "Copy commit ID",
            Some(Control::Copy),
            ButtonLook::Outline,
            colors,
        );
        copy_id.deactivate();
        copy_id.hide();
        let data = Rc::new(RefCell::new(ViewData::default()));
        let model = data.clone();
        let palette = colors.clone();
        let mut changed_heading = button("Changed files", None, ButtonLook::Quiet, colors);
        changed_heading.set_tooltip("Show or hide the changed files");
        changed_heading.draw(move |heading| {
            let rect = (heading.x(), heading.y(), heading.w(), heading.h());
            groups::draw(
                &heading.label(),
                model.borrow().files_hidden,
                rect,
                palette.get(),
                appearance::hovered(heading) || appearance::focused(heading),
            );
        });
        let mut patch_heading = ui::label("");
        drawing::path(&mut patch_heading, colors, false);
        let mut sidebar_rule = ui::panel(colors, true, false);
        let mut commits_heading = ui::label("");
        caption(&mut commits_heading, "Commits", colors, true);
        if !history {
            changed_heading.hide();
            patch_heading.hide();
            commits_heading.hide();
        }
        let mut progress = themed_label("", colors);
        let mut status = themed_label("", colors);
        let mut pager = paging::Pager::new(id, colors, sender, history);
        let mut list = table();
        let mut files = table();
        let mut patch = table();
        list.set_cols(1);
        list.set_row_height_all(if history { COMMIT_ROW } else { CHANGE_ROW });
        files.set_cols(1);
        files.set_row_height_all(25);
        patch.set_cols(1);
        let mut commit_border = Frame::new(0, 0, 0, 0, None);
        let mut commit = fltk::input::MultilineInput::new(0, 0, 0, 0, None);
        ui::input_border(&mut commit_border, &commit, colors);
        ui::input_hint(&mut commit, "Commit message", true, colors);
        commit.set_wrap(true);
        commit.set_tooltip("Commit message");
        commit.set_text_size(13);
        let mut submit = button("Commit", None, ButtonLook::Primary, colors);
        let model = data.clone();
        copy_id.set_callback(move |_| {
            let data = model.borrow();
            if let Some(row) = data.commit {
                data.copy_commit_id(row, sender);
            }
        });
        let palette = colors.clone();
        let model = data.clone();
        appearance::table_cells(&mut list, move |table, context, row, _, x, y, w, h| {
            if context != TableContext::Cell {
                return;
            }
            let view = model.borrow();
            let p = palette.get();
            if history {
                drawing::commit(&view, row as usize, (x, y, w, h), p);
            } else {
                match view.change_rows.get(row as usize) {
                    Some(Some(index)) => drawing::file(
                        &view.files[*index],
                        view.differences[*index],
                        p,
                        (x, y, w, h),
                        view.file == Some(*index),
                    ),
                    Some(None) => {
                        let (label, closed) = view.group_label(row as usize);
                        groups::draw(&label, closed, (x, y, w, h), p, false);
                    }
                    None => (),
                }
            }
            keyboard::outline(table, row, view.cursor[0], y, h, p.accent);
        });
        let palette = colors.clone();
        let model = data.clone();
        appearance::table_cells(&mut files, move |table, context, row, _, x, y, w, h| {
            if context == TableContext::Cell {
                let data = model.borrow();
                if let Some(file) = data.files.get(row as usize) {
                    drawing::file(
                        file,
                        data.differences[row as usize],
                        palette.get(),
                        (x, y, w, h),
                        data.file == Some(row as usize),
                    );
                    keyboard::outline(table, row, data.cursor[1], y, h, palette.get().accent);
                }
            }
        });
        let palette = colors.clone();
        let model = data.clone();
        appearance::table_cells(&mut patch, move |table, context, row, _, x, y, w, h| {
            if context == TableContext::Cell {
                hunks::draw(
                    table,
                    &model.borrow(),
                    history,
                    row as usize,
                    (x, y, w, h),
                    palette.get(),
                );
                keyboard::outline(
                    table,
                    row,
                    model.borrow().cursor[2],
                    y,
                    h,
                    palette.get().accent,
                );
            }
        });
        for (pane, table) in [&mut list, &mut files, &mut patch].into_iter().enumerate() {
            keyboard::connect(table, pane, history, data.clone(), sender, id);
        }
        for (button, event) in [
            (&mut load, Event::Refresh),
            (&mut all, Event::StageAll),
            (&mut stage, Event::StageFile),
            (&mut changed_heading, Event::ToggleFiles),
            (&mut previous, Event::Previous),
            (&mut next, Event::Next),
            (&mut submit, Event::Commit),
        ] {
            button.set_callback(move |_| sender.send(Message::GitEvent(id, event)));
        }
        branch.set_callback(move |_| sender.send(Message::GitEvent(id, Event::Refresh)));
        scope.set_callback(move |_| sender.send(Message::GitEvent(id, Event::Refresh)));
        let view = GitView {
            repo,
            busy: false,
            loading_history: false,
            last_change: None,
            pending_filter: false,
            browse_matches: false,
            pager: pager.clone(),
            history,
            serial: 0,
            data: data.clone(),
            branch: branch.clone(),
            query: query.clone(),
            scope: scope.clone(),
            scope_path: None,
            list: list.clone(),
            files: files.clone(),
            patch: patch.clone(),
            changed_heading: changed_heading.clone(),
            patch_heading: patch_heading.clone(),
            title: title.clone(),
            context: context.clone(),
            copy_id: copy_id.clone(),
            label: progress.clone(),
            commit: commit.clone(),
            stage: stage.clone(),
            stage_all: all.clone(),
            submit: submit.clone(),
            status: status.clone(),
            submitted: None,
        };
        for button in [&mut all, &mut stage, &mut submit] {
            button.deactivate();
        }
        if history {
            all.hide();
            stage.hide();
            commit.hide();
            commit_border.hide();
            submit.hide();
        } else {
            scope.hide();
            files.hide();
            context.hide();
            branch.set_tooltip("Open commit history and choose a branch");
            branch.super_handle_first(false);
            branch.handle(move |widget, event| {
                use fltk::enums::{Event as Input, Key};
                if event == Input::Push
                    || (event == Input::KeyDown
                        && (matches!(
                            app::event_key(),
                            Key::Enter | Key::KPEnter | Key::Down | Key::Up
                        ) || app::event_key() == Key::from_char(' ')))
                {
                    let _ = widget.take_focus();
                    sender.send(Message::Do(Action::GitHistory));
                    return true;
                }
                if matches!(
                    event,
                    Input::Focus | Input::Unfocus | Input::Enter | Input::Leave
                ) {
                    appearance::redraw_region(widget, 1);
                }
                false
            });
        }
        let layout_data = data.clone();
        let layout_colors = colors.clone();
        end(window, &mut group);
        Self {
            group,
            icon: PaletteIcon::Control(Control::Branch),
            git: Some(view),
            json_pad: None,
            utility: None,
            comparison: None,
            hex: None,
            visual_choice: None,
            layout: Box::new(move |x, y, w, h| {
                paper.resize(x, y, w, h);
                let side = if history {
                    (w * 42 / 100).clamp(250, 495)
                } else {
                    (w * 28 / 100).clamp(242, 315)
                };
                header.resize(x, y, w, 34);
                let p = layout_colors.get();
                for grid in [&mut list, &mut files, &mut patch] {
                    grid.set_color(p.paper);
                    appearance::scrollbars([grid.scrollbar(), grid.hscrollbar()], p.paper, p);
                }
                ui::apply_input_theme(&mut query, p);
                ui::apply_input_theme(&mut commit, p);
                let narrow = w < 710;
                let branch_width = if history {
                    if narrow { 104 } else { 142 }
                } else {
                    (side - 130).clamp(84, 148)
                };
                branch.resize(x + 10, y + 5, branch_width, 24);
                let start = x + branch_width + 18;
                let scope_width = if narrow { 107 } else { 139 };
                let load_width = if history && !narrow { 88 } else { 28 };
                let query_width =
                    (x + w - 158 - start - scope_width - load_width - 16).clamp(78, 308);
                if history {
                    query_border.resize(start, y + 5, query_width, 24);
                    query.resize(start + 6, y + 7, query_width - 12, 20);
                }
                scope.resize(start + query_width + 8, y + 5, scope_width, 24);
                load.resize(
                    if history {
                        start + query_width + scope_width + 16
                    } else {
                        x + side - 116
                    },
                    y + 5,
                    load_width,
                    24,
                );
                all.resize(x + side - 81, y + 5, 73, 24);
                let split = x + side;
                sidebar_rule.resize(split, y + 34, 1, (h - 34).max(1));
                let bottom = y + h - 24;
                pager.layout(x, bottom, side);
                status.resize(split + 10, bottom, (w - side - 20).max(1), 23);
                progress.resize(x + w - 144, y + 5, 62, 24);
                previous.resize(x + w - 74, y + 5, 26, 24);
                next.resize(x + w - 42, y + 5, 26, 24);
                if history {
                    // In a shallow dock, use the heading's space for the
                    // second commit's author and date.
                    let compact_list = h < 229;
                    ui::set_visible(&mut commits_heading, !compact_list);
                    commits_heading.resize(x, y + 34, side, 27);
                    let top = y + if compact_list { 34 } else { 61 };
                    let available = bottom - top;
                    let height = if compact_list {
                        available / COMMIT_ROW * COMMIT_ROW
                    } else {
                        available
                    };
                    list.resize(x, top, side, height.max(1));
                    let left = split + 12;
                    let detail_width = w - side - 23;
                    let compact = h < 264;
                    ui::set_visible(&mut context, !compact);
                    ui::set_visible(&mut changed_heading, !compact);
                    let files_top = y + if compact { 64 } else { 127 };
                    title.resize(left, y + if compact { 34 } else { 42 }, detail_width, 30);
                    let show_id = !compact && copy_id.active();
                    ui::set_visible(&mut copy_id, show_id);
                    copy_id.resize(left, y + 73, 105, 22);
                    context.resize(left + 117, y + 72, detail_width - 117, 24);
                    changed_heading.resize(left, y + 101, detail_width, 26);
                    history_diff_layout(
                        &mut files,
                        &mut patch_heading,
                        &mut patch,
                        (left, files_top, detail_width, bottom),
                        layout_data.borrow().patch_columns,
                        !compact && layout_data.borrow().files_hidden,
                    );
                } else {
                    let inset = if h < 254 { 0 } else { 34 };
                    if let Some(field) = &mut filter {
                        let rect = if inset == 0 {
                            (split + 101, y + 5, (w - side - 245).clamp(90, 260))
                        } else {
                            (x + 10, y + 39, side - 20)
                        };
                        field.layout(&mut query_border, &mut query, rect);
                    }
                    if h < 218 {
                        // Reserve whole rows so that a group heading never
                        // peeks through behind the commit field at rest.
                        let available = (h - 98).max(1);
                        let height = (available / CHANGE_ROW * CHANGE_ROW).max(1);
                        let top = bottom - 36 - (available - height) / 2;
                        list.resize(x, y + 34, side, height);
                        commit_border.resize(x + 9, top, side - 113, 32);
                        commit.resize(x + 14, top + 5, side - 123, 22);
                        submit.resize(x + side - 98, top + 4, 86, 24);
                    } else {
                        // Leave a small gap above the message instead of
                        // clipping a filename against the field's border.
                        let rows = ((h - 145 - inset) / CHANGE_ROW).max(1);
                        list.resize(x, y + 34 + inset, side, rows * CHANGE_ROW);
                        commit_border.resize(x + 11, y + h - 109, side - 22, 50);
                        commit.resize(x + 17, y + h - 105, side - 34, 42);
                        submit.resize(x + side - 98, y + h - 53, 86, 24);
                    }
                    title.resize(split + 1, y + 34, w - side - 1, 33);
                    let available = (bottom - y - 67).max(1);
                    let height = if available >= 3 * PATCH_ROW {
                        available / PATCH_ROW * PATCH_ROW
                    } else {
                        available
                    };
                    patch.resize(split + 1, y + 67, w - side - 1, height);
                    fit_patch_width(&mut patch, layout_data.borrow().patch_columns);
                    stage.resize(split + 8, y + 5, 86, 24);
                }
                list.set_col_width(0, side - 9);
            }),
        }
    }
}
