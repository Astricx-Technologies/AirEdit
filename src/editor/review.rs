mod capture;
use super::*;
use crate::{
    files::{self, DiskStamp},
    merge::{self, Block, Choice, Link, Output},
    ui::Banner,
};

#[derive(Default)]
pub(super) struct State {
    pub scheduled: bool,
    pub running: bool,
    capture: Option<capture::Capture>,
    failed: std::collections::HashSet<u64>,
    key: Option<(u64, u64)>,
    blocks: Option<Vec<Block>>,
}

fn key(doc: &Document) -> (u64, u64) {
    (doc.id, doc.buffer.revision())
}

fn scan(doc: &Document) -> Option<Vec<Block>> {
    if doc.buffer.len() as usize > merge::DRAFT_LIMIT {
        return None;
    }
    merge::blocks(&doc.buffer.text()).ok()
}

impl State {
    fn rescan(&mut self, doc: &Document) {
        let new = key(doc);
        let old = self.key.replace(new);
        let buffer = &doc.buffer;
        if let Some((id, rev)) = old
            && id == new.0
            && rev.wrapping_add(1) == new.1
            && buffer.len() as usize <= merge::DRAFT_LIMIT
            && let Some(blocks) = self.blocks.as_mut()
        {
            let mut edit = None;
            if buffer.visit_edits(rev, |at, deleted, inserted| {
                edit = Some((at, deleted, inserted))
            }) && let Some(edit) = edit
                && merge::update_blocks(blocks, edit, buffer.len(), |r| {
                    (buffer.align(r.start), buffer.range(r))
                })
            {
                return;
            }
        }
        self.blocks = scan(doc);
    }
}

pub(super) fn resolved(doc: &Document) -> bool {
    scan(doc).is_some_and(|blocks| blocks.is_empty())
}

fn matches_link(doc: &Document, link: &Link) -> bool {
    !doc.private
        && doc.large.is_none()
        && doc.path.as_ref() == Some(&link.path)
        && doc.format == link.source_format
        && doc.stamp == link.source_stamp
        && doc.buffer.len() as usize <= merge::LIMIT
}

fn unchanged(link: &Link) -> bool {
    DiskStamp::read(&link.path).ok().flatten().as_ref() == Some(&link.disk_stamp)
}

fn current_block(blocks: &[Block], pos: i32) -> usize {
    blocks
        .partition_point(|block| block.span.end <= pos)
        .min(blocks.len().saturating_sub(1))
}

impl Editor {
    pub(super) fn paint_review(&self, styles: &mut [u8]) {
        if self.review.key != Some(key(self.document())) {
            return;
        }
        let Some(blocks) = self.review.blocks.as_ref() else {
            return;
        };
        for block in blocks {
            for (start, end, tone) in [
                (block.span.start, block.current.start, b'U'),
                (block.current.end, block.original.start, b'V'),
                (block.original.end, block.disk.start, b'W'),
                (block.disk.end, block.span.end, b'W'),
            ] {
                if let Some(marker) = styles.get_mut(start as usize..end as usize) {
                    marker.fill(tone);
                }
            }
        }
    }

    fn review_failed(&mut self, reason: &str) {
        let id = self.document().id;
        self.review
            .failed
            .retain(|id| self.documents.iter().any(|d| d.id == *id));
        self.review.failed.insert(id);
        self.refresh_review();
        self.ui.notice(reason);
    }

