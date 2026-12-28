//! Startup fixtures use the actual profile reader and a noninteractive AppKit
//! client. Create every fixture from scratch, before starting the timer.
use super::{Editor, Instant, Run, native};
use crate::files::{self, Encoding, Format, LineEnding};
use fltk::prelude::*;
use std::{fs, io};

const TABS: usize = 12;
const LINES: usize = 8192;
const DRAFT: &str = "Plan\nReview 東京 and दिल्ली\n";
const START: usize = 5;
const DRAFT_ROW: &str = "Review 東京 · हिन्दी\tpriority=\"high\" \\path 📝\n";

fn record(index: usize) -> String {
    let mut s = format!("event {index:02}  status=ok  दिल्ली 東京  ");
    s.push_str(&".".repeat(126 - s.len()));
    s
}

impl Run {
    fn sample_file(&self, index: usize) -> (String, Encoding) {
        if self.state != "startup-codecs" {
            return (record(index), Encoding::Utf8);
        }
        let (tail, encoding) = match index % 6 {
            0 => ("दिल्ली 東京 🚀", Encoding::Utf16Le),
            1 => ("مرحبا 東京 🦋", Encoding::Utf16Be),
            2 => ("façade été \u{85}", Encoding::Latin1),
            3 => ("東京 配送完了", Encoding::ShiftJis),
            4 => ("€12.99 “café”", Encoding::Windows1252),
            _ => ("गुजरात 東京", Encoding::Utf8Bom),
        };
        let mut row = format!("event {index:02}  status=ok  {tail}  ");
        row.push_str(&".".repeat(126 - row.len()));
        (row, encoding)
    }

    fn restored_lines(&self) -> usize {
        match self.state.as_str() {
            "startup-collection" => LINES * 8,
            "startup-midsize" => LINES * 3,
            "startup-crowded" => LINES / 4,
            _ => LINES,
        }
    }

    fn draft_size(&self) -> Option<usize> {
        match self.state.as_str() {
            "startup-draft" => Some(24),
            "startup-large" => Some(64),
            _ => None,
        }
    }

    pub(crate) fn prepare_startup(&self, started: Instant) -> io::Result<Instant> {
        if matches!(
            self.state.as_str(),
            "startup-secondary" | "startup-inherited"
        ) {
            // The launcher supplies disposable settings before starting the timer.
            // Install them only after from_args has verified profile isolation.
            let profile = self.root.join("state");
            fs::create_dir(&profile)?;
            for name in ["session.json", "window.json"] {
                fs::rename(self.root.join(name), profile.join(name))?;
            }
            return Ok(started);
        }
        if !matches!(
            self.state.as_str(),
            "startup-restored"
                | "startup-collection"
                | "startup-midsize"
                | "startup-crowded"
                | "startup-pages"
                | "startup-codecs"
                | "startup-draft"
                | "startup-large"
                | "startup-alongside"
                | "startup-switch"
                | "startup-reopen"
                | "startup-font"
                | "startup-ligatures"
        ) {
            return Ok(started);
        }
        // from_args requires a nonexistent, disposable profile. create_dir
        // fails rather than reusing anything created since that check.
        let dir = self.root.join("state");
        fs::create_dir(&dir)?;
        if self.second_tab() {
            let mut tabs = vec![
                serde_json::json!({"name":"Recovered.txt","text":DRAFT,"cursor":START,"bookmarks":[2], "format":{"encoding":"Utf8","line_ending":"Lf","mixed":false}}),
            ];
            if self.state == "startup-switch" {
                tabs.push(serde_json::json!({"name":"-first note.txt","path":self.launch_path(),"text":DRAFT,
                    "cursor":START,"bookmarks":[2],"format":{"encoding":"Utf8","line_ending":"Lf","mixed":false}}));
            }
            fs::write(
                dir.join("session.json"),
                serde_json::to_vec(&serde_json::json!({
                    "tabs":tabs, "active":0, "editor_size":16
                }))?,
            )?;
            return Ok(Instant::now());
        }
        if self.reopens_draft() {
            fs::write(
                dir.join("session.json"),
                serde_json::to_vec(&serde_json::json!({
                    "tabs":[{"name":"-first note.txt", "path": self.launch_path(), "text": DRAFT,
                             "cursor":START, "bookmarks":[2],
                             "format":{"encoding":"Utf8","line_ending":"Lf","mixed":false}}],
                    "active":0, "editor_size":16,
                    "editor_font":(self.state == "startup-font").then_some("Monaco"),
                    "ligatures":self.state == "startup-ligatures"
                }))?,
            )?;
            return Ok(Instant::now());
        }
        if self.draft_size().is_some()
            || matches!(
                self.state.as_str(),
                "startup-pages" | "startup-midsize" | "startup-crowded"
            )
        {
            // The parent created this fixture outside the timed process. Only
            // the newly created empty profile can receive the link.
            let file = self.root.join("fixture.json");
            if !file.symlink_metadata()?.is_file() {
                return Err(io::Error::other("Expected a regular draft fixture"));
            }
            fs::hard_link(file, dir.join("session.json"))?;
            let cache = self.root.join("fixture-window.json");
            if cache.symlink_metadata().is_ok_and(|entry| entry.is_file()) {
                fs::hard_link(cache, dir.join("window.json"))?;
            }
            return Ok(started);
        }
        let docs = dir.join("docs");
        fs::create_dir(&docs)?;
        let mut tabs = Vec::new();
        for index in 0..TABS {
            let name = format!("events-{index:02}.log");
            let path = docs.join(&name);
            let (row, encoding) = self.sample_file(index);
            let format = Format {
                encoding,
                line_ending: LineEnding::CrLf,
                utf16_no_bom: index >= TABS / 2
                    && matches!(encoding, Encoding::Utf16Le | Encoding::Utf16Be),
                ..Format::default()
            };
            if self.state == "startup-codecs" {
                let source = format!("{row}\n").repeat(self.restored_lines());
                fs::write(&path, files::encode(&source, format)?)?;
            } else {
                fs::write(&path, format!("{row}\r\n").repeat(self.restored_lines()))?;
            }
            tabs.push(serde_json::json!({
                "path": path, "name": name, "cursor": 127, "bookmarks":[2, 4],
                "format": format,
                "pinned":index == 0, "read_only":index == 1
            }));
        }
        tabs.insert(
            3,
            serde_json::json!({
                "name":"Notes.txt", "text":DRAFT, "cursor":START,
                "format": {"encoding":"Utf8","line_ending":"Lf","mixed":false}
            }),
        );
        fs::write(
            dir.join("session.json"),
            serde_json::to_vec(&serde_json::json!({
                "tabs":tabs, "active":3, "editor_size":16
            }))?,
        )?;
        Ok(Instant::now())
    }

