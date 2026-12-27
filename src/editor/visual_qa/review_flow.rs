use super::*;
use crate::{merge::Choice, ui::Banner};

const BASE: &str = "Status: Pending\nRegion: West\nPrice: 120\nDelivery: Monday\nPackages: 1\n";
const LOCAL: &str = "Status: Shipped\nRegion: West\nPrice: 130\nDelivery: Monday\nPackages: 1\n";
const DISK: &str = "Status: Cancelled\nRegion: West\nPrice: 125\nDelivery: Monday\nPackages: 2\n";
const RESULT: &str = "Status: Cancelled\nRegion: West\nPrice: 130\nDelivery: Monday\nPackages: 2\n";
const LATER: &str = "Received another update\n";

// A full-size review with two conflicts at the top, a local-only edit
// near the start and a disk edit after more than a million matching rows.
const ROW: &str = "shipment 123456 in transit west\n";
const REPEATS: usize = (1 << 20) - 32;
fn fixture(large: bool, head: &str) -> String {
    if !large {
        return head.to_owned();
    }
    let tail = match head {
        BASE | LOCAL => "Pending\n",
        _ => "Completed\n",
    };
    let mut output = String::with_capacity(head.len() + REPEATS * ROW.len() + tail.len() + 32);
    output.push_str(head);
    if matches!(head, LOCAL | RESULT) {
        output.push_str("Added by hand\n");
    }
    output.push_str(&ROW.repeat(REPEATS));
    output.push_str(tail);
    output
}

