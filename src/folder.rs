#[path = "folder_edits.rs"]
mod edits;
pub use edits::Sheet;
pub mod scope;
pub mod timeline;
use std::path::Path;

use crate::{
    files::{self, DiskStamp, Format},
    search::{self, Options},
};
use ignore::{WalkBuilder, overrides::OverrideBuilder};
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_FILE: u64 = 8 * 1024 * 1024;
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_FILES: usize = 500;
const MAX_WALK: usize = 30_000;
// Keep a basic preview for each file and share the remaining rows across the scan.
const BASE_ROWS: usize = 40;
const EXTRA_ROWS: usize = 20_000;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Request {
    pub root: PathBuf,
    pub query: String,
    pub replacement: String,
    pub include: String,
    pub options: Options,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Sample {
    #[serde(skip)]
    first_match: Option<Found>,
    // Current display context belongs only to the open preview.
    #[serde(skip)]
    pub review_hint: Option<Box<str>>,
    pub line: usize,
    pub before: String,
    pub after: String,
    pub changes: usize,
}

#[derive(Clone)]
struct Found {
    range: std::ops::Range<i32>,
    // Byte offsets in the displayed snippet, after normalizing tabs, control
    // characters and line breaks. Never use these to edit the actual file.
    marks: Vec<std::ops::Range<u16>>,
}

impl Sample {
    pub fn find_line(&self) -> (&str, impl Iterator<Item = std::ops::Range<usize>> + '_) {
        let marks = self
            .first_match
            .as_ref()
            .map_or(&[][..], |hit| hit.marks.as_slice());
        let indent = self.before.len() - self.before.trim_start().len();
        let skip = marks
            .first()
            .map_or(indent, |m| indent.min(m.start as usize));
        (
            &self.before[skip..],
            marks
                .iter()
                .map(move |m| m.start as usize - skip..m.end as usize - skip),
        )
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct FilePreview {
    #[serde(skip)]
    omitted: Vec<(usize, Option<usize>)>,
    pub path: PathBuf,
    pub matches: usize,
    #[serde(skip)]
    pub samples: Vec<Sample>,
    #[serde(skip)]
    edits: Option<Vec<(std::ops::Range<usize>, String)>>,
    stamp: DiskStamp,
    fingerprint: u64,
    format: Format,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Preview {
    #[serde(skip)]
    pub live: HashMap<usize, (u64, u64)>,
    #[serde(skip)]
    pub omissions: Vec<String>,
    pub files: Vec<FilePreview>,
    pub skipped: usize,
    pub limited: bool,
    #[serde(skip)]
    pub reversing: bool,
    #[serde(skip)]
    pub journal: Option<PathBuf>,
    #[serde(skip)]
    pub relocated: HashSet<usize>,
}

pub struct Rebase {
    path: PathBuf,
    stamp: DiskStamp,
    fingerprint: u64,
    lengths: Vec<(std::ops::Range<usize>, usize)>,
}

pub struct Backup {
    encoding: files::Encoding,
    pub path: PathBuf,
    stamp: DiskStamp,
    original: std::sync::Arc<std::fs::File>,
    span: std::ops::Range<u64>,
    saved: [u8; 32],
}

#[derive(Default)]
pub struct Applied {
    pub undo: Vec<Backup>,
    pub journal_warning: bool,
    pub paths: Vec<PathBuf>,
    pub failure: Option<String>,
    pub updates: Vec<Rebase>,
}

#[derive(Default)]
pub struct Scope {
    pub filters: scope::Selection,
    pub exclude: String,
    pub shallow: bool,
    pub individual: bool,
    pub live: HashMap<PathBuf, (u64, u64, String, Format)>,
}

impl Preview {
    // Called on the sheet worker. Live hits contain transient edits and must
    // never enter a write request or a persisted review.
    pub fn saved_only(self: std::sync::Arc<Self>) -> std::sync::Arc<Self> {
        if self.live.is_empty() {
            return self;
        }
        std::sync::Arc::new(Self {
            files: self
                .files
                .iter()
                .enumerate()
                .filter(|(i, _)| !self.live.contains_key(i))
                .map(|(_, f)| f.clone())
                .collect(),
            limited: self.limited,
            skipped: self.skipped + self.live.len(),
            ..Default::default()
        })
    }
    fn skip(&mut self, path: &Path, reason: &str) {
        self.skipped += 1;
        if self.omissions.len() < 500 {
            self.omissions.push(format!(
                "{}  ·  {}",
                path.display().to_string().replace(char::is_control, "�"),
                reason
            ));
        }
    }
}

pub fn preview(
    request: &Request,
    dirty: &HashSet<PathBuf>,
    cancel: &AtomicBool,
) -> io::Result<Preview> {
    preview_steps(request, dirty, cancel, &[])
}

pub fn preview_steps(
    request: &Request,
    dirty: &HashSet<PathBuf>,
    cancel: &AtomicBool,
    steps: &[crate::recipe::Step],
) -> io::Result<Preview> {
    scan(request, dirty, cancel, steps, false, Scope::default())
}

#[cfg(test)]
pub fn find(
    request: &Request,
    dirty: &HashSet<PathBuf>,
    cancel: &AtomicBool,
) -> io::Result<Preview> {
    scan(request, dirty, cancel, &[], true, Scope::default())
}

fn walker(root: &Path, include: &str, exclude: &str, shallow: bool) -> io::Result<ignore::Walk> {
    let mut overrides = OverrideBuilder::new(root);
    for glob in include
        .split(',')
        .map(str::trim)
        .filter(|glob| !glob.is_empty())
    {
        overrides
            .add(glob)
            .map_err(|error| files::invalid(&error.to_string()))?;
    }
    for pattern in exclude.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        overrides
            .add(&format!("!{pattern}"))
            .map_err(|e| files::invalid(&e.to_string()))?;
    }
    Ok(WalkBuilder::new(root)
        .max_depth(shallow.then_some(1))
        .follow_links(false)
        .require_git(false)
        .overrides(
            overrides
                .build()
                .map_err(|error| files::invalid(&error.to_string()))?,
        )
        .build())
}
pub fn scan(
    request: &Request,
    dirty: &HashSet<PathBuf>,
    cancel: &AtomicBool,
    steps: &[crate::recipe::Step],
    find_only: bool,
    mut scope: Scope,
) -> io::Result<Preview> {
    let mut extra_rows = EXTRA_ROWS;
    let mut retained = 0;
    let regex = compile(request)?;
    let root = request.root.canonicalize()?;
    let mut walk = walker(&root, &request.include, &scope.exclude, scope.shallow)?;
    let mut result = Preview::default();
    let mut bytes_read = 0;
    for entry in walk.by_ref().take(MAX_WALK) {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Preview canceled.",
            ));
        }
        let Ok(entry) = entry else {
            result.skip(&root, "Directory entry unavailable");
            continue;
        };
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let path = entry.path();
        if !scope
            .filters
            .allows(path.strip_prefix(&root).unwrap_or(path))
        {
            continue;
        }
        let live = if find_only {
            scope.live.remove(path)
        } else {
            None
        };
        if live.is_none() && dirty.contains(path) {
            result.skip(
                path,
                if find_only {
                    "Unsaved buffer unavailable or over search budget"
                } else {
                    "Unsaved edits"
                },
            );
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            result.skip(path, "Cannot read file metadata");
            continue;
        };
        let size = live
            .as_ref()
            .map_or(metadata.len(), |item| item.2.len() as u64);
        if size > MAX_FILE {
            result.skip(path, "Over 8 MiB");
            continue;
        }
        bytes_read += size;
        if bytes_read > MAX_BYTES || result.files.len() >= MAX_FILES {
            result.limited = true;
            return Ok(result);
        }
        let source = live.as_ref().map(|item| (item.0, item.1));
        let file = if let Some((_, _, text, format)) = live {
            files::Loaded {
                original: None,
                indent: Default::default(),
                path: path.to_owned(),
                text: text.into(),
                format,
                stamp: DiskStamp::from_metadata(&metadata),
            }
        } else {
            let file = match files::load_limited(path, None, MAX_FILE) {
                Ok(file) => file,
                Err(e) => {
                    result.skip(path, &e.to_string());
                    continue;
                }
            };
            if file.path != path || file.format.mixed {
                result.skip(
                    path,
                    if file.format.mixed {
                        "Mixed line endings"
                    } else {
                        "Path changed"
                    },
                );
                continue;
            }
            file
        };
        let sample_limit = BASE_ROWS + extra_rows;
        if !steps.is_empty() {
            if file.text.len() > crate::tools::MAX_BYTES {
                result.skip(path, "Over 2 MiB recipe limit");
                continue;
            }
            let output = crate::recipe::run(steps, &file.text)
                .map_err(|e| files::invalid(&format!("{} · {e}", file.path.display())))?;
            if output == file.text.as_str() {
                continue;
            }
            retained += output.len();
            if retained > 16 << 20 {
                return Err(files::invalid(
                    "Narrow the folder preview to 16 MiB of output.",
                ));
            }
            let mut samples = Vec::new();
            let mut spans = Vec::new();
            let mut offset = 0;
            let mut aligned = true;
            let mut before = file.text.split('\n');
            let mut after = output.split('\n');
            let mut matches = 0;
            for line in 1.. {
                let old = before.next();
                let new = after.next();
                if old.is_none() && new.is_none() {
                    break;
                }
                let start = offset;
                offset += old.map_or(0, |line| line.len() + 1);
                aligned &= old.is_some() == new.is_some();
                if old == new {
                    continue;
                }
                matches += 1;
                if samples.len() < sample_limit {
                    if let (Some(old), Some(new)) = (old, new) {
                        spans.push((start..start + old.len(), new.to_owned()))
                    }
                    let mut a = String::new();
                    let mut b = String::new();
                    append_fragment(&mut a, old.unwrap_or(""));
                    append_fragment(&mut b, new.unwrap_or(""));
                    samples.push(Sample {
                        first_match: None,
                        review_hint: None,
                        line,
                        before: a,
                        after: b,
                        changes: 1,
                    });
                }
            }
            extra_rows -= samples.len().saturating_sub(BASE_ROWS);
            result.files.push(FilePreview {
                omitted: Vec::new(),
                path: file.path,
                matches,
                samples,
                edits: Some(if aligned && spans.len() == matches {
                    spans
                } else {
                    vec![(0..file.text.len(), output)]
                }),
                stamp: file.stamp,
                fingerprint: fingerprint(&file.text),
                format: file.format,
            });
        } else if let Some(preview) = preview_file(
            file,
            &regex,
            request,
            cancel,
            sample_limit,
            find_only,
            scope.individual && !find_only,
        )? {
            extra_rows -= preview.samples.len().saturating_sub(BASE_ROWS);
            if let Some(identity) = source {
                result.live.insert(result.files.len(), identity);
            }
            result.files.push(preview);
        }
    }
    result.limited = walk.next().is_some();
    result.files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(result)
}