    fn restored_layout(&self) -> (usize, usize) {
        if self.state == "startup-crowded" {
            (crate::session::MAX_TABS - 1, crate::session::MAX_TABS - 1)
        } else {
            (TABS, 3)
        }
    }

    fn verify_recovered_draft(&self, editor: &Editor) -> Result<(), String> {
        let (tabs, active) = self.restored_layout();
        if editor.documents.len() != tabs + 1
            || editor.documents.iter().filter(|d| d.path.is_some()).count() != tabs
            || editor.document().path.is_some()
            || !editor.document().dirty()
            || editor.active != active
            || editor.editor_size != 16
            || editor.document().buffer.text()
                != format!("{}AirEdit{}", &DRAFT[..START], &DRAFT[START..])
        {
            return Err("The first edit failed to preserve the recovered draft or settings".into());
        }
        Ok(())
    }

    fn verify_pages(&self, editor: &Editor) -> Result<(), String> {
        use crate::large::PAGE_BYTES;
        self.verify_recovered_draft(editor)?;
        for (i, doc) in editor
            .documents
            .iter()
            .filter(|d| d.path.is_some())
            .enumerate()
        {
            let index = 173 + i as u64;
            let start = index * PAGE_BYTES;
            let page = doc.large.as_ref().ok_or("Missing saved log page")?;
            let row = format!("node-{i:02} 東京\n");
            let name = format!("sensor-{i:02}.log");
            if doc.name != name
                || doc.path.as_ref() != Some(&self.root.join(name))
                || page.index != index
                || page.start != start
                || page.end != start + PAGE_BYTES
                || doc.buffer.text() != row.repeat(PAGE_BYTES as usize / 16)
                || doc.cursor != 15
                || doc.format.line_ending != LineEnding::CrLf
                || doc.dirty()
                || doc.pinned != (i == 0)
                || doc.read_only != (i == 1)
                || page.position(start + 16) != 15
                || page.disk_offset(15) != start + 16
                || page.disk_offset(doc.buffer.len()) != page.end
            {
                return Err(format!("Incorrect restored page or cursor for sensor {i}"));
            }
        }
        eprintln!("PASS 12 saved log pages, CRLF offsets, tab order, draft and first edit");
        Ok(())
    }

