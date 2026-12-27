use std::{
    borrow::Cow,
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxSet};

mod json;
mod sql;
pub(crate) use json::colors as json_colors;
pub(crate) mod viewport;

pub const MAX_STYLED_BYTES: usize = 256 * 1024;
// A–W are shared style codes, X can set the row pitch. An identical
// palette at Y and above splits extremely long runs for native drawing.
pub const RUN_STYLE_OFFSET: u8 = 24;
pub const NORMAL: u8 = b'A';
pub const MATCH: u8 = b'Q';
pub const CURRENT_MATCH: u8 = b'R';
pub const CURSOR_SELECTION: u8 = b'S';
pub const BRACKET: u8 = b'T';

/// Non-overlapping common edges of two style buffers. Compare whole
/// blocks first so a caret move does not walk every byte in Rust.
pub fn unchanged_edges(old: &[u8], new: &[u8]) -> (usize, usize) {
    const BLOCK: usize = 256;
    let limit = old.len().min(new.len());
    let mut head = 0;
    while head + BLOCK <= limit && old[head..head + BLOCK] == new[head..head + BLOCK] {
        head += BLOCK;
    }
    while head < limit && old[head] == new[head] {
        head += 1;
    }
    let mut tail = 0;
    while tail + BLOCK <= limit - head
        && old[old.len() - tail - BLOCK..old.len() - tail]
            == new[new.len() - tail - BLOCK..new.len() - tail]
    {
        tail += BLOCK;
    }
    while tail < limit - head && old[old.len() - tail - 1] == new[new.len() - tail - 1] {
        tail += 1;
    }
    (head, tail)
}

#[test]
fn style_edges_bound_only_changed_bytes() {
    let old = b"BBFA".repeat(1000);
    for (start, end) in [
        (0, 0),
        (128, 130),
        (256, 256),
        (3070, 3500),
        (4000, 4000),
        (0, 4000),
    ] {
        let mut next = old.clone();
        next.splice(start..end, [b'Z'; 5]);
        assert_eq!(unchanged_edges(&old, &next), (start, old.len() - end));
        assert_eq!(unchanged_edges(&next, &old), (start, old.len() - end));
    }
    assert_eq!(unchanged_edges(&old, &old), (4000, 0));
}

pub struct Request {
    pub id: u64,
    pub language: String,
    pub revision: u64,
    pub map_tab_width: Option<usize>,
    pub text: String,
}

// Only the worker owns the incremental parse tree. Dropping a dense tree
// can take longer than a frame, so queue the release behind any in-flight
// parse, ahead of the next request. No messages for unrelated tabs.
pub enum Job {
    Parse(Request, Arc<AtomicBool>),
    Release,
}

pub enum Outcome {
    Ready(Request, Vec<u8>),
    Cancelled,
    Released,
}

pub struct Queue {
    sender: mpsc::Sender<Job>,
    owner: Option<u64>,
    pending: Option<Arc<AtomicBool>>,
}

impl Queue {
    pub fn channel() -> (Self, mpsc::Receiver<Job>) {
        let (sender, receiver) = mpsc::channel();
        (
            Self {
                sender,
                owner: None,
                pending: None,
            },
            receiver,
        )
    }

    pub fn send(&mut self, request: Request) -> bool {
        self.owner = Some(request.id);
        let stop = Arc::new(AtomicBool::new(false));
        self.pending = Some(stop.clone());
        self.sender.send(Job::Parse(request, stop)).is_ok()
    }

    // One request is in flight. Give each its own flag so a fast sequence
    // of tab switches cannot cancel a subsequent document by mistake.
    pub fn interrupt(&mut self) {
        if let Some(stop) = self.pending.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn forget(&mut self, id: u64) {
        if self.owner == Some(id) {
            self.interrupt();
            self.owner = None;
            let _ = self.sender.send(Job::Release);
        }
    }
}

#[derive(Default)]
pub struct Highlighter {
    previous: Option<(u64, bool, String, tree_sitter::Tree)>,
}

impl Highlighter {
    pub fn process(&mut self, job: Job) -> Outcome {
        let Job::Parse(request, stop) = job else {
            self.previous = None;
            return Outcome::Released;
        };
        if stop.load(Ordering::Relaxed) {
            // The queue already changed owner. Never pin a previous
            // document's source behind an interrupted replacement.
            self.previous = None;
            return Outcome::Cancelled;
        }
        let styles = self.parse(
            request.id,
            &request.language,
            Cow::Borrowed(&request.text),
            &stop,
        );
        if stop.load(Ordering::Relaxed) {
            self.previous = None;
            Outcome::Cancelled
        } else {
            Outcome::Ready(request, styles)
        }
    }