fn compile(request: &Request) -> io::Result<Regex> {
    if request.query.is_empty() || request.replacement.contains('\0') {
        return Err(files::invalid(
            "Enter a search term and a text replacement.",
        ));
    }
    search::pattern(&request.query, request.options)
        .map_err(|error| files::invalid(&error.to_string()))
}

fn preview_file(
    file: files::Loaded,
    regex: &Regex,
    request: &Request,
    cancel: &AtomicBool,
    sample_limit: usize,
    find_only: bool,
    individual: bool,
) -> io::Result<Option<FilePreview>> {
    let mut samples = Vec::new();
    let mut matches = 0;
    let mut prior = 0;
    let mut line = 1;
    let mut replacement = String::new();
    let mut hunk: Option<Hunk> = None;
    let (mut line_start, mut line_end) = (0, 0);
    for capture in regex.captures_iter(&file.text) {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Preview canceled.",
            ));
        }
        let hit = capture.get(0).expect("complete match");
        let value = if find_only {
            ""
        } else if request.options.regex {
            search::expand(&capture, &request.replacement, &mut replacement)?;
            replacement.as_str()
        } else {
            request.replacement.as_str()
        };
        if !find_only && hit.as_str() == value {
            continue;
        }
        matches += 1;
        if samples.len() >= sample_limit {
            continue;
        }
        if hunk
            .as_ref()
            .is_some_and(|hunk| individual || hit.start() > hunk.end)
        {
            samples.push(
                hunk.take()
                    .expect("open preview hunk")
                    .finish(&file.text, find_only),
            );
            if samples.len() >= sample_limit {
                continue;
            }
        }
        let hunk = hunk.get_or_insert_with(|| {
            let gap = &file.text.as_bytes()[prior..hit.start()];
            for nl in memchr::memchr_iter(b'\n', gap) {
                line += 1;
                line_start = prior + nl + 1;
            }
            prior = hit.start();
            let prefix = &file.text[line_start..hit.start()];
            let context = snippet_context(prefix);
            let mut before = String::new();
            if context.len() < prefix.len() {
                before.push('…');
            }
            append_fragment(&mut before, context);
            Hunk {
                first_match: Found {
                    range: hit.start() as i32..hit.end() as i32,
                    marks: Vec::new(),
                },
                line,
                before,
                end: hit.start(),
                cursor: hit.start(),
                changes: 0,
                after: String::new(),
            }
        });
        if hit.end() > hunk.end || hunk.changes == 0 {
            if line_end == 0 || hit.end() > line_end {
                line_end = file.text[hit.end()..]
                    .find('\n')
                    .map_or(file.text.len(), |offset| hit.end() + offset);
            }
            hunk.end = line_end;
        }
        let gap = &file.text[hunk.cursor..hit.start()];
        if !find_only {
            if hunk.changes == 0 {
                hunk.after.clone_from(&hunk.before);
            }
            append_fragment(&mut hunk.after, gap);
            append_fragment(&mut hunk.after, value);
        }
        append_fragment(&mut hunk.before, gap);
        let from = hunk.before.len();
        append_fragment(&mut hunk.before, hit.as_str());
        if find_only && from < FRAGMENT_BYTES {
            let to = hunk.before.len() as u16;
            let marks = &mut hunk.first_match.marks;
            if let Some(prior) = marks.last_mut()
                && prior.end as usize == from
            {
                prior.end = to;
            } else {
                marks.push(from as u16..to);
            }
        }
        hunk.cursor = hit.end();
        hunk.changes += 1;
    }
    if let Some(hunk) = hunk {
        samples.push(hunk.finish(&file.text, find_only));
    }
    Ok((matches != 0).then(|| FilePreview {
        omitted: Vec::new(),
        path: file.path,
        matches,
        samples,
        edits: None,
        stamp: file.stamp,
        fingerprint: fingerprint(&file.text),
        format: file.format,
    }))
}