    fn verify_recovered(&self, editor: &Editor) -> Result<(), String> {
        self.verify_recovered_draft(editor)?;
        for (index, doc) in editor
            .documents
            .iter()
            .filter(|doc| doc.path.is_some())
            .enumerate()
        {
            let (line, encoding) = self.sample_file(index);
            if doc.format.encoding != encoding || doc.format.mixed {
                return Err(format!("File {index} changed encoding or line endings"));
            }
            if self.state == "startup-codecs" {
                let disk = fs::read(doc.path.as_ref().ok_or("No source path")?)
                    .map_err(|e| e.to_string())?;
                if files::encode(&doc.buffer.text(), doc.format)
                    .map_err(|e| e.to_string())?
                    .as_ref()
                    != disk
                {
                    return Err(format!("File {index} did not round trip"));
                }
            }
            if doc.name != format!("events-{index:02}.log")
                || doc.buffer.text() != format!("{line}\n").repeat(self.restored_lines())
                || doc.cursor != 127
                || doc.dirty()
                || doc.format.line_ending != crate::files::LineEnding::CrLf
                || doc.buffer.bookmarks() != [2, 4]
                || doc.read_only != (index == 1)
                || doc.pinned != (index == 0)
            {
                return Err(format!(
                    "Unexpected file contents or attributes in restored file {index}"
                ));
            }
        }
        if self.state == "startup-codecs" {
            eprintln!(
                "PASS mixed encodings, all 12 files round-trip byte for byte, draft retained the first edit"
            );
            return Ok(());
        }
        if self.state == "startup-crowded" {
            eprintln!("PASS restored 127 CRLF files and edited the last draft");
            return Ok(());
        }
        eprintln!(
            "PASS restored 12 CRLF files and one unsaved draft, active caret, tab order, bookmarks and settings ({} MiB on disk)",
            (TABS * self.restored_lines() * 128) >> 20
        );
        Ok(())
    }

    fn second_tab(&self) -> bool {
        matches!(self.state.as_str(), "startup-switch" | "startup-alongside")
    }

    pub(super) fn late_finder_pair(&self) -> bool {
        self.state == "startup-pair" && std::env::var("AIREDIT_QA_FINDER").as_deref() == Ok("1")
    }

    // Capture when the main loop first yields to the toolkit. Capturing
    // only once the path check succeeds misses an earlier flash.
    pub(crate) fn first_yield(&self, editor: &Editor) -> Result<(), String> {
        if matches!(self.state.as_str(), "startup-folder" | "startup-mixed")
            && editor.launch_paths_ready()
        {
            if !editor.ui.qa_project_fully_open() {
                return Err("Files was requested but the editor painted at full width".into());
            }
            editor.ui.qa_check_sidebar()?;
            eprintln!("PASS Files and editor aligned on first yield");
        }
        if self.late_finder_pair() {
            let app = objc2_app_kit::NSApplication::sharedApplication(
                objc2::MainThreadMarker::new().expect("main thread"),
            );
            native::deliver_files(
                &app,
                &[
                    self.root.join("-first note.txt"),
                    self.root.join("last.txt"),
                ],
            );
            crate::startup_mark("AppKit after first draw");
            return Ok(());
        }
        if !self.second_tab()
            && !matches!(
                self.state.as_str(),
                "startup-medium" | "startup-many" | "startup-burst"
            )
        {
            return Ok(());
        }
        let doc = editor.document();
        let chosen = doc.path.as_ref() == self.launch_path().as_ref()
            && doc.buffer.attached_to(&editor.ui.editor)
            && doc.dirty() == (self.state == "startup-switch");
        eprintln!(
            "First yield requested={} active={} size={}",
            chosen,
            doc.name,
            doc.buffer.len()
        );
        crate::startup_mark("first yield");
        let frame = native::render(&editor.ui.window)?;
        crate::startup_mark("first yield image");
        native::save_bitmap(&frame, &self.root.join("first.png"))?;
        if self.state == "startup-burst" {
            let count = editor.documents.len();
            if !(1..=8).contains(&count) || doc.name != format!("part-{:02}.txt", count - 1) {
                return Err("First draw skipped the batch limit or showed a placeholder".into());
            }
            eprintln!("First yield batch tabs={count}");
            return Ok(());
        }
        if editor.ui.check_strip()? {
            return Err("First draw is animating from an unseen tab".into());
        }
        Ok(())
    }

    fn reopens_draft(&self) -> bool {
        matches!(
            self.state.as_str(),
            "startup-reopen" | "startup-font" | "startup-ligatures"
        )
    }

    pub(super) fn launch_path(&self) -> Option<std::path::PathBuf> {
        let name = match self.state.as_str() {
            "startup-alongside" | "startup-switch" | "startup-medium" | "startup-file"
            | "startup-typing" | "startup-close" | "startup-select" => "-first note.txt",
            _ if self.reopens_draft() => "-first note.txt",
            "startup-folder" => "Workspace",
            "startup-mixed" => "Workspace/-first note.txt",
            "startup-many" | "startup-burst" | "startup-wait" => "last.txt",
            "startup-log" => "fixture.log",
            _ => return None,
        };
        Some(self.root.join(name))
    }

    pub(super) fn path_check(&self) -> bool {
        matches!(self.state.as_str(), "startup-async" | "startup-pair")
            || (!self.is_log_probe() && self.launch_path().is_some())
    }

