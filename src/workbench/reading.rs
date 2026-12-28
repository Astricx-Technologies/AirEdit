use super::*;
use crate::{buffer::Buffer, files::DiskStamp};
use fltk::{input::Input, text::TextAttr};
use std::{
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const TAIL: u64 = 512 * 1024;
const ROWS: usize = 5000;
const PREVIEW: usize = 1024 * 1024;

#[derive(Clone, Default, PartialEq, Eq)]
struct LogFilter {
    query: String,
    regex: bool,
}

pub struct LogResult {
    stamp: DiskStamp,
    lines: String,
    filter: LogFilter,
    count: usize,
    clipped: bool,
    styles: String,
    problems: Vec<(String, i32)>,
}

fn read_tail(
    path: &Path,
    filter: LogFilter,
    previous: Option<DiskStamp>,
) -> Result<Option<LogResult>, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("Choose a regular log file.".into());
    }
    let stamp = DiskStamp::from_metadata(&metadata);
    if Some(&stamp) == previous.as_ref() {
        return Ok(None);
    }
    let offset = metadata.len().saturating_sub(TAIL);
    file.seek(SeekFrom::Start(offset.saturating_sub(1)))
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(TAIL + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.contains(&0) {
        return Err("Follow Log expects a text file.".into());
    }
    let mut clipped = offset != 0;
    let bytes = if !clipped {
        &bytes[..]
    } else if let Some(pos) = bytes.iter().position(|b| *b == b'\n') {
        &bytes[pos + 1..]
    } else {
        &bytes[1..]
    };
    let text = String::from_utf8_lossy(bytes);
    if filter.query.len() > 1024 {
        return Err("Choose a filter under 1 KiB.".into());
    }
    let matcher = if filter.query.is_empty() {
        None
    } else {
        let query = if filter.regex {
            std::borrow::Cow::Borrowed(filter.query.as_str())
        } else {
            std::borrow::Cow::Owned(regex::escape(&filter.query))
        };
        Some(
            regex::RegexBuilder::new(&query)
                .case_insensitive(true)
                .size_limit(1024 * 1024)
                .build()
                .map_err(|e| e.to_string())?,
        )
    };
    let mut matches = text
        .split_inclusive('\n')
        .rev()
        .filter(|line| matcher.as_ref().is_none_or(|m| m.is_match(line)))
        .take(ROWS + 1)
        .collect::<Vec<_>>();
    if matches.len() > ROWS {
        clipped = true;
        matches.pop();
    }
    matches.reverse();
    let lines = matches.concat().replace("\r\n", "\n");
    let styles = String::from_utf8(crate::syntax::highlight(&lines, "Log")).unwrap_or_default();
    let problems = problem_index(&lines);
    Ok(Some(LogResult {
        styles,
        problems,
        stamp,
        lines,
        filter,
        count: matches.len(),
        clipped,
    }))
}

#[derive(Default)]
struct Formatted {
    body: String,
    marks: String,
}
impl Formatted {
    fn append(&mut self, part: &str, style: u8) {
        self.body.push_str(part);
        self.marks
            .extend(std::iter::repeat_n(char::from(style), part.len()));
    }

    fn inline(&mut self, mut text: &str, base: u8) {
        if text.len() > 4096 {
            self.append(text, base);
            return;
        }
        // No HTML, network loads or executable links, even for untrusted source files.
        while !text.is_empty() {
            let n = text.find(['*', '`', '[']).unwrap_or(text.len());
            self.append(&text[..n], base);
            text = &text[n..];
            if text.is_empty() {
                break;
            }
            if let Some(link) = text.strip_prefix('[')
                && let Some((label, url)) = link.split_once("](")
                && let Some((_, rest)) = url.split_once(')')
            {
                self.append(label, b'F');
                text = rest;
                continue;
            }
            let (end, code) = if text.starts_with("**") {
                ("**", b'C')
            } else if text.starts_with('*') {
                ("*", b'D')
            } else {
                ("`", b'E')
            };
            if let Some(rest) = text.strip_prefix(end)
                && let Some((content, tail)) = rest.split_once(end)
            {
                self.append(content, code);
                text = tail;
            } else {
                self.append(&text[..1], base);
                text = &text[1..];
            }
        }
    }
}

