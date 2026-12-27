//! Bind each search and replacement to the displayed source and revision.
//! Tool tabs have an empty placeholder document that must never be edited.
mod worker;
use super::*;
use crate::search::{self, Options};
use regex::Regex;
use std::{ops::Range, rc::Rc};
use worker::{Operation, Reply, ResultData, Worker};

// A distant row has no display coordinates until the next paint.
// Look back only far enough to measure its prefix. Avoid scanning an
// entire minified document for an optional horizontal adjustment.
fn field_prefix(
    read: impl Fn(Range<i32>) -> String,
    hit: Range<i32>,
    limit: i32,
) -> Option<(String, usize)> {
    if hit.end - hit.start > limit {
        return None;
    }
    for bytes in [limit.min(512), limit] {
        let start = (hit.end - bytes).max(0);
        if start > hit.start {
            continue;
        }
        let mut sample = read(start..hit.end);
        // The read can round the start down to a UTF-8 boundary.
        let offset = sample.len().checked_sub((hit.end - hit.start) as usize)?;
        if sample[offset..].contains('\n') {
            return None;
        }
        if let Some(i) = sample[..offset].rfind('\n') {
            sample.drain(..=i);
            return Some((sample, offset - i - 1));
        }
        if sample.len() == hit.end as usize {
            return Some((sample, offset));
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Document,
    Json(usize),
    Compare(usize),
    Unified(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Target {
    tab: u64,
    source: u64,
    revision: u64,
    buffer_id: usize,
    scope: Scope,
    readonly: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct Key {
    target: Target,
    query: String,
    options: Options,
}

// Fallback when the user moves the caret while the worker is running.
// Avoid jumping to the old caret or retaining one offset per match.
fn after_replacement(cursor: usize, runs: &[(Range<usize>, std::ffi::CString)]) -> usize {
    let mut next = cursor;
    for (range, text) in runs {
        if cursor < range.start {
            break;
        }
        if cursor < range.end {
            return next
                .saturating_sub((cursor - range.start).saturating_sub(text.as_bytes().len()));
        }
        next = next - range.len() + text.as_bytes().len();
    }
    next
}

pub(super) fn ordinal(n: impl ToString) -> String {
    let mut digits = n.to_string();
    for i in (1..digits.len()).rev().skip(2).step_by(3) {
        digits.insert(i, ',');
    }
    digits
}

fn prefix_index(hits: &search::Matches, caret: usize, movement: i32) -> Option<usize> {
    let first = hits.at_caret(caret, 0)?;
    if hits.get(first)?.start < caret {
        return None;
    }
    let index = first.checked_add_signed(movement as isize)?;
    (index < hits.len()).then_some(index)
}

struct Source {
    target: Target,
    buffer: Rc<Buffer>,
    pane: Option<fltk::text::TextEditor>,
}

impl Source {
    fn cursor(&self, editor: &Editor) -> usize {
        self.pane
            .as_ref()
            .map_or_else(|| editor.cursor_position(), |p| p.insert_position())
            .max(0) as usize
    }
    fn move_to(&self, editor: &mut Editor, position: i32, selection: Option<Range<i32>>) {
        if let Some(mut pane) = self.pane.clone() {
            if let Some(range) = selection {
                self.buffer.select(range);
            }
            pane.set_insert_position(self.buffer.align(position));
            if let Scope::Unified(side) = self.target.scope {
                if let Some(view) = editor
                    .pages
                    .get_mut(&self.target.tab)
                    .and_then(|p| p.comparison.as_mut())
                {
                    view.reveal_unified_match(side, position);
                }
            } else {
                pane.show_insert_position();
            }
        } else {
            if let Some(range) = selection {
                editor.select(range);
            }
            editor.move_cursor(position);
        }
    }
}

#[derive(Default)]
pub(super) struct Find {
    // Only ordinary searches can be restored. Forget a private search as
    // soon as its document loses focus, even if the Find bar is hidden.
    private_owner: Option<u64>,
    ordinary: Option<(String, String, Options)>,
    pub options: Options,
    pub hits: search::Matches,
    pub active: Option<usize>,
    key: Option<Key>,
    pattern: Option<Regex>,
    timer: bool,
    select_on_refresh: bool,
    select_on_finish: bool,
    movement: i32,
    navigated: bool,
    error: Option<&'static str>,
    worker: Worker,
    pane_hit: Option<(std::rc::Weak<Buffer>, Range<i32>)>,
}

impl Find {
    fn reset(&mut self, keep: Option<Target>) {
        self.worker.cancel(keep);
        if let Some((weak, range)) = self.pane_hit.take()
            && let Some(buffer) = weak.upgrade()
            && buffer.selection().as_ref() == Some(&range)
        {
            buffer.unselect();
        }
        self.hits = search::Matches::default();
        self.active = None;
        self.pattern = None;
        self.key = None;
        self.error = None;
        self.movement = 0;
        self.navigated = false;
        self.select_on_finish = false;
        self.select_on_refresh = false;
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub fn qa_busy(&self) -> bool {
        self.timer || self.worker.has_work()
    }

    pub fn clear(&mut self) {
        self.reset(None);
    }

    pub fn current_for(&self, document: &Document) -> bool {
        self.key.as_ref().is_some_and(|key| {
            key.target.scope == Scope::Document
                && key.target.tab == document.id
                && key.target.revision == document.buffer.revision()
                && key.target.buffer_id == Rc::as_ptr(&document.buffer) as usize
        })
    }

    pub fn belongs_to(&self, id: u64) -> bool {
        self.key
            .as_ref()
            .is_some_and(|key| key.target.tab == id && key.target.scope != Scope::Document)
    }

    pub fn in_tool(&self) -> bool {
        self.key
            .as_ref()
            .is_some_and(|key| key.target.scope != Scope::Document)
    }

    fn matches(&self, key: &Key) -> bool {
        self.key.as_ref() == Some(key)
    }
}

impl Editor {
    pub(super) fn sync_find_privacy(&mut self) {
        let doc = self.document();
        let next = doc.private.then_some(doc.id);
        if next == self.find.private_owner {
            return;
        }
        if self.find.private_owner.is_none() {
            self.find.ordinary = Some((
                self.ui.find.value(),
                self.ui.replace.value(),
                self.find.options,
            ));
        }
        self.find.clear();
        self.find.private_owner = next;
        let (query, replacement, options) = if next.is_none() {
            self.find.ordinary.take().unwrap_or_default()
        } else {
            Default::default()
        };
        // FLTK's value setter clears each field's undo and redo lists too.
        self.ui.find.set_value(&query);
        self.ui.replace.set_value(&replacement);
        self.find.options = options;
        self.ui.set_private(next.is_some());
    }

    fn find_source(&self) -> Option<Source> {
        let doc = self.document();
        let tab = doc.id;
        let (source, scope, buffer, readonly, pane) = if let Some(page) = self.pages.get(&tab) {
            if let Some(pad) = &page.json_pad {
                let side = pad.selected();
                if side == 1 && pad.showing_previous() {
                    return None;
                }
                let buffer = if side == 0 { &pad.input } else { &pad.output };
                (
                    tab,
                    Scope::Json(side),
                    buffer,
                    side == 1,
                    Some(pad.pane(side)),
                )
            } else if let Some(view) = &page.comparison {
                let side = view.selected.get();
                let id = view.source().ids[side];
                let doc = self.documents.get(self.tab_index(id)?)?;
                if !view.matches(side, &doc.buffer) {
                    return None;
                }
                let unified = view.unified();
                (
                    id,
                    if unified {
                        Scope::Unified(side)
                    } else {
                        Scope::Compare(side)
                    },
                    &doc.buffer,
                    unified || doc.read_only || doc.large.is_some(),
                    Some(view.editor(side)),
                )
            } else {
                return None;
            }
        } else {
            (
                tab,
                Scope::Document,
                &doc.buffer,
                doc.read_only || doc.large.is_some(),
                None,
            )
        };
        Some(Source {
            target: Target {
                tab,
                source,
                scope,
                readonly,
                revision: buffer.revision(),
                buffer_id: Rc::as_ptr(buffer) as usize,
            },
            buffer: buffer.clone(),
            pane,
        })
    }

    pub(super) fn show_find(&mut self, replace: bool) {
        self.close_palette();
        self.clear_multicursor();
        let Some(source) = self.find_source() else {
            self.ui
                .notice("Open a document, Compare or JSON Tools to search its text.");
            return;
        };
        if !self.ui.find_open() {
            let selected = if source.pane.is_some() {
                source.buffer.selection()
            } else {
                self.selection()
            };
            if let Some(selection) = selected.filter(|range| range.len() <= 256) {
                let text = source.buffer.range(selection);
                if !text.contains('\n') {
                    self.ui.find.set_value(&text);
                }
            }
        }
        self.ui
            .show_find(replace && self.document().large.is_none());
        self.refresh_find(true);
        if source.pane.is_some() {
            self.show_active_page();
        }
    }

    pub(super) fn dismiss_find(&mut self) {
        self.ui.hide_find();
        // Keep the last selection for Copy when the user closes Find.
        self.find.pane_hit = None;
        self.find.clear();
        self.reset_large_find();
        self.ui.notice("");
        let id = self.document().id;
        if let Some(page) = self.pages.get_mut(&id) {
            if let Some(view) = page.comparison.as_mut() {
                view.clear_unified_match();
            }
            self.show_active_page();
            self.focus_content();
        } else {
            self.paint_editor();
        }
    }

    pub(super) fn choose_find_side(&mut self, side: usize) {
        if side > 1 || !self.ui.find_open() {
            return;
        }
        let Some(page) = self.pages.get(&self.document().id) else {
            return;
        };
        if let Some(pad) = &page.json_pad {
            if side == 1 && pad.showing_previous() {
                self.ui.notice("Wait for JSON Tools to finish updating.");
                return;
            }
            let _ = pad.pane(side).take_focus();
            pad.selected();
        } else if let Some(view) = &page.comparison {
            view.selected.set(side);
        } else {
            return;
        }
        let _ = self.ui.find.take_focus();
        self.refresh_find(true);
        self.update_status();
    }

    pub(super) fn track_find_pane(&mut self) {
        let Some(old) = self.find.key.as_ref().map(|k| k.target) else {
            return;
        };
        let Some(new) = self.find_source().map(|s| s.target) else {
            return;
        };
        if old.tab != new.tab
            || old.source != new.source
            || old.buffer_id != new.buffer_id
            || old.scope != new.scope
            || old.readonly != new.readonly
        {
            self.refresh_find(false);
        } else if old.revision != new.revision && !self.find.timer {
            self.schedule_find(false);
        }
    }

    pub(super) fn schedule_find(&mut self, select: bool) {
        if !self.ui.find_open() {
            return;
        }
        self.cancel_replacement();
        self.find.select_on_refresh = select;
        if !std::mem::replace(&mut self.find.timer, true) {
            let sender = self.sender;
            app::add_timeout3(0.07, move |_| sender.send(Message::RefreshFind));
        }
    }

    pub(super) fn cancel_replacement(&mut self) {
        if self.find.worker.pending() && self.find.pattern.is_some() {
            self.find
                .worker
                .cancel(self.find.key.as_ref().map(|key| key.target));
            self.ui.notice("Replacement cancelled after an edit.");
            self.update_find_status();
        }
    }

    pub(super) fn find_timer(&mut self) {
        self.find.timer = false;
        let select = std::mem::take(&mut self.find.select_on_refresh);
        if self.ui.find_open() {
            self.refresh_find(select);
        }
    }

    fn find_key(&self, target: Target) -> Key {
        Key {
            target,
            query: self.ui.find.value(),
            options: self.find.options,
        }
    }

    pub(super) fn refresh_find(&mut self, select: bool) {
        if !self.ui.find_open() {
            return;
        }
        if self.document().large.is_some() {
            self.prepare_large_find();
            return;
        }
        let Some(source) = self.find_source() else {
            return;
        };
        let key = self.find_key(source.target);
        match key.target.scope {
            Scope::Json(i) => self.ui.find_scope(
                ["Input", "Output"],
                i,
                key.target
                    .readonly
                    .then_some("Output is read-only. Select Input to replace text."),
            ),
            Scope::Compare(i) => self.ui.find_scope(
                ["Left", "Right"],
                i,
                key.target.readonly.then_some("This file is read-only."),
            ),
            Scope::Unified(i) => self.ui.find_scope(
                ["Left", "Right"],
                i,
                Some("Unified is read-only. Choose Side by side to replace text."),
            ),
            Scope::Document => {}
        }
        if self.find.matches(&key) {
            if select {
                if self.find.worker.pending() {
                    self.find.select_on_finish = true;
                } else {
                    self.select_active_match();
                }
            }
            self.update_find_status();
            return;
        }
        self.find
            .reset((!key.query.is_empty()).then_some(key.target));
        self.find.key = Some(key.clone());
        if let Some(view) = self
            .pages
            .get_mut(&key.target.tab)
            .and_then(|page| page.comparison.as_mut())
        {
            view.clear_unified_match();
        }
        if !key.query.is_empty() {
            self.find.select_on_finish = select;
            if let Some(reply) =
                self.find
                    .worker
                    .submit(key, source.buffer, Operation::Search, None)
            {
                self.finish_find(reply);
                return;
            }
            self.queue_find_pump();
        }
        self.update_find_status();
        if source.pane.is_none() {
            self.paint_editor();
        }
    }

    fn queue_find_pump(&mut self) {
        let worker = &mut self.find.worker;
        if worker.has_work() && !worker.scheduled {
            worker.scheduled = true;
            let sender = self.sender;
            app::add_timeout3(worker.delay(), move |_| sender.send(Message::PumpFind));
        }
    }

    pub(super) fn pump_find(&mut self) {
        self.find.worker.scheduled = false;
        if let Some(reply) = self.find.worker.poll() {
            self.finish_find(reply);
        }
        self.queue_find_pump();
    }

    fn finish_find(&mut self, reply: Reply) {
        let key = reply.key;
        if !self.ui.find_open() || !self.find.matches(&key) {
            return;
        }
        let Some(source) = self.find_source() else {
            return;
        };
        if self.find_key(source.target) != key {
            self.schedule_find(false);
            return;
        }
        match reply.result {
            Err(error) => {
                if self.find.pattern.is_none() {
                    self.find.hits = search::Matches::default();
                    self.find.active = None;
                    self.find.error = Some(if error.starts_with("Invalid regular expression") {
                        "Invalid regex"
                    } else {
                        "Failed"
                    });
                }
                self.ui.notice(&error);
            }
            Ok(ResultData::Prefix(hits)) => {
                let caret = source.cursor(self);
                // Do not wrap, select a match before the caret, or guess the
                // result of a backward jump until the true end is known.
                if let Some(index) = prefix_index(&hits, caret, self.find.movement) {
                    self.find.active = Some(index);
                    self.find.hits = hits;
                    self.find.movement = 0;
                    if std::mem::take(&mut self.find.select_on_finish) {
                        self.select_active_match();
                    }
                }
            }
            Ok(ResultData::Matches(pattern, matches)) => {
                let movement = std::mem::take(&mut self.find.movement);
                self.find.active = if let Some(index) = self.find.active
                    && !matches.is_empty()
                {
                    // A user may have navigated in the prefix. Preserve their
                    // current ordinal without selecting the same text twice.
                    Some(
                        (index as i64 + i64::from(movement)).rem_euclid(matches.len() as i64)
                            as usize,
                    )
                } else {
                    matches.at_caret(source.cursor(self), movement)
                };
                self.find.hits = matches;
                self.find.pattern = Some(pattern);
                if std::mem::take(&mut self.find.select_on_finish) {
                    self.select_active_match();
                }
            }
            Ok(ResultData::Replacement {
                template,
                count,
                all,
                runs,
                lines,
                cursor: (original, mapped),
            }) => {
                if source.target.readonly || self.ui.replace.value() != template {
                    self.ui
                        .notice("Replacement changed. Review it and try again.");
                } else if runs.is_empty() {
                    if !all {
                        self.step_match(false);
                    }
                    self.ui.notice("No text changed.");
                } else {
                    let next = if all {
                        let current = source.cursor(self);
                        if current == original {
                            mapped
                        } else {
                            after_replacement(current, &runs)
                        }
                    } else {
                        runs[0].0.start + runs[0].1.as_bytes().len()
                    };
                    if count > 0 {
                        if source.pane.is_none() {
                            self.unselect();
                        } else {
                            source.buffer.unselect();
                        }
                        #[cfg(feature = "desktop-qa")]
                        let start = std::time::Instant::now();
                        let view = source.pane.as_ref().unwrap_or(&self.ui.editor);
                        source.buffer.replace_in_view(view, &runs, next, lines);
                        #[cfg(feature = "desktop-qa")]
                        let replace = start.elapsed();
                        source.move_to(self, next as i32, None);
                        #[cfg(feature = "desktop-qa")]
                        if all {
                            eprintln!(
                                "Replace All native write {:.3} ms, through caret {:.3} ms, {} bytes in {} runs",
                                replace.as_secs_f64() * 1000.,
                                start.elapsed().as_secs_f64() * 1000.,
                                runs.iter().map(|v| v.1.as_bytes().len()).sum::<usize>(),
                                runs.len()
                            );
                        }
                        if all
                            && self.recorder.active
                            && !self.document().private
                            && source.pane.is_none()
                        {
                            self.recorder.push(crate::recipe::Step::Replace(
                                key.query,
                                template,
                                key.options,
                            ));
                        }
                    }
                    self.ui.notice(&format!(
                        "Replaced {count} {}",
                        if count == 1 { "match" } else { "matches" }
                    ));
                    self.refresh_find(!all);
                    return;
                }
            }
        }
        self.update_find_status();
        if source.pane.is_none() {
            self.paint_editor();
        }
    }

    fn update_find_status(&mut self) {
        let count = self.find.hits.len();
        let pending = self.find.worker.pending();
        let status = if pending && self.find.pattern.is_some() {
            "Replacing…".into()
        } else if pending && let Some(index) = self.find.active {
            format!("{} of {}+", ordinal(index + 1), ordinal(count))
        } else if pending {
            "Searching…".into()
        } else if let Some(error) = self.find.error {
            error.into()
        } else {
            match self.find.active {
                Some(index) if count > 0 => format!("{} of {}", ordinal(index + 1), ordinal(count)),
                _ if self.ui.find.value().is_empty() => String::new(),
                _ => "No matches".into(),
            }
        };
        self.ui.set_find_status(
            &status,
            self.find.options.case_sensitive,
            self.find.options.regex,
            !pending && count > 0 && self.find.key.as_ref().is_some_and(|k| !k.target.readonly),
        );
    }

    fn select_active_match(&mut self) {
        if let Some(range) = self.find.active.and_then(|i| self.find.hits.get(i))
            && let Some(source) = self.find_source()
            && self
                .find
                .key
                .as_ref()
                .is_some_and(|k| k.target == source.target)
        {
            let hit = range.start as i32..range.end as i32;
            if source.pane.is_some() {
                self.find.pane_hit = Some((Rc::downgrade(&source.buffer), hit.clone()));
            }
            source.move_to(self, hit.start, Some(hit));
            if source.pane.is_none() {
                self.reveal_match();
            }
        }
    }

    pub(super) fn reveal_match(&mut self) {
        let buffer = self.editor_buffer();
        let Some(span) = buffer.selection() else {
            return;
        };
        if self.ui.editor.position_to_xy(span.start).1 != 0 {
            self.ui.reveal_find_selection();
            return;
        }
        // Folded coordinates come from the displayed buffer.
        let limit = if self.document().large.is_some() {
            crate::large::PAGE_BYTES as i32
        } else {
            16 * 1024
        };
        if self.ui.wrap_modes()[0] {
            return;
        }
        let Some((field, offset)) = field_prefix(|r| buffer.range(r), span.clone(), limit) else {
            self.ui
                .clear_match_area(self.ui.editor.x() + self.ui.editor.w());
            return;
        };
        let text_x = self.ui.editor.x() + self.ui.editor.linenumber_width() + 3;
        let width = self.ui.editor.x() + self.ui.editor.w() - text_x - 16;
        let right = crate::ui::line_advance(&self.ui.editor, &field).ceil() as i32;
        let paged = self.document().large.is_some();
        if paged || right > width {
            let x = if right > width {
                let before = &field[..offset];
                let left = crate::ui::line_advance(&self.ui.editor, before).floor() as i32;
                (right - width + crate::ui::MATCH_CONTEXT).min(left)
            } else {
                0
            };
            // Leave enough neighbouring records to read a log event in
            // context. Already visible hits returned above without scrolling.
            let above = if paged {
                let pane = &self.ui.editor;
                let pitch = crate::appearance::row_geometry(pane, self.preferences.spacing.get()).0;
                pane.h() / pitch.max(1) / 2
            } else {
                3
            };
            let row = (buffer.line_and_column(span.start).0 - above).max(1);
            crate::motion::scroll_to(&mut self.ui.editor, row, x);
        }
        self.ui.clear_match_area(text_x + right);
    }

    pub(super) fn step_match(&mut self, previous: bool) {
        if !self.ui.find_open() {
            self.show_find(false);
            return;
        }
        if self.document().large.is_some() {
            self.search_large(previous);
            return;
        }
        let Some(source) = self.find_source() else {
            return;
        };
        if !self.find.matches(&self.find_key(source.target)) {
            self.refresh_find(true);
            return;
        }
        let count = self.find.hits.len();
        if self.find.worker.pending() {
            if self.find.pattern.is_some() {
                // A replacement owns the selection until its edit is applied.
                return;
            }
            if let Some(index) = self.find.active {
                self.find.movement =
                    self.find
                        .movement
                        .saturating_add(if previous { -1 } else { 1 });
                self.find.select_on_finish = true;
                let target = index as i64 + i64::from(self.find.movement);
                if (0..count as i64).contains(&target) {
                    self.find.active = Some(target as usize);
                    self.find.movement = 0;
                    self.find.select_on_finish = false;
                    self.select_active_match();
                    self.update_find_status();
                    if source.pane.is_none() {
                        self.paint_editor();
                    }
                }
                return;
            }
            // The first Return confirms the pending result. Subsequent
            // keystrokes move relative to it, including before the reply.
            if self.find.navigated || previous {
                self.find.movement =
                    self.find
                        .movement
                        .saturating_add(if previous { -1 } else { 1 });
            }
            self.find.navigated = true;
            self.find.select_on_finish = true;
            return;
        }
        if let Some(index) = self.find.active
            && count > 0
        {
            self.find.active = Some(if previous {
                (index + count - 1) % count
            } else {
                (index + 1) % count
            });
            self.select_active_match();
            self.update_find_status();
            if source.pane.is_none() {
                self.paint_editor();
            }
        }
    }

    pub(super) fn replace_matches(&mut self, all: bool) {
        if !self.ui.find_open() {
            return;
        }
        let Some(source) = self.find_source() else {
            return;
        };
        let key = self.find_key(source.target);
        if source.target.readonly {
            self.ui.notice("This search target is read-only.");
            return;
        }
        if !self.find.matches(&key) {
            self.refresh_find(true);
            self.ui
                .notice("Search changed. Check the matches before replacing.");
            return;
        }
        if self.find.worker.pending() {
            self.ui.notice("Wait for the search to finish.");
            return;
        }
        let Some(current) = self.find.active.and_then(|i| self.find.hits.get(i)) else {
            return;
        };
        self.ui.invalidate_field_events();
        let action = Operation::Replace {
            template: self.ui.replace.value(),
            range: (!all).then_some(current),
            cursor: source.cursor(self),
        };
        self.find
            .worker
            .submit(key, source.buffer, action, self.find.pattern.clone());
        self.update_find_status();
        self.queue_find_pump();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_text(text: &str) -> impl Fn(Range<i32>) -> String + '_ {
        move |r| {
            let mut start = r.start as usize;
            while !text.is_char_boundary(start) {
                start -= 1;
            }
            text[start..r.end as usize].to_owned()
        }
    }

    #[test]
    fn measuring_a_distant_match_stops_at_its_own_line() {
        let text = "0123456789\n東京\tमूल्य\nend";
        let buf = read_text(text);
        let start = text.find("मूल्य").unwrap() as i32;
        let end = text.rfind('\n').unwrap() as i32;
        assert_eq!(
            field_prefix(&buf, start..end, 512),
            Some(("東京\tमूल्य".into(), 7))
        );
        assert_eq!(field_prefix(&buf, 0..5, 5), Some(("01234".into(), 0)));
        assert_eq!(field_prefix(&buf, 6..9, 5), None);
        assert_eq!(field_prefix(&buf, start..end + 1, 512), None);
    }

    #[test]
    fn measuring_long_fields_respects_the_prefix_budget() {
        let text = format!("prior\n{}\tstatus", "λ".repeat(900));
        let buf = read_text(&text);
        let end = text.len() as i32;
        let hit = end - 6..end;
        let (prefix, offset) = field_prefix(&buf, hit.clone(), 2048).unwrap();
        assert_eq!(&prefix[offset..], "status");
        assert_eq!(offset, 1801);
        assert!(field_prefix(&buf, hit, 1024).is_none());
        assert!(field_prefix(&buf, 0..end, 512).is_none());
    }

    #[test]
    fn large_ordinals_remain_readable() {
        assert_eq!(ordinal(1), "1");
        assert_eq!(ordinal(999), "999");
        assert_eq!(ordinal(1000), "1,000");
        assert_eq!(ordinal(1048576), "1,048,576");
        assert_eq!(ordinal(134217729), "134,217,729");
    }

    #[test]
    fn preview_navigation_defers_wrapping_or_unknown_destinations() {
        let re = search::pattern("a", Options::default()).unwrap();
        let hits = search::matches(&re, " a a a");
        assert_eq!(prefix_index(&hits, 0, 0), Some(0));
        assert_eq!(prefix_index(&hits, 1, -1), None);
        assert_eq!(prefix_index(&hits, 2, 1), Some(2));
        assert_eq!(prefix_index(&hits, 5, 1), None);
        assert_eq!(prefix_index(&hits, 6, 0), None);
        assert_eq!(prefix_index(&hits, 6, -1), None);
        assert_eq!(prefix_index(&hits, 3, -1), Some(0));
    }
}