    pub(super) fn check_path(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let mut target = match self.state.as_str() {
            "startup-async" => self.root.join("-first note.txt"),
            "startup-pair" => self.root.join("last.txt"),
            _ => self.launch_path().ok_or("Missing CLI path")?,
        };
        if matches!(self.state.as_str(), "startup-close" | "startup-select") {
            return self.during_open(editor, &target);
        }
        let doc = editor.document();
        if matches!(self.state.as_str(), "startup-typing" | "startup-async") {
            if editor.documents.len() < 2 {
                return Ok(false);
            }
            if !self.issued {
                self.issued = true;
                // Inactive windows cannot receive physical keys. Use the same
                // native editor widget as the first half of the typing probe.
                editor.ui.editor.insert("x");
                editor.update();
                return Ok(false);
            }
            let file = &editor.documents[1];
            if doc.buffer.text() == "Notes before the file arrived" && !file.dirty() {
                return Ok(false);
            }
            if editor.active != 0
                || !doc.buffer.attached_to(&editor.ui.editor)
                || doc.buffer.text() != "Notes before the file arrivedx"
                || !doc.dirty()
                || file.path.as_ref() != Some(&target)
                || file.dirty()
                || file.buffer.text() != "Disk version\nNext line\n"
            {
                return Err(format!(
                    "Late file redirected input, active={} file dirty={}",
                    doc.name,
                    file.dirty()
                ));
            }
            if editor.ui.check_strip()? {
                return Ok(false);
            }
            native::capture(&editor.ui.window, &self.capture)?;
            eprintln!(
                "PASS {} next widget insertion reached the original draft, incoming file unmodified",
                self.state
            );
            return Ok(true);
        }
        if self.state == "startup-folder" {
            if !self.issued {
                if editor.index_loading || editor.root.as_ref() != Some(&target) {
                    return Ok(false);
                }
                // The host window is intentionally hidden. Check its children,
                // then route Return through the normal Quick Open handler.
                if !editor.ui.project_open()
                    || !crate::ui::visible_in_window(&editor.ui.palette_input, &editor.ui.window)
                    || editor.index.files.len() != 1
                    || !doc.is_placeholder()
                {
                    return Err("Expected the workspace and its Quick Open field".into());
                }
                editor.pick_palette(usize::MAX);
                self.issued = true;
                return Ok(false);
            }
            target.push("-first note.txt");
        }
        if doc.path.as_ref() != Some(&target) || !editor.pending.is_empty() {
            return Ok(false);
        }
        if editor.ui.check_strip()? {
            return Ok(false);
        }
        if matches!(self.state.as_str(), "startup-folder" | "startup-mixed") {
            if editor.index_loading || !editor.ui.qa_project_fully_open() {
                return Ok(false);
            }
            editor.ui.qa_check_sidebar()?;
            editor.ui.qa_project_row(&target)?;
        }
        if self.state == "startup-mixed"
            && (editor.root.as_deref() != target.parent()
                || !editor.ui.project_open()
                || editor.index.files.len() != 1
                || crate::ui::visible_in_window(&editor.ui.palette_input, &editor.ui.window))
        {
            return Err(
                "Opening a workspace and file must reveal the file without a chooser".into(),
            );
        }
        if self.state == "startup-wait" {
            if !editor.exit_on_last_close
                || editor.documents.len() != 2
                || editor.active != 1
                || editor.documents.iter().any(|d| d.dirty())
            {
                return Err("Expected a separate wait window with two files".into());
            }
            editor.close(1);
            if !editor.ui.window.shown() || editor.document().name != "-first note.txt" {
                return Err("Wait ended early or focused the wrong file".into());
            }
            native::capture(&editor.ui.window, &self.capture)?;
            editor.close(0);
            if editor.ui.window.shown() {
                return Err("Wait window remained after last close".into());
            }
            eprintln!("PASS startup-wait closed only after both files");
            return Ok(true);
        }
        if matches!(
            self.state.as_str(),
            "startup-many" | "startup-burst" | "startup-pair"
        ) {
            let mut expected = if self.state == "startup-pair" {
                vec!["-first note.txt".to_string()]
            } else if self.state == "startup-many" {
                vec!["-first note.txt".to_string(), "東京.txt".to_string()]
            } else {
                (0..24).map(|n| format!("part-{n:02}.txt")).collect()
            };
            expected.push("last.txt".to_string());
            if editor.documents.len() != expected.len()
                || !doc.buffer.attached_to(&editor.ui.editor)
                || editor.documents.iter().zip(&expected).any(|(tab, name)| {
                    tab.name != *name
                        || tab.dirty()
                        || tab.buffer.text()
                            != if name == "-first note.txt" {
                                "Disk version\nNext line\n"
                            } else {
                                name.as_str()
                            }
                })
            {
                return Err("CLI lost tab order, content, alias suppression or focus".into());
            }
            native::capture(&editor.ui.window, &self.capture)?;
            eprintln!(
                "PASS {} opened {} clean tabs in argument order",
                self.state,
                expected.len()
            );
            return Ok(true);
        }
        let recovered = self.reopens_draft() || self.state == "startup-switch";
        if self.second_tab() {
            let first = &editor.documents[0];
            if first.buffer.text() != DRAFT
                || !first.dirty()
                || first.path.is_some()
                || first.cursor != START as i32
                || first.buffer.bookmarks() != [2]
                || editor.active != 1
            {
                return Err("Launch discarded an unrelated recovery tab or its position".into());
            }
            eprintln!("PASS retained other draft, bookmarks and caret");
        }
        if self.state == "startup-medium" {
            let row = "0123456789abcdef".repeat(8) + "\n";
            if doc.dirty()
                || doc.large.is_some()
                || editor.documents.len() != 1
                || !doc.buffer.attached_to(&editor.ui.editor)
                || doc.buffer.text() != row.repeat(240_000)
            {
                return Err("Incomplete or modified medium file".into());
            }
            native::capture(&editor.ui.window, &self.capture)?;
            eprintln!("PASS {}", self.state);
            return Ok(true);
        }
        if recovered {
            let face = fltk::app::get_font(fltk::enums::Font::Courier);
            let custom = (self.state == "startup-font").then_some("Monaco");
            let ligatures = self.state == "startup-ligatures";
            let expected = custom.unwrap_or_else(|| crate::fonts::bundled_name(ligatures));
            if editor.editor_font.as_deref() != custom
                || editor.preferences.ligatures.get() != ligatures
                || !face.starts_with(expected)
                || editor.editor_size != 16
            {
                return Err(format!(
                    "Wrong face at startup. Expected {expected}, got {face}"
                ));
            }
            eprintln!("PASS restored font {face} at 16 pt");
        }
        let disk = "Disk version\nNext line\n";
        if !doc.buffer.attached_to(&editor.ui.editor)
            || doc.buffer.text() != if recovered { DRAFT } else { disk }
            || doc.dirty() != recovered
            || editor.documents.len() != 1 + usize::from(self.second_tab())
            || (recovered
                && (doc.buffer.bookmarks() != [2]
                    || editor.ui.editor.insert_position() != START as i32))
        {
            return Err("CLI open lost the first edit, recovered draft or active document".into());
        }
        native::capture(&editor.ui.window, &self.capture)?;
        eprintln!("PASS {}", self.state);
        Ok(true)
    }