    pub fn compute<'a>(
        &mut self,
        id: u64,
        language: &str,
        text: impl Into<Cow<'a, str>>,
    ) -> Vec<u8> {
        self.parse(id, language, text.into(), &AtomicBool::new(false))
    }

    fn parse(&mut self, id: u64, language: &str, text: Cow<'_, str>, stop: &AtomicBool) -> Vec<u8> {
        let previous = self.previous.take();
        let rust = language == "Rust";
        let grammar = match language {
            "Rust" => tree_sitter_rust::LANGUAGE,
            "JSON" if text.len() <= json::TREE_BYTES => tree_sitter_json::LANGUAGE,
            _ => {
                drop(previous);
                return highlight_until(&text, language, stop);
            }
        };
        let mut parser = tree_sitter::Parser::new();
        if parser.set_language(&grammar.into()).is_err() {
            return highlight_until(&text, language, stop);
        }
        let previous =
            previous.filter(|(old_id, was_rust, _, _)| *old_id == id && *was_rust == rust);
        let edited = previous.map(|(_, _, old, mut tree)| {
            tree.edit(&input_edit(&old, &text));
            tree
        });
        let bytes = text.as_bytes();
        let mut cancelled = |_: &tree_sitter::ParseState| stop.load(Ordering::Relaxed);
        let options = tree_sitter::ParseOptions::new().progress_callback(&mut cancelled);
        let Some(tree) = parser.parse_with_options(
            &mut |offset, _| bytes.get(offset..).unwrap_or_default(),
            edited.as_ref(),
            Some(options),
        ) else {
            return if stop.load(Ordering::Relaxed) {
                Vec::new()
            } else {
                highlight_until(&text, language, stop)
            };
        };
        // The pinned JSON grammar reports errors for valid positive exponents
        // like 1e+2 and while keys are being edited. Keep the tree for the
        // next edit, but avoid flashing partial colors during error recovery.
        if !rust && tree.root_node().has_error() {
            let styles = json::colors(&text);
            self.previous = Some((id, rust, text.into_owned(), tree));
            return styles;
        }
        let mut styles = vec![NORMAL; text.len()];
        let mut cursor = tree.walk();
        loop {
            if stop.load(Ordering::Relaxed) {
                return Vec::new();
            }
            let node = cursor.node();
            let tone = match node.kind() {
                "string" if language == "JSON" && cursor.field_name() != Some("key") => Some(b'H'),
                "string" | "string_literal" | "raw_string_literal" | "char_literal" => Some(b'C'),
                "comment" | "line_comment" | "block_comment" => Some(b'D'),
                "type_identifier" | "primitive_type" => Some(b'E'),
                "number" | "integer_literal" | "float_literal" | "boolean_literal" | "null"
                | "true" | "false" => Some(b'F'),
                "fn" | "let" | "mut" | "pub" | "impl" | "use" | "struct" | "enum" | "mod"
                | "where" | "const" | "static" | "unsafe" | "trait" | "as" | "match" | "return"
                | "if" | "else" | "loop" | "while" | "for" | "in" | "async" | "await" | "move"
                | "self" | "super" | "crate" => Some(b'B'),
                _ => None,
            };
            if let Some(tone) = tone {
                styles[node.byte_range()].fill(tone);
            } else if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    drop(cursor);
                    self.previous = Some((id, rust, text.into_owned(), tree));
                    return styles;
                }
            }
        }
    }
}

#[test]
fn release_follows_queued_edits_and_keeps_unrelated_panes() {
    let (mut queue, jobs) = Queue::channel();
    let mut worker = Highlighter::default();
    let request = |id| Request {
        id,
        language: "JSON".into(),
        revision: 1,
        map_tab_width: None,
        text: "[17]".into(),
    };
    assert!(queue.send(request(4)));
    queue.forget(9);
    let Outcome::Ready(_, styles) = worker.process(jobs.try_recv().unwrap()) else {
        panic!()
    };
    assert_eq!(&styles[1..3], b"FF");
    assert_eq!(worker.previous.as_ref().unwrap().0, 4);
    assert!(queue.send(request(4)));
    queue.forget(4);
    queue.forget(4);
    assert!(queue.send(request(9)));
    queue.forget(4);
    assert!(matches!(
        worker.process(jobs.try_recv().unwrap()),
        Outcome::Cancelled
    ));
    assert!(worker.previous.is_none());
    assert!(matches!(
        worker.process(jobs.try_recv().unwrap()),
        Outcome::Released
    ));
    assert!(worker.previous.is_none());
    assert!(matches!(
        worker.process(jobs.try_recv().unwrap()),
        Outcome::Ready(..)
    ));
    assert_eq!(worker.previous.as_ref().unwrap().0, 9);
    assert!(jobs.try_recv().is_err());
}