// Preserve a complete short line. On long lines, prefer a nearby word
// boundary and indicate that earlier text has been omitted.
fn snippet_context(prefix: &str) -> &str {
    let Some((cut, _)) = prefix.char_indices().rev().nth(64) else {
        return prefix;
    };
    let suffix = &prefix[cut..];
    if let Some((offset, _)) = suffix
        .char_indices()
        .take(20)
        .find(|(_, c)| c.is_whitespace())
    {
        return &suffix[offset..];
    }
    // The cut itself might be in a combining sequence.
    use unicode_segmentation::UnicodeSegmentation;
    &suffix[suffix.graphemes(true).next().unwrap().len()..]
}

struct Hunk {
    first_match: Found,
    line: usize,
    before: String,
    end: usize,
    cursor: usize,
    changes: usize,
    after: String,
}

impl Hunk {
    fn finish(mut self, source: &str, find_only: bool) -> Sample {
        let tail = &source[self.cursor..self.end];
        append_fragment(&mut self.before, tail);
        if !find_only {
            append_fragment(&mut self.after, tail);
        }
        Sample {
            first_match: Some(self.first_match),
            review_hint: None,
            line: self.line,
            before: self.before,
            after: self.after,
            changes: self.changes,
        }
    }
}

const FRAGMENT_BYTES: usize = 320;