    pub(super) fn refresh_review(&mut self) {
        let doc = &self.documents[self.active];
        if doc.review.is_some() {
            if self.review.key != Some(key(doc)) {
                self.review.rescan(doc);
                let ready = self.review.blocks.as_ref().is_some_and(Vec::is_empty);
                let rename = if ready {
                    doc.name
                        .strip_prefix("Conflicts · ")
                        .map(|file| format!("Merged · {file}"))
                } else {
                    doc.name
                        .strip_prefix("Merged · ")
                        .map(|file| format!("Conflicts · {file}"))
                };
                if let Some(name) = rename {
                    self.documents[self.active].name = name;
                    self.refresh_tabs();
                }
                self.paint_editor();
            }
            self.update_review_position(self.cursor_position());
            return;
        }
        self.review.key = None;
        self.review.blocks = None;
        let banner = doc
            .path
            .as_ref()
            .filter(|path| {
                doc.large.is_none() && !doc.private && self.disk_watch.changed.contains(*path)
            })
            .map(|path| {
                if self.disk_watch.missing.contains(path) {
                    Banner::Missing
                } else {
                    Banner::Changed {
                        merge: doc.saved_text.is_some()
                            && doc.buffer.len() as usize <= merge::LIMIT,
                    }
                }
            });
        self.ui.review_banner(doc.id, banner);
    }

    pub(super) fn update_review_position(&mut self, position: i32) {
        let doc = &self.documents[self.active];
        if self.review.key != Some(key(doc)) {
            return;
        }
        let banner = match self.review.blocks.as_deref() {
            None => Banner::Incomplete,
            Some([])
                if doc
                    .review
                    .as_deref()
                    .and_then(|link| self.review_source(link))
                    .is_none() =>
            {
                Banner::CopyOnly
            }
            Some([]) if self.review.failed.contains(&doc.id) => Banner::Stale,
            Some([]) => Banner::Ready,
            Some(blocks) => Banner::Conflicts(current_block(blocks, position) + 1, blocks.len()),
        };
        self.ui.review_banner(doc.id, Some(banner));
    }

    pub(super) fn review_disk(&mut self) {
        if self.review.running {
            self.ui.notice("Checking file changes…");
            return;
        }
        if self.document().review.is_some() {
            self.refresh_review();
            if let Some(mode) = self.ui.review_mode() {
                let id = self.document().id;
                self.choices(
                    "Resolve merge",
                    mode.choices()
                        .iter()
                        .map(|&item| (item.label().into(), palette::Choice::Resolve(id, item)))
                        .collect(),
                );
            }
            return;
        }
        let doc = self.document();
        if doc.private || doc.large.is_some() || doc.path.is_none() {
            self.ui
                .notice("Choose a saved, editable file to review disk changes.");
            return;
        }
        let (Some(path), Some(_)) = (&doc.path, &doc.saved_text) else {
            self.compare_saved();
            return;
        };
        if doc.buffer.len() as usize > merge::LIMIT {
            self.compare_saved();
            return;
        }
        if self.pending.contains_key(path) {
            self.ui.notice("Wait for the file to finish loading.");
            return;
        }
        self.start_review_copy(self.active, false);
    }

    fn prepare_review(&mut self, index: usize, local: String) {
        let doc = &self.documents[index];
        let (Some(path), Some(base)) = (&doc.path, &doc.saved_text) else {
            self.review.running = false;
            self.ui
                .notice("Original unavailable. Try Compare with File.");
            return;
        };
        let source = key(doc);
        let (id, revision) = key(self.document());
        let (path, base, local) = (path.clone(), base.shared(), Arc::new(local));
        let (source_format, source_stamp) = (doc.format, doc.stamp.clone());
        let sender = self.sender;
        std::thread::spawn(move || {
            let result = (|| {
                let disk =
                    files::load_limited(&path, Some(source_format.encoding), merge::LIMIT as u64)
                        .map_err(|err| err.to_string())?;
                if disk.path != path {
                    return Err("File location changed. Save a separate copy.".into());
                }
                if base.as_str() == disk.text.as_str() && source_stamp.as_ref() == Some(&disk.stamp)
                {
                    return Err("No additional changes to merge.".into());
                }
                let disk_text = std::sync::Arc::new(disk.text.into_string());
                let (merged, _) = merge::merge_saved(&base, &local, &disk_text)?;
                let blocks = merge::blocks(&merged)?;
                let mut text = files::Text::default();
                text.append_draft(merged).map_err(|err| err.to_string())?;
                text.finish_draft();
                let link = Box::new(Link {
                    path,
                    source_stamp,
                    source_format,
                    disk_stamp: disk.stamp,
                    disk_format: disk.format,
                    local: merge::digest(&local),
                    disk: merge::digest(&disk_text),
                });
                Ok(Output::Review {
                    source,
                    link,
                    text,
                    blocks,
                })
            })();
            sender.send(Message::DiskReview(id, revision, result));
        });
    }

