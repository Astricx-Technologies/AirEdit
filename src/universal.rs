//! Short-lived search, with live documents taking precedence over backing files.
use crate::{actions::Action, files, history, icons::Control};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
};
mod live;

pub(crate) const RESULTS: usize = 200;
const SCAN_BLOCK: usize = 128 << 10;
pub(crate) const TERM_LIMIT: usize = 256;
const FILE_LIMIT: usize = 2 << 20;
const BUDGET: usize = 64 << 20;

/// Only the matching bytes survive the scan, never a full buffer snapshot.
#[derive(Clone)]
pub struct TextMatch {
    pub range: Range<i32>,
    pub original: String,
    pub revision: Option<u64>,
}
impl TextMatch {
    fn new(text: &str, range: Range<i32>, revision: Option<u64>) -> Self {
        Self {
            original: text[range.start as usize..range.end as usize].into(),
            range,
            revision,
        }
    }
}

#[derive(Clone)]
pub enum Target {
    Live(u64, Option<TextMatch>),
    File(PathBuf, Option<Box<crate::folder::Hit>>),
    Setting(crate::workbench::Setting),
    Command(Action),
    History(history::Version, Option<TextMatch>),
}
#[derive(Clone)]
pub struct Hit {
    pub title: String,
    pub marked: Option<Range<usize>>,
    pub detail: String,
    pub target: Target,
    pub line: i32,
}
pub enum LiveText {
    Inline(String),
    // Only the toolkit thread touches an editable gap buffer. At most
    // one request from this worker can be outstanding at a time.
    Stream {
        len: usize,
        read: Box<dyn Fn(usize) -> Option<String> + Send>,
    },
}

pub struct Source {
    pub id: u64,
    pub revision: u64,
    pub name: String,
    pub path: Option<PathBuf>,
    pub kind: String,
    pub text: Option<LiveText>,
}
#[derive(Default)]
pub struct Request {
    pub query: String,
    pub live: Vec<Source>,
    pub recent: Vec<PathBuf>,
    pub root: Option<PathBuf>,
    pub state: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    All,
    Open,
    Folder,
    Recent,
    Notes,
    Symbols,
    Commands,
    Settings,
    History,
}

impl Scope {
    // The same catalog drives typed queries and keyboard-accessible suggestions.
    pub const FILTERS: &[(Self, &str, &str, Control)] = &[
        (
            Self::Open,
            "open:",
            "Open tabs and unsaved edits",
            Control::Tabs,
        ),
        (
            Self::Folder,
            "folder:",
            "Current folder",
            Control::SearchFolder,
        ),
        (Self::Notes, "notes:", "Scratchpads", Control::Notes),
        (Self::Recent, "recent:", "Recent files", Control::Document),
        (Self::Symbols, "symbols:", "Symbols", Control::Code),
        (Self::Commands, "commands:", "Commands", Control::Commands),
        (Self::Settings, "settings:", "Settings", Control::Gear),
        (Self::History, "history:", "Local history", Control::History),
    ];