    fn during_open(
        &mut self,
        editor: &mut Editor,
        first: &std::path::Path,
    ) -> Result<bool, String> {
        let closing = self.state == "startup-close";
        let next = self.root.join("last.txt");
        if !self.issued {
            if editor.document().path.as_deref() != Some(first) {
                return Ok(false);
            }
            editor.open(next);
            // Make the change before the main loop can process the reader's reply.
            if closing {
                editor.close(0);
                if !editor.ui.window.shown() {
                    return Err("Wait ended during a pending read".into());
                }
            } else {
                editor.select(0..4);
            }
            self.issued = true;
            return Ok(false);
        }
        if !editor.pending.is_empty() || editor.ui.check_strip()? {
            return Ok(false);
        }
        if editor.documents.len() != if closing { 1 } else { 2 }
            || editor.documents.last().and_then(|d| d.path.as_ref()) != Some(&next)
            || editor.documents.iter().any(|d| d.dirty())
            || !editor.document().buffer.attached_to(&editor.ui.editor)
            || (!closing
                && (editor.document().path.as_deref() != Some(first)
                    || editor.selection() != Some(0..4)))
        {
            return Err(format!(
                "Unexpected tab or selection after {} ({} tabs, active {})",
                self.state,
                editor.documents.len(),
                editor.document().name
            ));
        }
        native::capture(&editor.ui.window, &self.capture)?;
        if closing {
            editor.close(0);
            if editor.ui.window.shown() {
                return Err("Wait did not finish".into());
            }
        }
        eprintln!("PASS {}", self.state);
        Ok(true)
    }

    pub(crate) fn is_log_probe(&self) -> bool {
        self.state == "startup-log"
    }

    /// Only the CLI log probe waits for the background file reader. A
    /// successful flush of an empty placeholder isn't a rendered log.
    pub(crate) fn check_log_page(&self, editor: &Editor) -> Result<(), String> {
        use std::io::Read;
        let doc = editor.document();
        let path = self.root.join("fixture.log");
        let page = doc.large.as_ref().ok_or("No log page")?;
        if !native::background()
            || editor.storage.is_none()
            || !doc.buffer.attached_to(&editor.ui.editor)
            || doc.path.as_ref() != Some(&path)
            || doc.dirty()
            || page.index != 0
            || page.start != 0
            || !(crate::large::PAGE_BYTES..=crate::large::PAGE_BYTES + 80).contains(&page.end)
            || doc.stamp.as_ref().map(|stamp| stamp.len()) != Some(1_000_000_000)
        {
            return Err("Expected a mounted first page of the 1 GB log".into());
        }
        native::log_peak_rss("ready");
        let frame = native::render(&editor.ui.window)?;
        crate::startup_mark("page bitmap");
        let mut source = String::new();
        fs::File::open(path)
            .and_then(|file| file.take(page.end).read_to_string(&mut source))
            .map_err(|e| e.to_string())?;
        if doc.buffer.text() != source
            || !source.starts_with("2026-01-01 10:00:00 INFO Request completed")
        {
            return Err("The log preview differs from its source".into());
        }
        native::save_bitmap(&frame, &self.capture)?;
        eprintln!("PASS first page of 1 GB log");
        Ok(())
    }

