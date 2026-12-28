//! JSON Tools keeps the editable input independent of the read-only preview.
//! Only immutable strings cross the worker boundary.
use super::*;
mod layout;
use crate::buffer::Buffer;
use fltk::text::{TextEditor, WrapMode};
use std::cell::Cell;

const INLINE: usize = 4096;
// Avoid full-document reflow on each resize in large JSON tabs. Once the
// user changes wrapping, keep that choice for the lifetime of this tab.
const AUTO_WRAP_LIMIT: usize = 256 * 1024;

#[derive(Clone, Copy, PartialEq)]
struct Request {
    revision: u64,
    width: usize,
    compact: bool,
}

// A short but deeply nested array can expand to hundreds of KiB. Count
// potential line breaks and cap the indentation work on the UI thread.
// Treat structural bytes inside strings conservatively. Full parsing happens
// only once in render, regardless of which thread handles the request.
fn inline_preview(source: &str, key: Request) -> bool {
    if source.len() > INLINE {
        return false;
    }
    if key.compact {
        return true;
    }
    let mut opens = 0usize;
    let mut breaks = 0usize;
    for byte in source.bytes() {
        match byte {
            b'[' | b'{' => {
                opens += 1;
                breaks += 1;
            }
            b']' | b'}' | b',' => breaks += 1,
            _ => {}
        }
    }
    source.len() * 2 + breaks * (1 + opens.min(127) * key.width.max(1)) < 32 * 1024
}

struct Render {
    lines: [usize; 2],
    input_styles: Vec<u8>,
    output_styles: Vec<u8>,
    output: Option<String>,
    status: String,
}

// Both panes already have a 2 MiB validation and formatting budget. Use
// the single-pass scanner for that whole range without retaining two trees.
fn highlight(source: &str) -> Vec<u8> {
    if source.len() > crate::tools::MAX_BYTES {
        return Vec::new();
    }
    crate::syntax::json_colors(source)
}

fn render(source: &str, key: Request) -> Render {
    let mut result = Render {
        lines: [crate::buffer::line_breaks(source.as_bytes()) + 1, 1],
        input_styles: highlight(source),
        output_styles: Vec::new(),
        output: None,
        status: String::new(),
    };
    if let Err(error) = crate::tools::validate_json(source) {
        result.status = error;
        return result;
    }
    match crate::tools::format_valid_json(source, key.width, key.compact) {
        Ok(text) => {
            result.status = format!(
                "Valid JSON   ·   {} bytes input   ·   {} bytes output",
                source.len(),
                text.len()
            );
            result.lines[1] += crate::buffer::line_breaks(text.as_bytes());
            result.output_styles = highlight(&text);
            result.output = Some(text);
        }
        Err(error) => result.status = format!("Valid JSON   ·   {error}"),
    }
    result
}

// Numeric coordinates only. A syntax error must drop the actual result.
#[derive(Clone, Copy)]
struct ReadingPosition {
    request: Request,
    row: i32,
    horizontal: i32,
    inset: i32,
    cursor: i32,
}

struct Preview {
    lines: Cell<[usize; 2]>,
    resume: Cell<Option<ReadingPosition>>,
    input: Rc<Buffer>,
    output: Rc<Buffer>,
    input_styles: Rc<Buffer>,
    output_styles: Rc<Buffer>,
    copy: Button,
    info: Frame,
    heading: Frame,
    showing_previous: Cell<bool>,
    mode: Choice,
    indent: Choice,
    panes: [TextEditor; 2],
    applied: Cell<Option<Request>>,
    running: Cell<bool>,
    scheduled: Cell<bool>,
    status: RefCell<String>,
}

impl Preview {
    fn key(&self) -> Request {
        Request {
            revision: self.input.revision(),
            width: [2, 4, 0]
                .get(self.indent.value() as usize)
                .copied()
                .unwrap_or(2),
            compact: self.mode.value() == 1,
        }
    }

    fn set_status(&self, status: &str) {
        self.info.clone().set_label(status);
        self.info.clone().set_tooltip(status);
    }

    // FLTK draws the number and the two trailing spaces inside 3 pt insets.
    // Measure on the UI thread. The format worker already counted both panes.
    fn fit_gutters(&self) {
        for (mut pane, lines) in self.panes.iter().cloned().zip(self.lines.get()) {
            let digits = lines.max(100).ilog10() as usize + 1;
            d::set_font(pane.text_font(), pane.linenumber_size());
            let label = format!("{}  ", "8".repeat(digits));
            let width = (d::width(&label).ceil() as i32 + 8)
                .max(42)
                .max(pane.text_size() * 3);
            if pane.linenumber_width() != width {
                pane.set_linenumber_width(width);
            }
        }
    }