    pub fn parse(query: &str) -> (Self, &str) {
        let query = query.trim();
        for &(scope, prefix, ..) in Self::FILTERS {
            if query
                .get(..prefix.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
            {
                return (scope, query[prefix.len()..].trim());
            }
        }
        (Self::All, query)
    }

    pub fn includes(
        self,
        scratchpad: bool,
        path: Option<&Path>,
        root: Option<&Path>,
        recent: &[PathBuf],
    ) -> bool {
        match self {
            Self::Recent => !scratchpad && path.is_some_and(|p| recent.iter().any(|r| r == p)),
            Self::Folder => {
                !scratchpad && path.zip(root).is_some_and(|(p, root)| p.starts_with(root))
            }
            Self::Notes => scratchpad,
            _ => self.needs_live(),
        }
    }

    pub fn needs_live(self) -> bool {
        !matches!(self, Self::Settings | Self::Commands | Self::History)
    }
}

// Fast declaration hints on a bounded line prefix, with no language server.
// Only the declared name is eligible, never a reference in a parameter or body.
fn declaration(line: &str) -> Option<&str> {
    fn identifier(text: &str) -> Option<&str> {
        let name = text
            .trim_start()
            .split(|ch: char| !ch.is_alphanumeric() && ch != '_' && ch != '$')
            .next()?;
        (!name.is_empty()).then_some(name)
    }

    let mut words = line.split_whitespace();
    let mut first = words.next()?;
    if first.eq_ignore_ascii_case("create") {
        let mut kind = words.next()?;
        if kind.eq_ignore_ascii_case("or") && words.next()?.eq_ignore_ascii_case("replace") {
            kind = words.next()?;
        }
        if ["table", "view", "index", "function", "procedure", "trigger"]
            .iter()
            .any(|k| k.eq_ignore_ascii_case(kind))
        {
            let mut name = words.next()?;
            if name.eq_ignore_ascii_case("if")
                && words.next()?.eq_ignore_ascii_case("not")
                && words.next()?.eq_ignore_ascii_case("exists")
            {
                name = words.next()?;
            }
            return Some(name.split('(').next()?.trim_matches(['"', '`', '[', ']']));
        }
        return None;
    }
    let mut modifiers = false;
    while matches!(
        first,
        "pub"
            | "pub(crate)"
            | "pub(super)"
            | "public"
            | "private"
            | "protected"
            | "internal"
            | "static"
            | "abstract"
            | "virtual"
            | "default"
            | "final"
            | "override"
            | "export"
            | "async"
            | "unsafe"
            | "extern"
            | "inline"
            | "sealed"
            | "open"
            | "suspend"
    ) {
        modifiers = true;
        first = words.next()?;
    }
    match first {
        "func" if line.contains("func (") => identifier(line.split_once(')')?.1),
        "const" => {
            let name = words.next()?;
            identifier(if name == "fn" { words.next()? } else { name })
        }
        "class" | "struct" | "record" | "trait" | "enum" | "def" | "fn" | "function" | "func"
        | "interface" | "type" | "fun" | "protocol" | "namespace" | "mod" => {
            identifier(words.next()?)
        }
        "return" | "throw" | "if" | "for" | "while" | "switch" | "catch" | "new" | "else"
        | "case" => None,
        _ => {
            // Typed Java, C-family and C# methods, including generic return types.
            let (head, _) = line.split_once('(')?;
            if head.contains(['=', ';', '{', '}', '"', '\'', '/', ':']) {
                return None;
            }
            let mut parts = head.split_whitespace().rev();
            let name = parts.next()?.trim_start_matches(['*', '&']);
            if !modifiers && parts.next().is_none() || name.contains('.') {
                return None;
            }
            identifier(name)
        }
    }
}

struct Scan<'a> {
    scope: Scope,
    literal: regex::Regex,
    fixed: Option<memchr::memmem::Finder<'a>>,
    hits: Vec<Hit>,
    seen: HashSet<PathBuf>,
    bytes: usize,
    files: usize,
    current: &'a dyn Fn() -> bool,
}
impl Scan<'_> {
    fn done(&self) -> bool {
        self.hits.len() >= RESULTS
            || self.files >= 4000
            || self.bytes >= BUDGET
            || !(self.current)()
    }
    // Search many lines at once. Only matching lines need to be decoded as
    // declarations or trimmed for display. The overlap handles a literal
    // crossing the edge even when Unicode case folding changes its byte size.
    fn next_match(&self, text: &str) -> Option<Range<usize>> {
        let mut from = 0;
        while from < text.len() && (self.current)() {
            let mut end = (from + SCAN_BLOCK).min(text.len());
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            let block = &text[from..end];
            // Use the longest case-invariant ASCII run. In a log, the
            // dash of an order ID can occur in every timestamp while
            // its numeric suffix may only occur in the final record.
            if (block.len() < 4096
                || self
                    .fixed
                    .as_ref()
                    .is_none_or(|finder| finder.find(block.as_bytes()).is_some()))
                && let Some(found) = self.literal.find(block)
            {
                return Some(from + found.start()..from + found.end());
            }
            if end == text.len() {
                break;
            }
            from = end - TERM_LIMIT * 4;
            while !text.is_char_boundary(from) {
                from -= 1;
            }
        }
        None
    }

    fn disk(&mut self, path: &Path, kind: &str) {
        if self.done() || !self.seen.insert(path.to_owned()) || path.is_symlink() {
            return;
        }
        self.files += 1;
        let Ok(meta) = path.metadata() else { return };
        if !meta.is_file() {
            return;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let limit = FILE_LIMIT.min(BUDGET - self.bytes);
        if meta.len() > limit as u64 {
            self.look(kind, &name, "", |_| Target::File(path.to_owned(), None));
        } else {
            self.bytes += meta.len() as usize;
            if let Ok(file) = files::load_limited(path, None, limit as u64) {
                self.look(kind, &name, &file.text, |span| {
                    Target::File(
                        file.path.clone(),
                        span.map(|range| {
                            Box::new(crate::folder::Hit {
                                range,
                                stamp: file.stamp.clone(),
                                format: file.format,
                            })
                        }),
                    )
                });
            }
        }
    }
}