#[test]
fn interruption_does_not_leak_to_a_new_request_or_publish_partial_styles() {
    let (mut queue, jobs) = Queue::channel();
    let mut worker = Highlighter::default();
    let request = |language: &str| Request {
        id: 12,
        language: language.to_owned(),
        revision: 6,
        map_tab_width: None,
        text: "SELECT 1".to_owned(),
    };
    assert!(queue.send(request("Java")));
    queue.interrupt();
    queue.interrupt();
    assert!(queue.send(request("SQL")));
    assert!(matches!(
        worker.process(jobs.try_recv().unwrap()),
        Outcome::Cancelled
    ));
    let Outcome::Ready(job, styles) = worker.process(jobs.try_recv().unwrap()) else {
        panic!()
    };
    assert_eq!(job.language, "SQL");
    assert_eq!(&styles, b"BBBBBBAF");
    assert!(jobs.try_recv().is_err());
}

#[test]
fn cancelling_during_parsing_skips_fallback_and_partial_results() {
    let mut worker = Highlighter::default();
    let stop = AtomicBool::new(true);
    for (language, input) in [
        ("Rust", "fn call() {}\n".repeat(3000)),
        ("JSON", "[1,2,3]".to_owned()),
        ("Java", "public class Price {}".to_owned()),
        ("JSP", "<%= data.getName() %>".to_owned()),
    ] {
        assert!(
            worker
                .parse(1, language, Cow::Borrowed(&input), &stop)
                .is_empty(),
            "{language}"
        );
        assert!(worker.previous.is_none());
    }
}

#[test]
fn changing_from_rust_to_plain_text_releases_the_old_tree() {
    let mut worker = Highlighter::default();
    let text = "fn read() {}";
    let colored = worker.compute(1, "Rust", text);
    assert_eq!(&colored[..2], b"BB");
    assert!(worker.previous.is_some());
    assert_eq!(
        worker.compute(1, "Plain Text", text),
        vec![NORMAL; text.len()]
    );
    assert!(worker.previous.is_none());
}

/// Prefix and suffix lengths in bytes, with all cuts on scalar boundaries.
/// Shared by incremental syntax parsing and the formatted JSON pane.
pub(crate) fn unchanged_text_edges(old: &str, new: &str) -> (usize, usize) {
    let (mut start, mut suffix) = unchanged_edges(old.as_bytes(), new.as_bytes());
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }
    (start, suffix)
}

#[test]
fn replacement_preserves_shared_utf8_prefix_and_suffix_bytes() {
    for a in ["", "x", "東京", "😀", "Áa", "ñ", "हिंदी", "λx", "م"] {
        for b in ["", "a", "東山", "😃", "Áb", "ı", "हिंदी", "μx", "ع"] {
            let old = format!("before{a}after");
            let new = format!("before{b}after");
            let (start, end) = unchanged_text_edges(&old, &new);
            let mut rebuilt = old.clone();
            rebuilt.replace_range(start..old.len() - end, &new[start..new.len() - end]);
            assert_eq!(rebuilt, new);
            // An insertion can begin with the first letter of "after".
            // Count those bytes once, even if the prefix absorbed them.
            assert!(start >= "before".len());
            assert!(start + end >= "beforeafter".len(), "{old:?} → {new:?}");
        }
    }
}

fn input_edit(old: &str, new: &str) -> tree_sitter::InputEdit {
    let (start, suffix) = unchanged_text_edges(old, new);
    let old_end = old.len() - suffix;
    let new_end = new.len() - suffix;
    tree_sitter::InputEdit {
        start_byte: start,
        old_end_byte: old_end,
        new_end_byte: new_end,
        start_position: point(old, start),
        old_end_position: point(old, old_end),
        new_end_position: point(new, new_end),
    }
}

fn point(text: &str, position: usize) -> tree_sitter::Point {
    let bytes = &text.as_bytes()[..position];
    let breaks = memchr::memchr_iter(b'\n', bytes);
    let row = breaks.count();
    let column = memchr::memrchr(b'\n', bytes).map_or(position, |last| position - last - 1);
    tree_sitter::Point::new(row, column)
}

