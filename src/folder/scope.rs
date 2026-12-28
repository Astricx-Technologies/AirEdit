//! Filename-only inventory. The checkboxes narrow the same walker used for previews.
//! Never convert literal folder names into globs.
use super::*;
use std::{collections::BTreeSet, ffi::OsString};

#[derive(Clone, Default)]
pub struct Selection {
    types: Option<HashSet<OsString>>,
    folders: HashMap<PathBuf, bool>,
}
fn extension(path: &Path) -> OsString {
    path.extension().unwrap_or_default().to_ascii_lowercase()
}
impl Selection {
    pub fn active(&self) -> bool {
        self.types.is_some() || !self.folders.is_empty()
    }
    fn includes_folder(&self, path: &Path) -> bool {
        self.folders.is_empty()
            || path
                .ancestors()
                .find_map(|p| self.folders.get(p).copied())
                .unwrap_or(true)
    }
    pub(super) fn allows(&self, path: &Path) -> bool {
        self.types
            .as_ref()
            .is_none_or(|types| types.contains(&extension(path)))
            && self.includes_folder(path.parent().unwrap_or(Path::new("")))
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Pick {
    Done,
    Reset,
    AllTypes,
    Folders,
    Types,
    Type(usize),
    Folder(usize),
    Page(usize),
}

pub struct Inventory {
    types: Vec<OsString>,
    folders: Vec<PathBuf>,
    counts: Vec<(usize, Option<usize>, usize)>,
    total: usize,
    partial: bool,
    tree: bool,
    page: usize,
}
pub fn inventory(
    root: &Path,
    include: &str,
    exclude: &str,
    shallow: bool,
    cancel: &AtomicBool,
) -> io::Result<Inventory> {
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(files::invalid("Choose a folder to search."));
    }
    let mut walk = walker(&root, include, exclude, shallow)?;
    let mut folders = BTreeSet::new();
    let mut types = BTreeSet::new();
    let mut counts = HashMap::new();
    let mut partial = false;
    let mut total = 0;
    let mut bytes = 0;
    for entry in walk.by_ref().take(MAX_WALK) {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let Ok(entry) = entry else {
            partial = true;
            continue;
        };
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let Ok(path) = entry.path().strip_prefix(&root) else {
            continue;
        };
        bytes += path.as_os_str().len();
        if bytes > 8 << 20 {
            partial = true;
            break;
        }
        let dir = path.parent().unwrap_or(Path::new(""));
        for ancestor in dir.ancestors() {
            if ancestor.as_os_str().is_empty() || folders.contains(ancestor) {
                break;
            }
            bytes += ancestor.as_os_str().len();
            if bytes > 8 << 20 {
                return Err(files::invalid(
                    "Too many nested paths. Choose a narrower folder.",
                ));
            }
            folders.insert(ancestor.to_owned());
        }
        let ext = extension(path);
        types.insert(ext.clone());
        *counts.entry((ext, dir.to_owned())).or_insert(0) += 1;
        total += 1;
    }
    let types: Vec<_> = types.into_iter().collect();
    let folders: Vec<_> = folders.into_iter().collect();
    let counts = counts
        .into_iter()
        .map(|((t, d), n)| {
            (
                types.binary_search(&t).unwrap(),
                folders.binary_search(&d).ok(),
                n,
            )
        })
        .collect();
    Ok(Inventory {
        types,
        folders,
        counts,
        total,
        partial: partial || walk.next().is_some(),
        tree: false,
        page: 0,
    })
}
const PAGE: usize = 160;
impl Inventory {
    pub fn select(&mut self, selection: &mut Selection, pick: Pick) {
        match pick {
            Pick::Reset => *selection = Selection::default(),
            Pick::AllTypes => {
                selection.types = if selection.types.is_some() {
                    None
                } else {
                    Some(HashSet::new())
                }
            }
            Pick::Types | Pick::Folders => {
                self.tree = pick == Pick::Folders;
                self.page = 0;
            }
            Pick::Page(p) => self.page = p,
            Pick::Type(i) => {
                if let Some(t) = self.types.get(i) {
                    let set = selection
                        .types
                        .get_or_insert_with(|| self.types.iter().cloned().collect());
                    if !set.remove(t) {
                        set.insert(t.clone());
                    }
                }
            }
            Pick::Folder(i) => {
                if let Some(d) = self.folders.get(i) {
                    // The closest rule wins. A child can be re-included under
                    // an excluded parent without enabling its siblings.
                    let new = !selection.includes_folder(d);
                    selection.folders.retain(|p, _| !p.starts_with(d));
                    if selection.includes_folder(d) != new {
                        selection.folders.insert(d.clone(), new);
                    }
                }
            }
            Pick::Done => {}
        }
    }