fn append_fragment(text: &mut String, value: &str) {
    for ch in value.chars() {
        if text.len() >= FRAGMENT_BYTES {
            if !text.ends_with('…') {
                text.push('…');
            }
            break;
        }
        match ch {
            '\n' => text.push('↵'),
            '\t' => text.push(' '),
            ch if ch.is_control() => text.push('�'),
            ch => text.push(ch),
        }
    }
}

impl Preview {
    pub fn line_selection(&self) -> Vec<Vec<bool>> {
        self.files
            .iter()
            .map(|file| {
                if file.by_line() {
                    vec![true; file.samples.len()]
                } else {
                    vec![]
                }
            })
            .collect()
    }
}

#[derive(Clone)]
pub struct Hit {
    pub range: std::ops::Range<i32>,
    pub stamp: DiskStamp,
    pub format: Format,
}

impl FilePreview {
    pub fn hit(&self, sample: usize) -> Option<Hit> {
        Some(Hit {
            range: self
                .samples
                .get(sample)?
                .first_match
                .as_ref()?
                .range
                .clone(),
            stamp: self.stamp.clone(),
            format: self.format,
        })
    }

    pub fn has_blocks(&self) -> bool {
        self.samples
            .iter()
            .any(|r| r.before.contains('\n') || r.after.contains('\n'))
    }

    pub fn by_line(&self) -> bool {
        if let Some(items) = &self.edits {
            return self.matches == self.samples.len()
                && items.len() == self.samples.len()
                && items
                    .iter()
                    .zip(&self.samples)
                    .all(|((_, value), sample)| !value.contains('\n') || value == &sample.after);
        }
        !self.samples.is_empty()
            && self.samples.iter().map(|s| s.changes).sum::<usize>() == self.matches
            && !self
                .samples
                .iter()
                .any(|s| s.before.contains('↵') || s.after.contains('↵'))
    }
    pub fn retain_rows(&mut self, flags: &[bool]) {
        if !self.by_line() || flags.len() != self.samples.len() {
            return;
        }
        if let Some(values) = &mut self.edits {
            let mut select = flags.iter();
            values.retain(|_| *select.next().unwrap());
        } else {
            self.omitted = self
                .samples
                .iter()
                .zip(flags)
                .filter_map(|(sample, yes)| {
                    let at = sample
                        .first_match
                        .as_ref()
                        .filter(|_| sample.changes == 1)
                        .map(|hit| hit.range.start as usize);
                    (!yes).then_some((sample.line, at))
                })
                .collect();
        }
        let mut select = flags.iter();
        self.samples.retain(|_| *select.next().unwrap());
    }
}

fn fingerprint(text: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    text.hash(&mut hash);
    hash.finish()
}

fn render(
    entry: &FilePreview,
    input: &str,
    regex: &Regex,
    request: &Request,
) -> io::Result<String> {
    let Some(edits) = &entry.edits else {
        if !entry.omitted.is_empty() {
            let mut output = String::new();
            let mut at = 0;
            let mut prior = 0;
            let mut line = 1;
            let mut replacement = String::new();
            for caps in regex.captures_iter(input) {
                let Some(hit) = caps.get(0) else { continue };
                line += memchr::memchr_iter(b'\n', &input.as_bytes()[prior..hit.start()]).count();
                prior = hit.start();
                if entry.omitted.binary_search(&(line, None)).is_ok()
                    || entry
                        .omitted
                        .binary_search(&(line, Some(hit.start())))
                        .is_ok()
                {
                    continue;
                }
                output.push_str(&input[at..hit.start()]);
                if request.options.regex {
                    search::expand(&caps, &request.replacement, &mut replacement)?;
                    output.push_str(&replacement);
                } else {
                    output.push_str(&request.replacement)
                }
                if output.len() as u64 > MAX_FILE {
                    return Err(files::invalid("Edited file would exceed 8 MiB."));
                }
                at = hit.end();
            }
            output.push_str(&input[at..]);
            if output.len() as u64 > MAX_FILE {
                return Err(files::invalid("Edited file would exceed 8 MiB."));
            }
            return Ok(output);
        }

        return search::replace_all(regex, input, &request.replacement, request.options.regex)
            .map(|result| result.0);
    };
    let mut output = String::with_capacity(input.len());
    let mut end = 0;
    for (span, value) in edits {
        output.push_str(&input[end..span.start]);
        output.push_str(value);
        end = span.end;
    }
    output.push_str(&input[end..]);
    if output.len() as u64 > MAX_FILE {
        return Err(files::invalid("Edited file would exceed 8 MiB."));
    }
    Ok(output)
}

