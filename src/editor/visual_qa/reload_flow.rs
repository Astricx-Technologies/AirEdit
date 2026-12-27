//! Real reader callbacks are delivered on a later UI turn. Interleave edits,
//! pane switches and closes before returning to the event loop.
use super::{Action, Document, Editor, Run, io};
use crate::{files, large, ui::Banner};
use fltk::prelude::*;
use std::{fs, io::Write, path::Path};

// Native buffers need the toolkit thread even when no view is attached.
fn check_identity(path: &Path) -> io::Result<()> {
    use super::super::documents::Pending;
    fs::write(path, "first")?;
    let mut doc = Document::loaded(42, files::load(path, None)?);
    let request = Pending::reload(&doc);
    let reopened = Document::loaded(43, files::load(path, None)?);
    if !request.applies_to(&doc) || request.applies_to(&reopened) {
        return Err(io::Error::other(
            "Reload accepted a reopened tab at the same path",
        ));
    }
    doc.private = true;
    if request.applies_to(&doc) {
        return Err(io::Error::other("Reload accepted a private tab"));
    }
    doc.private = false;
    let old = doc.format;
    doc.format.encoding = files::Encoding::Utf8Bom;
    if request.applies_to(&doc) {
        return Err(io::Error::other("Reload ignored an encoding change"));
    }
    doc.format = old;
    doc.buffer.replace(0..5, "edited");
    let revision = doc.buffer.revision();
    fs::write(path, "another")?;
    let mut fresh = Document::loaded(44, files::load(path, None)?);
    fresh.continue_after_reload(&doc);
    if request.applies_to(&doc)
        || fresh.id != doc.id
        || fresh.buffer.revision() != revision + 1
        || fresh.dirty()
        || fresh.buffer.visit_edits(revision, |_, _, _| {})
    {
        return Err(io::Error::other(
            "Reload reused a stale edit journal or lost tab identity",
        ));
    }
    eprintln!("PASS reload checked tab identity, privacy, format, revision and edit snapshots");
    Ok(())
}

fn add(editor: &mut Editor, path: &Path, text: &str) -> io::Result<usize> {
    fs::write(path, text)?;
    let id = editor.next_id();
    editor
        .documents
        .push(Document::loaded(id, files::load(path, None)?));
    let index = editor.documents.len() - 1;
    editor.activate(index);
    Ok(index)
}

fn notes(title: &str, city: &str) -> String {
    format!(
        "{title}\n{}हिन्दी {city} café\n{}",
        "item\n".repeat(58),
        "item\n".repeat(120)
    )
}

// Generate both files with a single 1 MiB scratch area. Each 32-byte
// record has a distinct ID. The last price differs by one digit.
fn price_fixture(root: &Path) -> io::Result<()> {
    let mut left = fs::File::create(root.join("left.txt"))?;
    let mut right = fs::File::create(root.join("right.txt"))?;
    let mut block = String::with_capacity(1 << 20);
    for chunk in 0..128 {
        use std::fmt::Write;
        block.clear();
        for row in chunk * 32768..(chunk + 1) * 32768 {
            writeln!(&mut block, "record,{row:08},price,000123.45").unwrap();
        }
        assert_eq!(block.len(), 1 << 20);
        left.write_all(block.as_bytes())?;
        if chunk == 127 {
            block.replace_range(block.len() - 2..block.len() - 1, "6");
        }
        right.write_all(block.as_bytes())?;
    }
    Ok(())
}