    // No screenshot allocations. Measure idle separately from startup and
    // from a real event-loop sequence of edit, scroll and resize operations.
    pub(super) fn sample_blank_window(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use super::window_flow::{SIZES, resize};
        let window = &editor.ui.window;
        native::check_inactive(native::native(window)?)?;
        let step = self.review_step;
        if !window.visible_r() || (step <= 6 && !editor.document().is_placeholder()) {
            return Err(format!("Unexpected client at step {step}"));
        }
        let sample = |stage: &str| native::sample_window(stage, self.started.elapsed());
        let contents = || "Review the local draft before saving.\n".repeat(500);
        match step {
            0 => sample("show"),
            1..=5 => {
                sample(&format!("idle {step}"));
                if step == 5 {
                    eprintln!(
                        "PASS blank client {} x {}, no capture",
                        window.w(),
                        window.h()
                    );
                }
            }
            6 => {
                editor.ui.editor.insert(&contents());
                editor.ui.editor.set_insert_position(0);
                editor.ui.editor.show_insert_position();
            }
            7..=70 => {
                if step == 7 {
                    sample("draft");
                }
                editor.ui.editor.insert("a");
            }
            71..=134 => {
                if step == 71 {
                    sample("typed");
                }
                if step == 103 && editor.ui.editor.get_absolute_top_line_number() <= 1 {
                    return Err("Scroll did not advance".into());
                }
                let delta = if step < 103 { 1 } else { -1 };
                if !crate::motion::Wheel::default().scroll(&editor.ui.editor, delta) {
                    return Err(format!("Missed wheel at step {step}"));
                }
            }
            135..=141 => {
                if step == 135 {
                    sample("scrolled");
                    if editor.ui.editor.get_absolute_top_line_number() != 1 {
                        return Err("Scroll did not reverse".into());
                    }
                } else {
                    let i = usize::from(step - 136);
                    if (window.w(), window.h()) != SIZES[i % SIZES.len()] || editor.ui.resized() {
                        return Err(format!("Incorrect client layout after resize {i}"));
                    }
                    sample(&format!("resize {}", i + 1));
                }
                if step < 141 {
                    resize(window, None, usize::from(step - 135) % SIZES.len());
                }
            }
            _ => {
                sample(&format!("settled {}", step - 141));
                if step == 145 {
                    if editor.document().buffer.text() != "a".repeat(64) + &contents()
                        || !editor.document().dirty()
                        || editor.ui.editor.insert_position() != 64
                    {
                        return Err("Edited text or caret changed after resizing".into());
                    }
                    eprintln!("PASS 64 edits, 64 scrolls and six resizes without readback");
                    return Ok(true);
                }
            }
        }
        self.review_step += 1;
        Ok(false)
    }

