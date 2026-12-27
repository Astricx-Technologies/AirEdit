//! File navigator model. No FLTK calls are permitted on this worker.
use crate::workspace::Index;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct ProjectTree {
    pub(super) items: Vec<Item>,
    // Sorted path lookup without storing a second copy of every path.
    pub(super) slots: Vec<usize>,
}

pub(super) struct Item {
    pub path: PathBuf,
    pub label: String,
    pub folder: bool,
    pub depth: i32,
    pub width: i32,
}

impl Item {
    pub fn inset(&self) -> i32 {
        super::labels::PADDING + self.level() * super::labels::STEP
    }

    fn new(path: PathBuf, folder: bool, depth: i32, letters: &[f64; 128]) -> Self {
        let label = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let mut row = Self {
            path,
            label,
            folder,
            depth,
            width: 0,
        };
        let width: f64 = row
            .label
            .chars()
            .map(|c| letters.get(c as usize).copied().unwrap_or(15.))
            .sum();
        row.width = width.ceil() as i32 + row.inset();
        row
    }
}

struct Node {
    path: PathBuf,
    dirs: BTreeMap<OsString, Node>,
    files: Vec<PathBuf>,
}

impl Node {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            dirs: Default::default(),
            files: Vec::new(),
        }
    }

    fn directory(&mut self, relative: &Path) -> &mut Self {
        let mut node = self;
        for part in relative {
            let Node { path, dirs, .. } = node;
            node = dirs
                .entry(part.to_owned())
                .or_insert_with(|| Node::new(path.join(part)));
        }
        node
    }

    fn append(
        self,
        depth: i32,
        items: &mut Vec<Item>,
        letters: &[f64; 128],
        current: &dyn Fn() -> bool,
    ) -> Option<()> {
        if !current() {
            return None;
        }
        items.push(Item::new(self.path, true, depth, letters));
        for node in self.dirs.into_values() {
            node.append(depth + 1, items, letters, current)?;
        }
        let mut files = self.files;
        files.sort_unstable_by(|a, b| a.as_os_str().cmp(b.as_os_str()));
        for (n, path) in files.into_iter().enumerate() {
            if n % 256 == 0 && !current() {
                return None;
            }
            items.push(Item::new(path, false, depth + 1, letters));
        }
        Some(())
    }
}

impl ProjectTree {
    pub(crate) fn prepare(
        root: &Path,
        index: &Index,
        letters: &[f64; 128],
        current: impl Fn() -> bool,
    ) -> Option<Self> {
        Self::with_folders(root, index, Vec::new(), letters, current)
    }

    pub(crate) fn with_folders(
        root: &Path,
        index: &Index,
        folders: Vec<PathBuf>,
        letters: &[f64; 128],
        current: impl Fn() -> bool,
    ) -> Option<Self> {
        let mut tree = Node::new(root.to_owned());
        for (n, dir) in folders.into_iter().enumerate() {
            if n % 256 == 0 && !current() {
                return None;
            }
            if let Ok(relative) = dir.strip_prefix(root) {
                tree.directory(relative);
            }
        }
        for (n, entry) in index.files.iter().enumerate() {
            if n % 256 == 0 && !current() {
                return None;
            }
            let Some(parent) = entry.path.parent().and_then(|p| p.strip_prefix(root).ok()) else {
                continue;
            };
            tree.directory(parent).files.push(entry.path.clone());
        }
        let mut items = Vec::with_capacity(index.files.len() + 1);
        tree.append(0, &mut items, letters, &current)?;
        let mut slots: Vec<_> = (0..items.len()).collect();
        // Compare components in both the sort and search. Windows accepts
        // mixed separators, including paths supplied on the command line.
        slots.sort_unstable_by(|&i, &j| items[i].path.cmp(&items[j].path));
        current().then_some(Self { items, slots })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace;
    use std::fs;

    #[test]
    fn scan_keeps_empty_directories_respects_ignores_and_cancels() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir_all(root.join("src/reports/ready")).unwrap();
        fs::create_dir_all(root.join("src/excluded")).unwrap();
        fs::create_dir_all(root.join(".hidden")).unwrap();
        fs::write(root.join(".ignore"), "excluded/\n").unwrap();
        fs::write(root.join("src/main.rs"), "").unwrap();
        let (index, folders) = workspace::scan(root, || true);
        assert_eq!(index.files.len(), 1);
        assert_eq!(index.files[0].name, "main.rs");
        let tree = ProjectTree::with_folders(root, &index, folders, &[7.; 128], || true).unwrap();
        assert_eq!(
            tree.items
                .iter()
                .skip(1)
                .map(|i| i.label.as_str())
                .collect::<Vec<_>>(),
            ["src", "reports", "ready", "main.rs"]
        );
        assert_eq!(tree.items[3].depth, 3);
        let (files, dirs) = workspace::scan(root, || false);
        assert!(files.files.is_empty() && dirs.is_empty());
        assert!(
            ProjectTree::with_folders(root, &index, vec![root.join("src")], &[7.; 128], || false)
                .is_none()
        );
    }
}