    fn related(&self, old: Request, key: Request) -> bool {
        let len = self.input.len();
        if old.width != key.width || old.compact != key.compact || len == 0 {
            return false;
        }
        let mut bytes = 0usize;
        self.input
            .visit_edits(old.revision, |start, deleted, inserted| {
                if start == 0 && deleted > 0 && inserted >= len {
                    // Replacing the entire input starts a different document.
                    bytes = INLINE + 1;
                }
                bytes = bytes.saturating_add(deleted as usize + inserted as usize);
            })
            && bytes <= INLINE
    }

    fn can_patch(&self, key: Request) -> bool {
        self.output.len() > 0 && self.applied.get().is_some_and(|old| self.related(old, key))
    }

    fn show_previous(&self, previous: bool) {
        if self.showing_previous.replace(previous) == previous {
            return;
        }
        Buffer::display_only(&mut self.panes[1].clone(), previous);
        self.heading.clone().set_label(if previous {
            "Previous result · Updating…"
        } else if self.key().compact {
            "Minified JSON"
        } else {
            "Formatted JSON"
        });
    }

    fn invalidate(&self, status: &str) {
        self.show_previous(false);
        self.applied.set(None);
        self.copy.clone().deactivate();
        if self.output.len() > 0 {
            self.output.set_text("");
            self.output_styles.set_text("");
        }
        self.set_status(status);
    }

    fn refresh(self: &Rc<Self>, automatic: bool) {
        let key = self.key();
        if self.applied.get() == Some(key) {
            self.set_status(&self.status.borrow());
            return;
        }
        if self
            .resume
            .get()
            .is_some_and(|position| !self.related(position.request, key))
        {
            self.resume.set(None);
        }
        let size = self.input.len() as usize;
        if size > crate::tools::MAX_BYTES {
            self.invalidate("JSON Tools supports up to 2 MiB of text.");
            return;
        }
        if size <= INLINE {
            let source = self.input.text();
            if inline_preview(&source, key) {
                self.apply(key, render(&source, key));
                return;
            }
        }
        if self.can_patch(key) && !self.panes[1].has_focus() {
            self.copy.clone().deactivate();
            self.show_previous(true);
            self.set_status("Checking JSON…");
        } else {
            self.invalidate("Checking JSON…");
        }
        if self.running.get() {
            return;
        }
        // Coalesce typing before copying the input. At most one worker owns
        // a snapshot at a time. Timers must not keep a closed page alive.
        if automatic {
            if !self.scheduled.replace(true) {
                let owner = Rc::downgrade(self);
                app::add_timeout3(0.12, move |_| {
                    if let Some(model) = owner.upgrade()
                        && model.scheduled.replace(false)
                    {
                        model.refresh(false);
                    }
                });
            }
            return;
        }
        self.scheduled.set(false);
        let source = self.input.text();
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        if std::thread::Builder::new()
            .name("json-preview".into())
            .spawn(move || {
                let _ = send.send(render(&source, key));
            })
            .is_err()
        {
            self.invalidate("Couldn’t start the JSON preview. Try Format again.");
            return;
        }
        self.running.set(true);
        let owner = Rc::downgrade(self);
        app::add_timeout3(0.016, move |timer| {
            let Some(model) = owner.upgrade() else { return };
            let ready = receive.try_recv();
            if matches!(ready, Err(std::sync::mpsc::TryRecvError::Empty)) {
                app::repeat_timeout3(0.016, timer);
                return;
            }
            model.running.set(false);
            if model.key() != key {
                if model.applied.get() != Some(model.key()) {
                    model.refresh(true);
                }
            } else if let Ok(result) = ready {
                model.apply(key, result);
            } else {
                model.invalidate("Couldn’t finish the JSON preview. Try Format again.");
            }
        });
    }