    pub(crate) fn startup_probe(&self, editor: &mut Editor) -> Result<bool, String> {
        if !matches!(
            self.state.as_str(),
            "startup-blank"
                | "startup-secondary"
                | "startup-inherited"
                | "startup-footprint"
                | "startup-restored"
                | "startup-collection"
                | "startup-midsize"
                | "startup-crowded"
                | "startup-pages"
                | "startup-codecs"
                | "startup-draft"
                | "startup-large"
        ) {
            return Ok(false);
        }
        let independent = matches!(
            self.state.as_str(),
            "startup-secondary" | "startup-inherited"
        );
        let restore =
            !independent && !matches!(self.state.as_str(), "startup-blank" | "startup-footprint");
        if !native::background()
            || editor.storage.is_none() != independent
            || !editor.document().buffer.attached_to(&editor.ui.editor)
            || if restore {
                !editor.document().dirty() || editor.ui.editor.insert_position() != START as i32
            } else {
                !editor.document().is_placeholder()
            }
        {
            return Err("Expected the isolated editor and its original insertion point".into());
        }
        if self.state == "startup-restored" {
            let caption = editor.ui.window.label();
            let notice = editor.ui.qa_notice();
            if caption != "• Notes.txt - AirEdit" || notice != "Draft recovered · Unsaved" {
                return Err(format!("Recovery caption {caption:?}, notice {notice:?}"));
            }
            eprintln!("PASS caption and recovered draft notice before first edit");
        }
        crate::startup_mark("editable buffer");
        native::log_peak_rss("ready");
        if self.state == "startup-footprint" {
            if editor.syntax_timer || editor.syntax_worker || editor.syntax_again {
                return Err("Empty startup client queued syntax work".into());
            }
            self.schedule_tick(editor);
            return Ok(false);
        }
        let frame = native::render(&editor.ui.window)?;
        crate::startup_mark("client bitmap");
        if self.state == "startup-crowded" {
            editor.ui.check_strip()?;
            editor.ui.qa_tab_caption("Notes.txt")?;
            if editor.ui.qa_tab_button(editor.active).is_none() {
                return Err("Active draft is absent from the first frame".into());
            }
            eprintln!("PASS visible last draft and close target");
        }
        editor.ui.editor.insert("AirEdit");
        editor.update();
        crate::startup_mark("first edit");
        let edited = native::render(&editor.ui.window)?;
        crate::startup_mark("edited bitmap");
        // Keep the post-draw sample separate from readiness. The two bitmap
        // images are still alive here, before serializing either one.
        native::log_peak_rss("edited");
        if frame.pixelsWide() == 0 || !editor.document().dirty() {
            return Err("Editor did not accept the first edit".into());
        }
        if independent {
            use crate::session::Profile;
            let inherited = self.state == "startup-inherited";
            let (size, profile) = if inherited {
                (17, Profile::Sublime)
            } else {
                (16, Profile::Notepad)
            };
            let expected = crate::fonts::bundled_name(inherited);
            let face = fltk::app::get_font(fltk::enums::Font::Courier);
            if editor.documents.len() != 1
                || !editor.recent_files.is_empty()
                || editor.scratch_path.is_some()
                || editor.ui.profile.get() != profile
                || editor.preferences.ligatures.get() != inherited
                || editor.ui.editor.text_size() != size
                || !face.starts_with(expected)
            {
                return Err(format!(
                    "Secondary window did not isolate drafts or load {expected} at {size}. Got {face}"
                ));
            }
            let key = if inherited { "⌘8" } else { "⌘7" };
            if super::Action::NewWindow.hint(profile) != key {
                return Err("New Window shortcut hint differs from the selected profile".into());
            }
            native::check_menu_key("File", "New Window", key)?;
            eprintln!("PASS independent window, shortcut profile and {expected} at {size}");
        }
        if let Some(mib) = self.draft_size() {
            let face = fltk::app::get_font(fltk::enums::Font::Courier);
            let ligatures = editor.preferences.ligatures.get();
            let expected = editor
                .editor_font
                .as_deref()
                .unwrap_or_else(|| crate::fonts::bundled_name(ligatures));
            if !face.starts_with(expected) || editor.editor_size != 16 {
                return Err(format!(
                    "Unexpected recovery face {face}, expected {expected} at 16"
                ));
            }
            eprintln!("PASS draft face {expected}, ligatures {ligatures}");
            let doc = editor.document();
            if doc.buffer.text()
                != format!(
                    "Plan\nAirEdit{}",
                    DRAFT_ROW.repeat((mib << 20) / DRAFT_ROW.len())
                )
                || doc.buffer.bookmarks() != [2, 5]
                || doc.path.is_some()
                || doc.name != "Big draft.txt"
            {
                return Err("Recovered draft lost text, caret, or bookmarks".into());
            }
            let total = doc.buffer.len();
            let row = DRAFT_ROW.len() as i32;
            for action in [super::Action::Undo, super::Action::Redo] {
                let undo = matches!(action, super::Action::Undo);
                editor.action(action);
                let doc = editor.document();
                let len = if undo { total - 7 } else { total };
                let prefix = if undo {
                    "Plan\nReview"
                } else {
                    "Plan\nAirEditReview"
                };
                if !doc.dirty()
                    || doc.buffer.len() != len
                    || doc.buffer.range(0..prefix.len() as i32) != prefix
                    || doc.buffer.range(len - row..len) != DRAFT_ROW
                    || doc.buffer.bookmarks() != [2, 5]
                {
                    return Err("Undo or Redo changed the recovered document".into());
                }
            }
            eprintln!(
                "PASS {mib} MiB draft with escapes, Unicode, bookmarks, first edit, Undo and Redo"
            );
        } else if self.state == "startup-pages" {
            self.verify_pages(editor)?;
        } else if restore {
            self.verify_recovered(editor)?;
        } else if editor.document().buffer.text() != "AirEdit" {
            return Err("First edit did not appear in the blank buffer".into());
        }
        if independent {
            let warning = editor.ui.qa_notice();
            if !warning.to_lowercase().contains("recovery") {
                return Err("No independent window warning on first edit".into());
            }
            editor.action(super::Action::Private);
            if !editor.document().private || editor.ui.qa_notice() != crate::ui::PRIVATE_NOTICE {
                return Err("Private tab did not explain its own recovery policy".into());
            }
            editor.activate(0);
            if editor.ui.qa_notice() != warning || editor.document().buffer.text() != "AirEdit" {
                return Err(
                    "Returning from a private tab lost the recovery warning or first edit".into(),
                );
            }
            editor.ui.notice(crate::updates::CHECKING);
            if editor.ui.qa_notice() != crate::updates::CHECKING {
                return Err("Recovery warning obscured an active message".into());
            }
            editor.ui.clear_checking_notice();
            if editor.ui.qa_notice() != warning {
                return Err("Clearing a temporary notice lost the recovery warning".into());
            }
            eprintln!("PASS recovery warning survives private tab and temporary status");
        }
        // Write both images after the timer, in the disposable profile.
        native::save_bitmap(&frame, &self.root.join("state/initial.png"))?;
        native::save_bitmap(&edited, &self.capture)?;
        eprintln!("PASS startup and initial input");
        if self.save_probe_enabled() {
            editor.set_theme(self.theme);
            self.schedule_tick(editor);
            return Ok(false);
        }
        Ok(true)
    }

