pub(crate) mod create;
use ignore::WalkBuilder;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

const INDEX_LIMIT: usize = 100_000;
const WALK_LIMIT: usize = 400_000;

// Ignore the common trailing directories (often src/main/java or src).
// The remaining shortest unique suffix is what distinguishes two workspaces.
pub(crate) fn labels<'a>(
    docs: impl Iterator<Item = (&'a str, Option<&'a std::path::Path>, bool)>,
) -> Vec<String> {
    use std::path::Path;
    let mut groups: HashMap<&str, Vec<(usize, &Path)>> = HashMap::new();
    let mut result = Vec::with_capacity(docs.size_hint().0);
    for (name, path, private) in docs {
        if private {
            result.push(format!("Private · {name}"));
            continue;
        }
        if let Some(dir) = path.and_then(Path::parent) {
            groups.entry(name).or_default().push((result.len(), dir));
        }
        result.push(name.to_string());
    }
    for (name, mut members) in groups.into_iter().filter(|(_, group)| group.len() > 1) {
        while let Some(common) = members[0].1.file_name() {
            if !members
                .iter()
                .all(|(_, dir)| dir.file_name() == Some(common))
            {
                break;
            }
            for (_, dir) in &mut members {
                *dir = dir.parent().unwrap_or(*dir);
            }
        }
        for &(index, dir) in &members {
            let mut suffix = PathBuf::new();
            for part in dir.components().rev() {
                suffix = Path::new(part.as_os_str()).join(suffix);
                if !members
                    .iter()
                    .any(|&(other, folder)| index != other && folder.ends_with(&suffix))
                {
                    break;
                }
            }
            let folder = suffix.to_string_lossy();
            let folder = folder.trim_end_matches(std::path::MAIN_SEPARATOR);
            let folder = if folder.is_empty() {
                if dir.has_root() {
                    std::path::MAIN_SEPARATOR_STR
                } else {
                    "."
                }
            } else {
                folder
            };
            result[index] = format!("{name} · {folder}");
        }
    }
    result
}

#[derive(Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub location: String,
    name_key: String,
    name_bytes: u64,
    location_key: String,
}

// A negative filter only. Collisions still run through the exact matcher.
fn present_bytes(key: &str) -> u64 {
    key.bytes().fold(0, |bits, byte| bits | (1 << (byte % 64)))
}

impl Entry {
    pub fn new(path: PathBuf, root: Option<&Path>) -> Self {
        let relative = root
            .and_then(|root| path.strip_prefix(root).ok())
            .unwrap_or(&path);
        let location = relative
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| parent.display().to_string())
            .unwrap_or_default();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let name_key = name.to_lowercase();
        Self {
            name_bytes: present_bytes(&name_key),
            name_key,
            location_key: if cfg!(windows) {
                location.to_lowercase().replace('\\', "/")
            } else {
                location.to_lowercase()
            },
            path,
            name,
            location,
        }
    }
}

#[derive(Default)]
pub struct Index {
    pub files: Vec<Entry>,
    pub limited: bool,
}

// The Files sidebar also needs directories that have no indexed children.
// Keep the extra paths only during this scan. Quick Open stays file-only.
pub fn scan(root: &Path, still_current: impl Fn() -> bool) -> (Index, Vec<PathBuf>) {
    let mut index = Index::default();
    let mut folders = Vec::new();
    let mut entries = WalkBuilder::new(root)
        .require_git(false)
        .follow_links(false)
        .build();
    for result in entries.by_ref().take(WALK_LIMIT) {
        if !still_current() {
            return Default::default();
        }
        let Ok(entry) = result else { continue };
        let Some(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() && entry.depth() > 0 {
            if folders.len() < INDEX_LIMIT {
                folders.push(entry.into_path());
            } else {
                index.limited = true;
            }
        } else if kind.is_file() {
            index.files.push(Entry::new(entry.into_path(), Some(root)));
            if index.files.len() == INDEX_LIMIT {
                index.limited = true;
                return (index, folders);
            }
        }
    }
    index.limited |= entries.next().is_some();
    (index, folders)
}

struct Matcher<'q> {
    needle: &'q str,
    required: u64,
    substring: memchr::memmem::Finder<'q>,
    path: Option<(&'q str, &'q str)>,
}