impl Run {
    pub(super) fn start_review(&mut self, editor: &mut Editor) -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = dir.path().join("manifest.txt");
        if self.state.starts_with("merge-compact") {
            editor.ui.set_project_open(true);
        }
        let large = self.state == "merge-large";
        std::fs::write(&path, fixture(large, BASE)).map_err(|e| e.to_string())?;
        let doc = Document::loaded(
            editor.next_id(),
            crate::files::load_for_editing(&path, None, crate::files::MAX_EDIT_BYTES)
                .map_err(|e| e.to_string())?,
        );
        if self.state == "merge-note" {
            editor.scratch_path = doc.path.clone();
        }
        editor.documents.push(doc);
        editor.activate(editor.documents.len() - 1);
        editor
            .document()
            .buffer
            .replace(0..BASE.len() as i32, LOCAL);
        if large {
            let end = LOCAL.len() as i32;
            editor
                .document()
                .buffer
                .replace(end..end, "Added by hand\n");
        }
        if self.state == "merge-missing" {
            std::fs::remove_file(&path).map_err(|e| e.to_string())?;
        } else {
            std::fs::write(&path, fixture(large, DISK)).map_err(|e| e.to_string())?;
        }
        self.scratch = Some(dir);
        Ok(())
    }

    pub(super) fn review_flow(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.review_step == u8::MAX {
            return Ok(true);
        }
        if !editor.saves.is_empty()
            || self.issued_at.elapsed() < Duration::from_millis(200)
            || editor.review.running
        {
            return Ok(false);
        }
        let banner = editor.ui.review_mode();
        let dir = self
            .scratch
            .as_ref()
            .ok_or("Missing test directory")?
            .path();
        let path = dir.join("manifest.txt");
        let source = editor
            .documents
            .iter()
            .position(|d| d.name == "manifest.txt")
            .ok_or("Missing original")?;
        let step = self.review_step;
        let large = self.state == "merge-large";
        let stale = matches!(self.state.as_str(), "merge-stale" | "merge-compact-stale");
        let local = self.state == "merge-local";
        let click = |editor: &mut Editor, choice: Choice| -> Result<(), String> {
            if self.state == "merge-keys" {
                editor.action(Action::ReviewDisk);
                if choice != Choice::Review {
                    if !editor.ui.palette_input.has_focus() {
                        return Err("Resolution picker did not receive keyboard focus".into());
                    }
                    editor.ui.palette_input.set_value(choice.label());
                    editor.refresh_palette(true);
                    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                    native::review_return(&editor.ui.window)?;
                    #[cfg(not(all(target_os = "macos", feature = "desktop-qa")))]
                    editor.pick_palette(0);
                }
                return Ok(());
            }
            if !editor.ui.qa_resolve(choice) {
                return Err(format!("Missing {} at step {step}", choice.label()));
            }
            Ok(())
        };
        if self.state == "merge-keys" && step > 0 && !editor.ui.editor.has_focus() {
            return Err(format!("Resolution lost keyboard focus at step {step}"));
        }
        match step {
            0 => {
                if self.state == "merge-missing" {
                    return Ok(
                        banner == Some(Banner::Missing) && editor.document().buffer.text() == LOCAL
                    );
                }
                if banner != Some(Banner::Changed { merge: true }) {
                    return Ok(false);
                }
                if matches!(self.state.as_str(), "merge-alert" | "merge-compact") {
                    return Ok(true);
                }
                if large {
                    editor.action(Action::ReviewDisk);
                    if !editor.review.running {
                        return Err("Large review did not yield during capture".into());
                    }
                    let end = editor.document().buffer.len();
                    editor.document().buffer.replace(end..end, "雪");
                    self.review_step = 20;
                    return Ok(false);
                }
                click(editor, Choice::Review)?;
            }
            20 => {
                if editor.active != source
                    || editor.document().buffer.text() != fixture(true, LOCAL) + "雪"
                {
                    return Err("Edits during capture unexpectedly opened a draft".into());
                }
                let end = editor.document().buffer.len();
                editor.document().buffer.replace(end - 3..end, "");
                eprintln!("PASS source edit interrupted review capture");
                click(editor, Choice::Review)?;
                self.review_step = 0;
            }
            1 => {
                if banner != Some(Banner::Conflicts(1, 2)) {
                    return Err("Missing two localized conflicts".into());
                }
                if self.state == "merge-compact-choice" {
                    return Ok(true);
                }
                if large {
                    let length = editor.document().buffer.len();
                    if !((31 << 20)..=(32 << 20)).contains(&length) {
                        return Err(format!("Unexpected review length {length}"));
                    }
                    let mut samples = vec![];
                    let mut buffer = &editor.document().buffer;
                    let offset = length / 2;
                    for _ in 0..32 {
                        for (cut, new) in [(0, "雪"), (3, "")] {
                            buffer.replace(offset..offset + cut, new);
                            let begin = Instant::now();
                            editor.refresh_review();
                            samples.push(begin.elapsed().as_secs_f64() * 1000.);
                            buffer = &editor.document().buffer;
                            if editor.ui.review_mode() != Some(Banner::Conflicts(1, 2)) {
                                return Err("Mid-document edit lost the active conflict".into());
                            }
                        }
                    }
                    samples.sort_by(f64::total_cmp);
                    eprintln!(
                        "Large review {length} bytes, 64 incremental marker refreshes, p95 {:.3} ms",
                        samples[60]
                    );
                }
                if self.state == "merge-incomplete" {
                    editor.document().buffer.replace(0..1, "");
                } else {
                    click(editor, Choice::Next)?;
                }
            }
            2 => {
                if self.state == "merge-incomplete" {
                    return Ok(
                        banner == Some(Banner::Incomplete) && !editor.ui.qa_resolve(Choice::Apply)
                    );
                }
                if banner != Some(Banner::Conflicts(2, 2)) {
                    return Err("Next conflict did not move the caret".into());
                }
                click(editor, Choice::Previous)?;
            }
            3 => {
                if banner != Some(Banner::Conflicts(1, 2)) {
                    return Err("Previous conflict did not move the caret".into());
                }
                click(editor, Choice::Disk)?;
            }
            4 => {
                if banner != Some(Banner::Conflicts(1, 1)) {
                    return Err("Expected one unresolved conflict".into());
                }
                if self.state == "merge-restart" || large {
                    let profile = dir.join("isolated");
                    let session = (|| -> io::Result<crate::session::Restored> {
                        Storage::open_in(profile.clone())?.save(&editor.recovery_snapshot())?;
                        Storage::open_in(profile)?.load()
                    })()
                    .map_err(|e| e.to_string())?;
                    let mut drafts = session
                        .tabs
                        .into_iter()
                        .filter(|d| d.name == "manifest.txt" || d.review.is_some());
                    let original = Document::recover(
                        editor.next_id(),
                        drafts.next().ok_or("No original snapshot")?,
                    )
                    .map_err(|e| e.to_string())?;
                    let review = Document::recover(
                        editor.next_id(),
                        drafts.next().ok_or("No review snapshot")?,
                    )
                    .map_err(|e| e.to_string())?;
                    if original.buffer.text() != fixture(large, LOCAL)
                        || original.saved_text.as_ref().map(|s| s.as_str())
                            != Some(fixture(large, BASE).as_str())
                        || review.review.is_none()
                    {
                        return Err("Lost edits or review metadata on restore".into());
                    }
                    editor.ui.bind_buffer(None);
                    editor.documents[source] = original;
                    editor.documents[editor.active] = review;
                    editor.bind_active();
                }
                click(editor, Choice::Current)?;
            }
            5 => {
                if self.state == "merge-note" {
                    if banner != Some(Banner::CopyOnly)
                        || editor.ui.qa_resolve(Choice::Apply)
                        || editor.documents[source].buffer.text() != LOCAL
                        || editor.document().buffer.text() != RESULT
                        || std::fs::read_to_string(path).map_err(|e| e.to_string())? != DISK
                    {
                        return Err("An autosaved note must stay separate from its review".into());
                    }
                    eprintln!("PASS review of an autosaved note is copy-only");
                    self.review_step = u8::MAX;
                    return Ok(true);
                }
                if banner != Some(Banner::Ready)
                    || editor.document().buffer.text() != fixture(large, RESULT)
                {
                    return Err("Merge lost independent edits".into());
                }
                if self.state == "merge-compact-ready" {
                    return Ok(true);
                }
                editor.action(Action::Undo);
            }
            6 => {
                if banner != Some(Banner::Conflicts(1, 1)) {
                    return Ok(false);
                }
                click(editor, Choice::Current)?;
            }
            7 => {
                if banner != Some(Banner::Ready) {
                    return Ok(false);
                }
                if stale {
                    std::fs::write(&path, LATER).map_err(|e| e.to_string())?;
                }
                if local {
                    editor.documents[source].buffer.replace(0..0, LATER);
                }
                if large {
                    // Select an unchanged row between two edits, with the caret on
                    // the leading edge. The original may have just been recovered.
                    let doc = &mut editor.documents[source];
                    let start = LOCAL.find("West").unwrap() as i32;
                    doc.buffer.select(start..start + 4);
                    doc.cursor = start;
                    doc.buffer.set_bookmarks(vec![2, 4, 500_000]);
                    editor.resolve(editor.document().id, Choice::Apply);
                    if !editor.review.running {
                        return Err("Large Apply did not yield during capture".into());
                    }
                    let end = editor.document().buffer.len();
                    editor.document().buffer.replace(end..end, "雪");
                    self.review_step = 21;
                    return Ok(false);
                }
                click(editor, Choice::Apply)?;
            }
            21 => {
                if editor.document().review.is_none()
                    || editor.document().buffer.text() != fixture(true, RESULT) + "雪"
                    || editor.documents[source].buffer.text() != fixture(true, LOCAL)
                    || std::fs::read_to_string(&path).map_err(|e| e.to_string())?
                        != fixture(true, DISK)
                {
                    return Err("Stale Apply changed a tab or wrote to disk".into());
                }
                let end = editor.document().buffer.len();
                editor.document().buffer.replace(end - 3..end, "");
                editor.refresh_review();
                eprintln!("PASS editing the review cancelled Apply without losing either version");
                click(editor, Choice::Apply)?;
                self.review_step = 7;
            }
            22 => {
                let expected = if local {
                    format!("{LATER}{LOCAL}")
                } else {
                    LOCAL.to_owned()
                };
                let disk = if stale { LATER } else { DISK };
                let link = editor
                    .document()
                    .review
                    .as_deref()
                    .ok_or("New review is missing")?;
                if link.local != crate::merge::digest(&expected)
                    || link.disk != crate::merge::digest(disk)
                    || editor.documents[source].buffer.text() != expected
                    || std::fs::read_to_string(&path).map_err(|e| e.to_string())? != disk
                    || !matches!(banner, Some(Banner::Conflicts(..)))
                {
                    return Err("New review did not use the current disk and tab versions".into());
                }
                let earlier = editor
                    .documents
                    .iter()
                    .position(|d| {
                        d.name == "Earlier · manifest.txt"
                            && d.review.is_some()
                            && d.buffer.text() == RESULT
                    })
                    .ok_or("Lost the earlier review")?;
                editor.activate(earlier);
            }
            23 => {
                if !editor.ui.qa_notice().is_empty() {
                    return Err(format!(
                        "Earlier review inherited a status hint {:?}",
                        editor.ui.qa_notice()
                    ));
                }
                if banner != Some(Banner::Stale) || editor.document().buffer.text() != RESULT {
                    return Err("Earlier review lost its warning or edits".into());
                }
                self.review_step = u8::MAX;
                eprintln!("PASS New Review used current versions and retained the previous draft");
                return Ok(true);
            }
            8 => {
                let disk = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                if stale || local {
                    let expected = if local {
                        format!("{LATER}{LOCAL}")
                    } else {
                        LOCAL.to_owned()
                    };
                    if disk != if stale { LATER } else { DISK }
                        || editor.documents[source].buffer.text() != expected
                        || editor.document().review.is_none()
                        || editor.document().buffer.text() != RESULT
                    {
                        return Err("Stale review damaged a newer version".into());
                    }
                    if banner != Some(Banner::Stale) {
                        return Err("Stale review warning was not retained".into());
                    }
                    eprintln!(
                        "PASS {} rejected stale apply and kept all edits",
                        self.state
                    );
                    click(editor, Choice::Restart)?;
                    self.review_step = 22;
                    self.issued_at = Instant::now();
                    return Ok(false);
                }
                if disk != fixture(large, DISK)
                    || editor.active != source
                    || editor.document().buffer.text() != fixture(large, RESULT)
                    || !editor.document().dirty()
                {
                    return Err("Apply failed or wrote to the file before Save".into());
                }
                if large {
                    let start = RESULT.find("West").unwrap() as i32;
                    let marks = editor.document().buffer.bookmarks();
                    if editor.cursor_position() != start
                        || editor.selection() != Some(start..start + 4)
                        || marks != [2, 4, 500_000]
                    {
                        return Err(format!(
                            "Apply moved the source selection. Expected {start}, got {} {:?}, marks {marks:?}",
                            editor.cursor_position(),
                            editor.selection()
                        ));
                    }
                    eprintln!(
                        "PASS merge preserved source caret, backward selection and bookmarks"
                    );
                    adjacent_typing()?;
                }
                editor.action(Action::Undo);
            }
            9 => {
                if editor.document().buffer.text() != fixture(large, LOCAL) {
                    return Err("Undo did not restore the exact local source".into());
                }
                editor.action(Action::Redo);
            }
            10 => {
                if editor.document().buffer.text() != fixture(large, RESULT)
                    || !editor.save(editor.active, false)
                {
                    return Err("Could not redo and save the reviewed result".into());
                }
            }
            _ => {
                if std::fs::read_to_string(path).map_err(|e| e.to_string())?
                    != fixture(large, RESULT)
                    || editor.document().saved_text.as_ref().map(|s| s.as_str())
                        != Some(fixture(large, RESULT).as_str())
                    || editor.document().dirty()
                    || banner.is_some()
                {
                    return Err("Wrong final file or stale warning".into());
                }
                self.review_step = u8::MAX;
                eprintln!(
                    "PASS {} conflict navigation, per-section resolution, undo, apply to tab only, undo, redo and explicit save",
                    self.state
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}

// Native insertion may join a previous typing action at the same offset.
fn adjacent_typing() -> Result<(), String> {
    let buffer = crate::buffer::Buffer::new("a", true);
    buffer.replace(1..1, "\n");
    let result = "a\n東京\n";
    let patch = crate::merge::Changes::prepare(buffer.text(), result.into(), result)?;
    patch.apply(&buffer, 2);
    if buffer.text() != result
        || buffer.undo(false).is_none()
        || buffer.text() != "a\n"
        || buffer.undo(false).is_none()
        || buffer.text() != "a"
    {
        return Err("Undo merged the preceding keystroke with Apply".into());
    }
    let buffer = crate::buffer::Buffer::new("one\nfoo\n", true);
    buffer.replace(4..7, "");
    let patch = crate::merge::Changes::prepare(buffer.text(), "\n".into(), "")?;
    patch.apply(&buffer, 4);
    if buffer.text() != "\n"
        || buffer.undo(false).is_none()
        || buffer.text() != "one\n\n"
        || buffer.undo(false).is_none()
        || buffer.text() != "one\nfoo\n"
    {
        return Err("Undo merged the preceding deletion with Apply".into());
    }
    for (initial, after, result) in [
        ("a\n尾", "a\n", "a\n東京\n"),
        ("a\nb\n尾", "a\nb\n", "a\n"),
        ("尾", "", "東京\n"),
    ] {
        let buffer = crate::buffer::Buffer::new(initial, true);
        buffer.replace(after.len() as i32..buffer.len(), "");
        let patch = crate::merge::Changes::prepare(buffer.text(), result.into(), result)?;
        patch.apply(&buffer, after.len() as i32);
        for (redo, expected) in [
            (false, after),
            (false, initial),
            (true, after),
            (true, result),
            (false, after),
        ] {
            if buffer.undo(redo).is_none() || buffer.text() != expected {
                return Err(format!(
                    "EOF deletion and review, redo={redo}, expected {expected:?}, got {:?}",
                    buffer.text()
                ));
            }
        }
    }
    // Park two successive commands, unwind past both, then type on
    // the old branch. Discarded redo entries must not survive the fork.
    let buffer = crate::buffer::Buffer::new("a", true);
    buffer.replace(1..1, "\n");
    for result in ["a\nb\n", "a\nb\nc\n"] {
        let patch = crate::merge::Changes::prepare(buffer.text(), result.into(), result)?;
        patch.apply(&buffer, buffer.len());
    }
    for (redo, expected) in [
        (false, "a\nb\n"),
        (false, "a\n"),
        (false, "a"),
        (true, "a\n"),
        (true, "a\nb\n"),
        (true, "a\nb\nc\n"),
        (false, "a\nb\n"),
        (false, "a\n"),
    ] {
        if buffer.undo(redo).is_none() || buffer.text() != expected {
            return Err(format!(
                "Consecutive review, redo={redo}, expected {expected:?}, got {:?}",
                buffer.text()
            ));
        }
    }
    buffer.replace(2..2, "新");
    if buffer.undo(true).is_some()
        || buffer.text() != "a\n新"
        || buffer.undo(false).is_none()
        || buffer.text() != "a"
    {
        return Err("Typing after Undo retained a discarded review".into());
    }
    eprintln!("PASS adjacent typing stayed separate from Apply");
    eprintln!("PASS deletion at EOF, empty tab, consecutive reviews and discarded redo");
    Ok(())
}