    pub(super) fn show_disk_review(&mut self, id: u64, rev: u64, result: Result<Output, String>) {
        self.review.running = false;
        if key(self.document()) != (id, rev) || self.folder_state.applying {
            self.ui
                .notice("Tab or edits changed. Run the review again.");
            return;
        }
        let result = match result {
            Ok(output) => output,
            Err(message) => {
                if self.document().review.is_some() {
                    self.review_failed(&message);
                } else {
                    self.ui.notice(&message);
                }
                return;
            }
        };
        match result {
            Output::Review {
                source,
                link,
                text,
                blocks,
            } => {
                let conflicts = !blocks.is_empty();
                let Some(index) = self
                    .documents
                    .iter()
                    .position(|d| key(d) == source && matches_link(d, &link))
                else {
                    self.ui
                        .notice("The original tab changed. Start a fresh review.");
                    return;
                };
                if !unchanged(&link)
                    || self.pending.contains_key(&link.path)
                    || self.saving_to(&link.path)
                    || (index != self.active
                        && self
                            .document()
                            .review
                            .as_deref()
                            .and_then(|old| self.review_source(old))
                            != Some(index))
                {
                    self.ui
                        .notice("File changed again. Run Review Disk Changes again.");
                    return;
                }
                if !self.room_for_draft(text.len()) {
                    return;
                }
                if self.ui.split() {
                    self.close_split();
                }
                if index != self.active {
                    self.documents[self.active].name =
                        format!("Earlier · {}", self.documents[index].name);
                }
                let name = format!(
                    "{} · {}",
                    if conflicts { "Conflicts" } else { "Merged" },
                    self.documents[index].name
                );
                let mut draft = Document::review_draft(self.next_id(), name, text);
                self.review.key = Some(key(&draft));
                self.review.blocks = Some(blocks);
                draft.format = link.source_format;
                draft.language = self.documents[index].language.clone();
                draft.review = Some(link);
                self.documents.push(draft);
                self.activate(self.documents.len() - 1);
                self.visit_conflict(0);
                // The banner follows the active draft. Never leave instructions
                // for this review in the status bar of the next tab.
                self.ui.notice("");
            }
            Output::Checked {
                source,
                disk,
                changes,
            } => self.finish_review(source, disk, changes),
        }
    }

    fn visit_conflict(&mut self, index: usize) {
        if let Some(block) = self.review.blocks.as_ref().and_then(|v| v.get(index)) {
            let pos = block.span.start;
            self.clear_multicursor();
            self.document().buffer.unselect();
            self.move_cursor(pos);
            self.update_review_position(pos);
        }
        let _ = self.ui.editor.take_focus();
    }

    pub(super) fn resolve(&mut self, id: u64, choice: Choice) {
        if self.document().id != id || self.folder_state.applying || self.review.running {
            return;
        }
        self.refresh_review();
        if !self
            .ui
            .review_mode()
            .is_some_and(|mode| mode.choices().contains(&choice))
        {
            self.ui
                .notice("The review changed. Check the available actions.");
            return;
        }
        match choice {
            Choice::SaveCopy => {
                self.save(self.active, true);
                return;
            }
            Choice::Compare => return self.compare_saved(),
            Choice::Review => return self.review_disk(),
            Choice::Retry | Choice::Apply | Choice::Restart => return self.check_review(choice),
            _ => {}
        }
        let Some(blocks) = self.review.blocks.as_ref().filter(|v| !v.is_empty()) else {
            return;
        };
        let count = blocks.len();
        let index = current_block(blocks, self.cursor_position());
        match choice {
            Choice::Next => return self.visit_conflict((index + 1) % count),
            Choice::Previous => return self.visit_conflict((index + count - 1) % count),
            _ => {}
        }
        if self.document().read_only {
            self.ui.notice("This review is read-only.");
            return;
        }
        let block = &blocks[index];
        let span = block.span.clone();
        let Some(text) = block.resolution(choice, |r| self.document().buffer.range(r)) else {
            return;
        };
        self.clear_multicursor();
        self.reveal_folds(span.clone());
        self.document().buffer.unselect();
        self.document().buffer.replace(span.clone(), &text);
        self.move_cursor(span.start);
        self.refresh_review();
        self.visit_conflict(if index + 1 < count { index } else { 0 });
    }