    fn apply(&self, key: Request, result: Render) {
        self.scheduled.set(false);
        let patch = self.can_patch(key);
        if patch && result.output.is_none() {
            let pane = &self.panes[1];
            self.resume.set(Some(ReadingPosition {
                request: key,
                row: pane.scroll_row().max(1),
                horizontal: pane.scroll_col(),
                inset: crate::motion::offset(pane),
                cursor: pane.insert_position(),
            }));
        }
        self.show_previous(false);
        self.lines.set(result.lines);
        self.fit_gutters();
        self.applied.set(Some(key));
        self.input_styles
            .set_text(String::from_utf8(result.input_styles).expect("ASCII styles"));
        self.panes[0].clone().redraw();
        if let Some(output) = result.output {
            let mut pane = self.panes[1].clone();
            if patch {
                // A native splice keeps the caret, selection and first visible
                // row attached to unchanged text. Formatting can be identical
                // after a whitespace edit. Avoid a buffer event in that case.
                let old = self.output.text();
                let (head, tail) = crate::syntax::unchanged_text_edges(&old, &output);
                if head != old.len() || head != output.len() {
                    self.output.replace(
                        head as i32..(old.len() - tail) as i32,
                        &output[head..output.len() - tail],
                    );
                }
            } else {
                self.output.set_text(output);
                if let Some(position) = self.resume.take() {
                    pane.set_insert_position(self.output.align(position.cursor));
                    crate::motion::scroll_at(
                        &mut pane,
                        position.row,
                        position.horizontal,
                        position.inset,
                    );
                } else {
                    pane.set_insert_position(0);
                    crate::motion::scroll_at(&mut pane, 1, 0, 0);
                }
            }
            self.output_styles
                .set_text(String::from_utf8(result.output_styles).expect("ASCII styles"));
            self.copy.clone().activate();
        } else {
            self.output.set_text("");
            self.output_styles.set_text("");
            self.copy.clone().deactivate();
        }
        self.set_status(&result.status);
        self.status.replace(result.status);
    }
}

pub struct JsonPad {
    columns: layout::Columns,
    pub origin: Option<u64>,
    pub input: Rc<Buffer>,
    pub output: Rc<Buffer>,
    initial: Option<String>,
    observed: u64,
    checkpoint_revision: u64,
    dirty: bool,
    wrap: bool,
    manual_wrap: bool,
    side: Cell<usize>,
    preview: Rc<Preview>,
}

impl JsonPad {
    // A command can refresh the preview directly (e.g. Undo). Track
    // unsnapshotted input independently of rendering and output focus.
    pub fn take_input_change(&mut self) -> bool {
        let revision = self.input.revision();
        std::mem::replace(&mut self.checkpoint_revision, revision) != revision
    }

    pub fn input_cursor(&self) -> i32 {
        self.preview.panes[0].insert_position()
    }

    pub fn dirty(&self) -> bool {
        self.dirty || self.observed != self.input.revision()
    }

    pub fn wrapped(&self) -> bool {
        self.wrap
    }

    pub fn toggle_wrap(&mut self) -> bool {
        self.manual_wrap = true;
        self.set_wrap(!self.wrap);
        self.wrap
    }

    fn set_wrap(&mut self, wrap: bool) {
        self.wrap = wrap;
        for pane in &self.preview.panes {
            pane.clone().wrap_mode(
                if wrap {
                    WrapMode::AtBounds
                } else {
                    WrapMode::None
                },
                0,
            );
        }
    }

    pub fn refresh(&mut self) {
        if self.observed == self.input.revision() {
            return;
        }
        self.input.align_styles(
            self.observed,
            &self.preview.input_styles,
            crate::tools::MAX_BYTES,
        );
        self.observed = self.input.revision();
        let size = self.input.len() as usize;
        if !self.manual_wrap {
            if self.wrap && size > AUTO_WRAP_LIMIT {
                self.set_wrap(false);
            } else if !self.wrap && size < AUTO_WRAP_LIMIT / 2 {
                // Hysteresis keeps a one-byte edit from switching back and forth.
                self.set_wrap(true);
            }
        }
        self.dirty = self
            .initial
            .as_ref()
            .is_none_or(|initial| !self.input.matches_text(initial));
        self.preview.refresh(true);
    }

    pub(crate) fn showing_previous(&self) -> bool {
        self.preview.showing_previous.get()
    }

    pub fn can_export_output(&self) -> bool {
        self.preview.applied.get() == Some(self.preview.key()) && self.output.len() > 0
    }

    pub fn input_saved(&mut self, revision: u64, base: Option<String>) {
        self.initial = base;
        self.dirty = self.input.revision() != revision;
    }

    pub fn pane(&self, side: usize) -> TextEditor {
        self.preview.panes[side].clone()
    }