impl<'q> Matcher<'q> {
    fn new(needle: &'q str) -> Self {
        Self {
            needle,
            required: present_bytes(needle),
            substring: memchr::memmem::Finder::new(needle.as_bytes()),
            path: needle.rsplit_once('/'),
        }
    }

    fn score(&self, entry: &Entry) -> Option<usize> {
        let file = &entry.name_key;
        let dir = &entry.location_key;
        if self.path.is_none() && self.required & entry.name_bytes == self.required {
            if file.starts_with(self.needle) {
                return Some(file.len());
            }
            if file.is_ascii() && self.needle.is_ascii() {
                if let Some(offset) = self.substring.find(file.as_bytes()) {
                    return Some(1000 + offset + file.len());
                }
                // A fuzzy hit must consume every query byte, including repeats.
                if let Some(index) = ascii_subsequence(file.as_bytes(), self.needle.as_bytes()) {
                    return Some(2000 + index + file.len());
                }
            } else if let Some(score) = fuzzy_score(file, self.needle) {
                return Some(score);
            }
        }
        if self.substring.find(dir.as_bytes()).is_some()
            || self
                .path
                .is_some_and(|(parent, name)| dir.ends_with(parent) && file.starts_with(name))
        {
            return Some(4000 + dir.len());
        }
        None
    }
}

fn ascii_subsequence(file: &[u8], query: &[u8]) -> Option<usize> {
    if query.is_empty() || query.len() > file.len() {
        return None;
    }
    let mut offset = 0;
    for (pos, &byte) in file.iter().enumerate() {
        if byte == query[offset] {
            offset += 1;
            if offset == query.len() {
                return Some(pos);
            }
        }
    }
    None
}

pub fn fuzzy_score(candidate: &str, query: &str) -> Option<usize> {
    if candidate.starts_with(query) {
        return Some(candidate.len());
    }
    if let Some(offset) = candidate.find(query) {
        return Some(1_000 + offset + candidate.len());
    }
    let mut needle = query.chars();
    let mut next = needle.next()?;
    for (index, character) in candidate.chars().enumerate() {
        if character == next {
            match needle.next() {
                Some(ch) => next = ch,
                None => return Some(2_000 + index + candidate.len()),
            }
        }
    }
    None
}