fn render(source: &str) -> Formatted {
    let mut result = Formatted::default();
    let mut fence = None;
    for raw in source.lines() {
        let line = raw.trim_start();
        if let Some(marker) = fence {
            if line.starts_with(marker) {
                fence = None;
            } else {
                result.append(raw, b'E');
                result.append("\n", b'E');
            }
            continue;
        }
        if let Some(marker) = ["```", "~~~"]
            .into_iter()
            .find(|mark| line.starts_with(mark))
        {
            fence = Some(marker);
            continue;
        }
        let level = line.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&level) && line[level..].starts_with(' ') {
            result.inline(line[level..].trim(), if level == 1 { b'B' } else { b'G' });
        } else if let Some(quote) = line.strip_prefix("> ") {
            result.append("  │  ", b'F');
            result.inline(quote, b'D');
        } else if let Some(item) = ["- ", "* ", "+ "]
            .into_iter()
            .find_map(|prefix| line.strip_prefix(prefix))
        {
            let (symbol, content) = if let Some(done) = item
                .strip_prefix("[x] ")
                .or_else(|| item.strip_prefix("[X] "))
            {
                ("✓", done)
            } else if let Some(todo) = item.strip_prefix("[ ] ") {
                ("□", todo)
            } else {
                ("•", item)
            };
            result.append("  ", b'A');
            result.append(symbol, b'F');
            result.append("  ", b'A');
            result.inline(content, b'A');
        } else if matches!(line, "---" | "***" | "___") {
            result.append("────────────────────────", b'F');
        } else {
            result.inline(raw, b'A');
        }
        result.append("\n", b'A');
    }
    result
}

fn preview_theme(pad: &mut CodePad, p: crate::appearance::Palette) {
    pad.apply_theme(p);
    let mut styles = p.editor_styles(ui::EDITOR_FONT, 14);
    styles.truncate(7);
    for (style, (font, size, tint)) in styles.iter_mut().zip([
        (Font::Helvetica, 15, p.ink),
        (Font::HelveticaBold, 24, p.ink),
        (Font::HelveticaBold, 15, p.ink),
        (Font::HelveticaItalic, 15, p.ink),
        (ui::EDITOR_FONT, 14, p.syntax[2]),
        (Font::Helvetica, 15, p.accent),
        (Font::HelveticaBold, 19, p.ink),
    ]) {
        style.font = font;
        style.size = size;
        style.color = tint;
        style.attr = TextAttr::None;
    }
    pad.styles.attach_styles(&pad.editor, &styles);
}

pub struct Preview {
    pub source: u64,
    pub input: Rc<Buffer>,
    pub output: Rc<Buffer>,
    styles: Rc<Buffer>,
    display: fltk::text::TextEditor,
    pub editor: fltk::text::TextEditor,
    mdx: bool,
    applied: u64,
    seen: u64,
    status: Frame,
    timer: bool,
}

impl Preview {
    fn refresh(&mut self) {
        self.timer = false;
        let rev = self.input.revision();
        if self.applied == rev {
            return;
        }
        self.applied = rev;
        if self.input.len() as usize > PREVIEW {
            self.styles.set_text("");
            self.output.set_text("");
            self.status
                .set_label("Preview is limited to 1 MiB. Your source is still editable.");
        } else {
            let result = render(&self.input.text());
            self.styles.set_text(&result.marks);
            self.output.set_text(&result.body);
            self.status.set_label(&format!(
                "{} words · {}",
                result.body.split_whitespace().count(),
                if self.mdx {
                    "MDX components are source only"
                } else {
                    "Local preview"
                }
            ));
        }
        self.display.redraw();
    }