#[cfg(test)]
fn search(req: Request, current: impl Fn() -> bool) -> Vec<Hit> {
    search_batches(req, current, |_| true)
}

// Local results keep their order when disk results arrive. The caller
// may publish the prefix and defer I/O while older reads are still busy.
pub fn search_batches(
    req: Request,
    current: impl Fn() -> bool,
    before_files: impl FnOnce(Vec<Hit>) -> bool,
) -> Vec<Hit> {
    let (scope, text) = Scope::parse(&req.query);
    if (text.is_empty() && !matches!(scope, Scope::Commands | Scope::Settings))
        || text.contains('\n')
        || text.len() > TERM_LIMIT
        || !current()
    {
        return vec![];
    }
    let Ok(literal) = regex::RegexBuilder::new(&regex::escape(text))
        .case_insensitive(true)
        .build()
    else {
        return vec![];
    };
    let mut scan = Scan {
        scope,
        literal,
        fixed: text
            .as_bytes()
            .split(|b| !b.is_ascii_digit() && !b.is_ascii_punctuation())
            .filter(|run| !run.is_empty())
            .max_by_key(|run| run.len())
            .map(memchr::memmem::Finder::new),
        hits: vec![],
        seen: HashSet::new(),
        files: 0,
        bytes: 0,
        current: &current,
    };
    if scope == Scope::History {
        if let Some(root) = req.state {
            if !before_files(Vec::new()) || !current() {
                return vec![];
            }
            for version in history::searchable(&root.join("history")).unwrap_or_default() {
                if scan.done() {
                    break;
                }
                if let Ok(text) = history::read(&version) {
                    scan.bytes += text.len();
                    scan.look("History", &version.label, &text, |span| {
                        Target::History(
                            version.clone(),
                            span.map(|range| TextMatch::new(&text, range, None)),
                        )
                    });
                }
            }
        }
        return scan.hits;
    }
    if matches!(scope, Scope::All | Scope::Settings) {
        for setting in crate::workbench::Setting::all() {
            if scan.literal.is_match(setting.name) {
                scan.hits.push(Hit {
                    title: setting.name.into(),
                    marked: None,
                    detail: if setting.category() == setting.name {
                        "Settings".into()
                    } else {
                        format!("Settings · {}", setting.category())
                    },
                    target: Target::Setting(setting),
                    line: 0,
                });
            }
        }
        scan.hits
            .sort_by_key(|hit| !hit.title.eq_ignore_ascii_case(text));
    }
    if matches!(scope, Scope::All | Scope::Commands) {
        let start = scan.hits.len();
        for &(action, name) in Action::COMMANDS {
            if scan.done() {
                break;
            }
            if scan.literal.is_match(name) {
                scan.hits.push(Hit {
                    title: name.into(),
                    marked: None,
                    detail: "Command".into(),
                    target: Target::Command(action),
                    line: 0,
                });
            }
        }
        if !text.is_empty() {
            scan.hits[start..].sort_by_key(|hit| {
                let title = hit.title.trim_end_matches('…');
                (
                    !title.eq_ignore_ascii_case(text),
                    !title
                        .get(..text.len())
                        .is_some_and(|p| p.eq_ignore_ascii_case(text)),
                    title.len(),
                )
            });
        }
    }
    if !scope.needs_live() {
        return scan.hits;
    }
    // Preserve room for file results when a short query matches most commands.
    if scope == Scope::All {
        scan.hits.truncate(32);
    }
    let menu_count = scan.hits.len();
    let mut live_paths = HashMap::new();
    for src in req.live {
        if scan.done() {
            break;
        }
        if scope.includes(
            src.kind == "Scratchpad",
            src.path.as_deref(),
            req.root.as_deref(),
            &req.recent,
        ) && !scan.live(&src)
        {
            // A vanished, replaced or cancelled buffer must never fall
            // through to a stale copy in recents or the folder walk.
            return Vec::new();
        }
        if let Some(path) = src.path {
            scan.seen.insert(path.clone());
            live_paths.insert(src.id, path);
        }
    }
    // Give live edits priority over loose menu matches. Exact setting names
    // remain the first choice and never toggle the preference on navigation.
    if scope == Scope::All && menu_count > 0 {
        let exact = scan.hits[..menu_count]
            .iter()
            .take_while(|h| h.title.eq_ignore_ascii_case(text))
            .count();
        scan.hits[exact..].rotate_left(menu_count - exact);
    }
    let notes = matches!(scope, Scope::All | Scope::Notes | Scope::Symbols);
    let recent = matches!(scope, Scope::All | Scope::Recent | Scope::Symbols);
    let folder = matches!(scope, Scope::All | Scope::Folder | Scope::Symbols);
    if !scan.done()
        && ((notes && req.state.is_some())
            || (recent && !req.recent.is_empty())
            || (folder && req.root.is_some()))
    {
        // Keep the originals unqualified until we know which other files
        // have the same name. No text buffer is retained here.
        let mut local = scan.hits.clone();
        qualify_duplicates(&mut local, &live_paths);
        if !before_files(local) || !current() {
            return Vec::new();
        }
    }
    if notes
        && !scan.done()
        && let Some(state) = req.state.as_deref()
    {
        for path in crate::session::notes(state) {
            if scan.done() {
                break;
            }
            scan.disk(&path, "Scratchpad");
        }
    }
    if recent {
        for path in req.recent {
            if scan.done() {
                break;
            }
            if !req.state.as_ref().is_some_and(|s| path.starts_with(s)) {
                scan.disk(&path, "Recent");
            }
        }
    }
    if !scan.done()
        && folder
        && let Some(root) = req.root
    {
        let state = req.state;
        let walk = ignore::WalkBuilder::new(&root)
            .require_git(false)
            .follow_links(false)
            .filter_entry(move |entry| !state.as_ref().is_some_and(|s| entry.path().starts_with(s)))
            .build();
        for item in walk.take(12000) {
            if scan.done() {
                break;
            }
            let Ok(entry) = item else { continue };
            if entry.file_type().is_some_and(|t| t.is_file()) {
                scan.disk(entry.path(), "Folder");
            }
        }
    }
    if current() {
        qualify_duplicates(&mut scan.hits, &live_paths);
    }
    scan.hits
}

// Give identical file names the same short folder suffix as the tab strip.
// Collapse occurrences by path before computing labels, otherwise repeated
// hits from a single file would incorrectly count as duplicate documents.
fn qualify_duplicates(hits: &mut [Hit], live: &HashMap<u64, PathBuf>) {
    let mut paths = HashMap::new();
    let mut files = Vec::new();
    let indices: Vec<_> = hits
        .iter()
        .map(|hit| {
            let path = match &hit.target {
                Target::File(path, _) => path,
                Target::Live(id, _) => live.get(id)?,
                _ => return None,
            };
            let name = path.file_name()?.to_str()?;
            Some(*paths.entry(path).or_insert_with(|| {
                files.push((name, Some(path.as_path()), false));
                files.len() - 1
            }))
        })
        .collect();
    let labels = crate::workspace::labels(files.iter().copied());
    let suffixes: Vec<_> = labels
        .iter()
        .zip(files)
        .map(|(label, (name, _, _))| &label[name.len()..])
        .collect();
    for (hit, index) in hits.iter_mut().zip(indices) {
        if let Some(index) = index {
            hit.detail.push_str(suffixes[index]);
        }
    }
}

#[cfg(test)]
mod tests;