    fn review_source(&self, link: &Link) -> Option<usize> {
        if self.pending.contains_key(&link.path)
            || self.saving_to(&link.path)
            || self.saves.contains_key(&self.document().id)
        {
            return None;
        }
        self.documents
            .iter()
            .position(|doc| !doc.read_only && matches_link(doc, link))
            // Notes autosave at checkpoint. A merge may never write a file
            // until the user intentionally saves or exports the review.
            .filter(|&index| !self.is_scratchpad(index))
    }

    fn check_review(&mut self, choice: Choice) {
        let doc = self.document();
        let Some(link) = doc.review.clone() else {
            return;
        };
        let Some(index) = self.review_source(&link) else {
            self.review_failed("Original tab changed, closed or locked. Save a separate copy.");
            return;
        };
        if choice == Choice::Restart && self.documents[index].saved_text.is_none() {
            self.activate(index);
            self.compare_saved();
            return;
        }
        self.start_review_copy(index, choice != Choice::Restart);
    }

    fn verify_review(&mut self, index: usize, local: String, merged: String) {
        let doc = self.document();
        let Some(link) = doc.review.clone() else {
            self.review.running = false;
            return;
        };
        let (id, rev) = key(doc);
        let source = key(&self.documents[index]);
        let sender = self.sender;
        std::thread::spawn(move || {
            let result = (|| {
                if merge::digest(&local) != link.local {
                    return Err("Original tab has newer edits. Start a fresh review.".into());
                }
                let disk = files::load_limited(
                    &link.path,
                    Some(link.disk_format.encoding),
                    merge::LIMIT as u64,
                )
                .map_err(|err| err.to_string())?;
                if disk.path != link.path
                    || disk.stamp != link.disk_stamp
                    || disk.format != link.disk_format
                    || merge::digest(&disk.text) != link.disk
                {
                    return Err(
                        "File changed again. Choose New Review to use the latest version.".into(),
                    );
                }
                if !merge::blocks(&merged)?.is_empty() {
                    return Err("Resolve all conflicts before applying.".into());
                }
                let changes = merge::Changes::prepare(local, merged, &disk.text)?;
                Ok(Output::Checked {
                    source,
                    changes,
                    disk: disk.text.into_string(),
                })
            })();
            sender.send(Message::DiskReview(id, rev, result));
        });
    }

    fn finish_review(&mut self, source: (u64, u64), disk: String, changes: merge::Changes) {
        let Some(link) = self.document().review.clone() else {
            return;
        };
        let Some(index) = self
            .review_source(&link)
            .filter(|&i| key(&self.documents[i]) == source)
        else {
            self.review_failed("Original tab has newer edits. Start a fresh review.");
            return;
        };
        // The worker checked the complete marker set on this exact draft revision.
        if !unchanged(&link) {
            self.review_failed("Review or file changed. Check both versions again.");
            return;
        }
        if self.ui.split() {
            self.close_split();
        }
        let format = self.document().format;
        self.documents[index].accept_review(&link, disk, changes, format);
        self.disk_watch.changed.remove(&link.path);
        self.disk_watch.missing.remove(&link.path);
        self.documents[self.active].mark_applied();
        self.close(self.active);
        if let Some(index) = self.documents.iter().position(|d| d.id == source.0) {
            self.activate(index);
        }
        self.schedule_checkpoint();
        self.ui.notice(if self.document().dirty() {
            "Merge applied to tab. Save to write to disk."
        } else {
            "Tab matches the file on disk."
        });
    }
}