    pub fn update(&mut self, id: u64, sender: app::Sender<Message>) -> bool {
        let changed = self.seen != self.input.revision();
        self.seen = self.input.revision();
        if !self.timer && self.applied != self.seen {
            self.timer = true;
            app::add_timeout3(0.15, move |_| sender.send(Message::UtilityTick(id)));
        }
        changed
    }
}

// Index only the bounded, filtered tail. Never retain another full log.
fn problem_index(text: &str) -> Vec<(String, i32)> {
    let mut groups = std::collections::BTreeMap::new();
    let mut frames = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if let Some(at) = crate::paste::error_start(line) {
            let row = groups.entry(&line[at..]).or_insert((0usize, n as i32 + 1));
            row.0 += 1;
        } else if frames.len() < 128
            && (line.trim_start().starts_with("at ") || line.trim_start().starts_with("File \""))
        {
            frames.push((line.trim().chars().take(140).collect(), n as i32 + 1));
        }
    }
    let mut entries = groups
        .into_iter()
        .map(|(text, (count, line))| (std::cmp::Reverse(count), line, text))
        .collect::<Vec<_>>();
    entries.sort_unstable();
    entries
        .into_iter()
        .take(128)
        .map(|(count, line, s)| {
            (
                format!("{}×   {}", count.0, s.chars().take(140).collect::<String>()),
                line,
            )
        })
        .chain(frames)
        .collect()
}

#[test]
fn group_errors_and_keep_first_matching_line() {
    let rows = problem_index("1 ERROR bad\n  at main()\n2 ERROR bad\n");
    assert_eq!(
        rows,
        vec![("2×   ERROR bad".into(), 1), ("at main()".into(), 2)]
    );
}

pub struct LiveLog {
    styles: Rc<Buffer>,
    pub(crate) problems: Vec<(String, i32)>,
    pub path: PathBuf,
    pub output: Rc<Buffer>,
    editor: fltk::text::TextEditor,
    query: Input,
    regex: Button,
    follow: Button,
    pause: Button,
    baseline: Button,
    transfer: Button,
    counts: Button,
    copy_new: Button,
    status: Frame,
    reference: Option<(LogFilter, String)>,
    filter: LogFilter,
    stamp: Option<DiskStamp>,
    timer: bool,
    busy: bool,
    next: Instant,
    last_error: Option<String>,
}

impl LiveLog {
    pub(crate) fn jump(&mut self, rev: u64, line: i32) -> bool {
        if rev != self.output.revision() {
            return false;
        }
        self.follow.set_value(false);
        let at = self.output.start_of_line(line.saturating_sub(1));
        self.editor.set_insert_position(at);
        self.editor.show_insert_position();
        self.output.select(self.output.line_range(at));
        let _ = self.editor.take_focus();
        true
    }
    fn current_filter(&self) -> LogFilter {
        LogFilter {
            query: self.query.value(),
            regex: self.regex.value(),
        }
    }