    pub(super) fn save_probe_enabled(&self) -> bool {
        matches!(
            self.state.as_str(),
            "startup-codecs" | "startup-midsize" | "startup-crowded"
        ) && std::env::var("AIREDIT_QA_CODEC_SAVES").as_deref() == Ok("1")
    }

    // Exercise tab activation, undo, the save queue and disk reload in
    // disposable fixtures only. Check the exact local target before saving.
    pub(super) fn check_restored_saves(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if !editor.saves.is_empty() || editor.ui.check_strip()? {
            return Ok(false);
        }
        let step = self.review_step as usize;
        let (_, draft) = self.restored_layout();
        let file_index = |step: usize| {
            if self.state == "startup-crowded" {
                [0, 1, 2, 3, 4, 5, 6, 63, 64, 98, 125, 126][step]
            } else {
                step
            }
        };
        let folder = if self.state == "startup-codecs" {
            self.root.join("state/docs")
        } else {
            self.root.clone()
        };
        if step > 0 {
            let i = file_index(step - 1);
            let doc = editor.document();
            let path = folder.join(format!("events-{i:02}.log"));
            let (row, encoding) = self.sample_file(i);
            let disk = files::load(&path, Some(encoding)).map_err(|e| e.to_string())?;
            let mut expected = format!("{row}\n").repeat(self.restored_lines());
            if i != 1 {
                expected.insert_str(127, "reviewed ");
            }
            if doc.dirty()
                || doc.read_only != (i == 1)
                || disk.format != doc.format
                || expected != doc.buffer.text()
                || expected != disk.text.as_str()
                || doc.path.as_ref() != Some(&disk.path)
            {
                return Err(format!("Save or reopening failed for {i}, {encoding:?}"));
            }
            if self.state == "startup-crowded" && step == TABS {
                for number in 122..=126 {
                    editor.ui.qa_tab_caption(&format!("events-{number}.log"))?;
                }
                editor.ui.qa_tab_caption("Notes.txt")?;
                eprintln!("PASS full captions and close targets for the last six tabs");
            }
            let last_capture = if self.state == "startup-codecs" {
                6
            } else {
                file_index(TABS - 1)
            };
            if i == 2 || i == last_capture {
                native::capture(&editor.ui.window, &self.root.join(format!("saved-{i}.png")))?;
            }
            editor
                .ui
                .check_encoding_label(doc.format.encoding_label())?;
        }
        if step == TABS {
            editor.activate(draft);
            self.verify_recovered_draft(editor)?;
            eprintln!("PASS reopened 11 saved files, read-only tab and unsaved draft intact");
            return Ok(true);
        }
        let i = file_index(step);
        let tab = i + usize::from(i >= draft);
        editor.activate(tab);
        let path = folder.join(format!("events-{i:02}.log"));
        if editor.document().path.as_ref() != Some(&path)
            || editor.ui.editor.insert_position() != 127
            || editor.document().read_only != (step == 1)
        {
            return Err(format!(
                "Unexpected active file or insertion point at {step}"
            ));
        }
        if i != 1 {
            editor.ui.editor.insert("reviewed ");
            editor.update();
            if !editor.document().dirty() {
                return Err(format!("Edit did not mark tab {step} dirty"));
            }
            editor.action(super::Action::Undo);
            if editor.document().buffer.range(127..132) != "event" {
                return Err(format!("Undo failed in restored file {i}"));
            }
            editor.action(super::Action::Redo);
            if editor.document().buffer.range(127..141) != "reviewed event" {
                return Err(format!("Redo failed in restored file {i}"));
            }
            editor.save(tab, false);
        }
        self.review_step += 1;
        Ok(false)
    }
}