// Verify both identity and content before offering any reverse edits.
pub fn reverse_preview(backups: &[Backup]) -> io::Result<Preview> {
    use sha2::Digest;
    use std::io::{Read, Seek, SeekFrom};
    let mut preview = Preview {
        reversing: true,
        ..Default::default()
    };
    let mut bytes = 0;
    for previous in backups {
        let path = &previous.path;
        let current = files::load_limited(path, Some(previous.encoding), MAX_FILE)?;
        if current.stamp != previous.stamp
            || current.path != *path
            || <[u8; 32]>::from(sha2::Sha256::digest(files::encode(
                &current.text,
                current.format,
            )?)) != previous.saved
        {
            return Err(files::invalid(&format!(
                "{} changed since the batch. Cannot undo.",
                path.display()
            )));
        }
        let mut input = previous.original.as_ref();
        input.seek(SeekFrom::Start(previous.span.start))?;
        let mut raw = Vec::new();
        input
            .take(previous.span.end - previous.span.start)
            .read_to_end(&mut raw)?;
        if raw.len() as u64 != previous.span.end - previous.span.start {
            return Err(files::invalid("Undo snapshot incomplete."));
        }
        let (old, format) = files::decode(raw, Some(previous.encoding))?;
        if current.format != format {
            return Err(files::invalid(
                "Line layout changed. Use Undo Last Folder Edit for the complete batch.",
            ));
        }
        let (edits, samples) = if old.split('\n').count() != current.text.split('\n').count() {
            let samples = timeline::blocks::inverse(&current.text, &old, &mut bytes)?;
            (timeline::blocks::edits(&current.text, &samples)?, samples)
        } else {
            let mut edits = Vec::new();
            let mut samples = Vec::new();
            let mut start = 0;
            for (i, (before, after)) in current.text.split('\n').zip(old.split('\n')).enumerate() {
                let end = start + before.len();
                if before != after {
                    bytes += before.len() + after.len();
                    if bytes > 8 << 20 || samples.len() >= 20_000 {
                        return Err(files::invalid(
                            "Use Undo Last Folder Edit for this large batch.",
                        ));
                    }
                    samples.push(Sample {
                        first_match: None,
                        review_hint: None,
                        line: i + 1,
                        before: before.into(),
                        after: after.into(),
                        changes: 1,
                    });
                    edits.push((start..end, after.to_owned()));
                }
                start = end + 1;
            }
            (edits, samples)
        };
        if !edits.is_empty() {
            preview.files.push(FilePreview {
                path: path.clone(),
                matches: edits.len(),
                samples,
                edits: Some(edits),
                omitted: Vec::new(),
                stamp: current.stamp,
                format,
                fingerprint: fingerprint(&current.text),
            });
        }
    }
    Ok(preview)
}

pub fn keep_pending(mut original: Vec<Backup>, result: &mut Applied, preview: &Preview) {
    for changed in std::mem::take(&mut result.undo) {
        if let Some(i) = original
            .iter()
            .position(|backup| backup.path == changed.path)
        {
            if preview
                .files
                .iter()
                .find(|file| file.path == changed.path)
                .is_some_and(|f| f.matches == f.samples.len())
            {
                original.remove(i);
            } else {
                original[i].stamp = changed.stamp;
                original[i].saved = changed.saved;
            }
        }
    }
    result.undo = original;
}

pub fn undo(mut backups: Vec<Backup>) -> Applied {
    let mut result = Applied::default();
    let restore = || -> io::Result<()> {
        for backup in &backups {
            use sha2::Digest;
            let mut hash = sha2::Sha256::new();
            if backup.path.canonicalize()? != backup.path
                || DiskStamp::read(&backup.path)?.as_ref() != Some(&backup.stamp)
                || io::copy(
                    &mut std::io::Read::take(
                        std::fs::File::open(&backup.path)?,
                        backup.stamp.len() + 1,
                    ),
                    &mut hash,
                )? != backup.stamp.len()
                || <[u8; 32]>::from(hash.finalize()) != backup.saved
            {
                return Err(files::invalid(&format!(
                    "{} changed since the batch.",
                    backup.path.display()
                )));
            }
        }
        Ok(())
    };
    if let Err(error) = restore() {
        result.failure = Some(error.to_string());
    } else {
        while let Some(backup) = backups.last() {
            let restore = files::write_stream(&backup.path, Some(&backup.stamp), false, |output| {
                use std::io::{Read, Seek, SeekFrom};
                let mut input = backup.original.as_ref();
                input.seek(SeekFrom::Start(backup.span.start))?;
                let length = backup.span.end - backup.span.start;
                if io::copy(&mut input.take(length), output)? != length {
                    return Err(files::invalid("Undo snapshot unavailable."));
                }
                Ok(())
            });
            match restore {
                Ok(_) => result.paths.push(backups.pop().unwrap().path),
                Err(e) => {
                    result.failure = Some(e.to_string());
                    break;
                }
            }
        }
    }
    result.undo = backups;
    result
}