    pub fn update(&mut self, id: u64, sender: app::Sender<Message>) {
        if self.busy || self.timer || self.pause.value() {
            return;
        }
        self.timer = true;
        let delay = if self.last_error.is_none() && self.current_filter() != self.filter {
            0.14
        } else {
            self.next
                .saturating_duration_since(Instant::now())
                .as_secs_f64()
                .max(0.001)
        };
        app::add_timeout3(delay, move |_| sender.send(Message::UtilityTick(id)));
    }
    fn read(&mut self, id: u64, sender: app::Sender<Message>) {
        self.timer = false;
        if self.busy {
            return;
        }
        let filter = self.current_filter();
        if self.pause.value() {
            return;
        }
        self.busy = true;
        let path = self.path.clone();
        let previous = (filter == self.filter)
            .then(|| self.stamp.clone())
            .flatten();
        std::thread::spawn(move || {
            sender.send(Message::LogRead(id, read_tail(&path, filter, previous)))
        });
    }
    pub fn finish(&mut self, result: Result<Option<LogResult>, String>) {
        self.busy = false;
        self.next = Instant::now() + Duration::from_millis(700);
        if self.pause.value() {
            return;
        }
        let data = match result {
            Ok(Some(value)) if value.filter == self.current_filter() => value,
            Ok(_) => return,
            Err(error) => {
                if self.last_error.as_ref() != Some(&error) {
                    self.status.set_label(&format!("Retrying · {error}"));
                    self.last_error = Some(error);
                }
                self.stamp = None;
                return;
            }
        };
        self.last_error = None;
        self.stamp = Some(data.stamp);
        self.filter = data.filter;
        let same = self
            .reference
            .as_ref()
            .is_some_and(|(filter, _)| *filter == self.filter);
        if same {
            self.transfer.activate();
            self.counts.activate();
            self.copy_new.activate();
        } else {
            self.transfer.deactivate();
            self.counts.deactivate();
            self.copy_new.deactivate();
        }
        let range = if data.clipped {
            "Recent window"
        } else {
            "Whole file"
        };
        self.status.set_label(&format!(
            "{} lines · {range} · Up to 512 KiB / 5,000 matches",
            data.count
        ));
        if !self.output.matches_text(&data.lines) {
            let top = self.editor.get_absolute_top_line_number().max(1);
            let horizontal =
                appearance::text_scrollbars(&self.editor).map_or(0, |[bar, _]| bar.value() as i32);
            self.output.set_text(&data.lines);
            self.styles.set_text(&data.styles);
            self.problems = data.problems;
            if self.follow.value() {
                self.editor.set_insert_position(self.output.len());
                self.editor.show_insert_position();
            } else {
                self.editor.scroll(top, horizontal);
            }
            self.editor.redraw();
        }
        if self.stamp.is_some() {
            self.baseline.activate();
        }
    }
    pub(crate) fn qa_filter(&mut self, value: &str) {
        self.query.set_value(value);
        self.stamp = None;
        self.next = Instant::now();
    }
    pub fn pin(&mut self) {
        if self.stamp.is_none() || self.current_filter() != self.filter {
            return;
        }
        self.reference = Some((self.filter.clone(), self.output.text()));
        self.counts.activate();
        self.copy_new.activate();
        self.baseline.set_label("Update baseline");
        self.transfer.activate();
        self.status
            .set_label("Baseline captured · Compare when new lines arrive");
    }
    pub fn new_matches(&self) -> Option<String> {
        let [old, current] = self.snapshots()?;
        Some(added_matches(&old, &current))
    }

    pub fn snapshots(&self) -> Option<[String; 2]> {
        let (query, old) = self.reference.as_ref()?;
        (self.stamp.is_some() && self.filter == *query && self.current_filter() == self.filter)
            .then(|| [old.clone(), self.output.text()])
    }
}

// Count occurrences so a recurring error survives even when its text is identical.
fn added_matches(old: &str, current: &str) -> String {
    let mut remaining = std::collections::HashMap::new();
    for line in old.lines() {
        *remaining.entry(line).or_insert(0usize) += 1;
    }
    let mut added = String::new();
    for line in current.lines() {
        if let Some(count) = remaining.get_mut(line)
            && *count > 0
        {
            *count -= 1;
            continue;
        }
        added.push_str(line);
        added.push('\n');
    }
    added
}

pub enum Utility {
    Preview(Preview),
    Log(Box<LiveLog>),
}

impl Utility {
    pub fn tick(&mut self, id: u64, sender: app::Sender<Message>, active: bool) {
        match self {
            Self::Preview(view) => {
                view.timer = false;
                if active {
                    view.refresh();
                }
            }
            Self::Log(log) => {
                log.timer = false;
                if active {
                    log.read(id, sender);
                }
            }
        }
    }
}

fn header(
    window: &Window,
    colors: &Colors,
    sender: app::Sender<Message>,
) -> (Group, Frame, Frame, Button) {
    let (group, mut paper) = start(window);
    surface(&mut paper, colors);
    let chrome = ui::panel(colors, true, false);
    let mut close = action(
        "",
        Some(Control::Close),
        ButtonLook::Quiet,
        colors,
        sender,
        Action::Close,
    );
    ui::name_action_button(&mut close, "Close view", Action::Close);
    (group, paper, chrome, close)
}

