use super::*;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod binding_flow;
mod checkpoint_flow;
mod column_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod compact_panes;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod compare_across;
mod compare_copy;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod compare_focus;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod compare_targets;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod compare_viewport;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod create_flow;
mod cursor_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod file_pair;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod find_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod find_visibility;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod format_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod git_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod hex_flow;
mod input_flow;
#[cfg(feature = "desktop-qa")]
mod inspection;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod inspector_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod json_branches;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod json_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod long_find;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod matching;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod modal_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
pub(crate) mod native;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod navigator;
mod page_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod paste_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa", pixel_scroll))]
mod plain_flow;
mod privacy;
mod reload_flow;
mod review_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod row_flow;
mod save_flow;
mod saved_undo;
mod scratch_focus;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod search_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod settings_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod sidebar_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod sparse_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod startup;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod swap_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod tab_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod timeline_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod trackpad_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod typing_flow;
mod viewport_flow;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod wide_panes;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod wide_text;
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod window_flow;
use fltk::image::RgbImage;
use std::{
    io::{self, Write},
    path::Path,
    time::{Duration, Instant},
};

pub(crate) struct Run {
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    timing: Option<native::Typing>,
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    initial_visibility_checked: bool,
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    transfer_bridge: super::accessibility::Bridge,
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    held_reads: Vec<std::sync::mpsc::Sender<()>>,
    scratch: Option<tempfile::TempDir>,
    state: String,
    root: PathBuf,
    capture: PathBuf,
    theme: Theme,
    started: Instant,
    issued: bool,
    compare_pending: bool,
    limit_undone: bool,
    tested_key: bool,
    switched_commit: bool,
    review_step: u8,
    issued_at: Instant,
}

// Opening reveals the first change at row 61 with three context rows.
// Scroll back to row one first. Between changes there is no copy target.
// Stop directly on the modified order going both ways to verify its ordinal.
type ScrollStep = (usize, i32, [i32; 2], Option<usize>);
const COMPARE_SCROLL: [ScrollStep; 9] = [
    (1, -19, [1, 1], None),
    (1, 26, [61, 79], Some(0)),
    (1, 30, [109, 169], None),
    (1, 14, [151, 211], Some(1)),
    (0, 14, [193, 241], Some(2)),
    (0, -14, [151, 211], Some(1)),
    (0, -14, [109, 169], None),
    (1, -30, [61, 79], Some(0)),
    (1, -26, [1, 1], None),
];

fn check_initial_scroll(
    panes: &[fltk::text::TextEditor; 2],
    selected: Option<usize>,
) -> Result<(), String> {
    let tops = panes.each_ref().map(|p| p.get_absolute_top_line_number());
    if tops != [58, 58] || selected != Some(0) {
        return Err(format!(
            "Expected context before row 61, got {tops:?}, change {selected:?}"
        ));
    }
    eprintln!("PASS first change revealed with three context rows at {tops:?}");
    Ok(())
}

impl Run {
    fn open_motion_comparison(editor: &mut Editor, long_tail: bool) {
        let lines = (0..400)
            .map(|i| format!("Order {i}   pending\n"))
            .collect::<Vec<_>>();
        let mut changed = lines.clone();
        if long_tail {
            // The final two changes share a clamped viewport in the
            // original. Only the modified side can scroll between them.
            changed[398] = "Order 398   shipped\n".into();
            changed.splice(
                396..396,
                (0..80).map(|i| format!("Shipment {i} received\n")),
            );
        }
        changed[150] = "Order 150   shipped\n".into();
        changed.drain(180..200);
        changed.splice(
            60..60,
            (0..60).map(|i| format!("Additional shipment {i}\n")),
        );
        editor.open_draft("before.txt".into(), &lines.concat());
        let original = editor.document().id;
        editor.open_draft("after.txt".into(), &changed.concat());
        editor.compare_document(original);
    }