    pub fn selected(&self) -> usize {
        if let Some(index) = self.preview.panes.iter().position(|pane| pane.has_focus()) {
            self.side.set(index);
        }
        self.side.get()
    }

    // The input and result can have equal buffer revisions, but byte
    // offsets from one must never be used to select text in the other.
    pub fn pane_revision(&self) -> u64 {
        self.active().0.revision().wrapping_mul(2) | self.selected() as u64
    }

    pub fn active(&self) -> (&Buffer, i32) {
        let side = self.selected();
        let buffer = if side == 0 { &self.input } else { &self.output };
        (buffer, self.preview.panes[side].insert_position())
    }

    pub fn undo(&mut self, redo: bool) {
        if self.selected() == 0
            && let Some(pos) = self.input.undo(redo)
        {
            let mut input = self.pane(0);
            input.set_insert_position(pos);
            input.show_insert_position();
            self.refresh();
        }
    }

    pub fn run(&self) {
        self.preview.refresh(false);
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_layout(&self, width: i32) -> bool {
        let bar = &self.preview;
        let [left, right] = &bar.panes;
        let stacked = left.x() == right.x();
        bar.copy.visible()
            && bar.copy.active()
            && (bar.copy.y() >= bar.mode.y() + bar.mode.h()) == (width < 785)
            && bar.copy.y() + bar.copy.h() < left.y()
            && bar.copy.x() + bar.copy.w() <= right.x() + right.w()
            && left.w() > 0
            && left.h() > 0
            && right.w() > 0
            && right.h() > 0
            && stacked == (width < 620)
            && if stacked {
                left.y() + left.h() <= right.y()
            } else {
                left.x() + left.w() <= right.x()
            }
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_styles(&self) -> [&Buffer; 2] {
        [&self.preview.input_styles, &self.preview.output_styles]
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(crate) fn qa_status(&self) -> (bool, String, bool) {
        (
            self.preview.copy.active(),
            self.preview.info.label(),
            self.preview.running.get() || self.preview.scheduled.get(),
        )
    }
}

impl Page {
    pub fn json(
        id: u64,
        window: &Window,
        colors: &Colors,
        sender: app::Sender<Message>,
        source: &str,
        preferences: SettingsState,
    ) -> Self {
        let (mut group, mut paper) = start(window);
        surface(&mut paper, colors);
        let mut bar = ui::panel(colors, true, false);
        let layout_colors = colors.clone();
        let mut kind = choice(&["Format & Validate", "Minify"], colors);
        let mut indent = choice(&["2 spaces", "4 spaces", "Tabs"], colors);
        let mut format = button("Format", Some(Control::Text), ButtonLook::Primary, colors);
        let mut validate = button(
            "Validate",
            Some(Control::Check),
            ButtonLook::Outline,
            colors,
        );
        let mut tree = action(
            "Tree",
            Some(Control::Tree),
            ButtonLook::Quiet,
            colors,
            sender,
            Action::JsonTree,
        );
        tree.set_tooltip("Browse JSON Tree in the selected pane");
        let mut copy = button(
            "Copy Output",
            Some(Control::Copy),
            ButtonLook::Quiet,
            colors,
        );
        format.set_tooltip("Format or minify the input");
        validate.set_tooltip("Check JSON syntax");
        copy.set_tooltip("Copy JSON output");
        let mut export = button("Export", Some(Control::Export), ButtonLook::Quiet, colors);
        export.set_tooltip("Save formatted output to a file…");
        export.set_callback(move |_| sender.send(Message::ExportJson(id)));
        let mut close = action(
            "",
            Some(Control::Close),
            ButtonLook::Quiet,
            colors,
            sender,
            Action::Close,
        );
        ui::name_action_button(&mut close, "Close JSON Tools", Action::Close);
        let mut left = ui::label("");
        let mut right = ui::label("");
        let mut status = themed_label("", colors);
        caption(&mut left, "Input · Working copy", colors, true);
        caption(&mut right, "Formatted JSON", colors, true);
        let wrap = source.len() <= AUTO_WRAP_LIMIT;
        let mut input = CodePad::with_wrap(colors, Rc::new(Buffer::new(source, true)), wrap);
        let mut output = CodePad::with_wrap(colors, Rc::new(Buffer::new("", false)), wrap);

        input.bind_events(colors, sender, false, preferences.spacing.clone());
        output.bind_events(colors, sender, true, preferences.spacing.clone());
        copy.deactivate();
        let model = Rc::new(Preview {
            lines: Cell::new([1; 2]),
            resume: Cell::default(),
            input: input.buffer.clone(),
            output: output.buffer.clone(),
            input_styles: input.styles.clone(),
            output_styles: output.styles.clone(),
            panes: [input.editor.clone(), output.editor.clone()],
            copy: copy.clone(),
            info: status.clone(),
            heading: right.clone(),
            showing_previous: Cell::default(),
            mode: kind.clone(),
            indent: indent.clone(),
            scheduled: Cell::default(),
            running: Cell::default(),
            applied: Cell::default(),
            status: RefCell::default(),
        });
        let preview = Rc::downgrade(&model);
        format.set_callback(move |_| {
            if let Some(model) = preview.upgrade() {
                model.refresh(false);
            }
        });
        let preview = Rc::downgrade(&model);
        validate.set_callback(move |_| {
            if let Some(model) = preview.upgrade() {
                model.refresh(false);
            }
        });
        let preview = Rc::downgrade(&model);
        copy.set_callback(move |_| {
            if let Some(model) = preview.upgrade()
                && model.applied.get() == Some(model.key())
                && model.output.len() > 0
            {
                app::copy(&model.output.text());
                model.set_status("Copied JSON output");
            }
        });
        let mut title = right.clone();
        let mut run = format.clone();
        let mut spacing = indent.clone();
        indent.set_callback(move |_| run.do_callback());
        let mut run = format.clone();
        kind.set_callback(move |widget| {
            let compact = widget.value() == 1;
            title.set_label(if compact {
                "Minified JSON"
            } else {
                "Formatted JSON"
            });
            run.set_label(if compact { "Minify" } else { "Format" });
            if compact {
                spacing.deactivate();
            } else {
                spacing.activate();
            }
            run.do_callback();
        });
        if !source.is_empty() {
            model.refresh(false);
        }
        let columns = layout::Columns::new(id, sender, colors, bar.clone(), [left, right]);
        end(window, &mut group);
        let mut last_style = None;
        Self {
            group,
            icon: PaletteIcon::File(FileIcon::for_name("document.json")),
            git: None,
            json_pad: Some(JsonPad {
                columns,
                origin: None,
                input: input.buffer.clone(),
                output: output.buffer.clone(),
                initial: Some(source.to_owned()),
                dirty: false,
                wrap,
                manual_wrap: false,
                side: Cell::default(),
                observed: input.buffer.revision(),
                checkpoint_revision: input.buffer.revision(),
                preview: model.clone(),
            }),
            utility: None,
            comparison: None,
            hex: None,
            visual_choice: Some(kind.clone()),
            layout: Box::new(move |x, y, w, h| {
                paper.resize(x, y, w, h);
                let narrow = w < 785;
                let short = narrow && h < 216;
                let toolbar = if narrow && !short { 78 } else { 43 };
                bar.resize(x, y, w, toolbar);
                let tool_width = if narrow {
                    (w - 255).clamp(84, 174)
                } else {
                    (w - 651).clamp(84, 174)
                };
                kind.resize(x + 10, y + 7, tool_width, 29);
                indent.resize(x + tool_width + 18, y + 7, 103, 29);
                close.resize(x + w - 39, y + 7, 28, 29);
                if short {
                    export.hide();
                } else {
                    export.show();
                    if narrow {
                        export.resize(x + w - 79, y + 7, 32, 29);
                    } else {
                        let width = if w >= 901 { 90 } else { 32 };
                        export.resize(x + w - 181 - width, y + 7, width, 29);
                    }
                }
                if short {
                    // Keep Format labeled. The remaining 30 pt buttons draw
                    // just the icon, retaining their names and tooltips.
                    format.resize(x + tool_width + 129, y + 7, 101, 29);
                    validate.resize(x + tool_width + 238, y + 7, 30, 29);
                    tree.resize(x + tool_width + 276, y + 7, 30, 29);
                    copy.set_label("Copy Output");
                    copy.resize(x + tool_width + 314, y + 7, 30, 29);
                } else if narrow {
                    tree.resize(x + tool_width + 129, y + 7, 78, 29);
                    let slot = ((w - 36) / 3).clamp(62, 134);
                    copy.set_label(if slot < 130 { "Copy" } else { "Copy Output" });
                    format.resize(x + 10, y + 42, slot, 29);
                    validate.resize(x + 18 + slot, y + 42, slot, 29);
                    copy.resize(x + 26 + 2 * slot, y + 42, slot, 29);
                } else {
                    copy.set_label("Copy Output");
                    format.resize(x + tool_width + 129, y + 7, 101, 29);
                    validate.resize(x + tool_width + 238, y + 7, 108, 29);
                    tree.resize(x + tool_width + 354, y + 7, 78, 29);
                    copy.resize(x + w - 177, y + 7, 134, 29);
                }
                let palette = layout_colors.get();
                // Resizing the sidebar changes geometry on every animation
                // frame. Avoid rebuilding two native style tables each time.
                let style = (
                    palette,
                    preferences.font.borrow().clone(),
                    preferences.size.get(),
                    preferences.spacing.get(),
                    preferences.ligatures.get(),
                );
                let restyle = last_style.as_ref() != Some(&style);
                last_style = Some(style);
                if restyle {
                    for pane in [&mut input, &mut output] {
                        pane.apply_metrics(
                            palette,
                            preferences.size.get(),
                            preferences.spacing.get(),
                        );
                    }
                    model.fit_gutters();
                }
                status.resize(x + 12, y + h - 28, w - 24, 26);
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUEST: Request = Request {
        revision: 1,
        width: 4,
        compact: false,
    };

    #[test]
    fn preview_preserves_duplicate_keys_unicode_and_number_tokens() {
        let raw = r#"{"名":"東京","n":12345678901234567890,"n":-0.5e+2}"#;
        assert!(inline_preview(raw, REQUEST));
        let result = render(raw, REQUEST);
        let pretty = result.output.unwrap();
        assert_eq!(result.lines, [1, 6]);
        assert_eq!(result.input_styles.len(), raw.len());
        assert_eq!(result.output_styles.len(), pretty.len());
        assert!(pretty.contains("\n    \"名\""));
        let compact = render(
            &pretty,
            Request {
                compact: true,
                ..REQUEST
            },
        );
        assert_eq!(compact.lines, [6, 1]);
        assert_eq!(compact.output.as_deref(), Some(raw));
    }

    #[test]
    fn preview_distinguishes_syntax_errors_from_output_limits() {
        let bad = render("{\n  \"key\": }", REQUEST);
        assert_eq!(bad.lines, [2, 1]);
        assert!(bad.status.contains("line 2"));
        assert!(bad.output.is_none() && bad.output_styles.is_empty());
        let deep = format!(
            "{}{}0{}",
            "[".repeat(40),
            "1,".repeat(16000),
            "]".repeat(40)
        );
        let big = render(&deep, REQUEST);
        assert!(big.output.is_none() && big.output_styles.is_empty());
        assert!(big.status.starts_with("Valid JSON") && big.status.contains("exceeds"));
        assert!(
            render(
                &deep,
                Request {
                    compact: true,
                    ..REQUEST
                }
            )
            .output
            .is_some()
        );
    }

    #[test]
    fn small_expanding_documents_skip_inline_formatting() {
        let source = format!("{}{}0{}", "[".repeat(70), "1,".repeat(1500), "]".repeat(70));
        assert!(source.len() < INLINE);
        assert!(!inline_preview(&source, REQUEST));
        assert!(inline_preview(
            &source,
            Request {
                compact: true,
                ..REQUEST
            }
        ));
        let rendered = render(&source, REQUEST);
        let output = rendered.output.unwrap();
        assert!(output.len() > crate::syntax::MAX_STYLED_BYTES);
        assert_eq!(rendered.output_styles.len(), output.len());
        assert_eq!(rendered.output_styles[output.rfind('0').unwrap()], b'F');
    }

    #[test]
    fn both_panes_keep_colors_through_the_tool_limit() {
        let mut source = format!("\"{}\"\n", "x".repeat(crate::tools::MAX_BYTES - 3));
        let valid = render(&source, REQUEST);
        assert!(valid.output.as_ref() == Some(&source), "{}", valid.status);
        for styles in [&valid.input_styles, &valid.output_styles] {
            assert_eq!(styles.len(), crate::tools::MAX_BYTES);
            assert!(styles[..styles.len() - 1].iter().all(|&s| s == b'H'));
            assert_eq!(styles.last(), Some(&crate::syntax::NORMAL));
        }
        source.push(' ');
        let over = render(&source, REQUEST);
        assert!(
            over.output.is_none() && over.input_styles.is_empty() && over.output_styles.is_empty()
        );
        assert!(over.status.contains("2 MiB"));
    }
}