impl Page {
    pub fn markdown(
        window: &Window,
        colors: &Colors,
        sender: app::Sender<Message>,
        id: u64,
        buffer: Rc<Buffer>,
        mdx: bool,
    ) -> Self {
        let (mut group, mut paper, mut bar, mut close) = header(window, colors, sender);
        let mut source = CodePad::shared(colors, buffer.clone());
        let mut result = CodePad::new(colors, "");
        result.protect(colors, sender);
        result.editor.set_linenumber_width(0);
        result.editor.set_text_size(15);
        let mut left = ui::label("");
        caption(&mut left, "Markdown", colors, true);
        let mut right = ui::label("");
        caption(&mut right, "Preview", colors, true);
        let mut line = Frame::new(0, 0, 0, 0, None);
        line.set_frame(FrameType::FlatBox);
        let mut status = themed_label("", colors);
        let mut save = action(
            "Save",
            Some(Control::Save),
            ButtonLook::Outline,
            colors,
            sender,
            Action::Save,
        );
        let mode = Rc::new(std::cell::Cell::new(1usize));
        let mut views: Vec<_> = ["Source", "Split", "Preview"]
            .into_iter()
            .enumerate()
            .map(|(index, label)| {
                let mut b = button(label, None, ButtonLook::Outline, colors);
                b.set_type(fltk::button::ButtonType::Toggle);
                b.set_value(index == 1);
                let current = mode.clone();
                b.set_callback(move |_| {
                    current.set(index);
                    sender.send(Message::ReadingLayout);
                });
                b
            })
            .collect();
        let mut preview = Preview {
            mdx,
            source: id,
            input: buffer.clone(),
            output: result.buffer.clone(),
            editor: source.editor.clone(),
            display: result.editor.clone(),
            styles: result.styles.clone(),
            applied: u64::MAX,
            seen: buffer.revision(),
            timer: false,
            status: status.clone(),
        };
        preview.refresh();
        let theme = colors.clone();
        let context = colors.clone();
        source.editor.super_handle_first(false);
        source
            .editor
            .handle(move |widget, event| ui::popup::code(widget, event, &context, false));
        end(window, &mut group);
        Self {
            group,
            icon: PaletteIcon::File(FileIcon::for_name("notes.md")),
            utility: Some(Utility::Preview(preview)),
            json_pad: None,
            comparison: None,
            git: None,
            hex: None,
            visual_choice: None,
            layout: Box::new(move |x, y, w, h| {
                let p = theme.get();
                paper.resize(x, y, w, h);
                bar.resize(x, y, w, 39);
                save.resize(x + w - 125, y + 6, 78, 27);
                close.resize(x + w - 36, y + 6, 26, 27);
                let mode = mode.get();
                for (i, b) in views.iter_mut().enumerate() {
                    b.set_value(i == mode);
                    b.resize(x + 8 + i as i32 * 77, y + 6, 75, 27);
                }
                if w > 510 {
                    status.show();
                    status.resize(x + 248, y + 6, w - 383, 27);
                } else {
                    status.hide();
                }
                let split = match mode {
                    0 => w,
                    1 => w / 2,
                    _ => 0,
                };
                if mode != 2 {
                    left.show();
                    source.editor.show();
                    left.resize(x, y + 39, split, 28);
                    source.editor.resize(x, y + 67, split, h - 67);
                    source.apply_theme(p);
                } else {
                    left.hide();
                    source.editor.hide();
                }
                if mode == 1 {
                    line.show();
                    line.set_color(p.line);
                    line.resize(x + split, y + 39, 1, h - 39);
                } else {
                    line.hide();
                }
                if mode != 0 {
                    right.show();
                    result.editor.show();
                    right.resize(x + split + 1, y + 39, w - split - 1, 28);
                    result
                        .editor
                        .resize(x + split + 14, y + 77, w - split - 23, h - 88);
                } else {
                    right.hide();
                    result.editor.hide();
                }
                preview_theme(&mut result, p);
            }),
        }
    }