impl Run {
    pub(super) fn setup_refresh(&mut self, editor: &mut Editor) -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        editor.root = Some(root.clone());
        editor.set_theme(self.theme);
        if self.state == "watch-flow" {
            fs::create_dir(root.join("inactive"))?;
            add(editor, &root.join("inactive/notes.txt"), "background\n")?;
            add(editor, &root.join("notes.txt"), "original\n")?;
            editor.document().buffer.replace(0..0, "edited ");
            self.issued_at = std::time::Instant::now();
        } else if matches!(self.state.as_str(), "page-compare" | "page-compare-max") {
            if self.state == "page-compare-max" {
                price_fixture(&root)?;
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                super::native::log_peak_rss("paged fixture");
            } else {
                let chunk = "0123456789abcde\n".repeat(65536);
                for file in ["left.txt", "right.txt"] {
                    let mut out = fs::File::create(root.join(file))?;
                    for _ in 0..33 {
                        out.write_all(chunk.as_bytes())?;
                    }
                    writeln!(out, "{file}")?;
                }
            }
            for file in ["left.txt", "right.txt"] {
                let path = root.join(file);
                let large::DocumentData::Large(page) = large::open(&path, None)? else {
                    return Err(io::Error::other("Expected a paged source"));
                };
                let id = editor.next_id();
                editor.documents.push(Document::large(id, page));
            }
            editor.activate(editor.documents.len() - 1);
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            super::native::log_peak_rss("prepared pages");
        } else {
            check_identity(&root.join("identity.txt"))?;
            let path = root.join("first.txt");
            add(editor, &path, "text\n")?;
            editor.action(Action::ReloadFile);
            editor.document().buffer.replace(0..0, "new ");
        }
        self.scratch = Some(temp);
        self.schedule_tick(editor);
        Ok(())
    }

    fn check_watch(&mut self, editor: &mut Editor) -> io::Result<bool> {
        let root = self.scratch.as_ref().expect("isolated watch folder").path();
        let background = root.join("inactive/notes.txt");
        let current = root.join("notes.txt");
        let last = editor.documents.len() - 1;
        let banner = editor.ui.review_mode();
        let changed = Some(Banner::Changed { merge: true });
        if editor.documents[last].buffer.text() != "edited original\n"
            || editor.documents[last - 1].buffer.text() != "background\n"
        {
            return Err(io::Error::other("External writes replaced a live buffer"));
        }
        match self.review_step {
            0 if self.issued_at.elapsed().as_millis() < 850 => return Ok(false),
            0 => eprintln!("Begin unrelated writes"),
            1..=40 => {
                let text = format!("build {} finished\n", self.review_step);
                fs::write(root.join("build.log"), &text)?;
                fs::write(&background, &text)?;
                self.issued_at = std::time::Instant::now();
            }
            41 if self.issued_at.elapsed().as_millis() < 650 => return Ok(false),
            41 => {
                eprintln!("End unrelated writes");
                if banner.is_some() {
                    return Err(io::Error::other("Alert for unrelated path"));
                }
                let temp = root.join("notes.tmp");
                fs::write(&temp, "replacement on disk\n")?;
                fs::rename(temp, current)?;
            }
            42 if banner == changed => {
                eprintln!("PASS atomic replacement detected");
                editor.activate(last - 1);
            }
            43 if banner == changed => {
                eprintln!("PASS background change detected on switch");
                fs::remove_file(background)?;
            }
            44 if banner == Some(Banner::Missing) => {
                eprintln!("PASS deleted file detected");
                fs::write(background, "recreated on disk\n")?;
            }
            45 if banner == changed => {
                eprintln!("PASS file recreation detected and both buffers preserved");
                return Ok(true);
            }
            _ => return Ok(false),
        }
        self.review_step += 1;
        Ok(false)
    }

    pub(super) fn check_refresh(&mut self, editor: &mut Editor) -> io::Result<bool> {
        if self.state == "watch-flow" {
            return self.check_watch(editor);
        }
        if !editor.pending.is_empty() {
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "page-compare-max"
            && std::env::var("AIREDIT_QA_COMPARE_MEMORY").as_deref() == Ok("1")
        {
            // The separate memory run omits only the offscreen bitmap capture.
            // Keep normal layout, event handling, editor buffers and undo paths.
            fltk::app::flush();
            if !self.issued {
                eprintln!("Compare memory check without bitmap captures");
            }
        } else {
            super::native::render(&editor.ui.window).map_err(io::Error::other)?;
        }
        if matches!(self.state.as_str(), "page-compare" | "page-compare-max") {
            return self.check_paged_compare(editor);
        }
        let root = editor.root.clone().unwrap();
        let source = root.join("report.txt");
        let first = editor
            .documents
            .iter()
            .position(|d| d.name == "first.txt")
            .ok_or_else(|| io::Error::other("Missing first document"))?;
        match self.review_step {
            0 => {
                if !editor.document().dirty() || editor.document().buffer.text() != "new text\n" {
                    return Err(io::Error::other("Reload lost a newer edit"));
                }
                let closing = add(
                    editor,
                    &root.join("closing.txt"),
                    "close before completion\n",
                )?;
                editor.action(Action::ReloadFile);
                editor.close(closing);
            }
            1 => {
                if editor.documents.iter().any(|d| d.name == "closing.txt") {
                    return Err(io::Error::other("Late reader reopened the closed tab"));
                }
                let text = notes("Old", "東京");
                let index = add(editor, &source, &text)?;
                editor.documents[index].language = Some("Log".into());
                editor.documents[index].pinned = true;
                editor.document().buffer.set_bookmarks(vec![60]);
                let start = text.find("東京").unwrap() as i32;
                editor.select(start..start + 6);
                editor.move_cursor(start + 6);
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                super::native::render(&editor.ui.window).map_err(io::Error::other)?;
                editor.ui.editor.scroll(41, 0);
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                super::native::render(&editor.ui.window).map_err(io::Error::other)?;
                eprintln!(
                    "Reload scroll state {} {}",
                    editor.ui.editor.scroll_row(),
                    editor.ui.editor.get_absolute_top_line_number()
                );
                fs::write(&source, notes("More detail", "東京"))?;
                editor.action(Action::ReloadFile);
                editor.activate(first);
            }
            2 => {
                let doc = editor.documents.last().unwrap();
                let text = notes("More detail", "東京");
                let start = text.find("東京").unwrap() as i32;
                if editor.active != first
                    || !editor.ui.editor.has_focus()
                    || doc.buffer.text() != text
                    || doc.cursor != start + 6
                    || doc.buffer.selection() != Some(start..start + 6)
                    || !doc.pinned
                    || doc.language.as_deref() != Some("Log")
                    || doc.buffer.bookmarks() != [60]
                    || !matches!(doc.viewport, Some((40..=42, 0)))
                {
                    return Err(io::Error::other(format!(
                        "Background reload lost tab state: active {}, first {first}, cursor {} expected {}, selection {:?}, viewport {:?}",
                        editor.active,
                        doc.cursor,
                        start + 6,
                        doc.buffer.selection(),
                        doc.viewport
                    )));
                }
                editor.toggle_split();
                editor.activate(editor.documents.len() - 1);
                editor.select(start..start + 6);
                editor.move_cursor(start);
                fs::write(&source, notes("Another longer heading", "京都"))?;
                editor.action(Action::ReloadFile);
                editor.activate(first);
            }
            3 => {
                let text = notes("Another longer heading", "京都");
                let doc = editor.documents.last().unwrap();
                if !editor.ui.split()
                    || editor.active != first
                    || !editor.ui.editor.has_focus()
                    || !doc
                        .buffer
                        .attached_to(editor.ui.editor_at(!editor.ui.active_on_right()))
                    || doc.buffer.text() != text
                    || doc.buffer.selection().is_some()
                    || editor.parked_position().0 != text.find("京都").unwrap() as i32
                {
                    return Err(io::Error::other(
                        "Background reload changed the split, focus, caret or selection",
                    ));
                }
                editor.activate(editor.documents.len() - 1);
                fs::write(&source, "external update\n")?;
            }
            4 => {
                if editor.ui.review_mode() != Some(Banner::Changed { merge: true }) {
                    return Ok(false);
                }
                editor.activate(first);
                if editor.ui.review_mode().is_some() {
                    return Err(io::Error::other(
                        "Disk alert followed focus to another pane",
                    ));
                }
                editor.activate(editor.documents.len() - 1);
                if editor.ui.review_mode() != Some(Banner::Changed { merge: true }) {
                    return Err(io::Error::other(
                        "Disk alert not restored to the changed file",
                    ));
                }
                editor.action(Action::ReloadFile);
            }
            5 => {
                if editor.ui.review_mode().is_some()
                    || !editor.ui.split()
                    || editor.document().buffer.text() != "external update\n"
                    || editor.documents[first].buffer.text() != "new text\n"
                    || !editor.documents[first].dirty()
                {
                    return Err(io::Error::other(
                        "Reload discarded edits or left a stale alert",
                    ));
                }
                eprintln!(
                    "PASS reload rejected stale edits and closed tabs, kept Unicode caret, selection, viewport, split and focus, refreshed disk alert"
                );
                editor.close_split();
                editor.compare_document(editor.documents[first].id);
                editor.compare_document(editor.documents[first].id);
                // Same length and contents, different buffer revision, before
                // the initial worker result can be delivered.
                let left = &editor.documents[first].buffer;
                left.replace(0..1, "N");
                left.replace(0..1, "n");
                editor.activate(first);
            }
            6 => {
                let Some((id, view)) = editor
                    .pages
                    .iter()
                    .find_map(|(id, p)| p.comparison.as_ref().map(|view| (*id, view)))
                else {
                    return Ok(false);
                };
                if editor.active != first || !editor.ui.editor.has_focus() {
                    return Err(io::Error::other(
                        "A late comparison interrupted the active editor",
                    ));
                }
                if !view.is_current() || editor.pages.len() != 1 {
                    return Err(io::Error::other(
                        "Late comparison used an obsolete revision or created duplicate tabs",
                    ));
                }
                eprintln!("PASS initial comparison retried edits made during worker preparation");
                eprintln!("PASS late comparison opened in a background tab without moving focus");
                let page = editor
                    .tab_index(id)
                    .ok_or_else(|| io::Error::other("Missing background comparison tab"))?;
                let doc = editor
                    .tab_index(view.source().ids[1])
                    .ok_or_else(|| io::Error::other("Compare lost its source"))?;
                editor.activate(doc);
                fs::write(&source, "new text\n")?;
                editor.action(Action::ReloadFile);
                editor.activate(page);
            }
            _ => {
                let Some(view) = editor
                    .pages
                    .get(&editor.document().id)
                    .and_then(|p| p.comparison.as_ref())
                else {
                    return Err(io::Error::other("Reload closed Compare or stole focus"));
                };
                let id = view.source().ids[1];
                let index = editor
                    .tab_index(id)
                    .ok_or_else(|| io::Error::other("Reload left a detached Compare source"))?;
                if !view.matches(1, &editor.documents[index].buffer) {
                    return Err(io::Error::other("Compare is editing an obsolete buffer"));
                }
                if !view.is_current() {
                    return Ok(false);
                }
                if view.qa_count() != 0 || editor.documents[index].dirty() {
                    return Err(io::Error::other(
                        "Reload left obsolete differences or dirty state",
                    ));
                }
                let mut pane = view.editor(1);
                pane.set_insert_position(0);
                pane.insert("updated ");
                if editor.documents[index].buffer.text() != "updated new text\n"
                    || !editor.documents[index].dirty()
                    || fs::read_to_string(&source)? != "new text\n"
                {
                    return Err(io::Error::other(
                        "Compare edit after reload missed the new buffer or changed disk",
                    ));
                }
                eprintln!(
                    "PASS open Compare followed a reloaded source, removed stale differences and edited the current buffer"
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }

    fn check_paged_compare(&mut self, editor: &mut Editor) -> io::Result<bool> {
        if !self.issued {
            self.issued = true;
            self.issued_at = std::time::Instant::now();
            editor.action(Action::CompareFile);
            if editor.pending.is_empty() {
                return Err(io::Error::other(
                    "Compare did not request the full document",
                ));
            }
            return Ok(false);
        }
        if self.review_step == 0 {
            if !editor.ui.palette_input.has_focus()
                || editor.document().name != "right.txt"
                || editor.document().large.is_some()
            {
                return Err(io::Error::other(format!(
                    "Compare did not open the source picker: active {} id {} large {} visible {} focused {} focused widget {:?}",
                    editor.document().name,
                    editor.document().id,
                    editor.document().large.is_some(),
                    editor.ui.palette_input.visible(),
                    editor.ui.palette_input.has_focus(),
                    fltk::app::focus().map(|widget| widget.label())
                )));
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            super::native::log_peak_rss("first editable file");
            editor.ui.palette_input.set_value("left.txt");
            editor.refresh_palette(true);
            editor.pick_palette(usize::MAX);
            self.review_step = 1;
            return Ok(false);
        }
        let Some(view) = editor
            .pages
            .get(&editor.document().id)
            .and_then(|p| p.comparison.as_ref())
        else {
            return Ok(false);
        };
        if !view.is_current() {
            return Ok(false);
        }
        let pair = view.source();
        if self.state == "page-compare-max" {
            const LEN: usize = 128 << 20;
            let prices = match self.review_step {
                2 => ["000123.46", "000123.46"],
                4 => ["000123.45", "000123.45"],
                _ => ["000123.45", "000123.46"],
            };
            let expected = usize::from(prices[0] != prices[1]);
            if view.qa_count() != expected
                || pair.original != "left.txt"
                || pair.modified != "right.txt"
                || pair.before.len() != LEN
                || pair.after.len() != LEN
                || pair.before.slice(LEN - 10..LEN - 1) != prices[0]
                || pair.after.slice(LEN - 10..LEN - 1) != prices[1]
                || !pair.ids.iter().enumerate().all(|(side, id)| {
                    editor.documents.iter().any(|doc| {
                        doc.id == *id
                            && doc.large.is_none()
                            && view.matches(side, &doc.buffer)
                            && doc.buffer.range((LEN - 10) as i32..(LEN - 1) as i32) == prices[side]
                    })
                })
            {
                return Err(io::Error::other(format!(
                    "128 MiB prices or inputs changed at step {}",
                    self.review_step
                )));
            }
            drop(pair);
            match self.review_step {
                1 | 3 => {
                    if self.review_step == 1 {
                        eprintln!(
                            "Paged picker to first 128 MiB comparison {:.3} ms",
                            self.issued_at.elapsed().as_secs_f64() * 1000.
                        );
                        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                        super::native::log_peak_rss("paged comparison");
                    }
                    let message = view
                        .qa_copy(usize::from(self.review_step == 3))
                        .map_err(io::Error::other)?;
                    editor.handle(message);
                }
                2 | 4 => {
                    if view.selected.get() != usize::from(self.review_step == 4) {
                        return Err(io::Error::other(
                            "Transfer did not target the receiving pane",
                        ));
                    }
                    editor.action(Action::Undo);
                }
                _ => {
                    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                    super::native::log_peak_rss("paged transfers");
                    eprintln!(
                        "PASS two paged 128 MiB inputs, last price, both transfers and both undos"
                    );
                    return Ok(true);
                }
            }
            self.review_step += 1;
            return Ok(false);
        }
        if view.qa_count() != 1
            || pair.original != "left.txt"
            || pair.modified != "right.txt"
            || !pair.ids.iter().enumerate().all(|(side, id)| {
                editor.documents.iter().any(|doc| {
                    doc.id == *id
                        && doc.large.is_none()
                        && doc.buffer.len() > 33 * 1024 * 1024
                        && view.matches(side, &doc.buffer)
                })
            })
        {
            return Err(io::Error::other(
                "Compare did not bind both complete files and the change after 33 MiB",
            ));
        }
        eprintln!(
            "PASS Compare source picker, two paged files and a single difference after 33 MiB"
        );
        Ok(true)
    }
}