pub fn guess(path: Option<&Path>) -> &'static str {
    crate::languages::detect(
        path.and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .unwrap_or(""),
    )
    .name
}

#[cfg(test)]
pub fn highlight(text: &str, language: &str) -> Vec<u8> {
    highlight_until(text, language, &AtomicBool::new(false))
}

fn highlight_until(text: &str, language: &str, stop: &AtomicBool) -> Vec<u8> {
    if language == "JSON" && text.len() <= MAX_STYLED_BYTES {
        return json::colors(text);
    }
    let mut result = vec![NORMAL; text.len()];
    if text.len() > MAX_STYLED_BYTES || language == "Plain Text" {
        return result;
    }
    if matches!(language, "SQL" | "PL/SQL") {
        sql::paint(text, &mut result);
        return result;
    }
    if language == "Log" {
        paint_log(text, &mut result);
        return result;
    }
    if language == "TOML" {
        paint_toml(text, &mut result);
        return result;
    }
    if language == "JSP" {
        return highlight_jsp(text, stop);
    }
    static GRAMMARS: OnceLock<SyntaxSet> = OnceLock::new();
    let grammars = GRAMMARS.get_or_init(SyntaxSet::load_defaults_newlines);
    let definition = crate::languages::named(language);
    let syntax = definition
        .and_then(|language| {
            grammars
                .find_syntax_by_name(language.grammar)
                .or_else(|| {
                    language
                        .extensions
                        .iter()
                        .find_map(|ext| grammars.find_syntax_by_extension(ext))
                })
                .or_else(|| match language.name {
                    "JSP" => grammars.find_syntax_by_name("HTML"),
                    "TypeScript" => grammars.find_syntax_by_name("JavaScript"),
                    _ => None,
                })
        })
        .or_else(|| grammars.find_syntax_by_name(language));
    let Some(syntax) = syntax else {
        paint_fallback(
            text,
            &mut result,
            definition.and_then(|language| language.comment),
        );
        return result;
    };
    let mut parser = ParseState::new(syntax);
    let mut scopes = ScopeStack::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        // A single grammar line cannot be interrupted. Yield between
        // lines, including during the initial pass through a new tab.
        if stop.load(Ordering::Relaxed) {
            return Vec::new();
        }
        if line.len() <= 8192
            && let Ok(operations) = parser.parse_line(line, grammars)
        {
            let mut start = 0;
            for (end, operation) in operations {
                if end <= line.len() {
                    result[offset + start..offset + end].fill(role(&scopes));
                    start = end;
                }
                let _ = scopes.apply(&operation);
            }
            result[offset + start..offset + line.len()].fill(role(&scopes));
        }
        offset += line.len();
    }
    if language == "Java" {
        color_java_names(text, &mut result);
    }
    result
}

fn color_java_names(text: &str, styles: &mut [u8]) {
    static NAMES: OnceLock<regex::Regex> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        regex::Regex::new(r"(?m)@[A-Za-z_][A-Za-z_0-9]*|\b[A-Z][A-Za-z_0-9]+\b")
            .expect("Java name pattern")
    });
    for name in names.find_iter(text) {
        let token = &mut styles[name.range()];
        if !token.iter().any(|style| matches!(style, b'C' | b'D')) {
            if name.as_str().starts_with('@') {
                token.fill(b'G');
            } else if token.iter().all(|style| *style == NORMAL) {
                token.fill(b'E');
            }
        }
    }
}

fn paint_log(text: &str, styles: &mut [u8]) {
    let mut offset = 0;
    for record in text.split_inclusive('\n') {
        let line = record.trim_end();
        let frame = line.trim_start();
        let paint = &mut styles[offset..offset + line.len()];
        offset += record.len();
        if frame.starts_with("at ") || frame.starts_with("File \"") {
            paint.fill(b'E');
            if let Some(i) = line.rfind('(').or_else(|| line.find('"')) {
                paint[i..].fill(b'B');
            }
        } else {
            let lower = frame.to_ascii_lowercase();
            if let Some(i) = [
                "error",
                "panic",
                "exception",
                "traceback",
                "fatal",
                "caused by:",
            ]
            .into_iter()
            .filter_map(|k| lower.find(k))
            .min()
            {
                let start = line.len() - frame.len() + i;
                paint[start..].fill(b'C');
            } else if let Some(i) = lower.find("warn") {
                paint[line.len() - frame.len() + i..].fill(b'G');
            }
        }
    }
}