    pub fn rows(&self, s: &Selection) -> (String, Vec<(String, Pick, Option<bool>)>) {
        let folders: Vec<_> = self
            .folders
            .iter()
            .map(|dir| s.includes_folder(dir))
            .collect();
        let types: Vec<_> = self
            .types
            .iter()
            .map(|t| s.types.as_ref().is_none_or(|set| set.contains(t)))
            .collect();
        let mut files = 0;
        let mut by_type = vec![0; types.len()];
        for &(t, d, n) in &self.counts {
            if d.is_none_or(|i| folders[i]) {
                by_type[t] += n;
                if types[t] {
                    files += n;
                }
            }
        }
        let mut rows = vec![
            ("Done".into(), Pick::Done, None),
            ("Reset types and folders".into(), Pick::Reset, None),
        ];
        let range = self.page * PAGE..(self.page + 1) * PAGE;
        let len = if self.tree {
            rows.push(("File types".into(), Pick::Types, None));
            for i in range.take_while(|&i| i < folders.len()) {
                let f = &self.folders[i];
                let pad = "    ".repeat(f.components().count().saturating_sub(1).min(8));
                let parent = f.parent().filter(|p| !p.as_os_str().is_empty());
                let hint = if parent.is_some_and(|p| !s.includes_folder(p)) {
                    "  ·  Parent excluded"
                } else {
                    ""
                };
                rows.push((
                    format!("{pad}{}{hint}", f.display()),
                    Pick::Folder(i),
                    Some(folders[i]),
                ));
            }
            folders.len()
        } else {
            rows.push(("Folder tree".into(), Pick::Folders, None));
            rows.push((
                "All file types".into(),
                Pick::AllTypes,
                Some(s.types.is_none()),
            ));
            for i in range.take_while(|&i| i < types.len()) {
                let name = if self.types[i].is_empty() {
                    "No extension".into()
                } else {
                    format!(".{}", self.types[i].to_string_lossy())
                };
                rows.push((
                    format!("{name}  ·  {}", by_type[i]),
                    Pick::Type(i),
                    Some(types[i]),
                ));
            }
            types.len()
        };
        if self.page > 0 {
            rows.push(("Previous page".into(), Pick::Page(self.page - 1), None));
        }
        if (self.page + 1) * PAGE < len {
            rows.push(("Next page".into(), Pick::Page(self.page + 1), None));
        }
        let title = if self.tree { "Folders" } else { "File types" };
        let suffix = if self.partial {
            " · Partial inventory"
        } else {
            ""
        };
        (
            format!("{title} · {files} of {} files{suffix}", self.total),
            rows,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_share_patterns_and_literal_paths_with_replace() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::create_dir_all(dir.join("one [a]/nested")).unwrap();
        for f in [
            "sample.CSV",
            "untitled",
            "one [a]/nested/test.csv",
            "one [a]/test.txt",
            "omit.md",
        ] {
            std::fs::write(dir.join(f), "hit").unwrap();
        }
        let cancel = AtomicBool::new(false);
        let mut inv = inventory(dir, "", "*.md", false, &cancel).unwrap();
        let mut s = Selection::default();
        assert!(inv.rows(&s).0.contains("4 of 4"));
        inv.select(&mut s, Pick::AllTypes);
        inv.select(&mut s, Pick::Type(1));
        assert!(inv.rows(&s).0.contains("2 of 4"));
        inv.select(&mut s, Pick::Folders);
        inv.select(&mut s, Pick::Folder(0));
        assert!(inv.rows(&s).0.contains("1 of 4"));
        let req = Request {
            root: dir.into(),
            include: String::new(),
            query: "hit".into(),
            replacement: "new".into(),
            options: Default::default(),
        };
        let preview = scan(
            &req,
            &HashSet::new(),
            &cancel,
            &[],
            false,
            Scope {
                filters: s.clone(),
                exclude: "*.md".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(preview.files.len(), 1);
        assert!(preview.files[0].path.ends_with("sample.CSV"));
        inv.select(&mut s, Pick::Folder(1));
        assert!(inv.rows(&s).0.contains("2 of 4"));
        assert!(s.allows(Path::new("one [a]/nested/price.csv")));
        assert!(!s.allows(Path::new("one [a]/other.csv")));
        inv.select(&mut s, Pick::Reset);
        assert!(!s.active());
        assert_eq!(inventory(dir, "*.csv", "", true, &cancel).unwrap().total, 0);
        cancel.store(true, Ordering::Relaxed);
        assert!(inventory(dir, "", "", false, &cancel).is_err());
    }
}