pub fn find(
    index: &Index,
    recent: &[Entry],
    query: &str,
    folder: Option<&Path>,
    limit: usize,
    current: impl Fn() -> bool,
) -> Vec<Entry> {
    if limit == 0 || !current() {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let query = query.trim().to_lowercase();
    #[cfg(windows)]
    let query = query.replace('\\', "/");
    // Compare actual path components. Display labels can be shortened, lossy,
    // or repeated in different branches of the same workspace.
    let includes = |e: &Entry| folder.is_none_or(|scope| e.path.starts_with(scope));
    let recent = recent
        .iter()
        .filter(|e| includes(e) && seen.insert(&e.path))
        .collect::<Vec<_>>();
    if query.is_empty() {
        let mut rows: Vec<_> = recent.into_iter().take(limit).cloned().collect();
        for chunk in index.files.chunks(256) {
            if rows.len() == limit {
                break;
            }
            if !current() {
                return Vec::new();
            }
            rows.extend(
                chunk
                    .iter()
                    .filter(|e| includes(e) && !seen.contains(&e.path))
                    .take(limit - rows.len())
                    .cloned(),
            );
        }
        return rows;
    }
    let matcher = Matcher::new(&query);
    let mut candidates = Vec::new();
    for entry in recent {
        if let Some(rank) = matcher.score(entry) {
            candidates.push((rank, entry));
        }
    }
    // Bound work between cancellation checks, and avoid hashing every path
    // just to suppress the handful that are already open.
    for chunk in index.files.chunks(256) {
        if !current() {
            return Vec::new();
        }
        for entry in chunk {
            if includes(entry)
                && let Some(rank) = matcher.score(entry)
                && !seen.contains(&entry.path)
            {
                candidates.push((rank, entry));
            }
        }
    }
    if !current() {
        return Vec::new();
    }
    if candidates.len() > limit {
        candidates.select_nth_unstable_by(limit, |a, b| {
            (a.0, a.1.path.as_os_str()).cmp(&(b.0, b.1.path.as_os_str()))
        });
        candidates.truncate(limit);
    }
    candidates
        .sort_unstable_by(|a, b| (a.0, a.1.path.as_os_str()).cmp(&(b.0, b.1.path.as_os_str())));
    candidates
        .into_iter()
        .map(|(_, entry)| entry.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "timing fixture, run with --include-ignored"]
    fn quick_open_large_workspace() {
        let root = Path::new("project");
        let index = Index {
            files: (0..100_000).map(|id| Entry::new(root.join(format!("module{}/src/main/java/com/airedit/controller/Shipment{id}Controller.java", id/500)), Some(root))).collect(),
            limited: false,
        };
        for query in ["ship", "shipment99872", "controller/shipment99872"] {
            let started = std::time::Instant::now();
            let matches = find(&index, &[], query, None, 500, || true);
            eprintln!(
                "100k Quick Open '{query}' {:.2} ms",
                started.elapsed().as_secs_f64() * 1000.
            );
            assert_eq!(matches.len(), if query == "ship" { 500 } else { 1 });
        }
    }

    #[test]
    fn quick_open_stops_mid_scan_and_preserves_fuzzy_ranking() {
        let entry = Entry::new(PathBuf::from("app/v1/src/shipments.rs"), None);
        for needle in [
            "shipments.rs",
            "ship",
            "mnt",
            "ments",
            "shmt",
            "shmm",
            "ss",
            "t.x",
        ] {
            assert_eq!(
                Matcher::new(needle).score(&entry),
                fuzzy_score("shipments.rs", needle)
            );
        }
        assert!(Matcher::new("v1/src/ship").score(&entry).is_some());
        let index = Index {
            files: vec![entry; 2048],
            limited: false,
        };
        let count = std::cell::Cell::new(0);
        let results = find(&index, &[], "ship", None, 500, || {
            count.set(count.get() + 1);
            count.get() < 4
        });
        assert!(results.is_empty());
        assert_eq!(count.get(), 4);
        assert!(find(&index, &[], "", None, 0, || true).is_empty());
    }

    #[test]
    fn scoped_open_filters_recents_and_nested_files_by_component() {
        let root = Path::new("demo");
        let entry = |s: &str| Entry::new(root.join(s), Some(root));
        let folder = root.join("src/api");
        let index = Index {
            files: vec![
                entry("src/api-old/View.rs"),
                entry("other/api/View.rs"),
                entry("src/api/routes/View.rs"),
                entry("src/api/View.rs"),
            ],
            limited: false,
        };
        let recent = [entry("src/api-old/View.rs"), entry("src/api/View.rs")];
        for query in ["", "view", "vW"] {
            let rows = find(&index, &recent, query, Some(&folder), 50, || true);
            assert_eq!(rows.len(), 2);
            assert!(rows.iter().all(|e| e.path.starts_with(&folder)));
            assert_ne!(rows[0].path, rows[1].path);
        }
        let first = find(&index, &recent, "", Some(&folder), 1, || true);
        assert_eq!(first[0].path, recent[1].path);
        let index = Index {
            files: vec![entry("src/api-old/View.rs"); 1024],
            limited: false,
        };
        let n = std::cell::Cell::new(0);
        assert!(
            find(&index, &recent, "", Some(&folder), 50, || {
                n.set(n.get() + 1);
                n.get() < 3
            })
            .is_empty()
        );
        assert_eq!(n.get(), 3);
    }

    #[test]
    fn quick_open_prefers_names_and_deduplicates_open_paths() {
        let root = Path::new("/project");
        let entry = |path: &str| Entry::new(root.join(path), Some(root));
        let index = Index {
            files: vec![
                entry("field/config.toml"),
                entry("notes/field-notes.md"),
                entry("data/afield.csv"),
            ],
            limited: false,
        };
        let recent = [entry("notes/field-notes.md")];
        let results = find(&index, &recent, "field", None, 3, || true);
        let names: Vec<_> = results.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["field-notes.md", "afield.csv", "config.toml"]);
    }
}