#[test]
fn marks_log_frames_and_keeps_byte_alignment() {
    let log = "INFO started\n请求 ERROR failed\n    at Ship.run(Ship.java:19)\n  File \"包.py\", line 4\n";
    let styles = highlight(log, guess(Some(Path::new("sample.log"))));
    assert_eq!(styles.len(), log.len());
    for (token, tone) in [
        ("INFO", NORMAL),
        ("ERROR", b'C'),
        ("Ship.run", b'E'),
        ("Ship.java", b'B'),
        ("包.py", b'B'),
    ] {
        assert_eq!(styles[log.find(token).unwrap()], tone);
    }
}

fn highlight_jsp(text: &str, stop: &AtomicBool) -> Vec<u8> {
    static JSP: OnceLock<regex::Regex> = OnceLock::new();
    let mut styles = highlight_until(text, "HTML", stop);
    let fragments = JSP.get_or_init(|| {
        regex::Regex::new(r"(?s)<%--.*?--%>|<%[@!=]?(.*?)%>|\$\{([^}]*?)\}")
            .expect("JSP fragment pattern")
    });
    for fragment in fragments.captures_iter(text) {
        if stop.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let whole = fragment.get(0).expect("JSP match");
        if whole.as_str().starts_with("<%--") {
            styles[whole.range()].fill(b'D');
        } else {
            styles[whole.range()].fill(b'B');
            if let Some(java) = fragment.get(1) {
                let embedded = highlight_until(java.as_str(), "Java", stop);
                if stop.load(Ordering::Relaxed) {
                    return Vec::new();
                }
                styles[java.range()].copy_from_slice(&embedded);
            } else if let Some(expression) = fragment.get(2) {
                paint_fallback(expression.as_str(), &mut styles[expression.range()], None);
            }
        }
    }
    styles
}

fn role(scopes: &ScopeStack) -> u8 {
    static GROUPS: OnceLock<Vec<(Scope, u8)>> = OnceLock::new();
    let groups = GROUPS.get_or_init(|| {
        [
            ("entity.name", b'E'),
            ("support.type", b'E'),
            ("storage.type", b'B'),
            ("storage", b'B'),
            ("keyword", b'B'),
            ("comment", b'D'),
            ("string", b'C'),
            ("constant", b'F'),
            ("markup.heading", b'G'),
            ("markup.raw", b'C'),
            ("punctuation.definition.heading", b'G'),
            ("punctuation.definition.comment", b'D'),
        ]
        .into_iter()
        .filter_map(|(name, style)| Scope::new(name).ok().map(|scope| (scope, style)))
        .collect()
    });
    for scope in scopes.as_slice().iter().rev() {
        if let Some((_, style)) = groups
            .iter()
            .find(|(prefix, _)| prefix.is_prefix_of(*scope))
        {
            return *style;
        }
    }
    NORMAL
}

fn paint_toml(text: &str, styles: &mut [u8]) {
    static TOKENS: OnceLock<regex::Regex> = OnceLock::new();
    let tokens = TOKENS.get_or_init(|| regex::Regex::new(
        r#"(?m)^(?:[ \t]*)(\[.*?\])|("(?:\\.|[^"\\\n])*"|'[^'\n]*')|(#.*$)|(\b(?:true|false|[0-9]+)\b)"#,
    ).expect("TOML highlighting pattern"));
    for capture in tokens.captures_iter(text) {
        for (group, color) in [(1, b'G'), (2, b'C'), (3, b'D'), (4, b'F')] {
            if let Some(token) = capture.get(group) {
                styles[token.range()].fill(color);
            }
        }
    }
}

fn paint_fallback(text: &str, styles: &mut [u8], comment: Option<&str>) {
    static TOKENS: OnceLock<regex::Regex> = OnceLock::new();
    let tokens = TOKENS.get_or_init(|| regex::Regex::new(
        r#"("(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*')|(//|--|#)|\b(class|struct|enum|import|package|fun|fn|func|let|var|val|const|if|else|return|for|while|public|private|true|false|null|nil|[0-9]+)\b"#,
    ).expect("fallback syntax pattern"));
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        for capture in tokens.captures_iter(line) {
            if let Some(string) = capture.get(1) {
                styles[offset + string.start()..offset + string.end()].fill(b'C');
            } else if let Some(marker) = capture.get(2) {
                if Some(marker.as_str()) == comment {
                    styles[offset + marker.start()..offset + line.len()].fill(b'D');
                    break;
                }
            } else if let Some(word) = capture.get(3) {
                styles[offset + word.start()..offset + word.end()].fill(b'B');
            }
        }
        offset += line.len();
    }
}
