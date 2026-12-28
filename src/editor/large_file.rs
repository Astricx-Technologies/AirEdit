use super::*;
use crate::{large, search};
use std::{
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};

const SEARCHING: &str = "Searching the file on disk. Esc cancels.";
const LOADING: &str = "Loading page…";

// Accept a plain byte count or the grouped value shown in the status bar.
// Reject misplaced separators instead of silently going to a different byte.
fn parse_offset(input: &str, length: u64) -> Result<u64, ()> {
    let input = input.trim();
    if input.contains(',') {
        let mut groups = input.split(',');
        if !(1..=3).contains(&groups.next().unwrap_or_default().len())
            || groups.any(|part| part.len() != 3)
        {
            return Err(());
        }
    }
    let number = input.replace(',', "");
    if !number.bytes().all(|ch| ch.is_ascii_digit()) {
        return Err(());
    }
    number.parse().ok().filter(|n| *n <= length).ok_or(())
}

#[test]
fn byte_prompt_accepts_grouped_offsets_and_eof_only_in_range() {
    for (value, expected) in [
        ("0", 0),
        (" 1,000 ", 1000),
        ("196608", 196608),
        ("1,000,000", 1_000_000),
    ] {
        assert_eq!(parse_offset(value, 1_000_000), Ok(expected));
    }
    for value in [
        "",
        "-1",
        "+42",
        "1,23",
        "4,,512",
        "125,",
        ",000",
        "1,000,001",
        "18446744073709551616",
    ] {
        assert!(parse_offset(value, 1_000_000).is_err());
    }
}

// Only the latest destination matters while storage is busy. Keep the
// selection with that destination so a late read cannot select an old hit.
struct Destination {
    id: u64,
    index: u64,
    stamp: crate::files::DiskStamp,
    selection: Option<Range<u64>>,
    from_find: bool,
}

#[derive(Default)]
pub(super) struct State {
    page_request: u64,
    reading: Option<(u64, u64)>,
    destination: Option<Destination>,
    search_request: u64,
    cancel: Option<Arc<AtomicBool>>,
    query: Option<(String, search::Options)>,
    hits: Option<large::Hits>,
    selected: Option<u64>,
    movement: i64,
}