pub fn apply(
    request: &Request,
    entries: &[FilePreview],
    selected: &[usize],
    history: Option<&Path>,
) -> Applied {
    let mut result = Applied::default();
    // A single private temporary file keeps even a multi-file undo off the editor heap.
    let original = match tempfile::tempfile() {
        Ok(file) => std::sync::Arc::new(file),
        Err(e) => {
            result.failure = Some(e.to_string());
            return result;
        }
    };
    let mut spans = Vec::new();
    let mut operation = || -> io::Result<Regex> {
        let regex = compile(request)?;
        for &index in selected {
            let entry = &entries[index];
            let file = checked_load(entry)?;
            let output = render(entry, &file.text, &regex, request)?;
            files::validate_encoding(&output, file.format)?;
            use std::io::{Read, Seek};
            let mut backup = original.as_ref();
            let start = backup.stream_position()?;
            let n = io::copy(
                &mut std::fs::File::open(&file.path)?.take(MAX_FILE + 1),
                &mut backup,
            )?;
            if n != file.stamp.len() || DiskStamp::read(&file.path)?.as_ref() != Some(&file.stamp) {
                return Err(files::invalid(
                    "A file changed while staging undo. Refresh the preview.",
                ));
            }
            spans.push(start..start + n);
        }
        Ok(regex)
    };
    let regex = match operation() {
        Ok(regex) => regex,
        Err(error) => {
            result.failure = Some(error.to_string());
            return result;
        }
    };
    for (&index, span) in selected.iter().zip(spans) {
        let entry = &entries[index];
        let written = checked_load(entry).and_then(|file| {
            let output = render(entry, &file.text, &regex, request)?;
            if let Some(dir) = history {
                crate::history::capture(dir, &file.path, &file.stamp, file.format.encoding)?;
            }
            use sha2::Digest;
            let encoded = files::encode(&output, file.format)?;
            let saved = sha2::Sha256::digest(&encoded).into();
            files::write_checked(&file.path, Some(&file.stamp), &encoded, false)?;
            let stamp = DiskStamp::read(&file.path)?
                .ok_or_else(|| files::invalid("File unavailable after saving."))?;
            if let Some(edits) = &entry.edits
                && edits.len() == entry.samples.len()
            {
                result.updates.push(Rebase {
                    path: file.path.clone(),
                    stamp: stamp.clone(),
                    fingerprint: fingerprint(&output),
                    lengths: edits
                        .iter()
                        .map(|(span, value)| (span.clone(), value.len()))
                        .collect(),
                });
            }
            result.undo.push(Backup {
                encoding: file.format.encoding,
                path: file.path,
                stamp,
                original: original.clone(),
                span,
                saved,
            });
            Ok(())
        });
        match written {
            Ok(_) => result.paths.push(entry.path.clone()),
            Err(error) => {
                result.failure = Some(format!("{}: {error}", entry.path.display()));
                break;
            }
        }
    }
    result
}