    pub fn from_args(args: &mut Vec<std::ffi::OsString>) -> Option<Self> {
        let [mode, state, theme, root, capture, launch @ ..] = args.as_slice() else {
            return None;
        };
        debug_assert_eq!(mode, "--visual-qa");
        // Only the wait and startup probes need the regular startup
        // path. Other fixtures always start with isolated demo data.
        if state == "native-wait" {
            if !cfg!(all(target_os = "macos", feature = "desktop-qa"))
                || !matches!(launch, [wait, literal, _, _] if wait == "--wait" && literal == "--")
            {
                return None;
            }
        } else if state == "startup-blank"
            || state == "startup-secondary"
            || state == "startup-inherited"
            || state == "startup-footprint"
            || state == "startup-restored"
            || state == "startup-collection"
            || state == "startup-midsize"
            || state == "startup-crowded"
            || state == "startup-pages"
            || state == "startup-codecs"
            || state == "startup-draft"
            || state == "startup-large"
            || state == "startup-log"
            || state == "startup-alongside"
            || state == "startup-switch"
            || state == "startup-medium"
            || state == "startup-file"
            || state == "startup-typing"
            || state == "startup-async"
            || state == "startup-pair"
            || state == "startup-many"
            || state == "startup-burst"
            || state == "startup-wait"
            || state == "startup-close"
            || state == "startup-select"
            || state == "startup-mixed"
            || state == "startup-reopen"
            || state == "startup-font"
            || state == "startup-ligatures"
            || state == "startup-folder"
        {
            // Exercise normal session restore only with an unused disposable profile.
            let profile = PathBuf::from(std::env::var_os("AIREDIT_STATE_DIR")?);
            if !cfg!(all(target_os = "macos", feature = "desktop-qa"))
                || !matches!(launch, [flag] if flag == "--profile-startup")
                || std::env::var("AIREDIT_QA_BACKGROUND").as_deref() != Ok("1")
                || !Path::new(root).is_absolute()
                || profile != Path::new(root).join("state")
                || !Path::new(root).is_dir()
                || profile.try_exists().ok()?
            {
                return None;
            }
        } else if !launch.is_empty() {
            return None;
        }
        let theme = match theme.to_str()? {
            "white" => Theme::White,
            "slate" => Theme::Slate,
            _ => return None,
        };
        let run = Self {
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            timing: None,
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            initial_visibility_checked: false,
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            transfer_bridge: Default::default(),
            scratch: None,
            state: state.to_str()?.into(),
            capture: capture.into(),
            root: root.into(),
            theme,
            started: Instant::now(),
            issued: false,
            compare_pending: false,
            limit_undone: false,
            tested_key: false,
            switched_commit: false,
            review_step: 0,
            issued_at: Instant::now(),
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            held_reads: Vec::new(),
        };
        args.drain(..5);
        if matches!(
            run.state.as_str(),
            "startup-secondary" | "startup-inherited"
        ) {
            args.push("--new-window".into());
            if run.state == "startup-inherited" {
                args.push("--inherit-view".into());
            }
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if let Some(path) = run.launch_path() {
            if matches!(run.state.as_str(), "startup-wait" | "startup-close") {
                args.push("--wait".into());
            }
            args.push("--".into());
            if run.state == "startup-mixed" {
                args.push(run.root.join("Workspace").into_os_string());
            } else if run.state == "startup-wait" {
                args.push(run.root.join("-first note.txt").into_os_string());
            } else if run.state == "startup-many" {
                for name in ["-first note.txt", "alias.txt", "東京.txt"] {
                    args.push(run.root.join(name).into_os_string());
                }
            } else if run.state == "startup-burst" {
                for n in 0..24 {
                    args.push(run.root.join(format!("part-{n:02}.txt")).into_os_string());
                }
            }
            args.push(path.into_os_string());
        }
        Some(run)
    }

    pub fn setup(&mut self, editor: &mut Editor) -> io::Result<()> {
        // Every preview uses a local fixture, including the real worker path.
        editor.updater.request = crate::updates::empty_sample;
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(
            self.state.as_str(),
            "git-pages" | "git-pages-small" | "git-hunks" | "git-file-scope" | "git-page-keys"
        ) {
            if self.state == "git-pages-small" {
                editor.ui.window.set_size(790, 425);
            }
            editor.set_theme(self.theme);
            editor.open_draft(
                "Pricing.java".into(),
                "class Pricing {}
",
            );
            self.schedule_tick(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state.starts_with("record-") || self.state == "window-wide" {
            self.open_wide_text(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "page-find-long" {
            return self.open_long_find(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(
            self.state.as_str(),
            "inspector" | "inspector-narrow" | "inspector-workspace"
        ) {
            return self.open_inspector(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.path_check() {
            if matches!(self.state.as_str(), "startup-async" | "startup-pair")
                && !self.late_finder_pair()
            {
                editor.open(self.root.join("-first note.txt"));
                if self.state == "startup-pair" {
                    editor.open(self.root.join("last.txt"));
                }
            }
            if matches!(self.state.as_str(), "startup-typing" | "startup-async") {
                editor.ui.editor.insert("Notes before the file arrived");
                editor.update();
            }
            self.schedule_tick(editor);
            return Ok(());
        }
        if matches!(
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
                | "startup-log"
        ) {
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(self.state.as_str(), "hex-open" | "hex" | "hex-compact") {
            return self.open_hex(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.is_find_flow() {
            self.setup_find_flow(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(
            self.state.as_str(),
            "json-workflow" | "json-colors" | "json-position"
        ) {
            self.setup_json_workflow(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "indexed-tabs" {
            self.setup_indexed_tabs(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(self.state.as_str(), "pixel-editor" | "pixel-wrap") {
            self.setup_pixel_editor(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "trackpad" {
            self.setup_trackpad(editor);
            return Ok(());
        }
        if self.state == "paste-table" {
            editor.set_theme(self.theme);
            editor.ui.window.set_size(720, 480);
            editor.open_draft("Notes.txt".into(), "");
            self.schedule_tick(editor);
            return Ok(());
        }
        if self.state == "data-lens" {
            editor.set_theme(self.theme);
            editor.open_draft("orders.json".into(), "");
            self.schedule_tick(editor);
            return Ok(());
        }
        if self.state == "quit-session" {
            editor.set_theme(self.theme);
            let dir = self.capture.with_extension("state");
            std::fs::create_dir(&dir)?;
            editor.storage = Some(Storage::open_in(dir)?);
            editor.open_draft("closing.txt".into(), "start");
            self.schedule_tick(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state.starts_with("json-diff-") {
            self.start_branches(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state.starts_with("matching-") {
            self.start_matching(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.is_transfer_test() {
            self.start_transfer_test(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "word-pick" || self.state == "word-pick-large" {
            editor.set_theme(self.theme);
            let code = "package com.airedit.cargo;\n\npublic class ShipmentService {\n    private final ShipmentRepository repository;\n\n    public Shipment findShipment(Long shipmentId) {\n        Shipment shipment = repository.findById(shipmentId);\n        if (shipment == null) {\n            throw new ShipmentNotFoundException(shipmentId);\n        }\n        return shipment;\n    }\n}\n";
            let source = if self.state == "word-pick-large" {
                code.repeat(1500)
            } else {
                code.into()
            };
            editor.open_draft("ShipmentService.java".into(), &source);
            self.schedule_tick(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(self.state.as_str(), "format-keys" | "daily-workflow") {
            editor.set_theme(self.theme);
            self.schedule_tick(editor);
            return Ok(());
        }
        #[cfg(feature = "desktop-qa")]
        if matches!(
            self.state.as_str(),
            "workspace-layout"
                | "data-view"
                | "scope-tree"
                | "file-types"
                | "svg-static"
                | "config-picker"
                | "toolbar-pins"
                | "raster-static"
        ) {
            editor.set_theme(self.theme);
            self.schedule_tick(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(
            self.state.as_str(),
            "compare-wide"
                | "compare-wide-unified"
                | "compare-prices"
                | "compare-prices-unified"
                | "compare-parts"
        ) {
            self.setup_wide_panes(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(self.state.as_str(), "compare-compact" | "split-compact") {
            return self.setup_compact_panes(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(
            self.state.as_str(),
            "compare-swap" | "compare-resize" | "window-panes"
        ) {
            self.start_swap_test(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.viewport_test() {
            self.start_viewport_test(editor);
            return Ok(());
        }
        if self.state == "compare-copy" {
            self.start_compare_copy(editor);
            return Ok(());
        }
        if matches!(
            self.state.as_str(),
            "page-compare" | "page-compare-max" | "reload-flow" | "watch-flow"
        ) {
            return self.setup_refresh(editor);
        }
        if self.state == "save-workflow" {
            return self.setup_saves(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa", pixel_scroll))]
        if self.state == "plain-scroll" {
            self.setup_plain(editor);
            return Ok(());
        }
        if self.state == "saved-undo" {
            return self.setup_saved_undo(editor);
        }
        if self.state == "checkpoint-timing" {
            return self.setup_checkpoint(editor);
        }
        if self.state == "small-json" {
            editor.ui.window.set_size(790, 540);
        }
        if self.state == "update-offline" {
            editor.updater.request = || crate::updates::Outcome::Offline;
        }
        if matches!(
            self.state.as_str(),
            "small-settings"
                | "small-fonts"
                | "small-replace"
                | "merge-compact"
                | "merge-compact-choice"
                | "merge-compact-ready"
                | "merge-compact-stale"
                | "update-offline"
                | "dock-json"
                | "dock-compare"
                | "dock-history"
                | "dock-changes"
        ) {
            editor.ui.window.set_size(790, 425);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(self.state.as_str(), "native-wait" | "native-editing") {
            editor.set_theme(self.theme);
            self.schedule_tick(editor);
            return Ok(());
        }
        if matches!(
            self.state.as_str(),
            "page-boundary"
                | "page-caret"
                | "page-tab"
                | "page-preview"
                | "page-find"
                | "page-find-small"
        ) {
            return self.open_page_fixture(editor);
        }
        if matches!(self.state.as_str(), "full-edit" | "edit-128") {
            let tmp = tempfile::tempdir()?;
            let path = tmp.path().join("full.txt");
            let mut out = std::fs::File::create(&path)?;
            let chunk = "0123456789abcde\n".repeat(65536);
            for _ in 0..if self.state == "edit-128" { 128 } else { 64 } {
                out.write_all(chunk.as_bytes())?;
            }
            self.scratch = Some(tmp);
            editor.open(path);
            self.schedule_tick(editor);
            return Ok(());
        }
        if matches!(
            self.state.as_str(),
            "interaction-plain" | "interaction-ligatures"
        ) {
            if editor.preferences.ligatures.get() != (self.state == "interaction-ligatures") {
                editor.action(Action::ToggleLigatures);
            }
            self.state = "interaction".into();
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(
            self.state.as_str(),
            "native-typing"
                | "native-typing-ligatures"
                | "queued-typing"
                | "queued-typing-ligatures"
        ) {
            if self.state.ends_with("-ligatures") && !editor.preferences.ligatures.get() {
                editor.action(Action::ToggleLigatures);
            }
            self.state = self.state.trim_end_matches("-ligatures").to_owned();
            editor.set_theme(self.theme);
            self.schedule_tick(editor);
            return Ok(());
        }
        if matches!(
            self.state.as_str(),
            "compare-motion"
                | "compare-unified-scroll"
                | "compare-unified-switch"
                | "compare-precise-edge"
        ) {
            editor.set_theme(self.theme);
            if self.state == "compare-precise-edge" {
                editor.ui.window.set_size(940, 520);
            }
            Self::open_motion_comparison(editor, false);
            self.schedule_tick(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "cursor-panes" {
            editor.set_theme(self.theme);
            self.open_cursor_panes(editor)?;
            self.schedule_tick(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "cursor-tabs" {
            editor.set_theme(self.theme);
            column_flow::open_tabbed_draft(editor).map_err(io::Error::other)?;
            self.schedule_tick(editor);
            return Ok(());
        }
        if self.state == "cursor-steps" {
            editor.set_theme(self.theme);
            self.schedule_tick(editor);
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state.starts_with("typing-") {
            if self.state.ends_with("-ligatures") != editor.preferences.ligatures.get() {
                editor.action(Action::ToggleLigatures);
            }
            if matches!(
                self.state.as_str(),
                "typing-cache" | "typing-colors" | "typing-priority"
            ) {
                editor.set_theme(self.theme);
                editor.open_draft("Keep.txt".into(), "");
                self.schedule_tick(editor);
                return Ok(());
            }
            if self.state == "typing-empty" {
                editor.set_theme(self.theme);
                editor.open_draft("First.rs".into(), "fn first() {\n    prepare();\n}\n");
                self.schedule_tick(editor);
                return Ok(());
            }
            if self.state.starts_with("typing-log") || self.state.starts_with("typing-edge") {
                editor.set_theme(self.theme);
                self.schedule_tick(editor);
                return Ok(());
            }
        }
        if self.state == "styled" || self.state.starts_with("typing-code") {
            editor.set_theme(self.theme);
            let row = "    let cost = price + units; // café\n";
            let head = "fn cost() {\n";
            let source = format!("{head}{}}}\nfn finish() {{}}\n", row.repeat(5000));
            editor.open_draft("Pricing.rs".into(), &source);
            editor.move_cursor((head.len() + row.len() * 2500 + 10) as i32);
            self.schedule_tick(editor);
            return Ok(());
        }
        if matches!(self.state.as_str(), "interaction" | "wheel") {
            editor.set_theme(self.theme);
            self.schedule_tick(editor);
            return Ok(());
        }
        if matches!(
            self.state.as_str(),
            "tab-switch"
                | "tab-new"
                | "tab-overflow"
                | "tab-drag"
                | "tab-motion"
                | "json-changes"
                | "json-reveal"
        ) {
            // Keep strip checks independent of any workspace and its index.
            editor.ui.bind_buffer(None);
            editor.documents.clear();
            for (name, text) in [
                ("Application.java", "class Application {}\n"),
                ("index.jsp", "<main>Overview</main>\n"),
                ("query.sql", "SELECT 1;\n"),
                ("processor.py", "def total(rows):\n    return sum(rows)\n"),
                ("main.rs", "fn main() {}\n"),
            ] {
                let id = editor.next_id();
                editor.documents.push(Document::untitled(
                    id,
                    name.into(),
                    text,
                    name == "processor.py",
                ));
            }
            editor.active = 0;
            editor.bind_active();
            editor.set_theme(self.theme);
            self.schedule_tick(editor);
            return Ok(());
        }
        if self.state == "git-direct" {
            editor.set_theme(self.theme);
            editor.open(self.root.join("src/main/java/Application.java"));
            self.schedule_tick(editor);
            return Ok(());
        }
        editor.ui.bind_buffer(None);
        editor.documents.clear();
        editor.root = Some(self.root.clone());
        for name in [
            "src/main/java/Application.java",
            "index.jsp",
            "src/main/resources/query.sql",
            "processor.py",
            "main.rs",
        ] {
            let id = editor.next_id();
            let mut doc = Document::loaded(id, crate::files::load(&self.root.join(name), None)?);
            if name == "processor.py" {
                let end = doc.buffer.len();
                doc.buffer.replace(end..end, "# Track deliveries\n");
                doc.mark_changed();
            }
            editor.documents.push(doc);
        }
        editor.active = 0;
        editor.bind_active();
        editor.set_theme(self.theme);
        editor.start_index();
        self.schedule_tick(editor);
        Ok(())
    }

    // FLTK buffers initialize the display, so run this on the toolkit main thread.
    fn local_repaint_requires_a_single_printable_byte_at_the_caret() {
        let buffer = Buffer::new("éa", true);
        let rev = buffer.revision();
        buffer.replace(2..2, ">");
        assert!(buffer.inserted_byte(rev, 2));
        assert!(!buffer.inserted_byte(rev, 1));
        buffer.replace(2..3, "x");
        assert!(!buffer.inserted_byte(rev + 1, 2));
        for text in ["\n", "\t", "é", "=="] {
            let before = buffer.revision();
            buffer.replace(2..2, text);
            assert!(!buffer.inserted_byte(before, 2));
        }
        buffer.replace(2..2, "b");
        assert!(!buffer.inserted_byte(rev, 2));
    }

    fn setup_panes(editor: &mut Editor) -> (usize, i32) {
        let line =
            "2026-05-20T09:30:01Z  incoming request  /api/orders/1420  status=200  elapsed=16ms\n";
        let rows = 15 * 1024 * 1024 / line.len() + 1;
        let started = Instant::now();
        let input = line.repeat(rows);
        for name in ["left.log", "right.log"] {
            let id = editor.next_id();
            editor
                .documents
                .push(Document::untitled(id, name.into(), &input, false));
        }
        let right = editor.documents.len() - 1;
        editor.activate(right);
        editor.ui.set_split(true);
        editor.open_other(right - 1);
        editor.move_cursor(editor.document().buffer.len());
        editor.update();
        app::flush();
        eprintln!(
            "Two-pane setup: {:.2} ms, ligatures: {}",
            started.elapsed().as_secs_f64() * 1000.,
            editor.preferences.ligatures.get()
        );
        (rows, input.len() as i32)
    }

    // Large-file mode skips styling. Also exercise a parsed document during
    // a burst, before the asynchronous highlighter can deliver another result.
    fn measure_styled(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use fltk::prelude::*;
        if editor.syntax_timer
            || editor.syntax_again
            || editor.syntax_worker
            || editor.syntax_base.is_none()
        {
            return Ok(false);
        }
        let src = &editor.document().buffer;
        if self.issued {
            let parsed = syntax::Highlighter::default().compute(
                editor.document().id,
                editor.document().language(),
                src.text(),
            );
            let base = editor.syntax_base.as_ref().unwrap();
            if editor.styles.text().as_bytes() != editor.rendered_styles
                || base.2 != src.revision()
                || base.3 != parsed
            {
                return Err("Stale style buffer after reparse".into());
            }
            eprintln!("PASS styled typing through reparse");
            return Ok(true);
        }
        let before = editor.rendered_styles.clone();
        let line = src.line_range(editor.cursor_position());
        let prefix = &before[..line.start as usize];
        let suffix = &before[line.end as usize..];
        if [prefix, suffix]
            .iter()
            .any(|part| part.iter().all(|&b| b == syntax::NORMAL))
        {
            return Err("Missing initial token styles".into());
        }
        let mut samples = Vec::new();
        let mut drops = 0;
        for i in 0..45 {
            let t = Instant::now();
            let pos = editor.ui.editor.insert_position();
            editor.document().buffer.replace(pos..pos, "a");
            editor.ui.editor.set_insert_position(pos + 1);
            editor.ui.editor.show_insert_position();
            editor.update();
            app::flush();
            if i >= 5 {
                samples.push(t.elapsed().as_secs_f64() * 1000.);
            }
            let styles = &editor.rendered_styles;
            if !styles.starts_with(prefix)
                || !styles.ends_with(suffix)
                || editor.styles.len() as usize != before.len() + i + 1
            {
                drops += 1;
            }
        }
        samples.sort_by(f64::total_cmp);
        eprintln!(
            "Styled {} bytes: median {:.3} ms, p95 {:.3} ms, {drops}/45 unrelated style changes",
            before.len(),
            samples[20],
            samples[37]
        );
        if drops != 0 {
            return Err("Unrelated lines changed color during typing".into());
        }
        self.issued = true;
        Ok(false)
    }

    // Exercise two actual FLTK panes and the normal editor update path. The demo
    // session owns these buffers. No input file or user session is modified.
    fn measure_interaction(&self, editor: &mut Editor) -> Result<bool, String> {
        use fltk::prelude::*;
        fn report(group: &str, mut times: Vec<f64>) {
            times.sort_by(f64::total_cmp);
            eprintln!(
                "{group}: median {:.3} ms, p95 {:.3} ms",
                times[times.len() / 2],
                times[times.len() * 95 / 100]
            );
        }
        let (rows, bytes) = Self::setup_panes(editor);
        let mut typing = Vec::new();
        let mut scrolling = Vec::new();
        for i in 0..45 {
            let t = Instant::now();
            let pos = editor.document().buffer.len();
            editor.document().buffer.replace(pos..pos, "a");
            editor.ui.editor.set_insert_position(pos + 1);
            editor.ui.editor.show_insert_position();
            editor.update();
            app::flush();
            if i >= 5 {
                typing.push(t.elapsed().as_secs_f64() * 1000.)
            }
        }
        for i in 0..45 {
            let t = Instant::now();
            crate::motion::scroll_to(&mut editor.ui.editor, (rows - i * 4 - 60) as i32, 0);
            editor.update();
            app::flush();
            if i >= 5 {
                scrolling.push(t.elapsed().as_secs_f64() * 1000.)
            }
        }
        if editor.document().buffer.len() != bytes + 45
            || editor.ui.editor.get_absolute_top_line_number() >= rows as i32 - 90
        {
            return Err("Benchmark did not move through both workloads".into());
        }
        report("typing", typing);
        report("scrolling", scrolling);
        let t = Instant::now();
        let _draft = editor.document().snapshot();
        eprintln!("snapshot {:.3} ms", t.elapsed().as_secs_f64() * 1000.);
        Ok(true)
    }

    // Re-arm only after each step, including the initial draft open. A
    // repeating timeout can catch up by queuing two ticks before AppKit
    // gets to dispatch the key posted by the first one.
    pub(crate) fn schedule_tick(&self, editor: &Editor) {
        let sender = editor.sender;
        let delay = if matches!(self.state.as_str(), "typing-colors" | "typing-priority") {
            0.004
        } else if self.state == "startup-footprint" {
            match self.review_step {
                0 => 0.05, // allow the inactive window's initial Show to settle
                7..=135 => 0.016,
                136..=141 => 0.16,
                _ => 1.0,
            }
        } else {
            0.04
        };
        app::add_timeout3(delay, move |_| sender.send(Message::VisualTick));
    }

    // Opt-in frame grabs use the live widget tree. Keep the native bitmap
    // readback and the extra dwell out of performance tests and normal runs.
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    fn motion_frame(&self, window: &mut impl WindowExt, stage: &str) -> Result<(), String> {
        app::flush();
        let suffix = format!("{stage}-{:05}.png", self.started.elapsed().as_millis());
        capture_client(window, &self.capture.with_extension(suffix))
    }

    pub fn tick(&mut self, editor: &mut Editor) -> Result<bool, String> {
        // A prohibited background process can miss the initial toolkit
        // Show. FLTK omits line numbers and focus events for hidden clients.
        // Only correct the initial event, never a subsequent user action.
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if native::background() && !std::mem::replace(&mut self.initial_visibility_checked, true) {
            let window = &editor.ui.window;
            let win = native::native(window)?;
            native::check_inactive(win)?;
            if !window.visible_r() && !win.isMiniaturized() {
                app::handle(fltk::enums::Event::Show, window).map_err(|e| e.to_string())?;
                if !window.visible_r() {
                    return Err("Unable to display the test client".into());
                }
                native::check_inactive(win)?;
            }
        }
        if self.started.elapsed()
            > Duration::from_secs(
                if matches!(
                    self.state.as_str(),
                    "checkpoint-timing"
                        | "startup-footprint"
                        | "merge-large"
                        | "find-volume"
                        | "compare-64"
                        | "compare-records"
                        | "compare-dense"
                        | "compare-dense-unified"
                        | "compare-128"
                        | "page-compare-max"
                        | "full-edit"
                        | "edit-128"
                ) {
                    55
                } else {
                    12
                },
            )
        {
            return Err(format!("Timed out preparing {}", self.state));
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "startup-footprint" {
            return self.sample_blank_window(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "icon-cache" {
            return self.check_icon_lifetime(editor);
        }
        // A branch name or comparison title can arrive after the view
        // opens. Check its live close targets during the spring, then
        // capture the settled title. The tab-motion fixture still samples
        // interrupted transitions and the window suite checks first paints.
        if matches!(
            self.state.as_str(),
            "history"
                | "changes"
                | "history-branch"
                | "history-switch"
                | "history-pages"
                | "compare-prices"
                | "compare-prices-unified"
                | "compare-wide"
                | "compare-wide-unified"
                | "find-compare"
                | "find-unified"
                | "compare-row"
        ) && editor.ui.check_strip()?
        {
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.path_check() {
            return self.check_path(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.save_probe_enabled() {
            return self.check_restored_saves(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(self.state.as_str(), "hex-open" | "hex" | "hex-compact") {
            return self.hex_step(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.is_find_flow() {
            return self.find_flow(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "json-position" {
            return self.json_position(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "json-colors" {
            return self.json_colors(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "json-workflow" {
            return self.json_workflow(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "indexed-tabs" {
            return self.indexed_tab_step(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(self.state.as_str(), "pixel-editor" | "pixel-wrap") {
            return self.check_pixel_editor(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(
            self.state.as_str(),
            "compare-unified-scroll" | "compare-unified-switch"
        ) {
            return self.unified_motion(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "compare-precise-edge" {
            return self.precise_change_edge(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "trackpad" {
            return self.trackpad_step(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "native-editing" {
            return self.editing_step(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "native-wait" {
            if !editor.exit_on_last_close {
                return Err("Missing --wait mode".into());
            }
            if editor.pending.is_empty()
                && editor
                    .documents
                    .iter()
                    .all(|d| d.path.is_some() && !d.dirty())
            {
                match (self.review_step, editor.documents.len()) {
                    (0, 2) | (1, 1) => {
                        eprintln!("Wait fixture closing {} of 2", self.review_step + 1);
                        native::key(&editor.ui.window, "w", 13, true)?;
                        self.review_step += 1;
                    }
                    _ => {}
                }
            }
            // Only the real last-tab handler may end this process. A missing
            // close leaves the test running until the normal timeout above.
            return Ok(false);
        }
        if self.state == "quit-session" {
            return self.check_quit(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state.starts_with("json-diff-") {
            return self.check_branches(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state.starts_with("matching-") {
            return self.check_matching(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.is_transfer_test() {
            return self.check_transfer_test(editor);
        }
        if self.state == "paste-table" {
            return self.check_paste_table(editor);
        }
        if self.state == "data-lens" {
            use crate::workbench::lens::Event;
            const INPUT: &str = r#"{"shipments":[{"tracking":"AE-1001","city":"Hamburg","price":470},{"tracking":"AE-1002","city":"Delhi","price":187}]}"#;
            let action = |editor: &mut Editor, event| {
                let token = editor.lens_serial;
                editor.handle(Message::Lens(token, event));
            };
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if std::env::var_os("AIREDIT_CAPTURE_STEPS").is_some()
                && matches!(self.review_step, 1 | 2 | 4)
                && !editor.lens_busy
            {
                app::flush();
                let suffix = format!(
                    "step-{}-{:04}.png",
                    self.review_step,
                    self.issued_at.elapsed().as_millis()
                );
                capture_client(&mut editor.ui.window, &self.capture.with_extension(suffix))?;
            }
            if editor.lens_busy {
                return Ok(false);
            }
            match self.review_step {
                0 => {
                    // Use only a disposable X server's clipboard for a native paste.
                    if cfg!(all(target_os = "linux", feature = "desktop-qa"))
                        && std::env::var_os("AIREDIT_QA_ISOLATED_CLIPBOARD").is_some()
                    {
                        app::copy(INPUT);
                        app::paste_text(&editor.ui.editor);
                        self.review_step += 1;
                        self.issued_at = Instant::now();
                        eprintln!("CHECK native clipboard paste");
                        return Ok(false);
                    }
                    editor.document().buffer.replace(0..0, INPUT);
                    editor.move_cursor(INPUT.len() as i32);
                    editor.handle(Message::Pasted(
                        crate::multicursor::Origin::new(
                            &editor.ui.editor,
                            editor.ui.active_on_right(),
                        ),
                        0,
                    ));
                }
                1 => {
                    if self.issued_at.elapsed() < Duration::from_millis(260) {
                        return Ok(false);
                    }
                    if editor.lens.is_none() {
                        return Err("Missing paste chip".into());
                    }
                    capture_client(
                        &mut editor.ui.window,
                        &self.capture.with_extension("chip.png"),
                    )?;
                    action(editor, Event::Preview);
                }
                2 => {
                    if self.issued_at.elapsed() < Duration::from_millis(260) {
                        return Ok(false);
                    }
                    if editor
                        .ui
                        .lens_bounds
                        .is_none_or(|(x, _, _, _)| editor.ui.editor.x() + editor.ui.editor.w() > x)
                    {
                        return Err("Source overlaps preview".into());
                    }
                    if editor.lens.is_none() || editor.document().buffer.text() != INPUT {
                        return Err("Preview changed the paste".into());
                    }
                    capture_client(&mut editor.ui.window, &self.capture)?;
                    action(editor, Event::Next);
                }
                3 => {
                    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                    if std::env::var_os("AIREDIT_CAPTURE_STEPS").is_some() {
                        self.motion_frame(&mut editor.ui.window, "four")?;
                    }
                    action(editor, Event::Apply);
                    if !editor
                        .document()
                        .buffer
                        .text()
                        .contains("\n    \"shipments\"")
                    {
                        return Err("Four-space preview was not applied".into());
                    }
                }
                4 => {
                    if self.issued_at.elapsed() < Duration::from_millis(230) {
                        return Ok(false);
                    }
                    capture_client(
                        &mut editor.ui.window,
                        &self.capture.with_extension("receipt.png"),
                    )?;
                    action(editor, Event::Undo);
                    if editor.document().buffer.text() != INPUT {
                        return Err("Lens undo merged with paste".into());
                    }
                    editor.action(Action::DataLens);
                }
                _ => {
                    editor.document().buffer.replace(0..0, " ");
                    action(editor, Event::Apply);
                    if editor.document().buffer.text() != format!(" {INPUT}") {
                        return Err("Stale preview applied".into());
                    }
                    eprintln!(
                        "PASS paste suggestion, preview, indent, apply, separate undo and stale revision"
                    );
                    return Ok(true);
                }
            }
            self.review_step += 1;
            self.issued_at = Instant::now();
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(self.state.as_str(), "word-pick" | "word-pick-large") {
            return self.word_pick(editor);
        }
        #[cfg(feature = "desktop-qa")]
        if matches!(
            self.state.as_str(),
            "workspace-layout"
                | "data-view"
                | "scope-tree"
                | "file-types"
                | "svg-static"
                | "config-picker"
                | "toolbar-pins"
                | "raster-static"
        ) {
            return self.check_inspection(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "daily-workflow" {
            return self.check_daily(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "format-keys" {
            return self.check_format_keys(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(
            self.state.as_str(),
            "compare-wide"
                | "compare-wide-unified"
                | "compare-prices"
                | "compare-prices-unified"
                | "compare-parts"
        ) {
            return self.check_wide_panes(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(self.state.as_str(), "compare-compact" | "split-compact") {
            return self.check_compact_panes(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(
            self.state.as_str(),
            "window-panes"
                | "window-wide"
                | "window-editor"
                | "window-json"
                | "window-split"
                | "window-settings"
        ) {
            return self.check_window_cycle(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(self.state.as_str(), "compare-swap" | "compare-resize") {
            return self.check_swap_test(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.viewport_test() {
            return self.check_viewport_test(editor);
        }
        if self.state == "compare-copy" {
            return self.check_compare_copy(editor);
        }
        if matches!(
            self.state.as_str(),
            "page-compare" | "page-compare-max" | "reload-flow" | "watch-flow"
        ) {
            return self.check_refresh(editor).map_err(|e| e.to_string());
        }
        if self.state == "save-workflow" {
            return self.check_saves(editor).map_err(|e| e.to_string());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa", pixel_scroll))]
        if self.state == "plain-scroll" {
            return self.plain_step(editor);
        }
        if self.state == "saved-undo" {
            return self.check_saved_undo(editor);
        }
        if self.state == "checkpoint-timing" {
            return self.check_checkpoint(editor);
        }
        if matches!(
            self.state.as_str(),
            "page-boundary"
                | "page-caret"
                | "page-tab"
                | "page-preview"
                | "page-find"
                | "page-find-small"
        ) {
            return self.check_page_caret(editor);
        }
        if matches!(self.state.as_str(), "full-edit" | "edit-128") {
            let path = self.scratch.as_ref().unwrap().path().join("full.txt");
            if editor.document().path.as_ref() != path.canonicalize().ok().as_ref() {
                return Ok(false);
            }
            if !self.issued {
                if editor.document().large.is_none() {
                    return Err("Expected paged open".into());
                }
                editor.action(Action::ToggleWrap);
                if !editor.word_wrap || editor.ui.wrap_modes()[0] {
                    return Err("Word wrap was applied to a paged view".into());
                }
                eprintln!("paged open complete");
                self.issued_at = Instant::now();
                editor.action(Action::EditLargeFile);
                self.issued = true;
                return Ok(false);
            }
            if editor.document().large.is_some() {
                return Ok(false);
            }
            let size = if self.state == "edit-128" { 128 } else { 64 };
            let end = size * 1024 * 1024;
            if editor.ui.wrap_modes()[0] {
                return Err("Word wrap was applied to the full large file".into());
            }
            if self.review_step == 0 {
                eprintln!(
                    "Full edit observed after {:.2} ms",
                    self.issued_at.elapsed().as_secs_f64() * 1000.
                );
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                native::log_peak_rss("full edit");
                let large = editor.active;
                editor.open_draft("notes.txt".into(), "A small note\n");
                editor.ui.set_split(true);
                editor.open_other(large);
                if editor.ui.wrap_modes() != [true, false] {
                    return Err("Small note and large file need independent wrap modes".into());
                }
                editor.focus_pane(true);
                editor.action(Action::ToggleWrap);
                if editor.ui.wrap_modes() != [false, false] {
                    return Err("Wrap did not turn off in both panes".into());
                }
                editor.action(Action::ToggleWrap);
                if editor.ui.wrap_modes() != [false, true] || editor.active != large {
                    return Err("Pane focus mixed up effective wrap modes".into());
                }
                editor.move_cursor(42);
                editor.close_split();
                if editor.cursor_position() != 42
                    || editor.active != large
                    || editor.ui.active_on_right()
                {
                    return Err("Right pane cursor or document lost after closing split".into());
                }
                if editor.ui.wrap_modes() != [false, false] {
                    return Err("Word wrap was applied after closing a split".into());
                }
                eprintln!("PASS independent large-file and note wrapping");
                let doc = editor.document();
                if doc.buffer.len() != end {
                    return Err("Truncated large document".into());
                }
                doc.buffer.replace(end - 2..end - 1, "Z");
                editor.action(Action::Undo);
                if editor.document().buffer.range(end - 2..end - 1) != "e" {
                    return Err("Undo failed".into());
                }
                editor.action(Action::Redo);
                let save = Instant::now();
                editor.action(Action::Save);
                eprintln!(
                    "Save {size} MiB first UI turn {:.2} ms",
                    save.elapsed().as_secs_f64() * 1000.
                );
                if editor.saves.is_empty() {
                    return Err("Save did not yield to the UI".into());
                }
                self.issued_at = save;
                self.review_step = 1;
                editor.document().buffer.replace(end - 2..end - 1, "Y");
                if size == 128 {
                    editor.action(Action::Save);
                    editor.document().buffer.replace(end - 2..end - 1, "X");
                }
                return Ok(false);
            }
            if !editor.saves.is_empty() {
                return Ok(false);
            }
            eprintln!(
                "Save {size} MiB observed completion {:.2} ms",
                self.issued_at.elapsed().as_secs_f64() * 1000.
            );
            if self.review_step == 1 {
                use std::io::{Seek, SeekFrom};
                let mut file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
                file.seek(SeekFrom::End(-2)).map_err(|e| e.to_string())?;
                let mut tail = [0; 2];
                file.read_exact(&mut tail).map_err(|e| e.to_string())?;
                let (disk, live) = if size == 64 {
                    (b"Z\n", "Y")
                } else {
                    (b"Y\n", "X")
                };
                if &tail != disk
                    || !editor.document().dirty()
                    || editor.document().buffer.range(end - 2..end - 1) != live
                {
                    return Err("Typing during save was lost or marked clean".into());
                }
                eprintln!("PASS saved requested revision and retained the newer dirty edit");
                self.review_step = 2;
                self.issued_at = Instant::now();
                editor.action(Action::Save);
                return Ok(false);
            }
            let mut file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
            use std::io::Read;
            let mut chunk = vec![0; 1024 * 1024];
            let mut expected = "0123456789abcde\n".repeat(65536).into_bytes();
            for part in 0..size {
                if part == size - 1 {
                    expected[1024 * 1024 - 2] = if size == 64 { b'Y' } else { b'X' }
                }
                file.read_exact(&mut chunk).map_err(|e| e.to_string())?;
                if expected != chunk {
                    return Err(format!("Mismatched MiB at {part}"));
                }
            }
            if editor.document().dirty() || file.metadata().unwrap().len() != end as u64 {
                return Err("Large save incomplete".into());
            }
            eprintln!("PASS {size} MiB paged open, full edit, undo, redo and byte-exact save");
            return Ok(true);
        }
        if self.state == "compare-motion" {
            let Some(view) = editor
                .pages
                .get(&editor.document().id)
                .and_then(|p| p.comparison.as_ref())
            else {
                return Ok(false);
            };
            if view.qa_count() != 3 {
                return Err(format!("Expected 3 changes, got {}", view.qa_count()));
            }
            let panes = [view.editor(0), view.editor(1)];
            // Inactive AppKit windows defer drawing after a toolkit flush.
            // Force a client image before inspecting the painted top line.
            let paint = |_ui: &Ui| -> Result<(), String> {
                app::flush();
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                if native::background() {
                    native::render(&_ui.window)?;
                }
                Ok(())
            };
            paint(&editor.ui)?;
            check_initial_scroll(&panes, view.selected_change())?;
            let tops = || {
                panes
                    .each_ref()
                    .map(|pane| pane.get_absolute_top_line_number())
            };
            // Enter an insertion, pass it, enter a deletion on the opposite
            // side, then reverse. Give deferred layout time to feed back.
            for (side, steps, expected, active) in COMPARE_SCROLL {
                let mut wheel = crate::motion::Wheel::default();
                if !wheel.scroll(&panes[side], steps) {
                    return Err("Compare refused wheel".into());
                }
                let mut frames = Vec::new();
                for _ in 0..5 {
                    editor.update();
                    paint(&editor.ui)?;
                    frames.push(tops());
                }
                let view = editor.pages[&editor.document().id]
                    .comparison
                    .as_ref()
                    .unwrap();
                if frames.iter().any(|frame| *frame != expected) || view.selected_change() != active
                {
                    return Err(format!(
                        "Compare wheel on side {side} expected {expected:?}, change {active:?}, saw {frames:?}, change {:?}",
                        view.selected_change()
                    ));
                }
            }
            // A single wheel action every frame. Check the actual side at
            // each step, including the point where the follower pauses.
            let mut samples = Vec::new();
            for pass in 1..=45 {
                let mut wheel = crate::motion::Wheel::default();
                let now = Instant::now();
                if !wheel.scroll(&panes[1], 2) {
                    return Err("Missing wheel action".into());
                }
                editor.update();
                paint(&editor.ui)?;
                let elapsed = now.elapsed().as_secs_f64() * 1000.;
                if pass > 5 {
                    samples.push(elapsed);
                }
                if tops()[1] != 1 + 6 * pass {
                    return Err(format!("Scroll drift on step {pass}, {:?} ", tops()));
                }
                if matches!(pass, 12 | 29 | 40) {
                    Self::check_repaint(editor, "linked Compare scrolling")?;
                }
            }
            samples.sort_by(f64::total_cmp);
            eprintln!(
                "Compare scroll through {}: median {:.3} ms, p95 {:.3} ms",
                if std::env::var_os("AIREDIT_QA_BACKGROUND").is_some() {
                    "client image"
                } else {
                    "flush"
                },
                samples[20],
                samples[37]
            );
            eprintln!("PASS asymmetric Compare scrolling, change tracking and reversal");
            return Ok(true);
        }
        if self.state == "wheel" {
            use fltk::prelude::*;
            if !self.issued {
                Self::local_repaint_requires_a_single_printable_byte_at_the_caret();
                let id = editor.next_id();
                editor.documents.push(Document::untitled(
                    id,
                    "wheel.txt".into(),
                    &format!(
                        "{}{}\n{}",
                        "row\n".repeat(200),
                        "Long line ".repeat(60),
                        "row\n".repeat(9799)
                    ),
                    false,
                ));
                editor.activate(editor.documents.len() - 1);
                editor.move_cursor(804);
                editor.ui.editor.scroll(201, 0);
                app::flush();
                self.issued = true;
                return Ok(false);
            }
            if !self.tested_key {
                self.tested_key = true;
                let mut wheel = crate::motion::Wheel::default();
                let [horizontal, _] = crate::appearance::text_scrollbars(&editor.ui.editor)
                    .ok_or("Missing horizontal bar")?;
                for delta in [0.25, -0.25] {
                    for _ in 0..36 {
                        if !wheel.scroll_across(&editor.ui.editor, delta) {
                            return Err("Precise horizontal gesture not consumed".into());
                        }
                    }
                    app::flush();
                    let expected = if delta > 0. { 9. } else { 0. };
                    if horizontal.value() != expected {
                        return Err(format!(
                            "Expected {expected} points, observed {}",
                            horizontal.value()
                        ));
                    }
                    Self::check_repaint(editor, "fractional horizontal scroll")?;
                }
                eprintln!("PASS precise horizontal movement and reversal");
                eprintln!(
                    "Initial row {}",
                    editor.ui.editor.get_absolute_top_line_number()
                );
                for _ in 0..12 {
                    if !wheel.scroll(&editor.ui.editor, 1) {
                        return Err("Wheel not consumed".into());
                    }
                }
                self.issued_at = Instant::now();
                return Ok(false);
            }
            if self.issued_at.elapsed() < Duration::from_millis(150) {
                return Ok(false);
            }
            let row = editor.ui.editor.get_absolute_top_line_number();
            if self.review_step == 1 {
                if row != 240 {
                    return Err(format!(
                        "A queued scroll crossed tabs and moved the next file to row {row}"
                    ));
                }
                Self::check_repaint(editor, "tab switch during wheel burst")?;
                eprintln!("PASS queued scroll stays in original tab");
                return Ok(true);
            }
            if row != 237 {
                return Err(format!("Expected line 237 after wheel burst, got {row}"));
            }
            Self::check_repaint(editor, "wheel")?;
            eprintln!("PASS 12 wheel events advanced exactly 36 lines");
            // Queue a second tick, then bind another file at the same scroll
            // position before the timer can fire. Position alone is ambiguous.
            let mut wheel = crate::motion::Wheel::default();
            for _ in 0..2 {
                if !wheel.scroll(&editor.ui.editor, 1) {
                    return Err("Second wheel burst failed".into());
                }
            }
            editor.open_draft("destination.txt".into(), &"new\n".repeat(10000));
            editor.move_cursor(960);
            editor.ui.editor.scroll(240, 0);
            app::flush();
            self.review_step = 1;
            self.issued_at = Instant::now();
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "native-typing" || self.state == "queued-typing" {
            if self.started.elapsed() >= Duration::from_millis(450) && self.timing.is_none() {
                Self::setup_panes(editor);
                editor.ui.editor.take_focus().map_err(|e| e.to_string())?;
                self.timing = Some(native::Typing::start(
                    editor,
                    self.state == "queued-typing",
                )?);
            }
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state.starts_with("record-") {
            return self.check_wide_text(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "page-find-long" {
            return self.check_long_find(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(
            self.state.as_str(),
            "inspector" | "inspector-narrow" | "inspector-workspace"
        ) {
            return self.check_inspector(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "cursor-panes" {
            return self.check_cursor_panes(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "cursor-tabs" {
            if editor.ui.check_strip()? {
                return Ok(false);
            }
            column_flow::check_tabbed_draft(editor, &self.capture)?;
            return Ok(true);
        }
        if self.state == "cursor-steps" {
            cursor_flow::verify(editor)?;
            return Ok(true);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state.starts_with("typing-") {
            return self.time_insertions(editor);
        }
        if self.state == "styled" {
            return self.measure_styled(editor);
        }
        if self.state == "interaction" {
            if self.started.elapsed() < Duration::from_millis(450) {
                return Ok(false);
            }
            return self.measure_interaction(editor);
        }
        if !self.issued {
            if editor.index_loading || editor.syntax_base.is_none() {
                return Ok(false);
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if matches!(
                self.state.as_str(),
                "warning-duplicate"
                    | "warning-long"
                    | "warning-private"
                    | "warning-untitled"
                    | "warning-detail"
                    | "prompt-keys"
            ) {
                self.check_modal_flow(editor)?;
                return Ok(true);
            }
            if self.state == "warning" {
                self.check_warning(editor)?;
                return Ok(true);
            }
            if self.state == "update-prompt" {
                self.check_update_prompt(editor)?;
                return Ok(true);
            }
            if self.state == "table-cell" {
                self.check_cell(editor)?;
                return Ok(true);
            }
            if self.state == "prompt" {
                self.check_prompt(editor)?;
                return Ok(true);
            }
            self.prepare(editor)?;
            self.issued = true;
            self.issued_at = Instant::now();
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if !self.switched_commit
            && matches!(
                self.state.as_str(),
                "appearance-input"
                    | "compare-spacing"
                    | "theme-list"
                    | "section-cycle"
                    | "footer-controls"
                    | "csv-large"
                    | "csv-menu"
            )
        {
            let ready = if matches!(self.state.as_str(), "csv-large" | "csv-menu") {
                self.check_csv(editor)?
            } else if self.state == "footer-controls" {
                self.check_footer_controls(editor)?
            } else if self.state == "section-cycle" {
                self.check_settings_sections(editor)?
            } else if self.state == "compare-spacing" {
                self.check_compare_spacing(editor)?
            } else {
                self.check_appearance(editor)?
            };
            if !ready {
                return Ok(false);
            }
            self.switched_commit = true;
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(
            self.state.as_str(),
            "timeline-many" | "timeline-picker" | "timeline-repeat" | "timeline-remaining"
        ) {
            return self.check_timeline(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "search-slow" {
            return self.check_slow_search(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "search-delay" {
            return self.check_search_delay(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "search-limits" {
            return self.check_search_limits(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "search-stream" {
            return self.check_search_stream(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "search-locations" {
            return self.check_locations(editor);
        }
        if self.state == "private" && !self.check_private_recording(editor)? {
            return Ok(false);
        }
        if matches!(self.state.as_str(), "update-settings" | "update-offline") {
            let outcome = if self.state == "update-offline" {
                crate::updates::Outcome::Offline
            } else {
                crate::updates::Outcome::Empty
            };
            if editor.preferences.update_status.get() != outcome.notice() {
                return Ok(false);
            }
            if editor.settings_overlay.is_none() || editor.ui.qa_update_visible() {
                return Err("Empty update result dismissed Settings or showed a release".into());
            }
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "folding" && self.review_step < 3 {
            let expanded = editor.editor_buffer().text().contains("Hidden café");
            if expanded != (self.review_step == 1) {
                return Err("AppKit fold click did not toggle the intended block".into());
            }
            if self.review_step < 2 {
                let header = editor
                    .document()
                    .buffer
                    .text()
                    .find("    public Shipment getShipment")
                    .ok_or("Missing header")? as i32;
                app::flush();
                // The hit map belongs to the actual painted gutter. AppKit
                // may skip a flush entirely for an intentionally hidden window.
                if native::background() {
                    native::render(&editor.ui.window)?;
                }
                let widget = &editor.ui.editor;
                let (_, y) = widget.position_to_xy(editor.view_position(header));
                let x = widget.x() + widget.linenumber_width() - 10;
                if y < widget.y() || y >= widget.y() + widget.height() {
                    return Err("Fold target is outside the viewport".into());
                }
                native::click(&editor.ui.window, (x, y + 8))?;
                self.review_step += 1;
                return Ok(false);
            }
            self.review_step = 3;
            eprintln!("PASS AppKit gutter clicks expanded and collapsed the visible block");
        }
        if self.state == "split" {
            if self.review_step == 0 {
                if self.issued_at.elapsed() < Duration::from_millis(68) {
                    return Ok(false);
                }
                editor.ui.qa_split_drag(18)?;
                editor.ui.adjust_split(Action::BalancePanes);
                editor.set_theme(self.theme);
                self.review_step = 1;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            if self.issued_at.elapsed() < Duration::from_millis(320) {
                return Ok(false);
            }
            if !editor.ui.qa_balanced() || editor.ui.colors.get().theme != self.theme {
                return Err("Divider or theme did not settle after rapid reversal".into());
            }
            if !editor.qa_both_panes_styled() {
                return Ok(false);
            }
            if self.review_step == 1 {
                eprintln!("PASS active Java and inactive SQL both received syntax highlighting");
                eprintln!("PASS split drag limits, interrupted recenter and theme switch");
                self.review_step = 2;
            }
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state.starts_with("dock-") {
            return self.check_docked_tool(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(
            self.state.as_str(),
            "file-pair"
                | "pair-menu"
                | "pair-focus"
                | "file-side"
                | "pair-picker"
                | "pair-active"
                | "pair-folder"
                | "pair-delay"
                | "pair-blank"
                | "pair-charset"
        ) {
            return self.pair_step(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state.starts_with("files-") {
            return self.navigator_step(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "file-chooser" {
            return self.file_chooser_step(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "workspace" && std::env::var_os("AIREDIT_CAPTURE_STEPS").is_some() {
            if editor.index_loading {
                return Ok(false);
            }
            self.motion_frame(
                &mut editor.ui.window,
                &format!("files-{}", self.review_step),
            )?;
            if self.issued_at.elapsed() < Duration::from_millis(300) {
                return Ok(false);
            }
            match self.review_step {
                0 => editor.ui.set_project_open(false),
                1 => editor.ui.set_project_open(true),
                2 => editor.activate(2),
                3 => editor.activate(0),
                _ => {
                    if editor.active != 0 || !editor.ui.project_open() {
                        return Err("Workspace motion changed the active tab or sidebar".into());
                    }
                    capture_client(&mut editor.ui.window, &self.capture)?;
                    return Ok(true);
                }
            }
            self.review_step += 1;
            self.issued_at = Instant::now();
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "sidebar" {
            return self.sidebar_step(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "file-create" {
            return self.create_step(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "file-filter" {
            return self.sidebar_filter_step(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "sidebar-scroll" {
            return self.sidebar_scroll_step(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "scratch-return" {
            return self.check_return(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "scratch-escape" && !self.check_escape(editor)? {
            return Ok(false);
        }
        if self.state == "code-font" && self.review_step == 0 {
            self.check_code_font(editor)?;
            self.review_step = 1;
        }
        if matches!(
            self.state.as_str(),
            "code-window" | "code-review" | "code-unified"
        ) {
            return self.viewport_step(editor);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if (self.state == "paste-tree" && !self.check_paste(editor)?)
            || (self.state == "paste-rows" && !self.check_row_paste(editor)?)
            || (self.state == "table-paste" && !self.check_cell_paste(editor)?)
        {
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        {
            use crate::icons::Control::*;
            match self.state.as_str() {
                "json-tree" if editor.qa_tree_state().0 => return Ok(false),
                "json-tree" => editor
                    .ui
                    .qa_picker_icons(&[Up, Reveal, Count, Text, Count])?,
                "paste-tree" => editor.ui.qa_picker_icons(&[Up, Clipboard])?,
                "layout-picker" => editor.ui.qa_picker_icons(&[Focus, Code, Table])?,
                "fonts" | "small-fonts" => editor.ui.qa_picker_icons(&[Font, Font])?,
                _ => {}
            }
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "path-open" && !self.check_path_open(editor)? {
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "navigation" && !self.check_navigation(editor)? {
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "tab-switch" && !self.check_tab_switch(editor)? {
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "tab-new" && !self.check_tab_new(editor)? {
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "tab-drag" && !self.check_tab_drag(editor)? {
            return Ok(false);
        }
        if self.state == "tab-motion" {
            let moving = editor.ui.check_strip()?;
            if self.review_step == 0 {
                if self.issued_at.elapsed() < Duration::from_millis(72) {
                    return Ok(false);
                }
                Self::check_window_repaint(&editor.ui.window, "moving tab strip", 0)?;
                let id = editor.document().id;
                let count = editor.documents.len();
                let initial = editor.documents[0].id;
                let target = editor.documents[1].id;
                editor.reorder_tab(editor.active, 0);
                editor.handle(Message::Tab(target));
                if editor.document().id != target {
                    return Err("Reorder changed click destination".into());
                }
                editor.handle(Message::TabClose(id));
                editor.handle(Message::TabClose(id));
                if editor.documents.len() + 1 != count
                    || editor.documents[0].id != initial
                    || editor.document().id != target
                {
                    return Err("A repeated close reached another document".into());
                }
                editor.reorder_tab(1, 2);
                editor.ui.check_strip()?;
                self.review_step = 1;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            if self.review_step == 1 {
                if moving {
                    return Ok(false);
                }
                Self::check_window_repaint(&editor.ui.window, "reordered tab strip", 0)?;
                crate::motion::reduce_motion(true);
                editor.reorder_tab(2, 1);
                editor.activate(0);
                if editor.ui.check_strip()? {
                    return Err("Reduced motion left a pending tab transition".into());
                }
                crate::motion::reduce_motion(false);
                editor.activate(2);
                self.review_step = 2;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            if moving {
                return Ok(false);
            }
            if editor.active != 2 || !editor.documents[3].dirty() {
                return Err("Tab state was lost".into());
            }
            if self.review_step == 2 {
                eprintln!(
                    "PASS tab motion, interrupted reorder, repeated close, aligned targets and reduced motion"
                );
                self.review_step = 3;
            }
        }
        if self.state == "quick-burst" {
            if editor.ui.palette_input.visible_r() {
                return Ok(false);
            }
            if editor.document().name != "index.jsp" || !editor.ui.editor.has_focus() {
                return Err("A superseded lookup stole Return or editor focus".into());
            }
            eprintln!("PASS 100k files, rapid queries and Return select the latest result only");
        }
        if matches!(self.state.as_str(), "search-settings" | "small-settings") {
            if editor.ui.palette_input.visible_r() {
                return Ok(false);
            }
            if editor.settings_slide.fraction < 1. {
                return Ok(false);
            }
            let focus = app::focus().ok_or("No focus after selecting a setting")?;
            let (label, actual) = if self.state == "small-settings" {
                ("Minimap", editor.preferences.minimap.get())
            } else {
                ("Word wrap", editor.word_wrap)
            };
            if editor.settings_overlay.is_none()
                || focus.label() != label
                || !crate::ui::visible_in_window(&focus, &editor.ui.window)
                || !{
                    let (x, y, w, h) = editor.preferences.region.get();
                    focus.x() >= x
                        && focus.x() + focus.w() <= x + w
                        && focus.y() >= y
                        && focus.y() + focus.h() <= y + h
                }
                || actual != self.tested_key
            {
                return Err(format!(
                    "Expected {label} on screen without changing it, focused {:?} at y={}..{} within {}",
                    focus.label(),
                    focus.y(),
                    focus.y() + focus.h(),
                    editor.ui.window.h()
                ));
            }
            eprintln!("PASS search focuses visible {label} without toggling it");
        }
        if self.state.starts_with("merge-") {
            if !self.review_flow(editor)? {
                return Ok(false);
            }
            if self.state == "merge-large" {
                return Ok(true);
            }
            if self.state.starts_with("merge-compact") {
                editor.ui.qa_review_labels()?;
            }
        }
        if matches!(self.state.as_str(), "disk-review" | "disk-conflict")
            && self.issued_at.elapsed() >= Duration::from_millis(400)
        {
            let conflict = self.state == "disk-conflict";
            if !editor
                .document()
                .name
                .starts_with(if conflict { "Conflicts" } else { "Merged" })
            {
                return Ok(false);
            }
            let path = self.scratch.as_ref().unwrap().path().join("manifest.txt");
            let disk = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let source = editor
                .documents
                .iter()
                .find(|d| d.name == "manifest.txt")
                .ok_or("Original lost")?;
            let draft = editor.document();
            let text = draft.buffer.text();
            let expected = if conflict {
                "Status: Cancelled\nPrice: 120\n"
            } else {
                "Status: Pending\nPrice: 125\n"
            };
            if disk != expected
                || source.buffer.text() != "Status: Shipped\nPrice: 120\n"
                || !source.dirty()
                || draft.path.is_some()
                || !draft.dirty()
                || (conflict
                    && ![
                        "<<<<<<< Current",
                        "Shipped",
                        "||||||| Original",
                        "Pending",
                        "Cancelled",
                        ">>>>>>> Disk",
                    ]
                    .iter()
                    .all(|s| text.contains(s)))
                || (!conflict && text != "Status: Shipped\nPrice: 125\n")
            {
                return Err("Disk review lost changes or discarded a version".into());
            }
            eprintln!(
                "PASS {} preserved local, original and disk versions",
                self.state
            );
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "timeline-moved" && self.review_step < 5 {
            if self.issued_at.elapsed() < Duration::from_millis(125) {
                return Ok(false);
            }
            let key = match self.review_step {
                0 => Some(("\u{f703}", 124)),
                1 => {
                    native::key(&editor.ui.window, "\u{f701}", 125, false)?;
                    Some((" ", 49))
                }
                2 => {
                    editor.qa_check_line_keys([false, true])?;
                    Some(("\u{f702}", 123))
                }
                3 => Some(("\r", 36)),
                _ => {
                    editor.qa_check_line_keys([false, false])?;
                    eprintln!("PASS AppKit review navigation, Space, file focus and Return");
                    None
                }
            };
            self.review_step += 1;
            if let Some((text, code)) = key {
                native::key(&editor.ui.window, text, code, false)?;
                self.issued_at = Instant::now();
                return Ok(false);
            }
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "find-navigation" && self.review_step <= 5 {
            if !editor.qa_folder_has_results(&self.root)
                || self.issued_at.elapsed() < Duration::from_millis(140)
            {
                return Ok(false);
            }
            if matches!(self.review_step, 1..=4) {
                super::accessibility::qa_label(editor, "Search results, ")?;
            }
            if matches!(self.review_step, 1..=3) {
                editor.qa_find_group(self.review_step == 2)?;
            }
            use fltk::enums::Key;
            let key = match self.review_step {
                0 | 3 => Some((Key::Down, "\u{f701}", 125)),
                1 => Some((Key::Left, "\u{f702}", 123)),
                2 => Some((Key::Right, "\u{f703}", 124)),
                4 => Some((Key::Enter, "\r", 36)),
                _ => None,
            };
            if let Some((key, text, code)) = key {
                if native::background() {
                    // Exercise the focused widget's handlers without posting
                    // a native event or activating the user's desktop.
                    editor
                        .folder_state
                        .view
                        .as_mut()
                        .ok_or("Missing folder panel")?
                        .qa_find_key(key, editor.sender)?;
                } else {
                    native::key(&editor.ui.window, text, code, false)?;
                }
                self.issued_at = Instant::now();
                self.review_step += 1;
                return Ok(false);
            }
            editor.qa_check_find_jump()?;
            self.review_step += 1;
            if native::background() {
                eprintln!(
                    "PASS focused Find handlers, group navigation, exact jump and editor focus"
                );
            } else {
                eprintln!("PASS AppKit find list navigation and jump");
            }
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "project-spelling" {
            if !editor.qa_language()? || self.issued_at.elapsed() < Duration::from_millis(480) {
                return Ok(false);
            }
            eprintln!("PASS project dictionary first and filter preserved");
        }
        if matches!(
            self.state.as_str(),
            "pdf-selection" | "pdf-folded" | "pdf-busy"
        ) {
            if self.state == "pdf-busy" && editor.pdf_path.is_some() {
                self.review_step = self.review_step.saturating_add(1);
            }
            if editor.pdf_path.is_some() || self.issued_at.elapsed() < Duration::from_millis(420) {
                return Ok(false);
            }
            let path = self.capture.with_extension("pdf");
            let pdf = std::fs::read(path).map_err(|e| e.to_string())?;
            let doc = editor.document();
            if !pdf.starts_with(b"%PDF-")
                || !doc.dirty()
                || doc.path.is_some()
                || !doc.buffer.text().ends_with("Edited after export\n")
            {
                return Err("Export interrupted edits or changed the source".into());
            }
            if self.state == "pdf-busy" {
                eprintln!(
                    "PDF export UI turns while busy {}, elapsed {:.1} ms",
                    self.review_step,
                    self.issued_at.elapsed().as_secs_f64() * 1000.
                );
            }
            eprintln!("PASS export snapshot kept unsaved edits and produced a PDF");
        }
        if self.state == "indentation" && !self.check_indent_picker(editor)? {
            return Ok(false);
        }
        if self.state == "project-style" {
            if editor.style_pending {
                return Ok(false);
            }
            if !self.tested_key {
                if editor.documents.len() != 6
                    || !editor.document().buffer.text().starts_with("// unsaved\n")
                {
                    return Err("A stale EditorConfig preview replaced the current tab".into());
                }
                editor.action(Action::ProjectStyle);
                self.tested_key = true;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            let draft = editor.document();
            let file = self
                .scratch
                .as_ref()
                .ok_or("Missing style fixture")?
                .path()
                .join("route4.rs");
            if editor.documents.len() != 7
                || draft.path.is_some()
                || !draft.dirty()
                || draft.buffer.text()
                    != "// unsaved\nfn route() {\n  let city = \"Zürich\";\n  println!(\"{city}\");\n}\n"
                || draft.buffer.indent()
                    != crate::indent::Indent::new(crate::indent::Style::Spaces, 2, 2)
                || draft.format.line_ending != crate::files::LineEnding::CrLf
                || !std::fs::read_to_string(file)
                    .map_err(|e| e.to_string())?
                    .starts_with("fn route() {\n\t")
            {
                return Err(
                    "Project style did not preserve the original and open a formatted draft".into(),
                );
            }
            if self.issued_at.elapsed() < Duration::from_millis(400) {
                return Ok(false);
            }
            eprintln!(
                "PASS EditorConfig rejected stale results and formatted current unsaved text in a new draft"
            );
        }
        if self.state == "window-cycle" {
            if self.issued_at.elapsed() < Duration::from_millis(650) {
                return Ok(false);
            }
            if !self.tested_key {
                self.tested_key = true;
                editor.show();
                self.issued_at = Instant::now();
                return Ok(false);
            }
            if !editor.ui.window.visible_r()
                || !editor.ui.editor.visible_r()
                || editor.cursor_position() != 80
            {
                return Err("Failed to restore the editor and cursor after minimize".into());
            }
            eprintln!("PASS editor visible and cursor preserved after iconize/show");
        }
        if matches!(
            self.state.as_str(),
            "edit-results" | "batch-roundtrip" | "line-review" | "line-undo"
        ) {
            let temp = self.scratch.as_ref().ok_or("missing results fixture")?;
            let path = temp.path().canonicalize().map_err(|e| e.to_string())?;
            if self.compare_pending {
                if editor.folder_state.applying {
                    return Ok(false);
                }
                let orders =
                    std::fs::read_to_string(path.join("orders.txt")).map_err(|e| e.to_string())?;
                let returns =
                    std::fs::read_to_string(path.join("returns.txt")).map_err(|e| e.to_string())?;
                if !self.tested_key {
                    if orders.matches("pending").count() != 2 || !returns.contains("pending") {
                        return Err("Batch undo failed".into());
                    }
                    self.compare_pending = false;
                    self.state = "batch-finished".into();
                    eprintln!("PASS real find, sheet, review, apply and undo on two source files");
                } else {
                    if orders.matches("in_transit").count() != 2 || !returns.contains("in_transit")
                    {
                        return Err("Batch write failed".into());
                    }
                    self.tested_key = false;
                    editor.qa_undo_checked();
                    return Ok(false);
                }
            } else if self.switched_commit {
                if !editor.qa_folder_has_results(&path) {
                    return Ok(false);
                }
                if editor
                    .document()
                    .buffer
                    .text()
                    .matches("in_transit")
                    .count()
                    != 3
                {
                    return Err("Result edits were lost".into());
                }
                if std::fs::read_to_string(path.join("orders.txt"))
                    .unwrap()
                    .contains("in_transit")
                {
                    return Err("Review wrote files before Apply".into());
                }
                if self.issued_at.elapsed() < Duration::from_millis(400) {
                    return Ok(false);
                }
                if self.state == "line-review" && self.tested_key {
                    editor.folder_event(crate::folder_ui::Event::Row(0, 1));
                    self.tested_key = false;
                    self.issued_at = Instant::now();
                    return Ok(false);
                }
                if self.state == "line-undo" {
                    editor.folder_event(crate::folder_ui::Event::Apply);
                    self.state = "undo-launch".into();
                    return Ok(false);
                }
                if self.state == "batch-roundtrip" {
                    self.compare_pending = true;
                    editor.folder_event(crate::folder_ui::Event::Apply);
                    return Ok(false);
                }
                eprintln!("PASS editable results and review before writes");
            } else if editor.document().name.starts_with("Results · ") {
                let text = editor.document().buffer.text();
                if text.lines().count() != 3 {
                    return Err("Unexpected number of results".into());
                }
                let edited = text.replace("pending", "in_transit");
                editor
                    .document()
                    .buffer
                    .replace(0..editor.document().buffer.len(), &edited);
                if matches!(self.state.as_str(), "line-review" | "line-undo") {
                    let dir = tempfile::tempdir().map_err(|err| err.to_string())?;
                    editor.storage = Some(
                        Storage::open_in(dir.path().to_owned()).map_err(|err| err.to_string())?,
                    );
                    if !editor.checkpoint() {
                        return Err("Result checkpoint failed".into());
                    }
                    let saved = editor.storage.take().unwrap();
                    drop(saved);
                    let saved =
                        Storage::open_in(dir.path().to_owned()).map_err(|err| err.to_string())?;
                    let mut session = saved.load().map_err(|err| err.to_string())?;
                    let mut draft = session.tabs.remove(session.active);
                    let sheet = draft.sheet.take().ok_or("Sheet metadata lost")?;
                    let id = editor.document().id;
                    let active = editor.active;
                    let doc = Document::recover(id, draft).map_err(|e| e.to_string())?;
                    if !doc.dirty() || doc.buffer.text() != edited {
                        return Err("Dirty sheet text lost".into());
                    }
                    editor.ui.bind_buffer(None);
                    editor.documents[active] = doc;
                    editor.folder_state.sheets.insert(id, sheet);
                    editor.bind_active();
                    eprintln!("PASS reopened result draft from a private session on disk");
                }
                editor.action(Action::Save);
                self.switched_commit = true;
                self.issued_at = Instant::now();
                return Ok(false);
            } else {
                if !self.tested_key && editor.qa_folder_has_results(&path) {
                    self.tested_key = true;
                    editor.action(Action::EditResults);
                }
                return Ok(false);
            }
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "editor-settings"
            && std::env::var_os("AIREDIT_CAPTURE_STEPS").is_some()
            && !self.tested_key
        {
            app::flush();
            let suffix = format!(
                "enter-{:04}.png",
                (editor.settings_slide.fraction * 1000.) as u32
            );
            capture_client(&mut editor.ui.window, &self.capture.with_extension(suffix))?;
        }
        if self.state == "editor-settings"
            && editor.settings_slide.fraction >= 1.
            && !self.tested_key
        {
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if std::env::var_os("AIREDIT_CAPTURE_STEPS").is_some() && self.review_step < 3 {
                self.motion_frame(
                    &mut editor.ui.window,
                    &format!("toggle-{}", self.review_step),
                )?;
                if self.issued_at.elapsed() < Duration::from_millis(305) {
                    return Ok(false);
                }
                if self.review_step < 2 {
                    editor.action(Action::ToggleIndent);
                }
                self.review_step += 1;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            self.tested_key = true;
            let old = editor.auto_indent;
            editor.action(Action::ToggleIndent);
            if editor.auto_indent == old || editor.settings_overlay.is_none() {
                return Err("Switch closed the overlay".into());
            }
            editor.action(Action::ToggleIndent);
            editor.action(Action::Settings);
            self.state = "settings-closing".into();
            return Ok(false);
        }
        if self.state == "settings-closing" {
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if std::env::var_os("AIREDIT_CAPTURE_STEPS").is_some() {
                self.motion_frame(&mut editor.ui.window, "close")?;
            }
            if editor.settings_overlay.is_some() {
                return Ok(false);
            }
            if editor.ui.settings_open.get() {
                return Err("Modal still active".into());
            }
            self.state = "editor-settings".into();
            editor.action(Action::Settings);
            let page = editor.settings_overlay.as_mut().ok_or("Reopen failed")?;
            (0..page.group.children())
                .filter_map(|i| page.group.child(i))
                .find(|c| c.label() == "Editor")
                .ok_or("Editor missing")?
                .do_callback();
            self.issued_at = Instant::now();
            eprintln!("PASS settings switch, close and reopen on original editor");
            return Ok(false);
        }
        if self.state == "local-history" && self.issued_at.elapsed() < Duration::from_millis(400) {
            return Ok(false);
        }
        if self.state == "local-history" {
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
            let snapshot = view.source();
            let (old, live) = (
                snapshot.before.flat().unwrap(),
                snapshot.after.flat().unwrap(),
            );
            if view.qa_can_copy(0) || !view.qa_can_copy(1) || !live.contains("Delhi") {
                return Err("Invalid local version or transfer permissions".into());
            }
            let id = editor.document().id;
            match self.review_step {
                0 => {
                    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                    if std::env::var_os("AIREDIT_CAPTURE_STEPS").is_some() {
                        self.motion_frame(&mut editor.ui.window, "scrub")?;
                    }
                    if !old.contains("Pune") {
                        return Err("Unexpected initial snapshot".into());
                    }
                    drop(snapshot);
                    editor.handle(Message::HistoryStep(id, 1));
                }
                1 => {
                    if !old.contains("Jaipur") || !old.contains("187") || !live.contains("224") {
                        return Err("Scrub failed".into());
                    }
                    let pos = live.find("224").unwrap() as i32;
                    view.editor(1).set_insert_position(pos);
                    drop(snapshot);
                    if !self.switched_commit {
                        self.switched_commit = true;
                        self.issued_at = Instant::now();
                        return Ok(false);
                    }
                    capture_client(
                        &mut editor.ui.window,
                        &self.capture.with_extension("before.png"),
                    )?;
                    editor
                        .pages
                        .get_mut(&id)
                        .unwrap()
                        .comparison
                        .as_mut()
                        .unwrap()
                        .qa_restore_line(pos);
                }
                _ => {
                    if !live.contains("187") || live.contains("224") || !old.contains("Jaipur") {
                        return Err("Line restoration failed".into());
                    }
                    eprintln!(
                        "PASS local history opens the original read-only and leaves the current side editable"
                    );
                    eprintln!("PASS scrub and restore price 187 while keeping Delhi");
                    capture_client(&mut editor.ui.window, &self.capture)?;
                    return Ok(true);
                }
            }
            self.issued_at = Instant::now();
            self.review_step += 1;
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "compare-arrows" && !self.switched_commit {
            if !self.check_arrows(editor)? {
                return Ok(false);
            }
            self.switched_commit = true;
        }
        if self.state == "compare-input" && !self.switched_commit {
            if !self.check_compare_input(editor)? {
                return Ok(false);
            }
            self.switched_commit = true;
        }
        if self.compare_pending {
            let modified = self.root.join("src/main/java/CargoService.java");
            if editor.document().path.as_ref() != Some(&modified) {
                return Ok(false);
            }
            if self.state == "compare-scroll" {
                let end = editor.document().buffer.len();
                editor
                    .document()
                    .buffer
                    .replace(end..end, &format!("// {}\n", "0123456789".repeat(32)));
            }
            editor.compare_path(self.root.join("CargoService.old.java"));
            self.compare_pending = false;
            self.issued_at = Instant::now();
            return Ok(false);
        }
        if (!matches!(
            self.state.as_str(),
            "compare-large"
                | "compare-dense"
                | "compare-dense-unified"
                | "compare-64"
                | "compare-records"
                | "compare-128"
        ) && self.issued_at.elapsed() < Duration::from_millis(400))
            || editor
                .pages
                .values()
                .any(|page| page.git.as_ref().is_some_and(|view| view.busy))
        {
            return Ok(false);
        }
        match self.state.as_str() {
            "compare" | "compare-hit" | "compare-click" | "compare-scroll" | "compare-transfer"
                if editor.document().name != "Compare: CargoService.java" =>
            {
                return Ok(false);
            }
            "history" | "history-keys" | "changes-keys" | "history-branch" | "history-click"
            | "changes" | "git-hunks" | "git-direct" | "history-switch" | "history-pages"
                if !editor
                    .pages
                    .get(&editor.document().id)
                    .and_then(|page| page.git.as_ref())
                    .is_some_and(|view| view.has_loaded_content()) =>
            {
                return Ok(false);
            }
            "find-files" | "find-navigation" | "replace-files" | "small-replace" | "long-paths"
                if !editor.qa_folder_has_results(&self.root) =>
            {
                return Ok(false);
            }
            "find-files" | "replace-files" | "small-replace" => {
                editor
                    .folder_state
                    .view
                    .as_ref()
                    .ok_or("Missing folder search panel")?
                    .qa_check_header()?;
            }
            _ => {}
        }
        if matches!(
            self.state.as_str(),
            "compare"
                | "compare-scroll"
                | "compare-transfer"
                | "history"
                | "changes"
                | "git-direct"
                | "history-switch"
                | "history-pages"
        ) {
            if editor.ui.qa_editor_is_visible() {
                return Err("The document editor can repaint over the active workbench".into());
            }
            let index = editor.active;
            editor.activate(0);
            app::flush();
            if !editor.ui.qa_editor_is_visible() {
                return Err(
                    "The editor did not return when switching back to a document tab".into(),
                );
            }
            editor.activate(index);
            app::flush();
            if editor.ui.qa_editor_is_visible() {
                return Err(
                    "The workbench did not hide the document editor after switching back".into(),
                );
            }
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "git-file-scope" && !self.review_scope(editor)? {
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(self.state.as_str(), "git-pages" | "git-pages-small")
            && !self.review_change_pages(editor)?
        {
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "git-hunks" && !self.review_hunks(editor)? {
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(
            self.state.as_str(),
            "history-keys" | "changes-keys" | "git-page-keys"
        ) && !self.git_keys(editor)?
        {
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state.ends_with("-click") {
            if native::background() {
                native::render(&editor.ui.window)?;
            }
            let page = &editor.pages[&editor.document().id];
            if self.state == "history-click" {
                let view = page.git.as_ref().ok_or("Missing history")?;
                if !self.tested_key {
                    native::click(&editor.ui.window, view.qa_second_commit()?)?;
                    self.tested_key = true;
                    self.issued_at = Instant::now();
                    return Ok(false);
                }
                if view.qa_commit() != Some(1) || !view.has_loaded_content() {
                    return Err("Click did not load the second commit and its patch".into());
                }
                if self.review_step < 2 {
                    native::click(&editor.ui.window, view.qa_heading(self.review_step == 1)?)?;
                    self.review_step += 1;
                    self.issued_at = Instant::now();
                    return Ok(false);
                }
                view.qa_heading(false)?;
                eprintln!(
                    "PASS history changed files collapse and reopen, selected patch preserved"
                );
                eprintln!("PASS native pointer selected second history row and loaded its patch");
            } else if self.state == "compare-click" {
                let view = page.comparison.as_ref().ok_or("Missing comparison")?;
                if !self.tested_key {
                    native::click(&editor.ui.window, view.qa_location(0, 2)?)?;
                    self.tested_key = true;
                    self.issued_at = Instant::now();
                    return Ok(false);
                }
                if !self.switched_commit {
                    if view.selected_change() != Some(2) {
                        return Err(format!(
                            "Left pane click at {:?} selected {:?}",
                            view.qa_location(0, 2)?,
                            view.selected_change()
                        ));
                    }
                    native::click(&editor.ui.window, view.qa_location(1, 3)?)?;
                    self.switched_commit = true;
                    self.issued_at = Instant::now();
                    return Ok(false);
                }
            }
        }
        #[cfg(not(all(target_os = "macos", feature = "desktop-qa")))]
        if self.state.ends_with("-click") && self.issued_at.elapsed() < Duration::from_millis(2000)
        {
            return Ok(false);
        }
        if matches!(self.state.as_str(), "scratchpad" | "scratch-shortcut") && !self.tested_key {
            let Some(path) = editor.scratch_path.clone() else {
                return Err("Missing scratch path".into());
            };
            if editor.document().path.as_ref() != Some(&path) {
                return Ok(false);
            }
            if !self.switched_commit {
                editor
                    .document()
                    .buffer
                    .replace(0..0, "Review HTTP retry limits");
                self.switched_commit = true;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            if editor.document().dirty() {
                return Ok(false);
            }
            if std::fs::read_to_string(&path).map_err(|e| e.to_string())?
                != "Review HTTP retry limits"
            {
                return Err("Autosave lost the note".into());
            }
            eprintln!("PASS scratchpad auto-save in isolated user state");
            if self.state == "scratch-shortcut" {
                let prior = editor
                    .capture
                    .previous_tab
                    .ok_or("Missing capture origin")?;
                editor.end_capture();
                if editor.document().id != prior || editor.ui.capturing.get() {
                    return Err("Capture did not return to the previous tab".into());
                }
                eprintln!("PASS capture returned to the original editor tab");
                self.tested_key = true;
                self.issued_at = Instant::now();
                return Ok(false);
            }
        }
        if self.state == "markdown" {
            let Some(crate::workbench::Utility::Preview(view)) =
                editor.pages[&editor.document().id].utility.as_ref()
            else {
                return Err("No Markdown preview".into());
            };
            if !view.output.text().contains("Deployment notes") {
                return Ok(false);
            }
            if !self.switched_commit {
                view.input.replace(0..0, "# Updated\n\n");
                self.switched_commit = true;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            if !view.output.text().starts_with("Updated") {
                return Ok(false);
            }
            if !editor
                .documents
                .iter()
                .any(|d| d.id == view.source && d.dirty())
            {
                return Err("Preview lost unsaved edits".into());
            }
            eprintln!("PASS live Markdown source and preview");
        }
        if self.state == "live-log" || self.state == "log-compare" {
            let id = editor.document().id;
            if let Some(crate::workbench::Utility::Log(log)) =
                editor.pages.get_mut(&id).and_then(|p| p.utility.as_mut())
            {
                if !log.output.text().contains("ERROR timeout")
                    || log.output.text().contains("DEBUG")
                {
                    return Ok(false);
                }
                if !self.switched_commit {
                    log.pin();
                    use std::io::Write;
                    let mut file = std::fs::OpenOptions::new()
                        .append(true)
                        .open(&log.path)
                        .map_err(|e| e.to_string())?;
                    writeln!(file, "14:09:41   ERROR unable to open destination folder")
                        .map_err(|e| e.to_string())?;
                    self.switched_commit = true;
                    return Ok(false);
                }
                if !log.output.text().contains("destination folder") {
                    return Ok(false);
                }
                if self.state == "log-compare" {
                    if log.new_matches().as_deref()
                        != Some("14:09:41   ERROR unable to open destination folder\n")
                    {
                        return Err("Wrong lines in clipboard delta".into());
                    }
                    editor.compare_log(id);
                    return Ok(false);
                }
            } else if let Some(view) = editor
                .pages
                .get(&id)
                .and_then(|page| page.comparison.as_ref())
            {
                let source = view.source();
                if source.before.flat().unwrap().contains("destination folder")
                    || !source.after.flat().unwrap().contains("destination folder")
                    || source.after.flat().unwrap().contains("DEBUG")
                {
                    return Err("Snapshot comparison included wrong lines".into());
                }
                eprintln!("PASS filter, pin, append, refresh and compare");
            } else {
                return Ok(false);
            }
        }
        if self.state == "compare-scroll" {
            let page = editor
                .pages
                .get(&editor.document().id)
                .ok_or("Missing comparison page")?;
            let mut mode = page
                .visual_choice
                .clone()
                .ok_or("Missing comparison layout selector")?;
            let scroll = (0..page.group.children())
                .filter_map(|index| page.group.child(index))
                .find(|widget| {
                    widget.tooltip().as_deref() == Some("Scroll comparison horizontally")
                })
                .ok_or("Missing comparison horizontal scrollbar")?;
            // The comparison page creates a Scrollbar for this tooltip.
            let mut scroll =
                unsafe { fltk::valuator::Scrollbar::from_widget_ptr(scroll.as_widget_ptr()) };
            mode.set_value(1);
            mode.do_callback();
            if !scroll.visible() || scroll.maximum() <= 0.0 {
                return Err("A long line in the comparison could not be scrolled".into());
            }
            if !page
                .comparison
                .as_ref()
                .is_some_and(|comparison| comparison.qa_shift_scroll())
            {
                return Err(format!(
                    "Unified Shift scroll failed, offset {} of {}, visible {}, ancestors {}, window {}",
                    scroll.value(),
                    scroll.maximum(),
                    scroll.visible(),
                    scroll.visible_r(),
                    editor.ui.window.visible_r()
                ));
            }
            scroll.set_value(scroll.maximum());
            scroll.do_callback();
            app::flush();
            mode.set_value(0);
            mode.do_callback();
            if scroll.value() != 0.0 {
                return Err("Changing to Unified did not reset the invalid scroll offset".into());
            }
            eprintln!("PASS horizontal comparison scroll, Unified, and return to Side by side");
        }
        if self.state == "compare-hit" {
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if native::background() {
                // AppKit can defer invisible-window layout until the first draw.
                native::capture(&editor.ui.window, &self.capture)?;
            }
            let id = editor.document().id;
            let view = editor
                .pages
                .get_mut(&id)
                .unwrap()
                .comparison
                .as_mut()
                .unwrap();
            view.qa_hit(0, 2)?;
            view.qa_hit(1, 3)?;
            eprintln!("PASS mapping rendered coordinates to changes in both panes");
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state.starts_with("native-") && !self.keyboard_step(editor)? {
            return Ok(false);
        }
        if self.state == "compare-click" {
            let view = editor.pages[&editor.document().id]
                .comparison
                .as_ref()
                .unwrap();
            if view.selected_change() != Some(3) {
                return Err(format!(
                    "Expected fourth change, selected {:?}",
                    view.selected_change()
                ));
            }
            eprintln!("PASS pointer selection across both diff panes");
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            {
                let id = editor.document().id;
                editor
                    .pages
                    .get_mut(&id)
                    .unwrap()
                    .comparison
                    .as_mut()
                    .unwrap()
                    .qa_navigation()?;
            }
        }
        if matches!(self.state.as_str(), "compare-saved" | "compare-clipboard") {
            let Some(view) = editor
                .pages
                .get(&editor.document().id)
                .and_then(|page| page.comparison.as_ref())
            else {
                return Ok(false);
            };
            let source = view.source();
            let doc = editor
                .documents
                .iter()
                .find(|doc| doc.id == source.ids[0])
                .ok_or("Missing baseline")?;
            if view.qa_can_copy(0)
                || !view.qa_can_copy(1)
                || !matches!(view.qa_copy(0)?, Message::InputNotice(_))
                || !matches!(
                    view.qa_copy(1)?,
                    Message::Transfer(crate::actions::Transfer {
                        side: 1,
                        mark: None,
                        ..
                    })
                )
            {
                return Err("Invalid directions for read-only baseline".into());
            }
            if !doc.read_only || doc.path.is_some() {
                return Err("Baseline could write over a file".into());
            }
            if self.state == "compare-saved" {
                if source.after.flat().unwrap()
                    != format!("// draft\n{}", source.before.flat().unwrap())
                {
                    return Err("Saved comparison read the wrong source".into());
                }
            } else if source.before.flat().unwrap() != "temporary clipboard contents" {
                return Err("Clipboard was not compared".into());
            }
            eprintln!("PASS isolated read-only reference");
        }
        if self.state == "undo-launch" {
            if editor.folder_state.applying {
                return Ok(false);
            }
            if editor.folder_state.undo.len() != 2 {
                return Err(format!(
                    "Undo expected two files, found {}",
                    editor.folder_state.undo.len()
                ));
            }
            self.state = "undo-preview".into();
            editor.folder_event(crate::folder_ui::Event::Apply);
            return Ok(false);
        }
        if self.state == "undo-preview" {
            if editor.folder_state.applying {
                return Ok(false);
            }
            if !editor.qa_has_undo_preview() {
                return Err("Missing undo rows".into());
            }
            editor.folder_event(crate::folder_ui::Event::Row(0, 0));
            self.issued_at = Instant::now();
            self.state = "undo-ready".into();
            eprintln!("PASS reverse preview and row selection");
            return Ok(false);
        }
        if self.state == "undo-ready" {
            if !editor.qa_has_undo_preview() {
                return Err("Undo preview unexpectedly closed".into());
            }
            if self.issued_at.elapsed() < Duration::from_millis(400) {
                return Ok(false);
            }

            if editor.folder_state.undo.len() != 2 {
                return Err("Undo lost source files".into());
            }
            editor.folder_event(crate::folder_ui::Event::Apply);
            self.state = "restore-selection".into();
            return Ok(false);
        }
        if self.state == "restore-selection" {
            if editor.folder_state.applying {
                return Ok(false);
            }
            let temp = self.scratch.as_ref().ok_or("missing undo test files")?;
            let orders = std::fs::read_to_string(temp.path().join("orders.txt"))
                .map_err(|e| e.to_string())?;
            let other = std::fs::read_to_string(temp.path().join("returns.txt"))
                .map_err(|e| e.to_string())?;
            if orders.matches("in_transit").count() != 1
                || orders.matches("pending").count() != 1
                || !other.contains("pending")
                || editor.folder_state.undo.len() != 1
            {
                return Err("Selective undo restored incorrect rows".into());
            }
            self.state = "remaining-line".into();
            editor.action(Action::UndoLines);
            eprintln!("PASS selective undo restored two lines and kept the last change available");
            return Ok(false);
        }
        if self.state == "remaining-line" {
            if editor.folder_state.applying {
                return Ok(false);
            }
            if !editor.qa_has_undo_preview() {
                return Err("Remaining change unavailable".into());
            }
            self.state = "remaining-ready".into();
            self.issued_at = Instant::now();
            return Ok(false);
        }
        if self.state == "macro-workspace" {
            if editor.tool_running {
                return Ok(false);
            }
            if editor.document().buffer.text() != "ALPHA\nBETA\n" || !editor.ui.split() {
                return Err("Macro or workspace split failed.".into());
            }
            if !self.switched_commit {
                editor.action(Action::StopMacro);
                if editor.recorder.steps.len() != 1 {
                    return Err("Missing recorded step".into());
                }
                editor.action(Action::Undo);
                let temp = tempfile::tempdir().map_err(|err| err.to_string())?;
                editor.storage =
                    Some(Storage::open_in(temp.path().to_owned()).map_err(|err| err.to_string())?);
                when_modal_ready(0.18, app::modal, move |mut window| {
                    let field = (0..window.children())
                        .filter_map(|n| window.child(n))
                        .find(|w| w.tooltip().as_deref() == Some("Name"));
                    let save = (0..window.children())
                        .filter_map(|n| window.child(n))
                        .find(|w| w.label() == "Save");
                    if let (Some(field), Some(mut save)) = (field, save) {
                        // This modal owns the labeled Input built by Ui::prompt.
                        let mut field =
                            unsafe { fltk::input::Input::from_widget_ptr(field.as_widget_ptr()) };
                        field.set_value("Uppercase");
                        save.do_callback();
                    } else {
                        window.do_callback()
                    }
                });
                editor.action(Action::SaveMacro);
                if editor.library.macros.len() != 1 {
                    return Err("Save Recorded Macro failed".into());
                }
                editor.assign_macro(0, Some(1));
                if !editor.checkpoint() {
                    return Err("Macro session was not saved".into());
                }
                let stored = editor.storage.take().unwrap();
                editor.library = stored.load().map_err(|e| e.to_string())?.library;
                editor.recorder.steps.clear();
                eprintln!("PASS saved named edits via prompt, assigned key and loaded from disk");
                editor.action(Action::Slot(1));
                self.switched_commit = true;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            self.state = "macro-finished".into();
            eprintln!("PASS named workspace split and record, undo, replay on active text");
        }
        if matches!(
            self.state.as_str(),
            "compare-key" | "csv-key" | "saved-rule"
        ) {
            let id = editor.document().id;
            let Some(view) = editor
                .pages
                .get_mut(&id)
                .and_then(|p| p.comparison.as_mut())
            else {
                return Ok(false);
            };
            if !self.switched_commit {
                self.switched_commit = true;
                if self.state == "saved-rule" {
                    editor.library.rules.push(crate::recipe::Named {
                        name: "Orders by ID".into(),
                        shortcut: None,
                        value: crate::workbench::keyed::Options {
                            delimiter: None,
                            path: "/orders".into(),
                            key: "orderId".into(),
                            ignore: "timestamp".into(),
                        },
                    });
                    editor.select_rule(0, false);
                } else {
                    view.qa_by_key(self.state == "csv-key");
                }
                return Ok(false);
            }
            if !view.is_current() {
                return Ok(false);
            }
            if view.selected_change() != Some(0) || view.source().keyed.is_none() {
                return Err("Key match missing".into());
            }
            let ids = view.source().ids;
            for (side, price) in [(0, "245"), (1, "215")] {
                if view.edit(side).ok_or("Missing price edit")?.1 != price {
                    return Err("Expected a price-only edit".into());
                }
            }
            if self.state == "saved-rule" {
                self.state = "rule-ready".into();
                eprintln!("PASS applied named comparison rule");
                return Ok(false);
            } else if !self.tested_key {
                self.tested_key = true;
                let old = view.source().after.flat().unwrap().to_owned();
                let request = Message::Transfer(crate::actions::Transfer::block(
                    id,
                    1,
                    view.selected_change().ok_or("Missing active change")?,
                    view.generation(),
                ));
                editor.handle(request);
                let doc = editor.documents.iter().find(|d| d.id == ids[1]).unwrap();
                if doc.buffer.text() != old.replace("245", "215") {
                    return Err("Key transfer altered another value".into());
                }
                editor.action(Action::Undo);
                if editor
                    .documents
                    .iter()
                    .find(|d| d.id == ids[1])
                    .unwrap()
                    .buffer
                    .text()
                    != old
                {
                    return Err("Key undo failed".into());
                }
                return Ok(false);
            }
            // A refresh must not move a caret back onto the price field just
            // because the detail pane is still showing that difference.
            let buffer = &editor
                .documents
                .iter()
                .find(|d| d.id == ids[0])
                .unwrap()
                .buffer;
            if !self.limit_undone {
                buffer.unselect();
                view.editor(0).set_insert_position(2);
                let pos = buffer
                    .text()
                    .find(if self.state == "csv-key" {
                        "09:12"
                    } else {
                        "08:15"
                    })
                    .ok_or("Missing comparison timestamp")? as i32;
                buffer.replace(pos..pos + 5, "08:16");
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                {
                    view.editor(0).take_focus().map_err(|e| e.to_string())?;
                    let name = &editor.documents
                        [editor.tab_index(ids[0]).ok_or("Missing left source")?]
                    .name;
                    super::accessibility::qa_label(
                        editor,
                        &format!("Compare left, {name}, Updating comparison"),
                    )?;
                }
                self.limit_undone = true;
                return Ok(false);
            }
            if view.editor(0).insert_position() != 2 || buffer.selection().is_some() {
                return Err("Keyed refresh overwrote the editing position".into());
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if native::background() {
                use objc2_app_kit::NSEventModifierFlags as Flags;
                let labels = ["JSON array path", "Unique record key", "Ignored fields"];
                let fields = &labels[usize::from(self.state == "csv-key")..];
                let step = self.review_step as usize;
                if step == 0 {
                    view.editor(1).take_focus().map_err(|e| e.to_string())?;
                } else if step <= fields.len() {
                    super::accessibility::qa_label(editor, fields[step - 1])?;
                } else if step < fields.len() * 2 {
                    super::accessibility::qa_label(editor, fields[fields.len() * 2 - step - 1])?;
                } else {
                    super::accessibility::qa_label(editor, "Compare right, ")?;
                    eprintln!(
                        "PASS F6 and Shift-F6 traverse visible record fields and return to the right pane"
                    );
                }
                if step < fields.len() * 2 {
                    let mut flags = Flags::Function;
                    if step >= fields.len() {
                        flags |= Flags::Shift;
                    }
                    native::review_key(&editor.ui.window, "\u{f709}", 97, flags)?;
                    self.review_step += 1;
                    return Ok(false);
                }
            }
            eprintln!("PASS keyed records, ignored timestamps, single price transfer and undo");
            eprintln!("PASS keyed refresh preserved the active caret");
        }
        if matches!(
            self.state.as_str(),
            "compare-large"
                | "compare-dense"
                | "compare-dense-unified"
                | "compare-64"
                | "compare-records"
                | "compare-128"
        ) {
            let id = editor.document().id;
            let Some(view) = editor.pages.get(&id).and_then(|p| p.comparison.as_ref()) else {
                return Ok(false);
            };
            if !self.tested_key && !self.switched_commit && view.is_current() {
                eprintln!(
                    "Compare request to first observed result {:.3} ms",
                    self.issued_at.elapsed().as_secs_f64() * 1e3
                );
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                {
                    native::log_peak_rss("Compare ready");
                    let paint = Instant::now();
                    native::render(&editor.ui.window)?;
                    eprintln!(
                        "Compare initial client bitmap {:.3} ms",
                        paint.elapsed().as_secs_f64() * 1e3
                    );
                }
            }
            if self.state.starts_with("compare-dense") && !self.switched_commit && view.is_current()
            {
                self.tested_key = true;
                if self.dense_transfer(editor, id)? {
                    return Ok(false);
                }
            }
            let view = editor.pages[&id].comparison.as_ref().unwrap();
            if self.state == "compare-128" && !self.tested_key {
                if !view.is_current() {
                    return Ok(false);
                }
                if view.qa_count() != 3 {
                    return Err("Expected three sparse changes".into());
                }
                let mut pane = view.editor(0);
                pane.set_insert_position(128 * 1024 * 1024);
                pane.insert("x");
                self.tested_key = true;
                return Ok(false);
            }
            if self.state == "compare-128" && !self.limit_undone {
                if !view.over_limit() {
                    return Ok(false);
                }
                view.selected.set(0);
                editor.action(Action::Undo);
                self.limit_undone = true;
                eprintln!("PASS suspended diff when one byte over limit, requested undo");
                return Ok(false);
            }
            if !view.is_current() {
                return Ok(false);
            }
            let ids = view.source().ids;
            if matches!(
                self.state.as_str(),
                "compare-64" | "compare-records" | "compare-128"
            ) && !self.switched_commit
            {
                if view.qa_count() != 3 {
                    return Err(format!(
                        "Expected three independent changes, got {}",
                        view.qa_count()
                    ));
                }
                if self.state == "compare-records" {
                    view.qa_check_records()?;
                } else {
                    view.qa_check_sparse(None)?;
                }
                eprintln!("PASS three sparse changes across {}", self.state);
            }
            if !self.switched_commit {
                for (i, word) in ["left edit", "right edit"].into_iter().enumerate() {
                    let mut pane = view.editor(i);
                    if !pane.visible() {
                        return Err("Hidden Compare text pane".into());
                    }
                    let end = editor
                        .documents
                        .iter()
                        .find(|d| d.id == ids[i])
                        .unwrap()
                        .buffer
                        .len();
                    if end < 15 * 1024 * 1024 {
                        return Err("Truncated source".into());
                    }
                    if self.state == "compare-128" {
                        let target = editor.documents.iter().find(|d| d.id == ids[i]).unwrap();
                        if end != 128 * 1024 * 1024 {
                            return Err("Over-limit undo failed".into());
                        }
                        // Replace in place at the exact size cap. Unlike a
                        // native insertion this low-level edit has no caret hint.
                        target.buffer.replace(end - word.len() as i32..end, word);
                        pane.set_insert_position(end);
                    } else {
                        pane.set_insert_position(end);
                        pane.insert(word);
                    }
                    pane.show_insert_position();
                }
                self.switched_commit = true;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            if !editor.saves.is_empty() {
                return Ok(false);
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if self.review_step == 0 {
                native::log_peak_rss("Compare refreshed");
            }
            for (side, word) in ["left edit", "right edit"].into_iter().enumerate() {
                let index = editor
                    .documents
                    .iter()
                    .position(|d| d.id == ids[side])
                    .unwrap();
                let target = &editor.documents[index];
                let size = target.buffer.len();
                if editor.pages[&id]
                    .comparison
                    .as_ref()
                    .unwrap()
                    .editor(side)
                    .insert_position()
                    != size
                {
                    return Err(format!("Pane {side} did not retain its end-of-file caret"));
                }
                if (self.review_step == 0 && !target.dirty())
                    || target.buffer.range(size - word.len() as i32..size) != word
                {
                    return Err("Pane edit missing from source".into());
                }
                editor.pages[&id]
                    .comparison
                    .as_ref()
                    .unwrap()
                    .selected
                    .set(side);
                let path = target.path.clone().unwrap();
                if self.review_step == 0 {
                    editor.action(Action::Save);
                    continue;
                }
                if editor.documents[index].dirty()
                    || !std::fs::read_to_string(path)
                        .map_err(|e| e.to_string())?
                        .ends_with(word)
                {
                    return Err("Save failed for comparison".into());
                }
            }
            if self.review_step == 0 {
                if editor.saves.len() != 2 {
                    return Err("Expected an independent background save on each side".into());
                }
                self.review_step = 1;
                return Ok(false);
            }
            // Refresh the pane captions before inspecting the saved view.
            editor.update();
            editor.pages[&id]
                .comparison
                .as_ref()
                .unwrap()
                .qa_saved_last_change()?;
            if matches!(self.state.as_str(), "compare-64" | "compare-128") {
                // 64 MiB appends a line. At the 128 MiB cap the edit
                // replaces the end of the existing final record instead.
                let last = (4 << 20) - usize::from(self.state == "compare-128");
                editor.pages[&id]
                    .comparison
                    .as_ref()
                    .unwrap()
                    .qa_check_sparse(Some(last))?;
            }
            eprintln!("PASS saved headers and counter at the final change");
            if self.state == "compare-dense-unified" {
                let started = Instant::now();
                editor
                    .pages
                    .get_mut(&id)
                    .unwrap()
                    .comparison
                    .as_mut()
                    .unwrap()
                    .qa_dense_unified()?;
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                native::render(&editor.ui.window)?;
                eprintln!(
                    "Dense Unified navigation through client bitmap {:.3} ms",
                    started.elapsed().as_secs_f64() * 1000.
                );
            }
            eprintln!(
                "PASS {}, direct pane edits, rediff and independent saves",
                self.state
            );
        }
        if self.state == "compare" {
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            {
                super::accessibility::qa_compare(editor)?;
                // As with the fold gutter, FLTK maps offsets to display rows
                // on paint. An inactive AppKit window can skip every flush.
                if native::background() {
                    native::render(&editor.ui.window)?;
                }
            }
            let view = editor.pages[&editor.document().id]
                .comparison
                .as_ref()
                .ok_or("Missing comparison")?;
            if view.qa_count() > 0 && view.qa_visible_transfers() == 0 {
                return Err("No comparison transfer arrows are visible".into());
            }
        }
        if self.state == "compare-transfer" && self.limit_undone {
            let view = editor.pages[&editor.document().id]
                .comparison
                .as_ref()
                .ok_or("No comparison after undo")?;
            if !view.is_current() {
                return Ok(false);
            }
            if !view.qa_styles_current() {
                return Err("Stale comparison styles after undo".into());
            }
            eprintln!("PASS final styles after rediff");
        }
        if self.state == "compare-transfer" && !self.limit_undone {
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if std::env::var_os("AIREDIT_CAPTURE_STEPS").is_some() {
                let step = if self.switched_commit {
                    "transfer"
                } else {
                    "original"
                };
                self.motion_frame(&mut editor.ui.window, step)?;
                if self.switched_commit && self.issued_at.elapsed() < Duration::from_millis(530) {
                    return Ok(false);
                }
            }
            let id = editor.document().id;
            let page = &editor.pages[&id];
            let view = page.comparison.as_ref().ok_or("Missing comparison")?;
            if !self.switched_commit {
                let mut original = view.source().before.flat().unwrap().to_owned();
                let (range, replacement) = view.edit(0).ok_or("Missing change")?;
                original.replace_range(range.start as usize..range.end as usize, &replacement);
                let ids = view.source().ids;
                let after = view.source().after.flat().unwrap().to_owned();
                if !view.qa_can_copy(0) {
                    return Err("Missing Copy to Left".into());
                }
                let change = view.selected_change().ok_or("Missing active change")?;
                let generation = view.generation();
                let left = view.source().before.flat().unwrap().to_owned();
                let selected = view.selected.clone();
                editor.handle(Message::Transfer(crate::actions::Transfer::block(
                    id,
                    0,
                    change,
                    generation.wrapping_sub(1),
                )));
                editor.handle(Message::Transfer(crate::actions::Transfer::block(
                    id,
                    0,
                    change + 1,
                    generation,
                )));
                if editor
                    .documents
                    .iter()
                    .find(|d| d.id == ids[0])
                    .unwrap()
                    .buffer
                    .text()
                    != left
                {
                    return Err("A stale arrow transferred a different change".into());
                }
                let request = editor.pages[&id].comparison.as_ref().unwrap().qa_copy(0)?;
                editor.handle(request);
                if selected.get() != 0 {
                    return Err("Undo still targeted the right pane after copying left".into());
                }
                eprintln!("PASS stale transfers rejected and Undo follows copy destination");
                let doc = editor
                    .documents
                    .iter()
                    .find(|doc| doc.id == ids[0])
                    .unwrap();
                if doc.buffer.text() != original
                    || !doc.dirty()
                    || editor
                        .documents
                        .iter()
                        .find(|doc| doc.id == ids[1])
                        .unwrap()
                        .buffer
                        .text()
                        != after
                {
                    return Err("Left transfer changed wrong content".into());
                }
                self.switched_commit = true;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            if !view.is_current() {
                return Ok(false);
            }
            let ids = view.source().ids;
            let before = view.source().before.flat().unwrap().to_owned();
            let after = view.source().after.flat().unwrap().to_owned();
            let mut expected = after.clone();
            let (range, replacement) = view.edit(1).ok_or("No second change")?;
            expected.replace_range(range.start as usize..range.end as usize, &replacement);
            if !view.qa_can_copy(1) {
                return Err("Missing Copy to Right".into());
            }
            let selected = view.selected.clone();
            let request = view.qa_copy(1)?;
            editor.handle(request);
            eprintln!("PASS Shift+F7/F8 resolution and context menu transfer directions");
            if selected.get() != 1 {
                return Err("Copy right did not move Undo to the destination".into());
            }
            for (side, original) in [
                std::fs::read_to_string(self.root.join("CargoService.old.java")).unwrap(),
                after,
            ]
            .into_iter()
            .enumerate()
            {
                let doc = editor
                    .documents
                    .iter()
                    .find(|doc| doc.id == ids[side])
                    .unwrap();
                if doc.buffer.text() != *([&before, &expected][side])
                    || !doc.dirty()
                    || std::fs::read_to_string(doc.path.as_ref().unwrap()).unwrap() != original
                {
                    return Err("Transfer saved or changed wrong content".into());
                }
                editor.handle(Message::CompareAction(id, ids[side], Action::Undo));
                let restored = editor
                    .documents
                    .iter()
                    .find(|doc| doc.id == ids[side])
                    .unwrap();
                if restored.buffer.text() != original || restored.dirty() {
                    return Err(
                        "Undo failed to restore the comparison and its saved indicator".into(),
                    );
                }
            }
            eprintln!("PASS both transfer directions, dirty flags, disk protection and undo");
            self.limit_undone = true;
            return Ok(false);
        }
        if matches!(self.state.as_str(), "json-changes" | "json-reveal") {
            let page = editor.document().id;
            let Some(view) = editor.pages.get(&page).and_then(|p| p.comparison.as_ref()) else {
                return Ok(false);
            };
            if view.pending || !view.is_current() || editor.json_waiting() {
                return Ok(false);
            }
            if !self.tested_key {
                self.tested_key = true;
                editor.action(Action::JsonChanges);
                return Ok(false);
            }
            if !self.switched_commit {
                if !editor.ui.palette_input.visible_r() {
                    return Ok(false);
                }
                editor.pick_palette(0);
                if !editor.ui.palette_input.visible_r() {
                    return Err("Expected nested JSON difference".into());
                }
                self.switched_commit = true;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            if self.state == "json-reveal" {
                if self.review_step == 0 {
                    editor.pick_palette(1);
                    self.review_step = 1;
                    self.issued_at = Instant::now();
                    return Ok(false);
                }
                for (side, price) in ["215", "245"].into_iter().enumerate() {
                    let buffer = view.editor(side).buffer().ok_or("Missing JSON pane")?;
                    if buffer.selection_text() != price {
                        return Err(format!(
                            "Expected {price} in pane {side}, received {:?}",
                            buffer.selection_text()
                        ));
                    }
                }
                eprintln!("PASS changed price selected in both panes after multibyte characters");
            }
        }
        if self.state == "history-branch" {
            let id = editor.document().id;
            let view = editor.pages.get_mut(&id).unwrap().git.as_mut().unwrap();
            if !view.qa_branch(!self.switched_commit) {
                return Err("History branch selection failed".into());
            }
            if !self.switched_commit {
                self.switched_commit = true;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            eprintln!("PASS changed history branch and loaded its commit and patch");
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "history-pages" {
            if native::background() {
                native::render(&editor.ui.window)?;
            }
            let view = editor.pages[&editor.document().id]
                .git
                .as_ref()
                .ok_or("Missing history page")?;
            let older = self.review_step.is_multiple_of(2);
            let point = view.qa_history_page(older)?;
            if self.review_step <= 2 {
                let label = view
                    .focused_row()
                    .ok_or("History list lost keyboard focus")?
                    .1;
                if !label.contains(if older { "commit 1," } else { "commit 161," }) {
                    return Err(format!("Incorrect accessible page position: {label}"));
                }
            }
            if self.review_step < 5 {
                if self.review_step < 2 {
                    native::history_page_key(&editor.ui.window, older)?;
                } else {
                    native::click(&editor.ui.window, point)?;
                }
                self.review_step += 1;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            eprintln!(
                "PASS paged back and forth across 177 commits by keyboard and pointer with branch, detail and patch intact"
            );
        }
        if self.state == "history-switch" {
            let id = editor.document().id;
            if !self.switched_commit {
                editor.git_event(id, crate::workbench::GitEvent::Pick(1));
                if editor
                    .pages
                    .get(&id)
                    .and_then(|p| p.git.as_ref())
                    .and_then(|view| view.qa_commit())
                    != Some(0)
                {
                    return Err(
                        "History changed its selection before the new patch was ready".into(),
                    );
                }
                self.switched_commit = true;
                return Ok(false);
            }
            if editor
                .pages
                .get(&id)
                .and_then(|p| p.git.as_ref())
                .and_then(|view| view.qa_commit())
                != Some(1)
            {
                return Err("History did not load the newly selected commit".into());
            }
            eprintln!("PASS commit and diff switch together, with the editor hidden");
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "small-json" {
            if editor.ui.workbench_bounds().2 > 600 {
                return Ok(false);
            }
            let page = &editor.pages[&editor.document().id];
            if !page
                .json_pad
                .as_ref()
                .is_some_and(|pad| pad.qa_layout(editor.ui.workbench_bounds().2))
            {
                return Err("Missing Copy Output button or overlapping controls".into());
            }
            eprintln!("PASS narrow JSON toolbar keeps Copy Output available");
        }
        if self.state == "tabs" {
            self.check_tab_controls(editor)?;
        }
        app::flush();
        if matches!(
            self.state.as_str(),
            "settings"
                | "editor-settings"
                | "recovery-settings"
                | "clips-settings"
                | "keyboard-shortcuts"
                | "scratch-picker"
                | "scratch-busy"
                | "scratch-keys"
                | "shortcut-edit"
                | "update-settings"
                | "update-offline"
        ) && editor.settings_slide.fraction < 1.
        {
            return Ok(false);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if matches!(self.state.as_str(), "recovery-settings" | "clips-settings") {
            if self.review_step == 0 {
                // Force the first actual AppKit paint in an inactive window
                // so the switch transition starts before the final capture.
                editor.ui.window.redraw();
                app::flush();
                native::render(&editor.ui.window)?;
                self.review_step = 1;
                self.issued_at = Instant::now();
                return Ok(false);
            }
            if self.issued_at.elapsed() < Duration::from_millis(140) {
                return Ok(false);
            }
        }
        if self.state == "keyboard-shortcuts" {
            fn locate(group: &fltk::group::Group, name: &str) -> Option<(i32, i32)> {
                for i in 0..group.children() {
                    let child = group.child(i)?;
                    // Check each ancestor within Settings. Background captures
                    // deliberately keep the containing NSWindow invisible.
                    if !child.visible() {
                        continue;
                    }
                    if child.label() == name {
                        return Some((child.y(), child.y() + child.h()));
                    }
                    if let Some(nested) = child.as_group()
                        && let Some(bounds) = locate(&nested, name)
                    {
                        return Some(bounds);
                    }
                }
                None
            }
            let group = &editor
                .settings_overlay
                .as_ref()
                .ok_or("No Settings view")?
                .group;
            let (_, bottom) =
                locate(group, "Open command palette").ok_or("Missing command button")?;
            let (top, _) = locate(group, "Shortcut reference").ok_or("Missing shortcut list")?;
            if top - bottom < 8 {
                return Err("Shortcut list overlaps command controls".into());
            }
            eprintln!(
                "PASS shortcut list follows its controls by {} points",
                top - bottom
            );
        }
        if self.state == "long-paths" {
            if !editor.ui.qa_project_controls() {
                return Err("Explorer toggle state mismatch".into());
            }
            let tree = editor.ui.qa_scroll_project();
            let results = editor.qa_scroll_folder();
            if !tree || !results {
                return Err(format!(
                    "Expected both path and result scrollers to move horizontally (tree={tree}, results={results}). Use visual-fixtures.py --overflow"
                ));
            }
            eprintln!("PASS project tree and search result horizontal scrolling");
        }
        if self.state == "tooltip" {
            if self.issued_at.elapsed() < Duration::from_millis(650) {
                return Ok(false);
            }
            if !editor.ui.qa_hint_visible() {
                return Err("The in-window tab hint disappeared".into());
            }
            capture_client(&mut editor.ui.window, &self.capture)?;
            return Ok(true);
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if native::background() && matches!(self.state.as_str(), "tab-menu" | "dropdown") {
            native::attach_menu(&mut editor.ui.window)?;
            capture_client(&mut editor.ui.window, &self.capture)?;
            return Ok(true);
        }
        if self.state == "tab-menu" {
            let mut menu = app::grab().ok_or("Context menu did not open")?;
            capture_client(&mut menu, &self.capture)?;
            menu.do_callback();
            return Ok(true);
        }
        if self.state == "dropdown" {
            let mut menu = app::grab().ok_or("Picker did not open")?;
            capture_client(&mut menu, &self.capture)?;
            menu.do_callback();
            return Ok(true);
        }
        let drawing = Instant::now();
        editor.ui.window.redraw();
        app::flush();
        let mut window = editor.ui.window.clone();
        capture_client(&mut window, &self.capture)?;
        eprintln!(
            "{} {:?}: {} ms to frame and capture",
            self.state,
            self.theme.label(),
            drawing.elapsed().as_millis()
        );
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if self.state == "compare-input" {
            self.compare_typing_burst(editor)?;
        }
        Ok(true)
    }

    // Compare only the editor and footer. Tab springs may legitimately
    // advance between the two captures. This is always a disposable fixture.
    fn check_repaint(editor: &Editor, event: &str) -> Result<(), String> {
        Self::check_repaint_from(editor, event, editor.ui.editor.y())
    }

    fn check_repaint_from(editor: &Editor, event: &str, from_y: i32) -> Result<(), String> {
        Self::check_window_repaint(&editor.ui.window, event, from_y)
    }

    fn check_window_repaint(
        window: &fltk::window::Window,
        event: &str,
        from_y: i32,
    ) -> Result<(), String> {
        let mut window = window.clone();
        let pixels = |window: &mut fltk::window::Window| -> Result<Vec<u8>, String> {
            app::flush();
            window.make_current();
            let image = fltk::draw::capture_window(window).map_err(|error| error.to_string())?;
            let top = from_y * image.data_h() / window.h();
            let start = top as usize * image.data_w() as usize * 3;
            let bytes = image.to_rgb_data();
            if start >= bytes.len() || !bytes[start..].iter().any(|x| *x != bytes[start]) {
                return Err(format!("Empty {event} capture"));
            }
            Ok(bytes[start..].to_vec())
        };
        let partial = pixels(&mut window)?;
        window.redraw();
        let full = pixels(&mut window)?;
        if partial != full {
            let mismatches = partial
                .as_chunks::<3>()
                .0
                .iter()
                .zip(full.as_chunks::<3>().0)
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .map(|(index, _)| index);
            let bounds = mismatches.fold((usize::MAX, 0, 0), |(first, _, count), idx| {
                (first.min(idx), idx, count + 1)
            });
            return Err(format!(
                "{event} differs from full repaint at {} pixels, offsets {}..{}",
                bounds.2, bounds.0, bounds.1
            ));
        }
        eprintln!("PASS {event} matches full repaint");
        Ok(())
    }

    fn check_tab_controls(&self, editor: &mut Editor) -> Result<(), String> {
        use fltk::enums::Event;
        let mut clean = editor
            .ui
            .qa_tab_button(0)
            .ok_or("Missing clean tab close")?;
        let mut dirty = editor
            .ui
            .qa_tab_button(3)
            .ok_or("Missing unsaved tab close")?;
        let mut window = editor.ui.window.clone();
        let button_pixels = |window: &mut fltk::window::Window, button: &fltk::button::Button| {
            app::flush();
            window.make_current();
            let image = fltk::draw::capture_window(window).map_err(|error| error.to_string())?;
            let pixels = image.to_rgb_data();
            let width = image.data_w() as usize;
            let scale = width / window.w() as usize;
            let x = (button.x() + 5) as usize * scale;
            let y = (button.y() + 5) as usize * scale;
            let w = (button.w() - 10) as usize * scale;
            let h = (button.h() - 10) as usize * scale;
            Ok::<Vec<u8>, String>(
                (y..y + h)
                    .flat_map(|row| {
                        let start = (row * width + x) * 3;
                        pixels[start..start + w * 3].iter().copied()
                    })
                    .collect(),
            )
        };
        for button in [&mut clean, &mut dirty] {
            let idle = button_pixels(&mut window, button)?;
            button.handle_event(Event::Enter);
            let hover = button_pixels(&mut window, button)?;
            button.handle_event(Event::Leave);
            let after = button_pixels(&mut window, button)?;
            if idle == hover || hover == after {
                return Err(
                    "The close control did not repaint while moving onto and off the tab".into(),
                );
            }
            let distinct = |pixels: &[u8]| {
                pixels
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .copied()
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
            };
            if distinct(&idle) < 2 || distinct(&hover) < 2 || distinct(&after) < 2 {
                return Err(
                    "The close or unsaved mark vanished during the hover transition".into(),
                );
            }
        }
        eprintln!(
            "PASS clean close button and unsaved dot remain visible through pointer enter and leave"
        );
        Ok(())
    }

    fn check_warning(&self, editor: &Editor) -> Result<(), String> {
        use crate::ui::SaveDecision;
        let mut pane = editor.ui.editor.clone();
        pane.take_focus().map_err(|e| e.to_string())?;
        for (label, expected) in [
            ("Cancel", SaveDecision::Cancel),
            ("Don’t Save", SaveDecision::Discard),
            ("Save", SaveDecision::Save),
        ] {
            let capture = self.capture.clone();
            when_modal_ready(0.1, app::modal, move |mut window| {
                app::flush();
                if let Err(error) = capture_client(&mut window, &capture) {
                    eprintln!("Could not capture warning: {error}");
                    window.do_callback();
                    return;
                }
                if let Some(mut button) = (0..window.children())
                    .filter_map(|i| window.child(i))
                    .find(|widget| widget.label() == label)
                {
                    button.do_callback();
                } else {
                    window.do_callback();
                }
            });
            if editor
                .ui
                .confirm_unsaved("UserSocialAccessChangedController.java")
                != expected
            {
                return Err(format!("Incorrect warning action for {label}"));
            }
            if !pane.has_focus() {
                return Err(format!("Save dialog lost keyboard focus on {label}"));
            }
        }
        eprintln!("PASS save, discard and cancel");
        Ok(())
    }

    fn check_update_prompt(&self, editor: &mut Editor) -> Result<(), String> {
        use std::{cell::Cell, rc::Rc};
        let succeeded = Rc::new(Cell::new(false));
        let clicked = succeeded.clone();
        let capture = self.capture.clone();
        when_modal_ready(0.13, app::modal, move |mut window| {
            let find = |name: &str| {
                (0..window.children())
                    .filter_map(|i| window.child(i))
                    .find(|w| w.visible() && w.label() == name)
            };
            let buttons = (find("Later"), find("Release Details"), find("Download"));
            if let (Some(mut later), Some(details), Some(download)) = buttons
                && later.x() + later.w() < details.x()
                && details.x() + details.w() < download.x()
                && download.x() + download.w() <= window.w()
            {
                app::flush();
                clicked.set(capture_client(&mut window, &capture).is_ok());
                later.do_callback();
            } else {
                window.do_callback();
            }
        });
        editor.update_done(crate::updates::Outcome::Offline);
        editor.updater.preferences.automatic = true;
        editor.update_done(crate::updates::sample());
        if !editor.ui.qa_update_visible() {
            return Err("Missing update notification".into());
        }
        // Let the first capture timer fire before creating the modal.
        #[cfg(feature = "desktop-qa")]
        if std::env::var_os("AIREDIT_QA_DELAY_UPDATE_DIALOG").is_some() {
            std::thread::sleep(Duration::from_millis(175));
            app::check();
            eprintln!("QA delayed update dialog");
        }
        editor.review_update();
        if editor.ui.qa_update_visible() || !succeeded.get() {
            return Err("Update actions missing, overlapping or Later failed".into());
        }
        eprintln!("PASS update actions and Later");
        Ok(())
    }

    fn check_cell(&self, editor: &mut Editor) -> Result<(), String> {
        let original = "Tracking,Instructions,Status\nAE-217,\"Ring bell\nLeave with concierge\",Delivered\nAE-225,Call first,Pending";
        editor.open_draft("Deliveries.csv".into(), original);
        let source = editor.active;
        editor.action(Action::Table);
        let id = editor.document().id;
        let mut table = editor.grids.get(&id).ok_or("Missing grid")?.qa_table();
        table.set_col_width(1, 243);
        table.set_selection(1, 1, 1, 1);
        if editor.grids[&id].selected_text()? != "Ring bell\nLeave with concierge" {
            return Err("Quoted source was not decoded".into());
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if !native::background() {
            when_modal_ready(0.09, app::modal, |window| {
                native::insert_cell_line(&window).unwrap();
            });
        }
        let capture = self.capture.clone();
        when_modal_ready(0.25, app::modal, move |mut window| {
            let result = (|| {
                let field = (0..window.children())
                    .filter_map(|i| window.child(i))
                    .find(|widget| widget.tooltip().as_deref() == Some("Row 2 · Column 2"))
                    .ok_or("Missing cell input")?;
                // This is the FLTK Input created by Ui::text_prompt.
                let mut field =
                    unsafe { fltk::input::Input::from_widget_ptr(field.as_widget_ptr()) };
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                if native::background() {
                    // Prohibited applications have no AppKit key window. Exercise
                    // the production field edit without synthesizing a system key.
                    crate::ui::Ui::insert_cell_line(&mut field);
                    eprintln!("Background check exercised cell editing without native keys");
                }
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                if field.value() != "Ring bell\nLeave with concierge\n" {
                    return Err(format!(
                        "Shift+Return did not insert a line break at the caret ({} bytes)",
                        field.value().len()
                    ));
                }
                let text = "Ring bell twice\nLeave with concierge, desk \"B\"\nConfirm delivery";
                field.set_value(text);
                let _ = field.set_position(text.len() as i32);
                let _ = field.set_mark(text.len() as i32);
                window.redraw();
                app::flush();
                capture_client(&mut window, &capture)?;
                let mut confirm = (0..window.children())
                    .filter_map(|i| window.child(i))
                    .find(|widget| widget.label() == "Apply")
                    .ok_or("Missing Apply")?;
                confirm.do_callback();
                Ok::<_, String>(())
            })();
            if let Err(e) = result {
                eprintln!("{e}");
                window.do_callback();
            }
        });
        editor.edit_cell(id, 1, 1, None);
        eprintln!("Applied multiline cell");
        let edited = original.replace(
            "Ring bell\nLeave with concierge",
            "Ring bell twice\nLeave with concierge, desk \"\"B\"\"\nConfirm delivery",
        );
        if editor.documents[source].buffer.text() != edited
            || table.col_width(1) != 243
            || table.get_selection() != (1, 1, 1, 1)
        {
            return Err(format!(
                "Multiline editing changed the wrong text or layout ({} bytes), {}, {:?}",
                editor.documents[source].buffer.len(),
                table.col_width(1),
                table.get_selection()
            ));
        }
        editor.action(Action::Undo);
        if editor.documents[source].buffer.text() != original {
            return Err("Undo did not restore a multiline field".into());
        }
        editor.action(Action::Redo);
        if editor.documents[source].buffer.text() != edited {
            return Err("Redo did not restore a multiline field".into());
        }
        eprintln!("Verified multiline undo and redo");
        let cancelled = std::rc::Rc::new(std::cell::Cell::new(false));
        let result = cancelled.clone();
        when_modal_ready(0.15, app::modal, move |mut modal| {
            if let Some(mut cancel) = (0..modal.children())
                .filter_map(|i| modal.child(i))
                .find(|w| w.label() == "Cancel")
            {
                result.set(true);
                cancel.do_callback();
            } else {
                modal.do_callback();
            }
        });
        editor.edit_cell(id, 1, 1, None);
        if !cancelled.get() {
            return Err("No cancel button".into());
        }
        if editor.documents[source].buffer.text() != edited {
            return Err("Cancel altered the field".into());
        }
        eprintln!("PASS multiline field, quoting, layout, undo, redo and cancel");
        Ok(())
    }

    fn check_prompt(&self, editor: &Editor) -> Result<(), String> {
        use std::{cell::RefCell, rc::Rc};
        let mut pane = editor.ui.editor.clone();
        pane.take_focus().map_err(|e| e.to_string())?;
        let capture = self.capture.clone();
        let recorded = Rc::new(RefCell::new(None));
        let status = recorded.clone();
        when_modal_ready(0.12, app::modal, move |mut window| {
            let result = (|| {
                let field = (0..window.children())
                    .filter_map(|index| window.child(index))
                    .find(|widget| widget.tooltip().as_deref() == Some("Line number"))
                    .ok_or("The text prompt did not create a line-number field")?;
                // The labeled widget belongs to the prompt and is created as a native Input.
                let mut field =
                    unsafe { fltk::input::Input::from_widget_ptr(field.as_widget_ptr()) };
                field.set_value("12");
                window.redraw();
                app::flush();
                capture_client(&mut window, &capture)?;
                let mut confirm = (0..window.children())
                    .filter_map(|index| window.child(index))
                    .find(|widget| widget.label() == "Go")
                    .ok_or("Missing prompt confirmation")?;
                confirm.do_callback();
                Ok::<_, String>(())
            })();
            if result.is_err() {
                window.do_callback();
            }
            status.replace(Some(result));
        });
        let confirmed = editor.ui.prompt("Go to Line", "Line number", "", "Go");
        recorded
            .take()
            .ok_or("The prompt closed before it was captured")??;
        if confirmed.as_deref() != Some("12") || !pane.has_focus() {
            return Err(
                "The text prompt did not return the edited value and keyboard focus".into(),
            );
        }
        when_modal_ready(0.04, app::modal, |mut window| window.do_callback());
        if editor
            .ui
            .prompt("Go to Line", "Line number", "12", "Go")
            .is_some()
        {
            return Err("Closing the text prompt accepted the value".into());
        }
        if !pane.has_focus() {
            return Err("Text prompt did not return keyboard focus on cancel".into());
        }
        eprintln!("PASS themed text prompt renders, accepts edited input, and cancels");
        Ok(())
    }

    fn prepare(&mut self, editor: &mut Editor) -> Result<(), String> {
        match self.state.as_str() {
            "code-font" => {}
            "code-window" | "code-review" | "code-unified" => self.open_code(editor)?,
            "editor" => {
                editor.show_find(false);
                editor.ui.find.set_value("shipment");
                editor.refresh_find(true);
                editor.step_match(false);
                let _ = editor.ui.editor.take_focus();
            }
            "folding" => {
                let original = editor.document().buffer.text();
                let header = original
                    .find("    public Shipment getShipment")
                    .ok_or("fold fixture is missing")? as i32;
                let suffix = original
                    .find("    @GetMapping(\"/shipments\")")
                    .ok_or("visible fixture is missing")? as i32;
                editor.toggle_gutter(header);
                if editor.editor_buffer().text().contains("Hidden café") {
                    return Err("Gutter did not fold the block".into());
                }
                let indent = crate::indent::Indent::new(crate::indent::Style::Spaces, 2, 2);
                editor.change_indent(editor.document().id, indent);
                editor.sync_folds();
                if editor.editor_buffer().indent() != indent
                    || editor.document().buffer.indent() != indent
                    || editor.document().buffer.text() != original
                    || editor.editor_buffer().text().contains("Hidden café")
                {
                    return Err("Tab reflow changed folded text".into());
                }
                let insertion = "    // Visible edit\n";
                let display = editor.view_position(suffix);
                editor.editor_buffer().replace(display..display, insertion);
                editor.sync_folds();
                let mut expected = original.clone();
                expected.insert_str(suffix as usize, insertion);
                if editor.document().buffer.text() != expected
                    || editor.editor_buffer().text().contains("Hidden café")
                {
                    return Err(
                        "Editing outside a fold changed hidden source or expanded the fold".into(),
                    );
                }
                let temporary = tempfile::tempdir().map_err(|error| error.to_string())?;
                let path = temporary.path().join("Application.java");
                crate::files::save(
                    &path,
                    None,
                    &editor.document().buffer.text(),
                    editor.document().format,
                )
                .map_err(|error| error.to_string())?;
                if std::fs::read_to_string(&path).map_err(|error| error.to_string())? != expected {
                    return Err("Saving did not preserve the source of the collapsed block".into());
                }
                editor.action(Action::Undo);
                if editor.document().buffer.text() != original {
                    return Err("Undo did not restore the canonical source".into());
                }
                editor.toggle_gutter(header);
                if !editor.editor_buffer().text().contains("Hidden café") {
                    return Err("Gutter did not unfold the block".into());
                }
                editor.toggle_gutter(header);
                editor.move_cursor(suffix);
                eprintln!(
                    "PASS fold, edit visible text, preserve hidden source on disk, undo, and unfold"
                );
            }
            "scrollbars" => {
                let source = editor.document().buffer.text();
                let end = editor.document().buffer.len();
                editor
                    .document()
                    .buffer
                    .replace(end..end, &source.repeat(4));
                editor.ui.editor.scroll(18, 0);
                editor.ui.editor.redraw();
            }
            "live-log" | "log-compare" => {
                let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
                let path = temp.path().join("delivery.log");
                let mut text = String::from(
                    "14:08:14   INFO  delivery worker started\n14:08:16   DEBUG loading configuration\n",
                );
                for i in 10..24 {
                    text.push_str(&format!(
                        "14:09:{i}   ERROR timeout fetching shipment Q-{i}    retry 2/3\n"
                    ));
                }
                std::fs::write(&path, text).map_err(|e| e.to_string())?;
                self.scratch = Some(temp);
                editor.follow_path(path);
                let id = editor.document().id;
                if let Some(crate::workbench::Utility::Log(log)) = editor
                    .pages
                    .get_mut(&id)
                    .and_then(|page| page.utility.as_mut())
                {
                    log.qa_filter("error");
                }
            }
            "markdown" => {
                editor.new_tab();
                editor.document().buffer.set_text("## Deployment notes\n\nRelease **0.4.7** is ready for review.\n\n### Verification\n\n- [x] Compare source files\n- [x] Check the release build\n- [ ] Publish the changelog\n\n> Keep the previous build until verification is complete.\n\n```rust\nlet version = env!(\"CARGO_PKG_VERSION\");\n```\n");
                editor.action(Action::PreviewMarkdown);
            }
            "scratchpad" => {
                let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
                editor.scratch_path = Some(temp.path().join("Scratchpad.md"));
                self.scratch = Some(temp);
                editor.action(Action::Scratchpad);
            }
            "compare-saved" | "compare-clipboard" => {
                if self.state == "compare-saved" {
                    editor.document().buffer.replace(0..0, "// draft\n");
                    editor.compare_saved();
                } else {
                    app::copy("temporary clipboard contents");
                    editor.compare_clipboard();
                }
            }
            "json-changes" | "json-reveal" => {
                for (name, price, status) in [
                    ("orders.json", 215, "Processing"),
                    ("updated.json", 245, "Shipped"),
                ] {
                    let body = format!(
                        "{{\n  \"orderId\": 1004,\n  \"shipment\": {{\n    \"destination\": \"東京\",\n    \"price\": {price},\n    \"status\": \"{status}\"\n  }}\n}}\n"
                    );
                    let id = editor.next_id();
                    editor
                        .documents
                        .push(Document::untitled(id, name.into(), &body, false));
                }
                editor.activate(editor.documents.len() - 1);
                editor.compare_document(editor.documents[editor.documents.len() - 2].id);
            }
            "split-input" => Self::check_split_input(editor)?,
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "compare-arrows" | "compare-spacing" => self.start_compare_input(editor)?,
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "csv-large" | "csv-menu" => self.prepare_csv(editor).map_err(|e| e.to_string())?,
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "footer-controls" => {
                editor.set_editor_size(15);
                if editor.word_wrap {
                    editor.action(Action::ToggleWrap);
                }
                editor.update_status();
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "appearance-input" | "theme-list" | "section-cycle" => editor.action(Action::Settings),
            "compare-input" => self.start_compare_input(editor)?,
            "compare-key" | "csv-key" | "saved-rule" => {
                for side in 0..2 {
                    let mut body = String::from("{\n  \"orders\": [\n");
                    for n in 0..12 {
                        let id = if side == 0 { 1001 + n } else { 1012 - n };
                        let price = if side == 1 && id == 1004 { 245 } else { 215 };
                        let stamp = if side == 0 { "08:15" } else { "14:30" };
                        if n > 0 {
                            body.push_str(",\n")
                        }
                        body.push_str(&format!(
                            r#"    {{"orderId": {id}, "price": {price}, "timestamp": "{stamp}"}}"#
                        ));
                    }
                    body.push_str("\n  ]\n}\n");
                    let name = if self.state == "csv-key" {
                        body = "orderId,price,timestamp,destination\n".into();
                        for n in 0..12 {
                            let id = if side == 0 { 1001 + n } else { 1012 - n };
                            let amount = if side == 1 && id == 1004 { 245 } else { 215 };
                            let when = if side == 0 { "09:12" } else { "13:28" };
                            body.push_str(&format!("{id},{amount},{when},\"Austin, TX\"\n"));
                        }
                        ["orders.csv", "updated.csv"][side]
                    } else {
                        ["orders.json", "updated.json"][side]
                    };
                    let id = editor.next_id();
                    editor
                        .documents
                        .push(Document::untitled(id, name.into(), &body, false));
                }
                editor.activate(editor.documents.len() - 1);
                editor.compare_document(editor.documents[editor.documents.len() - 2].id);
            }
            "macro-picker" => {
                for (name, shortcut, step) in [
                    (
                        "Capitalize headings",
                        Some(1),
                        crate::tools::Tool::Uppercase,
                    ),
                    ("Format payload", Some(2), crate::tools::Tool::JsonFormat),
                    ("Normalize case", None, crate::tools::Tool::Lowercase),
                ] {
                    editor.library.macros.push(crate::recipe::Named {
                        name: name.into(),
                        shortcut,
                        value: vec![crate::recipe::Step::Tool(step)],
                    });
                }
                editor.action(Action::PlayMacro);
            }
            "macro-workspace" => {
                let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
                let root = temp.path().canonicalize().map_err(|e| e.to_string())?;
                let paths = ["orders.txt", "returns.txt"].map(|name| root.join(name));
                for path in &paths {
                    std::fs::write(path, "alpha\nbeta\n").map_err(|e| e.to_string())?;
                    let id = editor.next_id();
                    editor.documents.push(Document::loaded(
                        id,
                        crate::files::load(path, None).map_err(|e| e.to_string())?,
                    ));
                }
                editor.restoring = Some(crate::session::Workspace {
                    name: "Text cleanup".into(),
                    layout: None,
                    root: None,
                    selected: paths[0].clone(),
                    split: Some(paths[1].clone()),
                    paths: paths.into_iter().map(|p| (p, 0)).collect(),
                });
                editor.finish_workspace();
                editor.action(Action::StartMacro);
                editor.action(Action::Tool(crate::tools::Tool::Uppercase));
                self.scratch = Some(temp);
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "project-spelling" => {
                let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
                let path = dir.path().join("Review.md");
                std::fs::write(
                    dir.path().join(".editorconfig"),
                    "root=true\n[*.md]\nspelling_language=en-GB\n",
                )
                .map_err(|e| e.to_string())?;
                std::fs::write(&path, "The colour of the harbour at dusk.\n")
                    .map_err(|e| e.to_string())?;
                let id = editor.next_id();
                editor.documents.push(Document::loaded(
                    id,
                    crate::files::load(&path, None).map_err(|e| e.to_string())?,
                ));
                editor.activate(editor.documents.len() - 1);
                editor.action(Action::Spelling);
                editor.ui.palette_input.set_value("en-");
                editor.refresh_palette(true);
                self.scratch = Some(dir);
            }
            "pdf-busy" => {
                use std::fmt::Write;
                let mut report = String::new();
                for row in 1..=7200 {
                    writeln!(
                        report,
                        "Order {row:04}    Product summary    Quantity    Price     Total"
                    )
                    .unwrap();
                }
                editor.open_draft("Report.txt".into(), &report);
                let started = Instant::now();
                let (text, tabs) = editor.printable().map_err(str::to_string)?;
                editor
                    .start_pdf(&self.capture.with_extension("pdf"), text, tabs)
                    .map_err(|e| e.to_string())?;
                eprintln!(
                    "PDF export returned to editor in {:.3} ms",
                    started.elapsed().as_secs_f64() * 1000.
                );
                let doc = editor.document();
                let end = doc.buffer.len();
                doc.buffer.replace(end..end, "Edited after export\n");
            }
            "pdf-folded" => {
                let selected = "# First\nCafé\n## Nested\n東京\n# Last\nFinal line";
                editor.open_draft("Review.md".into(), selected);
                editor.fold_action(Action::FoldAll);
                let view = editor.editor_buffer();
                if view.text() != "# First\n# Last\n" {
                    return Err(format!("Unexpected folded headings {:?}", view.text()));
                }
                let end = view.len();
                view.select(1..end);
                let (partial, _) = editor.printable().map_err(str::to_string)?;
                if partial != selected[1..selected.find("Final line").unwrap()] {
                    return Err(format!(
                        "Partial selection leaked a folded section: {partial:?}"
                    ));
                }
                view.select(0..end);
                let (text, tabs) = editor.printable().map_err(str::to_string)?;
                if text != selected || editor.selection() != Some(0..selected.len() as i32) {
                    return Err("Select All omitted the final folded body".into());
                }
                editor
                    .start_pdf(&self.capture.with_extension("pdf"), text, tabs)
                    .map_err(|e| e.to_string())?;
                editor.ui.clips.remember("Reviewed 東京".into());
                editor.insert_text(Action::Clips, 0);
                if editor.editor_buffer().text() != selected
                    || editor.document().buffer.text() != selected
                    || editor.selection() != Some(0..selected.len() as i32)
                {
                    return Err("Paste did not reveal exactly the selected source".into());
                }
                editor.insert_text(Action::Clips, 0);
                if editor.document().buffer.text() != "Reviewed 東京" {
                    return Err("Second Paste left old text".into());
                }
                editor.action(Action::Undo);
                if editor.document().buffer.text() != selected {
                    return Err("Undo after reviewed Paste lost hidden lines".into());
                }
                let doc = editor.document();
                let end = doc.buffer.len();
                doc.buffer.replace(end..end, "\nEdited after export\n");
                editor.select(0..end);
                eprintln!(
                    "PASS nested and trailing folded selections, paste review, retry and Undo"
                );
            }
            "pdf-selection" => {
                let prefix = "Exclude this heading\n\n";
                let selected = "Selected passage\nCafé   한국어   東京\nनमस्ते   କି   தமிழ்\n";
                editor.open_draft(
                    "Report.txt".into(),
                    &format!("{prefix}{selected}\nExclude this footer\n"),
                );
                editor.select(prefix.len() as i32..(prefix.len() + selected.len()) as i32);
                let (text, tabs) = editor.printable().map_err(str::to_string)?;
                if text != selected {
                    return Err("Wrong PDF selection".into());
                }
                editor
                    .start_pdf(&self.capture.with_extension("pdf"), text, tabs)
                    .map_err(|e| e.to_string())?;
                let doc = editor.document();
                let end = doc.buffer.len();
                doc.buffer.replace(end..end, "Edited after export\n");
            }
            "project-style" => {
                let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
                let root = dir.path().canonicalize().map_err(|e| e.to_string())?;
                let path = root.join("route4.rs");
                std::fs::write(root.join(".editorconfig"),"root = true\n[unused{-500000..999999}]\nindent_size=7\n[route{-250000..500000}.{rs,ts}]\nindent_style=space\nindent_size=2\ntrim_trailing_whitespace=true\nend_of_line=crlf\ninsert_final_newline=true\n").map_err(|e|e.to_string())?;
                std::fs::write(
                    &path,
                    "fn route() {\n\tlet city = \"Zürich\";  \u{2003}\n\tprintln!(\"{city}\");\n}",
                )
                .map_err(|e| e.to_string())?;
                let id = editor.next_id();
                editor.documents.push(Document::loaded(
                    id,
                    crate::files::load(&path, None).map_err(|e| e.to_string())?,
                ));
                editor.activate(editor.documents.len() - 1);
                editor.action(Action::ProjectStyle);
                if !editor.style_pending {
                    return Err("EditorConfig worker did not start".into());
                }
                editor.document().buffer.replace(0..0, "// unsaved\n");
                self.scratch = Some(dir);
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "timeline-many" | "timeline-picker" | "timeline-repeat" | "timeline-remaining" => {
                self.setup_timeline(editor).map_err(|e| e.to_string())?
            }
            "timeline-blocks" => {
                let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
                let preview=(|| -> io::Result<_> {
                    use crate::folder::{self,timeline};
                    let root=temp.path().canonicalize()?;
                    let path=root.join("shipments.txt");
                    let history=root.join("history");
                    std::fs::write(&path,"Order 104\nStatus: shipped\nDestination: Munich\n\nOrder 221\nStatus: shipped\nDestination: Osaka\n")?;
                    let request=folder::Request {root,query:"Status: shipped".into(), replacement:"Status: delivered\nConfirmed: yes".into(), include:"*.txt".into(), options:Default::default()};
                    let edits=folder::preview(&request,&Default::default(),&Default::default())?;
                    let changed=folder::apply(&request,&edits.files,&[0],None);
                    timeline::record(&history,&changed.undo)?;
                    drop(changed);
                    let entry=timeline::list(&history)?.pop().ok_or_else(||io::Error::other("Missing block journal"))?.1;
                    timeline::review(&entry)
                })().map_err(|e|e.to_string())?;
                if preview.line_selection() != [vec![true, true]] || !preview.files[0].has_blocks()
                {
                    return Err("Multiline replacements cannot be selected independently".into());
                }
                editor.show_undo(Vec::new(), Ok(preview));
                editor.folder_event(crate::folder_ui::Event::Row(0, 1));
                editor.qa_check_line_keys([true, false])?;
                eprintln!("PASS reopened multiline batch with independently selectable blocks");
                self.scratch = Some(temp);
            }
            "timeline-moved" => {
                let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
                let preview = (|| -> io::Result<_> {
                    use crate::folder::{self, timeline};
                    let root = temp.path().canonicalize()?;
                    let history = root.join("history");
                    let path = root.join("orders.txt");
                    let body = "Order   Status      Amount\nA104    pending     104.20\nB221    shipped     110.50\nC805    pending      78.00\nEnd of orders\n";
                    std::fs::write(&path,body)?;
                    let request=folder::Request {root,query:"pending".into(), replacement:"paid   ".into(),
                        include:"*.txt".into(),options: Default::default()};
                    let edits = folder::preview(&request,&Default::default(),&Default::default())?;
                    let changed = folder::apply(&request,&edits.files,&[0],None);
                    timeline::record(&history,&changed.undo)?;
                    drop(changed);
                    let entry = timeline::list(&history)?.pop().ok_or_else(||io::Error::other("No saved batch"))?.1;
                    std::fs::write(&path,format!("Orders for review\n\n{}",std::fs::read_to_string(&path)?))?;
                    timeline::review(&entry)
                })().map_err(|e|e.to_string())?;
                if preview.files.len() != 1
                    || preview.files[0].samples.iter().map(|s| s.line).ne([4, 6])
                {
                    return Err("Timeline did not show current line numbers".into());
                }
                editor.show_undo(Vec::new(), Ok(preview));
                editor.qa_review_moved()?;
                eprintln!("PASS moved timeline rows, explicit selection and undo gating");
                self.scratch = Some(temp);
            }
            "edit-results" | "batch-roundtrip" | "line-review" | "line-undo" => {
                let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
                let path = temp.path().canonicalize().map_err(|e| e.to_string())?;
                std::fs::write(
                    path.join("orders.txt"),
                    "A   pending   104.20\nB   shipped   110.50\nC   pending   78.00\n",
                )
                .map_err(|e| e.to_string())?;
                std::fs::write(path.join("returns.txt"), "D   pending   20.00\n")
                    .map_err(|e| e.to_string())?;
                self.scratch = Some(temp);
                editor.open_folder_replace(false);
                editor.qa_search_folder(&path, "pending");
            }
            "local-history" => {
                let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
                let dir = temp.path().canonicalize().map_err(|e| e.to_string())?;
                let path = dir.join("orders.json");
                let sample = |city: &str, price: u32| {
                    format!(
                        "{{\n    \"tracking\": \"AE-1002\",\n    \"origin\": \"Mumbai\",\n    \"destination\": \"{city}\",\n    \"price\": {price},\n    \"weightKg\": 12.5,\n    \"status\": \"In transit\"\n}}\n"
                    )
                };
                let folder = dir.join("history");
                for (city, price) in [("Jaipur", 187), ("Pune", 208)] {
                    std::fs::write(&path, sample(city, price)).map_err(|e| e.to_string())?;
                    let source = crate::files::load(&path, None).map_err(|e| e.to_string())?;
                    crate::history::capture(&folder, &path, &source.stamp, source.format.encoding)
                        .map_err(|e| e.to_string())?;
                }
                std::fs::write(&path, sample("Delhi", 224)).map_err(|e| e.to_string())?;
                let id = editor.next_id();
                editor.documents.push(Document::loaded(
                    id,
                    crate::files::load(&path, None).map_err(|e| e.to_string())?,
                ));
                editor.activate(editor.documents.len() - 1);
                let list =
                    Arc::new(crate::history::versions(&folder, &path).map_err(|e| e.to_string())?);
                if list.len() != 2 {
                    return Err("Versions missing".into());
                }
                editor.handle(Message::HistoryText(
                    id,
                    path,
                    "Local · orders.json".into(),
                    crate::history::read(&list[0]),
                    list,
                    0,
                ));
                self.scratch = Some(temp);
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "path-open" | "tab-new" => {}
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "navigation" => {
                editor.jump_to_line(15);
                editor.activate(3);
                editor.jump_to_line(2);
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "tab-switch" => self.prepare_tab_switch(editor)?,
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "tab-drag" => {
                editor.documents[0].pinned = true;
                for n in 1..=12 {
                    let id = editor.next_id();
                    editor.documents.push(Document::untitled(
                        id,
                        format!("Report-{n}.csv"),
                        "",
                        false,
                    ));
                }
                editor.activate(1);
            }
            "multi-move" => cursor_flow::prepare_movement(editor)?,
            "multi-log" => cursor_flow::prepare_log(editor)?,
            "tab-overflow" => {
                let examples = [
                    "routes.ts",
                    "metrics.py",
                    "cargo.sql",
                    "CargoService.java",
                    "config.json",
                    "CargoService.old.java",
                    "main.rs",
                    "website.html",
                ];
                while editor.documents.len() < 100 {
                    let i = editor.documents.len();
                    let id = editor.next_id();
                    let label = if i < 92 {
                        format!("Document-{i}.txt")
                    } else {
                        examples[i - 92].to_owned()
                    };
                    editor
                        .documents
                        .push(Document::untitled(id, label, "", false));
                }
                editor.activate(99);
                let active = editor.active;
                let reduced = crate::motion::reduced();
                crate::motion::reduce_motion(true);
                let start = Instant::now();
                for direction in [-1, 1, -1, 1] {
                    for _ in 0..50 {
                        editor.handle(Message::ScrollTabs(direction));
                    }
                }
                eprintln!(
                    "Tab wheel 100 documents 200 steps {:.3} ms",
                    start.elapsed().as_secs_f64() * 1000.
                );
                if editor.ui.tab_offset == 0 {
                    return Err("Tab overflow missing".into());
                }
                let old = editor.ui.tab_offset;
                editor.handle(Message::ScrollTabs(-1));
                if editor.active != active || editor.ui.tab_offset + 1 != old {
                    return Err("Scroll changed active file".into());
                }
                let previous_x = editor
                    .ui
                    .qa_tab_button(active - 1)
                    .ok_or("Missing tab before pan")?
                    .x();
                let mut wheel = crate::motion::Steps::default();
                for _ in 0..36 {
                    let dx = wheel.advance(0.25, 1);
                    if dx != 0 {
                        editor.handle(Message::PanTabs(dx));
                    }
                }
                editor.ui.check_strip()?;
                if editor.active != active
                    || editor
                        .ui
                        .qa_tab_button(active - 1)
                        .ok_or("Missing panned tab")?
                        .x()
                        != previous_x - 9
                {
                    return Err("Sub-point scrolling skipped a tab or lost fractions".into());
                }
                editor.handle(Message::PanTabs(-9));
                if editor
                    .ui
                    .qa_tab_button(active - 1)
                    .ok_or("Missing tab after pan")?
                    .x()
                    != previous_x
                {
                    return Err("Precise reversal lost alignment".into());
                }
                editor.handle(Message::PanTabs(-100_000));
                if editor.ui.tab_offset != 0 || editor.active != active {
                    return Err("Tab strip did not stop at its leading edge".into());
                }
                editor.activate(active);
                editor.ui.check_strip()?;
                if editor.ui.qa_tab_button(active).is_none() {
                    return Err("Tab selection did not reveal the current document".into());
                }
                for file in &examples[3..] {
                    editor.ui.qa_tab_caption(file)?;
                }
                let original_x = editor.ui.qa_tab_caption("website.html")?;
                editor.ui.editor.insert("x");
                editor.refresh_tabs();
                if !editor.document().dirty()
                    || editor.ui.qa_tab_caption("website.html")? != original_x
                {
                    return Err("First edit moved the tab close button".into());
                }
                editor.action(Action::Undo);
                editor.refresh_tabs();
                if editor.document().dirty()
                    || editor.ui.qa_tab_caption("website.html")? != original_x
                {
                    return Err("Undo moved the tab close button or left the document dirty".into());
                }
                eprintln!("PASS measured filenames and stable close after editing and undo");
                eprintln!("PASS tab gesture, clipped hit targets, precise reversal and reveal");
                crate::motion::reduce_motion(reduced);
                let next = crate::actions::shortcuts::resolve(
                    editor.ui.profile.get(),
                    fltk::enums::Key::from_char('`'),
                    fltk::enums::Shortcut::Command,
                    "`",
                )
                .ok_or("Missing grave shortcut")?;
                editor.action(next);
                if editor.active != 0 || editor.ui.tab_offset != 0 {
                    return Err("Next tab did not wrap".into());
                }
                let previous = crate::actions::shortcuts::resolve(
                    editor.ui.profile.get(),
                    fltk::enums::Key::from_char('~'),
                    fltk::enums::Shortcut::Command | fltk::enums::Shortcut::Shift,
                    "~",
                )
                .ok_or("Missing tilde shortcut")?;
                editor.action(previous);
                if editor.active != active || editor.ui.tab_offset == 0 {
                    return Err("Previous tab did not reveal final file".into());
                }
                let first = editor
                    .ui
                    .qa_tab_button(editor.ui.tab_offset)
                    .ok_or("First visible tab missing")?;
                let last = editor
                    .ui
                    .qa_tab_button(active)
                    .ok_or("Active tab missing")?;
                if first.y() != last.y()
                    || editor.ui.tab_index_at(first.x() + 5, first.y() + 5)
                        != Some(editor.ui.tab_offset)
                    || editor.ui.tab_index_at(last.x() + 5, last.y() + 5) != Some(active)
                    || editor.ui.tab_index_at(10, editor.ui.editor.y()).is_some()
                    || editor.ui.editor.y() != editor.ui.workbench_bounds().1
                {
                    return Err("Extra row between tabs and editor".into());
                }
                eprintln!(
                    "PASS horizontal tab offset, grave and tilde wraparound, single row flush with editor"
                );
            }
            "compare-large"
            | "compare-dense"
            | "compare-dense-unified"
            | "compare-64"
            | "compare-records"
            | "compare-128" => {
                let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
                let block = if self.state.starts_with("compare-dense") {
                    compare_copy::records(1 << 19)
                } else if self.state == "compare-records" {
                    compare_copy::records(2 << 20)
                } else if matches!(self.state.as_str(), "compare-64" | "compare-128") {
                    if self.state == "compare-128" {
                        "record,12345678,123456789012345\n".repeat(4 * 1024 * 1024)
                    } else {
                        "record,12345678\n".repeat(4 * 1024 * 1024)
                    }
                } else {
                    "record,1234567\n".repeat(1024 * 1024)
                };
                for title in ["original.txt", "modified.txt"] {
                    let path = temp.path().join(title);
                    if self.state.starts_with("compare-dense") && title == "modified.txt" {
                        let mut other = block.clone().into_bytes();
                        for row in other.as_chunks_mut::<64>().0 {
                            row[22..31].copy_from_slice(b"000999.99");
                        }
                        std::fs::write(&path, other).map_err(|e| e.to_string())?;
                    } else {
                        std::fs::write(&path, &block).map_err(|e| e.to_string())?;
                    }
                    if self.state == "compare-records" && title == "modified.txt" {
                        compare_copy::move_record(&path, &block).map_err(|err| err.to_string())?;
                    } else if matches!(self.state.as_str(), "compare-64" | "compare-128")
                        && title == "modified.txt"
                    {
                        use std::io::{Seek, Write};
                        let mut f = std::fs::OpenOptions::new()
                            .write(true)
                            .open(&path)
                            .map_err(|e| e.to_string())?;
                        for at in [1, 2_000_000, 4_000_000] {
                            f.seek(std::io::SeekFrom::Start(
                                at * if self.state == "compare-128" { 32 } else { 16 },
                            ))
                            .map_err(|e| e.to_string())?;
                            f.write_all(b"change").map_err(|e| e.to_string())?;
                        }
                    }
                    let started = Instant::now();
                    let file = crate::files::load(&path, None).map_err(|e| e.to_string())?;
                    let read = started.elapsed();
                    #[cfg(all(indexed_binding, feature = "desktop-qa"))]
                    let source = file.text.as_ptr();
                    let attach = Instant::now();
                    let doc = Document::loaded(editor.next_id(), file);
                    let attach = attach.elapsed();
                    #[cfg(all(indexed_binding, feature = "desktop-qa"))]
                    if !doc.buffer.qa_import(source) {
                        return Err(format!("Unexpected copy when importing {title}"));
                    } else {
                        eprintln!("PASS native import shares original allocation for {title}");
                    }
                    eprintln!(
                        "Compare source {title} read {:.3} ms, editable buffer {:.3} ms",
                        read.as_secs_f64() * 1000.,
                        attach.as_secs_f64() * 1000.
                    );
                    editor.documents.push(doc);
                }
                drop(block);
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                native::log_peak_rss("Compare fixture");
                self.scratch = Some(temp);
                editor.activate(editor.documents.len() - 1);
                editor.compare_document(editor.documents[editor.documents.len() - 2].id);
            }
            "compare" | "compare-hit" | "compare-click" | "compare-scroll" | "compare-transfer" => {
                editor.open(self.root.join("src/main/java/CargoService.java"));
                self.compare_pending = true;
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "git-hunks" | "git-pages" | "git-pages-small" | "git-file-scope" | "git-page-keys" => {
                self.prepare_git(editor)?
            }
            "history" | "history-keys" | "changes-keys" | "history-branch" | "history-click"
            | "changes" | "history-switch" | "history-pages" => {
                if let Some(root) = crate::workbench::git::worktree(&self.root) {
                    editor.trusted_repositories.insert(root);
                }
                editor.action(
                    if !matches!(self.state.as_str(), "changes" | "changes-keys") {
                        Action::GitHistory
                    } else {
                        Action::GitChanges
                    },
                );
            }

            "merge-compact"
            | "merge-compact-choice"
            | "merge-compact-ready"
            | "merge-compact-stale"
            | "merge-keys"
            | "merge-note"
            | "merge-apply"
            | "merge-stale"
            | "merge-local"
            | "merge-restart"
            | "merge-large"
            | "merge-alert"
            | "merge-missing"
            | "merge-incomplete" => self.start_review(editor)?,
            "disk-review" | "disk-conflict" => {
                let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
                let path = temp.path().join("manifest.txt");
                std::fs::write(&path, "Status: Pending\nPrice: 120\n")
                    .map_err(|e| e.to_string())?;
                let doc = Document::loaded(
                    editor.next_id(),
                    crate::files::load(&path, None).map_err(|e| e.to_string())?,
                );
                editor.documents.push(doc);
                editor.activate(editor.documents.len() - 1);
                editor.document().buffer.replace(8..15, "Shipped");
                std::fs::write(
                    &path,
                    if self.state == "disk-conflict" {
                        "Status: Cancelled\nPrice: 120\n"
                    } else {
                        "Status: Pending\nPrice: 125\n"
                    },
                )
                .map_err(|e| e.to_string())?;
                self.scratch = Some(temp);
                editor.action(Action::ReviewDisk);
            }
            "stack-trace" => {
                editor.open_draft("Application.log".into(), "2026-11-11 09:25:30  INFO  Cargo worker started\n2026-11-11 09:25:30  INFO  Loading shipments\n2026-11-11 09:25:32  WARN  Missing tracking number\n2026-11-11 09:25:33  ERROR Shipment not found\n    at cargo.ShipmentService.find(ShipmentService.java:42)\n    at cargo.CargoController.get(CargoController.java:18)\nCaused by: RecordMissingException\n    at storage.Shipments.lookup(Shipments.java:64)");
                if editor.document().language() != "Log" {
                    return Err("Missing log language".into());
                }
            }
            "window-cycle" => {
                editor.move_cursor(80);
                editor.ui.window.iconize();
            }
            "table" | "table-range" | "table-paste" | "table-compact" => {
                if self.state == "table-compact" {
                    editor.ui.window.set_size(790, 425);
                    editor
                        .ui
                        .set_branch(Some("feature/workspace/review-imported-customer-orders"));
                    editor.ui.update_available(true);
                }
                editor.open_draft("Shipments.csv".into(),"Tracking,Destination,Weight (kg),Price,Status\nAE-1001,New York,51.4,470,Delivered\nAE-1002,Delhi,12.5,165,In transit\nAE-1003,Paris,38.7,210,Pending\nAE-1004,London,87.0,510,In transit");
                let source = editor.active;
                let before = editor.document().buffer.text();
                editor.action(Action::Table);
                let id = editor.document().id;
                if !editor.grids.contains_key(&id) {
                    return Err("Grid did not open".into());
                }
                let mut grid = editor.grids[&id].qa_table();
                grid.set_selection(2, 3, 2, 3);
                grid.set_col_width(1, 218);
                editor.edit_cell(id, 2, 3, Some("187".into()));
                if editor.documents[source].buffer.text() != before.replace("165", "187") {
                    return Err("Cell changed an unrelated field".into());
                }
                editor.action(Action::Undo);
                if editor.documents[source].buffer.text() != before {
                    return Err("Cell undo failed".into());
                }
                editor.action(Action::Redo);
                if editor.documents[source].buffer.text() != before.replace("165", "187") {
                    return Err("Cell redo failed".into());
                }
                if grid.get_selection() != (2, 3, 2, 3)
                    || grid.col_width(1) != 218
                    || editor.grids[&id].selected_text()? != "187"
                {
                    return Err("Table lost active cell or custom column width".into());
                }
                eprintln!("PASS table source, edit, undo, redo");
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                {
                    row_flow::table(editor, self.state == "table-range")?;
                    if self.state == "table" {
                        editor.grids.get_mut(&id).unwrap().qa_pin_headers();
                        if editor.documents[source].buffer.text() != before.replace("165", "187") {
                            return Err("Pinning table headers changed source text".into());
                        }
                    }
                }
            }
            "writing" => {
                editor.jump_to_line(12);
                editor.action(Action::Bookmark);
                if editor.document().buffer.bookmarks() != [12] {
                    return Err("Bookmark line mismatch".into());
                }
                editor.document().buffer.replace(0..0, "// test\n");
                if editor.document().snapshot().bookmarks != [13] {
                    return Err("Bookmark did not follow the source".into());
                }
                editor.action(Action::Undo);
                if editor.document().buffer.bookmarks() != [12] {
                    return Err("Bookmark did not follow undo".into());
                }
                editor.jump_to_line(12);
                editor.jump_to_line(16);
                editor.action(Action::Back);
                if editor
                    .document()
                    .buffer
                    .line_and_column(editor.cursor_position())
                    .0
                    != 12
                {
                    return Err("Navigate back failed".into());
                }
                editor.action(Action::Forward);
                if editor
                    .document()
                    .buffer
                    .line_and_column(editor.cursor_position())
                    .0
                    != 16
                {
                    return Err("Navigate forward failed".into());
                }
                editor.action(Action::Writing);
                editor.action(Action::Writing);
                if editor.ui.writing.get() {
                    return Err("Writing mode did not close".into());
                }
                editor.action(Action::Writing);
                eprintln!("PASS bookmark, back/forward and writing round trip");
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "paste-tree" | "paste-rows" => {}
            "paste-special" => {
                let d = editor.document();
                editor.paste_choices(
                    d.id,
                    d.buffer.revision(),
                    editor.cursor_position(),
                    editor.selection(),
                    "id\tprice\n1\t20\n2\t10".into(),
                );
            }
            "remap" | "native-menu" => {
                editor.action(Action::Remap);
                editor.ui.palette_input.set_value("Quick Open");
                editor.refresh_palette(true);
                editor.pick_palette(0);
            }
            "spelling" => {
                editor.open_draft(
                    "Review.txt".into(),
                    "The quick brown fox jumpped over the lazy dog.",
                );
                #[cfg(target_os = "macos")]
                {
                    let langs = crate::spelling::languages();
                    let lang = langs
                        .iter()
                        .find(|s| s.starts_with("en"))
                        .ok_or("No English dictionary")?;
                    let issues = crate::spelling::native("🌊 The quik brown fox.", lang);
                    if !issues
                        .iter()
                        .any(|x| &"🌊 The quik brown fox."[x.range.clone()] == "quik")
                    {
                        return Err("Incorrect spelling range after emoji".into());
                    }
                    editor.check_spelling(lang.clone());
                    eprintln!(
                        "PASS macOS spelling and emoji offset, {} dictionaries",
                        langs.len()
                    );
                }
            }
            "operators" | "operators-plain" => {
                let sample = concat!(
                    "const active = orders.filter(order => order.status !== 'cancelled');\n",
                    "const total = active.reduce((sum, order) => sum + order.amount, 0);\n",
                    "\n",
                    "if (total >= limit && active.length != 0) {\n",
                    "    notify(account, total);\n",
                    "}\n\n",
                    "fn discount(price: u64) -> u64 {\n",
                    "    if price <= 500 { price } else { price / 2 }\n",
                    "}\n\n",
                    "2026-05-20T09:30:01Z  incoming request  /api/orders/1420  status=200\n",
                );
                editor.open_draft("Operators.txt".into(), sample);
                editor.move_cursor(0);
                app::flush();
                let expected = self.state == "operators";
                let end = sample.find('\n').unwrap() as i32;
                let point = editor.ui.editor.position_to_xy(end);
                let rev = editor.document().buffer.revision();
                for enabled in [!expected, expected] {
                    if editor.preferences.ligatures.get() != enabled {
                        editor.action(Action::ToggleLigatures);
                    }
                    app::flush();
                    if editor.document().buffer.revision() != rev
                        || editor.ui.editor.position_to_xy(end) != point
                        || point.0 <= editor.ui.editor.x()
                        || editor.ui.editor.insert_position() != 0
                        || *editor.preferences.font.borrow() != crate::fonts::bundled_name(enabled)
                    {
                        return Err(
                            "Ligatures changed text, caret, font label or line width".into()
                        );
                    }
                }
                eprintln!("PASS font switch preserved caret, revision and operator line width");
            }
            "international" => {
                let s = "English · AirEdit\n\nहिन्दी · नमस्ते दुनिया\nଓଡ଼ିଆ · ନମସ୍କାର\nবাংলা · নমস্কার\nதமிழ் · வணக்கம்\n\nالعربية · مرحبا بالعالم\nעברית · שלום עולם\n한국어 · 안녕하세요\n日本語 · こんにちは\n\n👩🏽‍💻   🌏   🇮🇳   🏏";
                editor.open_draft("Scripts.txt".into(), s);
                if editor.document().buffer.text() != s {
                    return Err("Multilingual text corrupted".into());
                }
                eprintln!("PASS multilingual byte round trip");
            }
            "layout-picker" => editor.layout_choices(),
            "json-tree" => {
                editor.open_draft("Shipments.json".into(),r#"{"shipments":[{"id":1001,"origin":"Mumbai","value":2100},{"id":1002,"origin":"Boston","value":5510}]}"#);
                editor.json_tree(
                    editor.document().id,
                    editor.document().buffer.revision(),
                    vec![0, 0, 0],
                );
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "scratch-return" => self.setup_return(editor)?,
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "scratch-escape" => self.start_escape(editor)?,
            "scratch-focus" => self.check_scratch_focus(editor)?,
            "scratch-shortcut" => {
                let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
                editor.scratch_path = Some(temp.path().join("Scratchpad.md"));
                self.scratch = Some(temp);
                editor.capture.configure(editor.sender, Some('J'))?;
                editor.capture_text(crate::capture::chord('J')?.id());
                editor.capture.previous_app = None;
                editor.capture.configure(editor.sender, None)?;
                eprintln!("PASS global shortcut register, dispatch and unregister");
            }
            "private" => {
                privacy::check(editor)?;
                editor.action(Action::Private);
                editor.document().buffer.set_text("Confidential draft");
                if !editor.document().private
                    || editor.recovery_snapshot().tabs.iter().any(|d| {
                        d.text.as_deref() == Some("Confidential draft")
                            || d.name == editor.document().name
                    })
                {
                    return Err("Private draft escaped".into());
                }
                editor.action(Action::StartMacro);
                editor.select(0..12);
                editor.action(Action::Clip);
                editor.action(Action::SaveSnippet);
                editor.unselect();
                let private_id = editor.document().id;
                let count = editor.documents.len();
                editor.compare_fragment(private_id, "Clipboard", "sample".into());
                if editor.ui.clips.get(0).is_some() || editor.documents.len() != count {
                    return Err("Private clipboard or comparison escaped".into());
                }
                editor.action(Action::JsonTools);
                editor.action(Action::Table);
                editor.action(Action::Spelling);
                editor.action(Action::ExportPdf);
                if editor.printable().is_ok() || editor.pdf_path.is_some() {
                    return Err("Private content could be printed or exported as PDF".into());
                }
                if editor.document().id != private_id {
                    return Err("Private export bypass".into());
                }
                editor.ui.find.set_value("private search");
                editor.activate(0);
                if !editor.ui.find.value().is_empty() {
                    return Err("Private search text leaked".into());
                }
                editor.activate(editor.documents.len() - 1);
                if editor.recorder.active || !editor.recovery_snapshot().snippets.is_empty() {
                    return Err("Private command bypass".into());
                }
                eprintln!("PASS private tab excluded from recovery");
                privacy::start_recording(editor)?;
            }
            "indentation" => self.start_indent_picker(editor)?,

            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "search-delay" | "search-slow" => {
                self.setup_search_delay(editor).map_err(|e| e.to_string())?
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "search-limits" => self.setup_search_limits(editor)?,
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "search-stream" => self
                .setup_search_stream(editor)
                .map_err(|err| err.to_string())?,
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "search-locations" => self
                .setup_locations(editor)
                .map_err(|err| err.to_string())?,
            "search-filters" => editor.action(Action::SearchAll),
            "everywhere" | "search-settings" | "search-commands" | "small-settings" => {
                self.tested_key = if self.state == "small-settings" {
                    editor.preferences.minimap.get()
                } else {
                    editor.word_wrap
                };
                editor.action(Action::SearchAll);
                if self.state == "search-settings" {
                    editor.move_palette(-2);
                    editor.pick_palette(usize::MAX);
                    if editor.ui.palette_input.value() != "settings:"
                        || !editor.ui.palette_input.has_focus()
                    {
                        return Err(
                            "Selecting the Settings filter did not keep insertion focus".into()
                        );
                    }
                }
                editor
                    .ui
                    .palette_input
                    .set_value(match self.state.as_str() {
                        "small-settings" => "settings:minimap",
                        "search-settings" => "settings:word wrap",
                        "search-commands" => "commands:open",
                        _ => "shipment",
                    });
                editor.refresh_palette(true);
                if matches!(self.state.as_str(), "search-settings" | "small-settings") {
                    editor.pick_palette(usize::MAX);
                }
            }
            #[cfg(debug_assertions)]
            "command-icons" => {
                use crate::icons::{Control, Size};
                use fltk::{draw, enums::Font, frame::Frame};
                let colors = editor.ui.colors.get();
                let window = &mut editor.ui.window;
                window.begin();
                let mut sheet = Frame::new(0, 0, window.width(), window.height(), None);
                window.end();
                if Control::ALL.len() > 90 {
                    return Err("Expand the icon fixture".into());
                }
                eprintln!("Icon grid: {} controls", Control::ALL.len());
                sheet.draw(move |frame| {
                    draw::set_draw_color(colors.paper);
                    draw::draw_rectf(0, 0, frame.w(), frame.h());
                    draw::set_font(Font::Helvetica, 12);
                    for (idx, icon) in Control::ALL.iter().enumerate() {
                        let x = 14 + idx as i32 % 6 * 193;
                        let y = 28 + idx as i32 / 6 * 48;
                        for (offset, size) in
                            [(12, Size::Small), (37, Size::Compact), (62, Size::Standard)]
                        {
                            icon.draw((x + offset, y), size, colors.theme, colors.ink, false);
                        }
                        draw::set_draw_color(colors.ink);
                        draw::draw_text(&format!("{icon:?}"), x + 81, y + 4);
                    }
                });
                window.redraw();
            }
            "palette" | "palette-shortcuts" => {
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                if self.state == "palette" {
                    for (label, key) in [
                        ("Format Document", "⌃⇧F"),
                        ("Format Selection", "⌃⇧S"),
                        ("Format SQL", "⌃⇧Q"),
                        ("Format JSON", "⌃⇧J"),
                        ("Format XML", "⌃⇧X"),
                    ] {
                        native::check_menu_key("Edit/Format", label, key)?;
                    }
                    native::check_menu_key("Edit/Indentation", "Change Indentation…", "⌃⇧I")?;
                    native::check_menu_layout()?;
                }
                editor.activate(2);
                editor.action(Action::Commands);
                editor
                    .ui
                    .palette_input
                    .set_value(if self.state == "palette" {
                        "format"
                    } else {
                        "open"
                    });
                editor.refresh_palette(true);
            }
            "sql-editor" => editor.activate(2),
            "tabs" => editor.activate(3),
            "tab-motion" => {
                editor.activate(0);
                editor.new_tab();
                if !crate::motion::reduced() && !editor.ui.check_strip()? {
                    return Err("New tab did not start a transition".into());
                }
            }
            "c-family" => {
                use crate::icons::FileIcon;
                let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
                let root = dir.path().canonicalize().map_err(|e| e.to_string())?;
                for (name, body) in [
                    ("Parser.c", "int main(void) { return 0; }"),
                    ("Scanner.cpp", "#include <vector>"),
                    ("Program.cs", "using System;"),
                ] {
                    let path = root.join(name);
                    std::fs::write(&path, body).map_err(|e| e.to_string())?;
                    let id = editor.next_id();
                    editor.documents.push(Document::loaded(
                        id,
                        crate::files::load(&path, None).map_err(|e| e.to_string())?,
                    ));
                }
                editor.root = Some(root);
                editor.start_index();
                editor.ui.set_project_open(true);
                editor.activate(editor.documents.len() - 1);
                editor.action(Action::SelectLanguage);
                editor.ui.palette_input.set_value("c");
                editor.refresh_palette(true);
                for icon in [FileIcon::C, FileIcon::Cpp, FileIcon::CSharp] {
                    if !(0..30).any(|index| editor.ui.qa_language_icon(index, icon)) {
                        return Err(format!("Missing language picker icon {icon:?}"));
                    }
                }
                self.scratch = Some(dir);
            }
            "language" => {
                editor.action(Action::SelectLanguage);
                editor.ui.palette_input.set_value("python");
                editor.refresh_palette(true);
                if !editor
                    .ui
                    .qa_language_icon(0, crate::icons::FileIcon::Python)
                {
                    return Err("The language picker did not show Python's Material icon".into());
                }
                editor.pick_palette(0);
                if editor.document().language() != "Python" {
                    return Err("The language selection did not apply".into());
                }
                editor.action(Action::SelectLanguage);
                eprintln!(
                    "PASS language icon renders with its entry and the picker applies the selection"
                );
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "dock-history" | "dock-changes" | "dock-json" | "dock-compare" | "file-chooser" => {
                self.start_docked_tool(editor)?
            }
            "workspace" | "sidebar" | "sidebar-scroll" | "file-filter" | "file-create"
            | "file-pair" | "pair-menu" | "pair-focus" | "file-side" | "pair-picker"
            | "pair-active" | "pair-folder" | "pair-delay" | "pair-blank" | "pair-charset"
            | "files-keys" | "files-fold" | "files-type" | "files-pan" | "files-bench" => {
                editor.ui.set_project_open(true)
            }
            "git-direct" => {
                if let Some(root) = crate::workbench::git::worktree(&self.root) {
                    editor.trusted_repositories.insert(root);
                }
                editor.action(Action::GitHistory);
            }
            "tab-menu" => editor.tab_menu(0),
            "tooltip" => editor.ui.qa_show_tooltip(),
            "find-files" | "find-navigation" | "replace-files" | "small-replace" | "long-paths" => {
                editor.ui.set_project_open(true);
                editor.open_folder_replace(matches!(
                    self.state.as_str(),
                    "replace-files" | "small-replace"
                ));
                editor.qa_search_folder(&self.root, "shipmentId");
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "native-panes" => {
                editor.ui.set_project_open(true);
                editor.action(Action::ToggleSplit);
                editor.move_cursor(7);
                editor.select(0..7);
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "native-popup" => {
                editor.activate(1);
                native::show_menu(editor);
                native::key(&editor.ui.window, "\u{f701}", 125, false)?;
                native::key(&editor.ui.window, "\r", 36, false)?;
            }
            "split" => {
                editor.ui.set_split(true);
                editor.open_other(2);
                editor.pane_names();
                editor.ui.qa_split_drag(98)?;
                editor.ui.adjust_split(Action::BalancePanes);
                editor.set_theme(if self.theme == Theme::White {
                    Theme::Slate
                } else {
                    Theme::White
                });
            }
            "json" | "dropdown" | "small-json" => {
                if self.state == "small-json" {
                    editor.ui.set_project_open(true);
                }
                let file = self.root.join("tracking.json");
                let source = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
                let id = editor.next_id();
                let page = crate::workbench::Page::json(
                    id,
                    &editor.ui.window,
                    &editor.ui.colors,
                    editor.sender,
                    &source,
                    editor.preferences.clone(),
                );
                editor.mount_identified_page(id, "JSON Tools".into(), page);
                let id = editor.document().id;
                let page = editor.pages.get_mut(&id).unwrap();
                let pad = page.json_pad.as_mut().unwrap();
                let mut kind = page.visual_choice.clone().unwrap();
                kind.set_value(1);
                kind.do_callback();
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                if !pad.qa_status().0 {
                    return Err("Valid JSON output unavailable".into());
                }
                if pad.output.text().contains('\n') || pad.output.len() == 0 {
                    return Err("Minify failed".into());
                }
                pad.input.set_text("{bad");
                pad.refresh();
                if pad.output.len() != 0 {
                    return Err("Stale JSON output".into());
                }
                pad.input.set_text(&source);
                pad.refresh();
                kind.set_value(0);
                kind.do_callback();
                if !pad.output.text().contains('\n') {
                    return Err("Format failed".into());
                }
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                if self.state == "small-json" {
                    let (x, y, w, h) = editor.ui.workbench_bounds();
                    for width in [790, 785, 784, 670, 669, 620, 619, 600, 620, 785, 790] {
                        page.place(790 - width, y, width, h);
                        if !page.json_pad.as_ref().unwrap().qa_layout(width) {
                            return Err(format!("Invalid JSON transition at {width}"));
                        }
                    }
                    page.place(x, y, w, h);
                }
                if self.state == "dropdown" {
                    let id = editor.document().id;
                    if let Some(page) = editor.pages.get_mut(&id) {
                        page.preview_choice(&editor.ui.colors);
                    }
                }
            }
            "update-notice" => {
                let focus = app::focus().map(|w| w.as_widget_ptr());
                editor.updater.preferences.automatic = false;
                editor.update_done(crate::updates::sample());
                if editor.ui.qa_update_visible() {
                    return Err("Disabled background check showed an alert".into());
                }
                editor.updater.preferences.automatic = true;
                editor.update_done(crate::updates::sample());
                if !editor.ui.qa_update_visible() {
                    return Err(format!(
                        "Missing automatic update (window visible = {}, shown = {})",
                        editor.ui.window.visible(),
                        editor.ui.window.shown()
                    ));
                }
                if app::focus().map(|w| w.as_widget_ptr()) != focus {
                    return Err(format!(
                        "Unexpected focus change (previous = {}, now = {})",
                        focus.is_some(),
                        app::focus().is_some()
                    ));
                }
                eprintln!("PASS quiet update and opt-out");
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "clips-settings" | "clips-picker" => {
                paste_flow::check_clips(editor, self.state == "clips-settings")?
            }
            "recovery-settings" => {
                let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
                editor.storage =
                    Some(Storage::open_in(dir.path().into()).map_err(|e| e.to_string())?);
                self.scratch = Some(dir);
                let item = crate::workbench::Setting::all()
                    .find(|s| s.name == "Recover JSON Tools input")
                    .ok_or("JSON recovery missing from settings search")?;
                editor.preferences.reveal.set(Some(item));
                editor.action(Action::Settings);
                if editor.preferences.recover_json.get() {
                    return Err("JSON recovery should be opt-in".into());
                }
                editor.action(Action::ToggleJsonRecovery);
                if !editor.preferences.recover_json.get() || editor.settings_overlay.is_none() {
                    return Err("Recovery toggle did not stay in Settings".into());
                }
                #[cfg(target_os = "macos")]
                if !editor
                    .preferences
                    .accessible_label(item.name.to_string())
                    .ends_with(", on")
                {
                    return Err("Missing accessible recovery state".into());
                }
                eprintln!("PASS JSON recovery preference and search");
            }
            "update-settings" | "update-offline" => {
                let enabled = self.state == "update-settings";
                editor.updater.preferences.automatic = enabled;
                let item = crate::workbench::Setting::all()
                    .find(|setting| setting.name == "Check daily for updates")
                    .ok_or("Missing daily check preference")?;
                editor.preferences.reveal.set(Some(item));
                editor.action(Action::Settings);
                if editor.preferences.updates.get() != enabled || editor.settings_overlay.is_none()
                {
                    return Err("Update toggle was not synced".into());
                }
                editor.action(Action::CheckUpdates);
                eprintln!("PASS update preference");
            }
            "shortcut-edit" | "scratch-picker" | "scratch-keys" | "scratch-busy" => {
                self.shortcut_settings(editor)?
            }
            "settings" | "fonts" | "small-fonts" | "editor-settings" | "keyboard-shortcuts" => {
                let initial_id = editor.document().id;
                editor.action(Action::Settings);
                if matches!(
                    self.state.as_str(),
                    "editor-settings" | "keyboard-shortcuts"
                ) {
                    let section = if self.state == "keyboard-shortcuts" {
                        "Keyboard Shortcuts"
                    } else {
                        "Editor"
                    };
                    let page = editor.settings_overlay.as_mut().ok_or("Missing settings")?;
                    (0..page.group.children())
                        .filter_map(|i| page.group.child(i))
                        .find(|c| c.label() == section)
                        .ok_or("Settings section missing")?
                        .do_callback();
                }
                if editor.settings_overlay.is_none() || editor.document().id != initial_id {
                    return Err("Settings did not open".into());
                }
                let initial = editor.editor_size;
                for (action, expected) in [
                    (Action::FontIncrease, initial + 1),
                    (Action::FontDecrease, initial),
                    (Action::FontReset, EDITOR_SIZE),
                ] {
                    editor.action(action);
                    if editor.editor_size != expected || editor.ui.editor.text_size() != expected {
                        return Err("Font size did not apply".into());
                    }
                }
                if matches!(self.state.as_str(), "fonts" | "small-fonts") {
                    editor.action(Action::SelectFont);

                    editor.pick_palette(1);
                    if editor.editor_font.is_none() {
                        return Err("Failed to set font".into());
                    }
                    editor.action(Action::SelectFont);
                    editor.pick_palette(0);
                    if editor.editor_font.is_some() {
                        return Err("Failed to restore default".into());
                    }
                    editor.action(Action::SelectFont);
                }
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "native-multiple" => {
                let first = "a👩🏽‍💻";
                editor.open_draft(
                    "Joined characters.txt".into(),
                    &format!("{first}b\ncक्षd\ne🇮🇳f"),
                );
                editor.move_cursor(first.len() as i32);
                editor.add_vertical_cursor(false);
                editor.add_vertical_cursor(false);
                native::key(&editor.ui.window, "\u{7f}", 51, false)?;
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "native-text" => {
                editor.open_draft("Graphemes.txt".into(), "start e\u{301}क्ष 👩🏽‍💻");
                editor.move_cursor(editor.document().buffer.len());
                native::key(&editor.ui.window, "\u{7f}", 51, false)?;
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "native-ime-fold" => {
                editor.open_draft(
                    "Travel.md".into(),
                    "# Day one\n京都\n## Stops\n嵐山\n# Day two\n東京",
                );
                editor.fold_action(Action::FoldAll);
                let view = editor.editor_buffer();
                view.select(0..view.len());
                let _ = editor.ui.editor.take_focus();
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "native-ime-multi" => {
                editor.open_draft("Addresses.txt".into(), "A: \nB: \nC: ");
                editor.move_cursor(3);
                editor.add_vertical_cursor(false);
                editor.add_vertical_cursor(false);
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "native-ime-compare" => {
                editor.open_draft("Original.txt".into(), "City: 京都\nLanguage: 日本語\n");
                let original = editor.document().id;
                editor.open_draft("Translation.txt".into(), "City: 교토\nLanguage: 한국어\n");
                editor.compare_document(original);
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "native-ime" => {
                editor.open_draft("Composition.txt".into(), "");
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "native-select" => {
                editor.open_draft("Selection.txt".into(), "Mixed text   e\u{301}क्ष👩🏽‍💻X");
                editor.move_cursor(editor.document().buffer.len() - 1);
                native::shift_arrow(&editor.ui.window, true)?;
                native::shift_arrow(&editor.ui.window, true)?;
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "accessibility" => super::accessibility::qa(editor)?,
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "native-settings" => {
                self.tested_key = editor.auto_indent;
                native::key(&editor.ui.window, ",", 43, true)?;
            }
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            "native-keys" => native::key(&editor.ui.window, "p", 35, true)?,
            "quick-burst" => {
                use crate::workspace::{Entry, Index};
                let mut files = (0..99_999)
                    .map(|id| Entry::new(self.root.join(format!("module{}/src/main/java/com/airedit/controller/Shipment{id}Controller.java",id/500)),Some(&self.root)))
                    .collect::<Vec<_>>();
                files.push(Entry::new(self.root.join("index.jsp"), Some(&self.root)));
                editor.index = Arc::new(Index {
                    files,
                    limited: false,
                });
                let started = Instant::now();
                let tree = crate::ui::ProjectTree::prepare(
                    &self.root,
                    &editor.index,
                    &crate::ui::measure_letters(),
                    || true,
                )
                .unwrap();
                eprintln!(
                    "Explorer 100k model preparation {:.2} ms",
                    started.elapsed().as_secs_f64() * 1000.
                );
                let started = Instant::now();
                editor.ui.index_project(tree);
                eprintln!(
                    "Explorer 100k entries on UI thread {:.2} ms",
                    started.elapsed().as_secs_f64() * 1000.
                );
                editor.action(Action::QuickOpen);
                let started = Instant::now();
                for query in [
                    "ship",
                    "shipment99872",
                    "controller/shipment99872",
                    "i",
                    "in",
                    "index.jsp",
                ] {
                    editor.ui.palette_input.set_value(query);
                    editor.refresh_palette(true);
                    if query == "ship" {
                        editor.pick_palette(usize::MAX);
                    }
                }
                editor.pick_palette(usize::MAX);
                eprintln!(
                    "Six query handlers with Return {:.2} ms",
                    started.elapsed().as_secs_f64() * 1000.
                );
            }
            "recent" => {
                use super::palette::Choice;
                editor.recent_files.clear();
                editor.action(Action::OpenRecent);
                if editor.selected_choice().is_some() {
                    return Err("Empty recents showed indexed files".into());
                }
                editor.close_palette();
                let path = editor.documents[3]
                    .path
                    .clone()
                    .ok_or("Missing dirty fixture")?;
                let duplicate = self
                    .root
                    .with_file_name("second-project")
                    .join("processor.py");
                editor.remember_file(&path);
                editor.remember_file(&duplicate);
                editor.remember_file(&duplicate);
                editor.action(Action::OpenRecent);
                if !matches!(editor.selected_choice(), Some(Choice::Path(p)) if p == &duplicate)
                    || editor.recent_files.len() != 2
                {
                    return Err(
                        "Recent files lost order, deduplication or cross-folder results".into(),
                    );
                }
                editor.ui.palette_input.set_value("second-project");
                editor.refresh_palette(true);
                if !matches!(editor.selected_choice(), Some(Choice::Path(p)) if p == &duplicate) {
                    return Err("Could not filter recent files by folder".into());
                }
                // Press Return before the text-change notification arrives.
                let text = editor.documents[3].buffer.text();
                let folder = self
                    .root
                    .file_name()
                    .ok_or("No fixture folder")?
                    .to_string_lossy();
                editor
                    .ui
                    .palette_input
                    .set_value(&format!("{folder}/processor.py"));
                editor.pick_palette(usize::MAX);
                if editor.active != 3
                    || !editor.document().dirty()
                    || editor.document().buffer.text() != text
                    || editor.recent_files.first() != Some(&path)
                    || editor.documents.len() != 5
                {
                    return Err("Open Recent failed to reuse the dirty tab".into());
                }
                for i in [4, 1, 2, 0, 3] {
                    let path = editor.documents[i].path.clone().ok_or("Missing fixture")?;
                    editor.remember_file(&path);
                }
                editor.action(Action::OpenRecent);
                eprintln!(
                    "PASS recent files isolation, cross-folder search, ordering and unsaved edits"
                );
            }
            "quick" => {
                editor.action(Action::QuickOpen);
                editor.ui.palette_input.set_value("index.jsp");
                editor.refresh_palette(true);
                if editor.index.files.is_empty() {
                    return Err("No indexed files".into());
                }
            }
            "language-scroll" => {
                editor.action(Action::SelectLanguage);
                editor.move_palette(15);
            }
            other => return Err(format!("Unknown visual QA state: {other}")),
        }
        Ok(())
    }
}

// The outer call is synchronous. An early timer can run during native
// window creation, before FLTK has installed its modal. Missing that
// first opportunity must not strand the fixture in the modal event loop.
fn when_modal_ready<W: WindowExt>(
    delay: f64,
    modal: impl Fn() -> Option<W> + 'static,
    mut inspect: impl FnMut(W) + 'static,
) {
    let started = Instant::now();
    let mut early = false;
    app::add_timeout3(delay, move |handle| {
        if let Some(window) = modal().filter(|w| w.shown() && w.visible()) {
            if early {
                eprintln!("QA waited for modal readiness");
            }
            inspect(window);
        } else if started.elapsed() < Duration::from_secs(5) {
            early = true;
            app::repeat_timeout3(0.03, handle);
        } else {
            eprintln!("No visible modal within five seconds");
        }
    });
}

fn capture_client(window: &mut impl WindowExt, path: &Path) -> Result<(), String> {
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    if std::env::var_os("AIREDIT_CAPTURE_NATIVE").is_some() {
        return native::capture(window, path);
    }
    window.make_current();
    let image = fltk::draw::capture_window(window).map_err(|error| error.to_string())?;
    write_ppm(path, image).map_err(|error| error.to_string())
}

fn write_ppm(path: &Path, image: RgbImage) -> io::Result<()> {
    let mut output = std::fs::File::create(path)?;
    write!(output, "P6\n{} {}\n255\n", image.w(), image.h())?;
    output.write_all(&image.to_rgb_data())
}