impl Editor {
    pub(super) fn paint_large_hits(&self, styles: &mut [u8]) {
        let (Some(page), Some(hits)) = (
            self.document().large.as_ref(),
            self.large_state.hits.as_ref(),
        ) else {
            return;
        };
        let first = hits.ranges.partition_point(|range| range.end <= page.start);
        for (index, range) in hits
            .ranges
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, range)| range.start < page.end)
        {
            let start = page.position(range.start) as usize;
            let end = page.position(range.end) as usize;
            if let Some(segment) = styles.get_mut(start..end) {
                segment.fill(
                    if self.large_state.selected == Some(hits.first + index as u64) {
                        syntax::CURRENT_MATCH
                    } else {
                        syntax::MATCH
                    },
                );
            }
        }
    }

    pub(super) fn load_entire(&mut self, index: usize, compare: crate::actions::AfterLoad) {
        let doc = &self.documents[index];
        let (Some(disk), Some(path), Some(page)) = (&doc.stamp, &doc.path, &doc.large) else {
            self.ui.notice("Choose a paged file first.");
            return;
        };
        if disk.len() > crate::files::MAX_EDIT_BYTES {
            self.ui.notice("Whole-file editing and comparison support 128 MiB per side. Use Edit Current Large File Page for larger files.");
            return;
        }
        if self.pending.contains_key(path)
            || self.page_edits.values().any(|patch| &patch.path == path)
        {
            self.ui
                .notice("Finish the open page edit or pending load first.");
            return;
        }
        let (id, path, stamp, encoding) = (doc.id, path.clone(), disk.clone(), doc.format.encoding);
        let start = page.start;
        let sender = self.sender;
        self.pending.insert(
            path.clone(),
            documents::Pending::FullPage {
                requester: self.document().id,
            },
        );
        self.ui.notice("Loading complete file…");
        std::thread::spawn(move || {
            let result = crate::files::load_at(&path, Some(encoding), start as usize).and_then(
                |(file, pos)| {
                    if file.stamp != stamp {
                        return Err(crate::files::invalid(
                            "The source changed. Reload before editing.",
                        ));
                    }
                    Ok((file, start, pos))
                },
            );
            sender.send(Message::FullText(id, path, compare, result));
        });
    }

    pub(super) fn finish_entire(
        &mut self,
        id: u64,
        path: PathBuf,
        compare: crate::actions::AfterLoad,
        result: std::io::Result<(crate::files::Loaded, u64, i32)>,
    ) {
        let Some(index) = self.documents.iter().position(|doc| {
            doc.id == id && doc.path.as_ref() == Some(&path) && doc.large.is_some()
        }) else {
            self.pending.remove(&path);
            return;
        };
        if self.page_edits.values().any(|patch| patch.path == path) {
            self.pending.remove(&path);
            self.ui.notice("Finish editing the page first.");
            return;
        }
        // A user can scroll, select, or load another page while the reader works.
        // Use the latest position on this page and never apply offsets to a new one.
        let doc = &self.documents[index];
        if let Ok((file, start, _)) = &result
            && (doc.large.as_ref().is_none_or(|page| page.start != *start)
                || doc.stamp.as_ref() != Some(&file.stamp))
        {
            self.pending.remove(&path);
            self.ui
                .notice("Page changed while loading. Try again on this page.");
            return;
        }
        // Loading a whole file intentionally replaces the paged buffer and
        // assigns a new document id. Check the originating tab *before* that
        // handoff. A switch to another tab cancels only the follow-up.
        let Some(&documents::Pending::FullPage { requester }) = self.pending.get(&path) else {
            return;
        };
        let current = self.document().id;
        let base = result.as_ref().ok().map(|(_, _, base)| *base);
        self.finish_open_at(
            path.clone(),
            result.map(|(file, _, _)| crate::large::DocumentData::Text(file)),
            base,
        );
        if self
            .documents
            .get(index)
            .is_none_or(|doc| doc.path.as_ref() != Some(&path) || doc.large.is_some())
        {
            return;
        }
        if current != requester {
            return;
        }
        use crate::actions::AfterLoad;
        match compare {
            AfterLoad::CompareDocument(other) if self.active == index => {
                self.compare_document(other)
            }
            AfterLoad::CompareDocument(requester) if requester == current => {
                self.compare_document(self.documents[index].id)
            }
            AfterLoad::ChooseComparison if self.active == index => self.open_compare(),
            AfterLoad::ComparePath(path) if self.active == index => self.compare_path(path),
            _ => {}
        }
    }

    pub(super) fn edit_page(&mut self) {
        let doc = self.document();
        let (Some(page), Some(path), Some(stamp)) = (&doc.large, &doc.path, &doc.stamp) else {
            self.ui
                .notice("Open a large file and choose the page to edit.");
            return;
        };
        if self.documents.len() + self.pending.len() >= documents::MAX_TABS
            || self
                .documents
                .iter()
                .map(|d| d.buffer.len() as usize)
                .sum::<usize>()
                + doc.buffer.len() as usize
                > documents::MAX_OPEN_BYTES
        {
            self.ui.notice("Close some tabs first.");
            return;
        }
        let patch = large::Patch {
            path: path.clone(),
            stamp: stamp.clone(),
            index: page.index,
            start: page.start,
            end: page.end,
            revision: 0,
        };
        let text = doc.buffer.text();
        let name = format!("Page {} · {}", page.index + 1, doc.name);
        let cursor = self.cursor_position();
        let selected = self.selection();
        let format = doc.format;
        let language = doc.language.clone();
        let id = self.next_id();
        let mut draft = Document::untitled(id, name, &text, false);
        draft.cursor = cursor;
        draft.format = format;
        draft.language = language;
        if let Some(range) = selected {
            draft.buffer.select(range);
        }
        self.documents.push(draft);
        self.page_edits.insert(id, patch);
        self.activate(self.documents.len() - 1);
        self.ui
            .notice("Edit this page · Save to review writing it back to the large file.");
    }

    pub(super) fn commit_page(&mut self, index: usize) {
        let doc = &self.documents[index];
        let Some(mut patch) = self.page_edits.get(&doc.id).cloned() else {
            self.ui.notice("Run Edit Current Large File Page first.");
            return;
        };
        if self.writing_page.is_some()
            || self.folder_state.applying
            || self.saving_to(&patch.path)
            || self.saves.contains_key(&doc.id)
            || !doc.dirty()
            || doc.read_only
            || self
                .documents
                .iter()
                .any(|d| d.path.as_ref() == Some(&patch.path) && d.dirty())
        {
            self.ui
                .notice("Edit the page first and finish any pending saves.");
            return;
        }
        let id = doc.id;
        let text = doc.buffer.text();
        patch.revision = doc.buffer.revision();
        // The original page may use CRLF. Reserve one extra byte per newline.
        let upper = patch.stamp.len() - (patch.end - patch.start)
            + text.len() as u64
            + memchr::memchr_iter(b'\n', text.as_bytes()).count() as u64;
        let detail = format!(
            "Replace bytes {}–{} (end excluded) in {}? Allow up to {} MiB free for a new copy of the file. Keep a backup. Undo only affects the page draft.",
            patch.start,
            patch.end,
            patch.path.display(),
            upper.div_ceil(1 << 20)
        );
        if !self
            .ui
            .confirm_change("Apply large file edit?", &detail, "Apply", false)
        {
            return;
        }
        self.writing_page = Some(id);
        self.ui.notice("Writing large file…");
        let sender = self.sender;
        std::thread::spawn(move || {
            let result = large::commit(&patch, &text, |percent, seconds| {
                sender.send(Message::PageWriteProgress(id, percent, seconds));
            });
            sender.send(Message::PageWritten(id, patch, result));
        });
    }

    pub(super) fn page_saved(
        &mut self,
        id: u64,
        patch: large::Patch,
        outcome: std::io::Result<crate::files::DiskStamp>,
    ) {
        self.writing_page = None;
        let stamp = match outcome {
            Ok(stamp) => stamp,
            Err(e) => {
                self.ui.notice("Page edit still in draft.");
                self.error("Could not apply page edit", e);
                return;
            }
        };
        self.page_edits.remove(&id);
        if let Some(doc) = self
            .documents
            .iter_mut()
            .find(|doc| doc.id == id && doc.path.is_none())
        {
            if doc.buffer.revision() == patch.revision {
                doc.mark_applied();
            }
            doc.name = "Page copy.txt".into();
        }
        self.refresh_tabs();
        if let Some(index) = self.documents.iter().position(|doc| {
            doc.path.as_ref() == Some(&patch.path) && doc.large.is_some() && !doc.dirty()
        }) {
            self.activate(index);
            if self.active == index {
                self.request_page(patch.index, stamp, None);
            }
        }
        self.ui.notice("Large file updated.");
    }

    pub(super) fn show_document_status(&mut self) {
        if self
            .large_state
            .destination
            .as_ref()
            .is_some_and(|page| page.id != self.document().id || self.document().large.is_none())
        {
            self.large_state.destination = None;
            self.ui.notice("");
        }
        let doc = self.document();
        self.ui.bind_input(doc);
        let path = doc.path.as_ref().filter(|_| !doc.private).cloned();
        let page = doc
            .large
            .as_ref()
            .zip(doc.stamp.as_ref())
            .map(|(page, stamp)| {
                let bytes = stamp.len();
                let size = if bytes >= 1024 * 1024 * 1024 {
                    format!("{:.1} GiB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
                } else {
                    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
                };
                crate::ui::PageInfo {
                    label: format!("Paged  ·  {size}"),
                    bytes: format!("Page byte range {}–{} (end excluded)", page.start, page.end),
                    previous: page.index > 0,
                    next: page.boundary < stamp.len(),
                    page_only: bytes > crate::files::MAX_EDIT_BYTES,
                }
            });
        self.ui.set_document(path, self.root.as_deref(), page);
    }

    fn show_paged_progress(&mut self) {
        let state = &self.large_state;

        if state.destination.is_some() {
            self.ui.notice(LOADING);
        } else if state.cancel.is_some() {
            self.ui.notice(SEARCHING);
        } else if let Some(hits) = state.hits.as_ref().filter(|h| h.skipped > 0) {
            let count = super::find::ordinal(hits.skipped);
            let noun = if hits.skipped == 1 { "line" } else { "lines" };
            let reason = if hits.unsupported == 0 {
                "Invalid UTF-8 or binary data"
            } else if hits.skipped == hits.unsupported {
                "Try plain text or a bounded regex"
            } else {
                "Invalid data or long lines with this regex"
            };
            self.ui
                .notice(&format!("{count} {noun} skipped · {reason}"));
        } else {
            self.ui.notice("");
        }
    }

    pub(super) fn reset_large_find(&mut self) {
        if self.large_state.query.is_some() {
            self.ui.notice("");
        }
        if let Some(cancel) = self.large_state.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.large_state.search_request += 1;
        self.large_state.query = None;
        self.large_state.hits = None;
        self.large_state.selected = None;
        self.large_state.movement = 0;
        if self
            .large_state
            .destination
            .as_ref()
            .is_some_and(|p| p.from_find)
        {
            self.cancel_destination();
        }
    }

    pub(super) fn prepare_large_find(&mut self) {
        let key = (self.ui.find.value(), self.find.options);
        if self.large_state.query.as_ref() != Some(&key) {
            self.reset_large_find();
            let status = if key.0.is_empty() {
                String::new()
            } else {
                format!("{} to scan", crate::actions::shortcuts::ENTER)
            };
            self.ui
                .notice("Find scans the entire file on disk, one line at a time.");
            self.ui
                .set_find_status(&status, key.1.case_sensitive, key.1.regex, false);
            self.paint_editor();
        }
    }

    pub(super) fn search_large(&mut self, previous: bool) {
        let key = (self.ui.find.value(), self.find.options);
        if key.0.is_empty() {
            return;
        }
        if self.large_state.query.as_ref() != Some(&key) {
            self.reset_large_find();
            self.large_state.query = Some(key);
            self.large_state.movement = if previous { -1 } else { 0 };
            self.run_large_find(None);
            return;
        }
        self.large_state.movement =
            self.large_state
                .movement
                .saturating_add(if previous { -1 } else { 1 });
        self.navigate_large_find();
    }

    fn run_large_find(&mut self, fetch: Option<(large::Hits, u64)>) {
        let Some((query, options)) = self.large_state.query.clone() else {
            return;
        };
        let doc = self.document();
        let (Some(path), Some(stamp), Some(page)) =
            (doc.path.clone(), doc.stamp.clone(), doc.large.as_ref())
        else {
            self.reset_large_find();
            return;
        };
        let caret = page.disk_offset(self.cursor_position());
        let id = doc.id;
        let request = self.large_state.search_request;
        let cancel = Arc::new(AtomicBool::new(false));
        self.large_state.cancel = Some(cancel.clone());
        self.ui
            .set_find_status("Searching…", options.case_sensitive, options.regex, false);
        self.show_paged_progress();
        let sender = self.sender;
        let job = std::thread::Builder::new()
            .name("find-log".into())
            .spawn(move || {
                let result = search::pattern(&query, options)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))
                    .and_then(|regex| {
                        if let Some((reader, target)) = fetch {
                            reader.fetch(target, &path, &stamp, &regex, &cancel)
                        } else {
                            large::scan(&path, &stamp, &regex, &cancel, caret, |preview| {
                                sender.send(Message::LargeResults(id, request, Ok(preview)));
                            })
                        }
                    });
                sender.send(Message::LargeResults(id, request, result));
            });
        if let Err(error) = job {
            self.finish_large_search(id, request, Err(error));
        }
    }

    pub(super) fn finish_large_search(
        &mut self,
        id: u64,
        request: u64,
        result: std::io::Result<large::Hits>,
    ) {
        if self.document().id != id
            || request != self.large_state.search_request
            || self.large_state.query.as_ref() != Some(&(self.ui.find.value(), self.find.options))
        {
            return;
        }
        let options = self.find.options;
        match result {
            Ok(hits) => {
                if hits.complete() {
                    self.large_state.cancel = None;
                }
                self.large_state.hits = Some(hits);
                self.show_paged_progress();
                self.navigate_large_find();
            }
            Err(error) => {
                self.reset_large_find();
                self.ui.notice(&error.to_string());
                let message = if error.kind() == std::io::ErrorKind::InvalidInput {
                    "Invalid regex"
                } else {
                    "Search stopped"
                };
                self.ui
                    .set_find_status(message, options.case_sensitive, options.regex, false);
                self.paint_editor();
            }
        }
    }

    fn navigate_large_find(&mut self) {
        use super::find::ordinal;
        let state = &self.large_state;
        let Some(hits) = &state.hits else { return };
        let options = self.find.options;
        if hits.total == 0 {
            let status = if hits.skipped > 0 {
                "Incomplete"
            } else {
                "No matches"
            };
            self.ui
                .set_find_status(status, options.case_sensitive, options.regex, false);
            self.paint_editor();
            return;
        }
        let Some(target) = hits.destination(state.selected, state.movement) else {
            // An unknown last result must wait for the complete count.
            return;
        };
        let Some(range) = hits.get(target).cloned() else {
            // Keep accumulating navigation during I/O. At most one reader is
            // active, even when the user reverses direction repeatedly.
            if state.cancel.is_none() {
                self.run_large_find(Some((hits.reader(), target)));
            }
            return;
        };
        let status = format!(
            "{} of {}{}",
            ordinal(target + 1),
            ordinal(hits.total),
            if !hits.complete() {
                "+"
            } else if hits.skipped > 0 {
                " · Partial"
            } else {
                ""
            }
        );
        self.ui
            .set_find_status(&status, options.case_sensitive, options.regex, false);
        let moved = self.large_state.selected != Some(target);
        self.large_state.movement = 0;
        self.large_state.selected = Some(target);
        if moved {
            self.go_to_byte(range.start, Some(range));
        } else {
            // Count updates must not move an existing selection or viewport.
            self.paint_editor();
        }
    }

    pub(super) fn large_page_action(&mut self, action: Action) {
        let doc = self.document();
        let (Some(page), Some(stamp)) = (doc.large.as_ref(), doc.stamp.as_ref()) else {
            self.ui.notice("Open a large file to use byte navigation.");
            return;
        };
        // Opening or cancelling the prompt must leave an in-flight Find,
        // the selected match and the current page untouched.
        if matches!(action, Action::LargeJump) {
            let current = page.disk_offset(self.cursor_position());
            let Some(input) =
                self.ui
                    .prompt("Go to Byte", "Byte offset", &current.to_string(), "Go")
            else {
                return;
            };
            let Ok(offset) = parse_offset(&input, stamp.len()) else {
                self.ui.notice(&format!(
                    "Enter a byte offset from 0 to {}.",
                    super::find::ordinal(stamp.len())
                ));
                return;
            };
            if offset != current {
                self.leave_large_search();
                self.go_to_byte(offset, Some(offset..offset));
            }
            return;
        }
        let (at, source) = self
            .large_state
            .destination
            .as_ref()
            .map_or((page.index, stamp), |target| (target.index, &target.stamp));
        let (index, stamp) = match action {
            Action::LargePrevious if at > 0 => (at - 1, source.clone()),
            Action::LargeNext if at < self.page_limit(source) => (at + 1, source.clone()),
            Action::LargeReload => {
                let path = doc.path.as_ref().expect("large file has path");
                match large::require_stamp(path) {
                    Ok(stamp) => (page.index.min(large::page_bound(stamp.len())), stamp),
                    Err(error) => {
                        self.ui.notice(&error.to_string());
                        return;
                    }
                }
            }
            Action::LargeEnd => {
                let end = stamp.len();
                self.leave_large_search();
                self.go_to_byte(end, Some(end..end));
                return;
            }
            _ => return,
        };
        // Reversing back to the displayed page needs no I/O and must
        // preserve its selection and scroll position.
        let reverse = matches!(action, Action::LargePrevious | Action::LargeNext)
            && index == page.index
            && doc.stamp.as_ref() == Some(&stamp);
        self.leave_large_search();
        if reverse {
            self.cancel_destination();
        } else {
            self.request_page(index, stamp, None);
        }
    }

    fn cancel_destination(&mut self) {
        if self.large_state.destination.take().is_some() {
            self.restore_page_arrows();
            self.show_paged_progress();
        }
    }

    fn restore_page_arrows(&mut self) {
        let doc = self.document();
        if let (Some(page), Some(stamp)) = (&doc.large, &doc.stamp) {
            self.ui
                .page_arrows(page.index > 0, page.boundary < stamp.len());
        }
    }

    fn leave_large_search(&mut self) {
        if self.large_state.query.is_some() {
            self.reset_large_find();
            self.prepare_large_find();
        }
    }

    fn go_to_byte(&mut self, offset: u64, selection: Option<Range<u64>>) {
        let doc = self.document();
        let (Some(page), Some(stamp)) = (doc.large.as_ref(), doc.stamp.as_ref()) else {
            return;
        };
        if offset >= page.start
            && (offset < page.boundary || offset == stamp.len() && page.boundary == offset)
            && !selection
                .as_ref()
                .is_some_and(|s| s.end > page.end && s.end - s.start <= large::PAGE_BYTES)
        {
            // A newer hit can land back in the current page before the
            // previous async page arrives.
            self.cancel_destination();
            self.set_large_selection(selection);
        } else {
            self.request_page(
                (offset / large::PAGE_BYTES).min(page.last_index),
                stamp.clone(),
                selection,
            );
        }
    }

    fn page_limit(&self, stamp: &crate::files::DiskStamp) -> u64 {
        let doc = self.document();
        if doc.stamp.as_ref() == Some(stamp)
            && let Some(page) = &doc.large
        {
            page.last_index
        } else {
            large::page_bound(stamp.len())
        }
    }

    fn request_page(
        &mut self,
        index: u64,
        stamp: crate::files::DiskStamp,
        selection: Option<Range<u64>>,
    ) {
        let id = self.document().id;
        self.ui
            .page_arrows(index > 0, index < self.page_limit(&stamp));
        self.large_state.page_request += 1;
        self.large_state.destination = Some(Destination {
            id,
            index,
            stamp,
            from_find: selection.is_some() && self.large_state.selected.is_some(),
            selection,
        });
        self.ui.notice(LOADING);
        if self
            .large_state
            .reading
            .is_none_or(|(owner, _)| owner != id)
        {
            self.read_destination();
        }
    }

    fn read_destination(&mut self) {
        let Some(target) = &self.large_state.destination else {
            return;
        };
        let (id, index, stamp) = (target.id, target.index, target.stamp.clone());
        let selection = target.selection.clone();
        let path = self.document().path.clone().expect("large file has path");
        let request = self.large_state.page_request;
        self.large_state.reading = Some((id, request));
        let sender = self.sender;
        if let Err(error) = std::thread::Builder::new()
            .name("read-page".into())
            .spawn(move || {
                let page = large::open_target(&path, &stamp, index, selection);
                sender.send(Message::LargePage(id, request, page));
            })
        {
            self.finish_large_page(id, request, Err(error));
        }
    }

    pub(super) fn finish_large_page(
        &mut self,
        id: u64,
        request: u64,
        result: std::io::Result<large::Opened>,
    ) {
        if self.large_state.reading != Some((id, request)) {
            return;
        }
        self.large_state.reading = None;
        if self.document().id != id {
            return;
        }
        if request != self.large_state.page_request {
            self.read_destination();
            return;
        }
        let Some(Destination {
            selection,
            from_find,
            ..
        }) = self.large_state.destination.take()
        else {
            return;
        };
        if result.is_err() {
            self.restore_page_arrows();
        }
        match result {
            Ok(page) => {
                self.documents[self.active].show_page(page);
                self.ui.editor.scroll(1, 0);
                self.show_document_status();
                self.set_large_selection(selection);
                self.update_status();
                self.show_paged_progress();
                self.schedule_checkpoint();
            }
            Err(error) if from_find => {
                self.finish_large_search(id, self.large_state.search_request, Err(error));
            }
            Err(error) => self.ui.notice(&error.to_string()),
        }
    }

    fn set_large_selection(&mut self, selection: Option<Range<u64>>) {
        let doc = self.document();
        let page = doc.large.as_ref().expect("large page");
        doc.buffer.unselect();
        let position = selection.map_or(0, |range| {
            let start = page.position(range.start);
            doc.buffer.select(start..page.position(range.end));
            start
        });
        self.move_cursor(position);
        self.paint_editor();
        if self.large_state.selected.is_some() {
            self.reveal_match();
        }
    }
}

impl State {
    pub(super) fn qa_page_motion(&self) -> (Option<u64>, Option<u64>) {
        (
            self.reading.map(|(_, token)| token),
            self.destination.as_ref().map(|p| p.index),
        )
    }
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
impl State {
    pub(super) fn qa_find_bytes(&self) -> usize {
        self.hits.as_ref().map_or(0, large::Hits::retained_bytes)
    }

    pub(super) fn qa_search(&self) -> (Option<u64>, bool) {
        (
            self.selected,
            self.cancel.is_some() || self.destination.as_ref().is_some_and(|p| p.from_find),
        )
    }
}