    pub fn live_log(
        window: &Window,
        colors: &Colors,
        sender: app::Sender<Message>,
        id: u64,
        path: PathBuf,
    ) -> Self {
        let (mut group, mut paper, mut bar, mut close) = header(window, colors, sender);
        let mut border = Frame::new(0, 0, 0, 0, None);
        let mut field = ui::input();
        ui::input_border(&mut border, &field, colors);
        ui::input_hint(&mut field, "Filter lines…", false, colors);

        let mut regex = button("", Some(Control::Regex), ButtonLook::Quiet, colors);
        ui::name_icon_button(
            &mut regex,
            "Use regex",
            "Use a regular expression to filter lines",
        );
        regex.set_type(fltk::button::ButtonType::Toggle);
        let mut follow = button(
            "Follow latest",
            Some(Control::Checkbox),
            ButtonLook::Quiet,
            colors,
        );
        follow.set_type(fltk::button::ButtonType::Toggle);
        follow.set_value(true);
        follow.set_tooltip("Keep the latest matches in view as the log updates");
        let mut pause = button("Pause", None, ButtonLook::Outline, colors);
        pause.set_type(fltk::button::ButtonType::Toggle);
        let mut baseline = button(
            "Pin baseline",
            Some(Control::Pin),
            ButtonLook::Quiet,
            colors,
        );
        let mut transfer = button(
            "Compare",
            Some(Control::Compare),
            ButtonLook::Outline,
            colors,
        );
        let mut copy_new = button("Copy new", None, ButtonLook::Outline, colors);
        let mut counts = button("Counts", None, ButtonLook::Outline, colors);
        counts.set_tooltip("Compare counts by log message");
        counts.deactivate();
        counts.set_callback(move |_| sender.send(Message::Do(Action::LogCounts)));
        copy_new.deactivate();
        copy_new.set_callback(move |_| sender.send(Message::CopyNewMatches(id)));
        baseline.deactivate();
        transfer.deactivate();
        transfer.set_callback(move |_| sender.send(Message::CompareLog(id)));
        let mut full = button(
            "Find in File",
            Some(Control::Search),
            ButtonLook::Quiet,
            colors,
        );
        full.set_tooltip("Search the whole source, including older entries outside the live tail");
        let source = path.clone();
        full.set_callback(move |_| {
            sender.send(Message::FileTarget(
                source.clone(),
                crate::actions::FileIntent::FindInLog,
            ))
        });
        let mut problems = button("Errors", Some(Control::Warning), ButtonLook::Quiet, colors);
        problems.set_tooltip("Group errors and jump to stack frames in this view");
        problems.set_callback(move |_| sender.send(Message::InspectLog(id)));
        let mut status = themed_label("Reading the last 512 KiB…", colors);
        let mut output = CodePad::new(colors, "");
        output.protect(colors, sender);
        output.editor.wrap_mode(fltk::text::WrapMode::None, 0);
        output.editor.set_linenumber_width(0);
        let mut log = LiveLog {
            styles: output.styles.clone(),
            problems: Vec::new(),
            path,
            output: output.buffer.clone(),
            editor: output.editor.clone(),
            query: field.clone(),
            regex: regex.clone(),
            follow: follow.clone(),
            pause: pause.clone(),
            baseline: baseline.clone(),
            transfer: transfer.clone(),
            counts: counts.clone(),
            copy_new: copy_new.clone(),
            status: status.clone(),
            reference: None,
            filter: LogFilter::default(),
            stamp: None,
            timer: false,
            busy: false,
            next: Instant::now(),
            last_error: None,
        };
        let mut info = status.clone();
        let mut query = field.clone();
        let mut pattern = regex.clone();
        pause.set_callback(move |button| {
            if button.value() {
                button.set_label("Resume");
                query.deactivate();
                pattern.deactivate();
                info.set_label("Paused · snapshot frozen");
            } else {
                button.set_label("Pause");
                query.activate();
                pattern.activate();
                info.set_label("Following…");
            }
        });
        let (mut display, latest) = (output.editor.clone(), output.buffer.clone());
        follow.set_callback(move |control| {
            if control.value() {
                display.set_insert_position(latest.len());
                display.show_insert_position();
            }
        });
        baseline.set_callback(move |_| sender.send(Message::PinLog(id)));
        let palette = colors.clone();
        log.update(id, sender);
        end(window, &mut group);
        Self {
            group,
            icon: PaletteIcon::File(FileIcon::for_name("live.log")),
            utility: Some(Utility::Log(Box::new(log))),
            json_pad: None,
            comparison: None,
            git: None,
            hex: None,
            visual_choice: None,
            layout: Box::new(move |x, y, w, h| {
                let p = palette.get();
                paper.resize(x, y, w, h);
                bar.resize(x, y, w, 77);
                let width = (w - 308).clamp(80, 660);
                border.resize(x + 12, y + 7, width, 28);
                field.resize(x + 20, y + 10, width - 16, 22);
                ui::apply_input_theme(&mut field, p);
                regex.resize(x + width + 16, y + 7, 27, 28);
                follow.resize(x + width + 47, y + 7, 120, 28);
                pause.resize(x + width + 173, y + 7, 79, 28);
                close.resize(x + w - 35, y + 7, 26, 28);
                baseline.resize(x + 12, y + 40, 145, 28);
                transfer.resize(x + 163, y + 40, 99, 28);
                copy_new.resize(x + 268, y + 40, 88, 28);
                counts.resize(x + 362, y + 40, 76, 28);
                output.apply_theme(p);
                output.editor.resize(x + 6, y + 83, w - 12, h - 119);
                problems.resize(x + 6, y + h - 30, 85, 26);
                status.resize(x + 98, y + h - 29, (w - 232).max(1), 24);
                full.resize(x + w - 128, y + h - 30, 116, 26);
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_matches_keep_extra_occurrences_in_arrival_order() {
        assert_eq!(added_matches("a\nb\na", "b\na\nc\na\na\nd"), "c\na\nd\n");
        assert_eq!(added_matches("a\nb", "b"), "");
    }

    #[test]
    fn live_tail_filters_and_follows_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trace.log");
        std::fs::write(
            &path,
            format!("{}\nINFO record\nERROR café\n", "x".repeat(TAIL as usize)),
        )
        .unwrap();
        let filter = LogFilter {
            query: "error".into(),
            regex: false,
        };
        let result = read_tail(&path, filter.clone(), None).unwrap().unwrap();
        let regex = LogFilter {
            query: r"^ERROR\s+caf.".into(),
            regex: true,
        };
        assert_eq!(
            read_tail(&path, regex, None).unwrap().unwrap().lines,
            "ERROR café\n"
        );
        let invalid = LogFilter {
            query: "[".into(),
            regex: true,
        };
        assert!(read_tail(&path, invalid, None).is_err());
        assert_eq!(result.lines, "ERROR café\n");
        assert!(result.clipped);
        assert!(
            read_tail(&path, filter.clone(), Some(result.stamp.clone()))
                .unwrap()
                .is_none()
        );
        std::fs::write(&path, "error after rotation").unwrap();
        assert_eq!(
            read_tail(&path, filter, Some(result.stamp))
                .unwrap()
                .unwrap()
                .lines,
            "error after rotation"
        );
    }

    #[test]
    fn preview_is_unicode_safe_and_does_not_evaluate_html() {
        let body =
            render("# Title\n\n- [x] café\n**ship** `code`\n```js\n*literal*\n```\n<script>");
        assert_eq!(body.marks.len(), body.body.len());
        assert!(body.body.contains("✓  café"));
        assert!(body.body.contains("*literal*"));
        assert!(body.body.contains("<script>"));
    }
}