fn checked_load(expected: &FilePreview) -> io::Result<files::Loaded> {
    let loaded = files::load_limited(&expected.path, Some(expected.format.encoding), MAX_FILE)?;
    if loaded.path != expected.path
        || loaded.stamp != expected.stamp
        || loaded.format != expected.format
        || fingerprint(&loaded.text) != expected.fingerprint
    {
        return Err(files::invalid(&format!(
            "{} changed after the preview. Refresh the preview to continue.",
            expected.path.display()
        )));
    }
    Ok(loaded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn live_find_respects_globs_and_depth_and_never_writes_dirty_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let live = root.join("open file.txt");
        fs::write(&live, "disk only").unwrap();
        fs::write(root.join("omit.txt"), "hit").unwrap();
        fs::write(root.join("other.md"), "hit").unwrap();
        fs::create_dir(root.join("dir")).unwrap();
        fs::write(root.join("dir/inside.txt"), "hit").unwrap();
        let req = Request {
            root,
            query: "hit".into(),
            replacement: "edit".into(),
            include: "*.txt".into(),
            options: Options::default(),
        };
        let scope = || Scope {
            filters: Default::default(),
            exclude: "omit*".into(),
            shallow: true,
            individual: false,
            live: HashMap::from([(
                live.clone(),
                (12, 7, "edited\nhit".into(), Format::default()),
            )]),
        };
        let dirty = HashSet::from([live.clone()]);
        let run =
            |find, scope| scan(&req, &dirty, &AtomicBool::new(false), &[], find, scope).unwrap();
        let found = run(true, scope());
        assert_eq!(found.files.len(), 1);
        assert_eq!(found.live[&0], (12, 7));
        assert_eq!(found.files[0].path, live);
        let saved = std::sync::Arc::new(found.clone()).saved_only();
        assert!(saved.live.is_empty());
        assert!(saved.files.iter().all(|f| f.path != live));
        let replace = run(false, scope());
        assert!(replace.files.is_empty());
        assert_eq!(replace.skipped, 1);
        assert!(replace.omissions[0].contains("open file.txt"));
        assert_eq!(
            run(
                true,
                Scope {
                    shallow: false,
                    ..scope()
                }
            )
            .files
            .len(),
            2
        );
        assert_eq!(fs::read_to_string(&live).unwrap(), "disk only");
    }
    #[test]
    fn individual_checks_skip_one_capture_on_the_same_line() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let path = root.join("s.txt");
        fs::write(&path, "ab12 ab13 ab14\nab15").unwrap();
        let req = Request {
            root,
            query: r"ab(\d+)".into(),
            replacement: "id=$1".into(),
            include: String::new(),
            options: Options {
                regex: true,
                case_sensitive: true,
            },
        };
        let mut preview = scan(
            &req,
            &HashSet::new(),
            &AtomicBool::new(false),
            &[],
            false,
            Scope {
                individual: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(preview.line_selection()[0].len(), 4);
        preview.files[0].retain_rows(&[true, false, true, false]);
        let result = apply(&req, &preview.files, &[0], None);
        assert!(result.failure.is_none());
        assert_eq!(fs::read_to_string(path).unwrap(), "id=12 ab13 id=14\nab15");
    }
    #[test]
    fn selective_edit_beyond_first_forty_lines() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let file = root.join("many.txt");
        fs::write(&file, "old\n".repeat(1000)).unwrap();
        let request = Request {
            root,
            query: "old".into(),
            replacement: "new".into(),
            include: String::new(),
            options: Options::default(),
        };
        let mut preview = preview(&request, &HashSet::new(), &AtomicBool::new(false)).unwrap();
        let mut flags = vec![false; 1000];
        flags[999] = true;
        assert_eq!(preview.line_selection()[0].len(), 1000);
        preview.files[0].retain_rows(&flags);
        let result = apply(&request, &preview.files, &[0], None);
        assert!(result.failure.is_none());
        assert_eq!(
            fs::read_to_string(file).unwrap(),
            "old\n".repeat(999) + "new\n"
        );
    }

    #[test]
    fn selective_regex_and_inverse_edits_preserve_the_remaining_undo() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let file = root.join("data.txt");
        let original = "id1 id2\r\nid3\r\nid4\r\n";
        fs::write(&file, original).unwrap();
        let request = Request {
            root,
            query: "id([0-9])".into(),
            replacement: "key-$1".into(),
            include: String::new(),
            options: Options {
                regex: true,
                ..Default::default()
            },
        };
        let mut changes = preview(&request, &HashSet::new(), &AtomicBool::new(false)).unwrap();
        assert_eq!(changes.line_selection()[0].len(), 3);
        changes.files[0].retain_rows(&[true, false, true]);
        let result = apply(&request, &changes.files, &[0], None);
        assert!(result.failure.is_none(), "{:?}", result.failure);
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "key-1 key-2\r\nid3\r\nkey-4\r\n"
        );
        let mut reverse = reverse_preview(&result.undo).unwrap();
        reverse.files[0].retain_rows(&[false, true]);
        let mut restored = apply(&request, &reverse.files, &[0], None);
        keep_pending(result.undo, &mut restored, &reverse);
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "key-1 key-2\r\nid3\r\nid4\r\n"
        );
        assert_eq!(
            reverse_preview(&restored.undo).unwrap().files[0]
                .samples
                .len(),
            1
        );
        assert!(undo(restored.undo).failure.is_none());
        assert_eq!(fs::read_to_string(&file).unwrap(), original);
    }

    #[test]
    fn macros_preview_globs_and_undo_original_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let source = root.join("notes.txt");
        let other = root.join("notes.md");
        let bytes = b"\xef\xbb\xbfleft\r\nright\r\n";
        fs::write(&source, bytes).unwrap();
        fs::write(&other, "keep").unwrap();
        let request = Request {
            root,
            query: "Recorded edits".into(),
            replacement: String::new(),
            include: "*.txt".into(),
            options: Options::default(),
        };
        let steps = [crate::recipe::Step::Tool(crate::tools::Tool::Uppercase)];
        let changes =
            preview_steps(&request, &HashSet::new(), &AtomicBool::new(false), &steps).unwrap();
        assert_eq!(changes.files.len(), 1);
        assert_eq!(changes.files[0].samples[1].after, "RIGHT");
        assert!(changes.files[0].by_line());
        let mut partial = changes.clone();
        partial.files[0].retain_rows(&[false, true]);
        let written = apply(&request, &partial.files, &[0], None);
        assert_eq!(fs::read(&source).unwrap(), b"\xef\xbb\xbfleft\r\nRIGHT\r\n");
        assert!(undo(written.undo).failure.is_none());
        let changes =
            preview_steps(&request, &HashSet::new(), &AtomicBool::new(false), &steps).unwrap();
        let output = apply(&request, &changes.files, &[0], None);
        assert_eq!(fs::read(&source).unwrap(), b"\xef\xbb\xbfLEFT\r\nRIGHT\r\n");
        assert!(undo(output.undo).failure.is_none());
        assert_eq!(fs::read(&source).unwrap(), bytes);
        assert_eq!(fs::read_to_string(other).unwrap(), "keep");
    }

    #[test]
    fn undo_refuses_external_changes_before_restoring_any_file() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let [a, b] = ["a.txt", "b.txt"].map(|name| root.join(name));
        for path in [&a, &b] {
            fs::write(path, "before").unwrap()
        }
        let request = Request {
            root,
            query: "before".into(),
            replacement: "after".into(),
            include: "*.txt".into(),
            options: Options::default(),
        };
        let results = super::preview(&request, &HashSet::new(), &AtomicBool::new(false)).unwrap();
        let applied = apply(&request, &results.files, &[0, 1], None);
        assert_eq!(applied.paths.len(), 2);
        fs::write(&a, "different").unwrap();
        let undone = undo(applied.undo);
        assert!(undone.failure.is_some());
        assert!(undone.paths.is_empty());
        assert_eq!(fs::read_to_string(&b).unwrap(), "after");
        assert_eq!(fs::read_to_string(&a).unwrap(), "different");
    }

    fn search_text(body: &str, expression: &str) -> FilePreview {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join("records.txt"), body).unwrap();
        let request = Request {
            root,
            query: expression.into(),
            replacement: String::new(),
            include: "*.txt".into(),
            options: Options {
                case_sensitive: true,
                regex: true,
            },
        };
        let mut result = find(&request, &HashSet::new(), &AtomicBool::new(false)).unwrap();
        assert_eq!(result.files.len(), 1);
        result.files.remove(0)
    }

    #[test]
    fn find_displays_whole_short_lines_and_marks_only_real_occurrences() {
        let code = "    public Shipment getShipment(@PathVariable Long shipmentId) {";
        let text = format!("{code}\n{} ID42 ID43\n", "東京 📝 नमस्ते ".repeat(60));
        let results = search_text(&text, r"shipmentId|ID\d+");
        let (line, mut marks) = results.samples[0].find_line();
        assert_eq!(line, code.trim_start());
        assert_eq!(&line[marks.next().unwrap()], "shipmentId");
        assert!(marks.next().is_none());
        let (tail, marks) = results.samples[1].find_line();
        assert!(tail.starts_with('…'));
        assert_eq!(
            marks.map(|range| &tail[range]).collect::<Vec<_>>(),
            ["ID42", "ID43"]
        );
        let hit = results.hit(1).unwrap();
        assert_eq!(
            &text[hit.range.start as usize..hit.range.end as usize],
            "ID42"
        );
    }

    #[test]
    fn find_marks_source_regex_even_when_the_preview_changes_whitespace_or_line_breaks() {
        let text = "\t🚚 red\n東京 blue\n\tred\n  red\n";
        let results = search_text(text, r"^\t|red\n東京|blue|^red");
        assert_eq!(results.matches, 4);
        assert_eq!(results.samples.len(), 2);
        let (line, marks) = results.samples[0].find_line();
        assert_eq!(line, " 🚚 red↵東京 blue");
        assert_eq!(
            marks.map(|range| &line[range]).collect::<Vec<_>>(),
            [" ", "red↵東京", "blue"]
        );
        let (line, marks) = results.samples[1].find_line();
        assert_eq!(line, " red");
        assert_eq!(marks.map(|range| &line[range]).collect::<Vec<_>>(), [" "]);
    }

    #[test]
    fn find_keeps_zero_width_anchors_and_bounds_dense_preview_marks() {
        let anchors = search_text("start\n  next", "^");
        assert_eq!(anchors.matches, 2);
        let (line, mut marks) = anchors.samples[1].find_line();
        assert_eq!(line, "  next");
        assert_eq!(marks.next(), Some(0..0));
        assert_eq!(anchors.hit(1).unwrap().range, 6..6);
        let dense = search_text(&"é".repeat(10_000), "é");
        let (line, mut marks) = dense.samples[0].find_line();
        assert!(line.ends_with('…'));
        assert_eq!(marks.next(), Some(0..FRAGMENT_BYTES));
        assert!(marks.next().is_none());
        assert_eq!(dense.matches, 10_000);
    }

    #[test]
    fn hit_ranges_point_into_the_source_even_when_the_preview_is_truncated() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().canonicalize().unwrap();
        let body = format!("{}\tID-1 ID-2\r\n🚚 ID-3\r\n", "नाम".repeat(100));
        let file = root.join("test.txt");
        fs::write(&file, &body).unwrap();
        let req = Request {
            root,
            query: "id-[0-9]".into(),
            replacement: String::new(),
            include: "*.txt".into(),
            options: Options {
                case_sensitive: false,
                regex: true,
            },
        };
        let result = preview(&req, &HashSet::new(), &AtomicBool::new(false)).unwrap();
        let source = files::load(&file, None).unwrap();
        let entry = &result.files[0];
        assert_eq!(entry.samples.len(), 2);
        for (i, expected) in ["ID-1", "ID-3"].iter().enumerate() {
            let hit = entry.hit(i).unwrap();
            assert_eq!(hit.stamp, source.stamp);
            assert_eq!(
                &source.text[hit.range.start as usize..hit.range.end as usize],
                *expected
            );
        }
    }

    #[test]
    fn previews_selected_files_and_refuses_a_stale_batch() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let one = root.join("one.txt");
        let two = root.join("two.txt");
        fs::write(&one, "trail trail\r\ntrail\r\n").unwrap();
        fs::write(&two, "trail").unwrap();
        fs::write(root.join("skip.md"), "trail").unwrap();
        let request = Request {
            root,
            query: "trail".into(),
            replacement: "path".into(),
            include: "*.txt".into(),
            options: Options::default(),
        };
        let preview = super::preview(&request, &HashSet::new(), &AtomicBool::new(false)).unwrap();
        assert_eq!(preview.files.len(), 2);
        assert_eq!(preview.files[0].samples[0].after, "path path");
        assert_eq!(preview.files[0].samples[1].line, 2);
        fs::write(&two, "externally changed").unwrap();
        let blocked = apply(&request, &preview.files, &[0, 1], None);
        assert!(blocked.paths.is_empty());
        assert!(blocked.failure.is_some());
        let applied = apply(&request, &preview.files, &[0], None);
        assert!(applied.failure.is_none());
        assert_eq!(fs::read(&one).unwrap(), b"path path\r\npath\r\n");
        assert_eq!(fs::read_to_string(two).unwrap(), "externally changed");
    }
}
