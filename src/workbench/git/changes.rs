//! Changes uses one bounded status snapshot. Only a page and its selected
//! patch cross into the table. Filtering never passes a path expression to Git.
use super::*;

#[derive(Clone, Default)]
pub(crate) struct ChangePage {
    entries: Arc<Vec<File>>,
    // In status order, with staged entries first. None means the full list.
    matches: Option<Arc<Vec<usize>>>,
    staged: usize,
    matched_staged: usize,
    pub(in crate::workbench) start: usize,
    pub(in crate::workbench) filter: String,
}

#[derive(Clone)]
pub(crate) struct Load {
    page: ChangePage,
    reread: bool,
    query: String,
    preferred: Option<File>,
}

impl ChangePage {
    pub(super) fn new(files: Vec<File>) -> Self {
        let staged = files.partition_point(|file| file.staged);
        Self {
            entries: Arc::new(files),
            staged,
            matched_staged: staged,
            ..Self::default()
        }
    }

    pub(in crate::workbench) fn same_snapshot(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.entries, &other.entries)
    }

    pub(in crate::workbench) fn total(&self) -> usize {
        self.entries.len()
    }

    pub(in crate::workbench) fn count(&self) -> usize {
        self.matches
            .as_ref()
            .map_or(self.total(), |rows| rows.len())
    }

    pub(in crate::workbench) fn has_unstaged(&self) -> bool {
        self.staged < self.total()
    }

    pub(in crate::workbench) fn can_stage_all(&self) -> bool {
        self.has_unstaged() && self.total() - self.staged == self.count() - self.matched_staged
    }

    pub(in crate::workbench) fn can_commit(&self) -> bool {
        self.staged > 0 && self.matched_staged == self.staged
    }

    pub(in crate::workbench) fn more(&self) -> bool {
        self.start + CHANGE_LIMIT < self.count()
    }

    fn load(&self, reread: bool, query: String, preferred: Option<File>) -> Request {
        Request::Changes(Box::new(Load {
            page: self.clone(),
            reread,
            query,
            preferred,
        }))
    }

    pub(in crate::workbench) fn refresh(&self, preferred: Option<File>) -> Request {
        self.load(true, self.filter.clone(), preferred)
    }

    pub(in crate::workbench) fn search(&self, query: String, preferred: Option<File>) -> Request {
        self.load(false, query, preferred)
    }

    pub(in crate::workbench) fn adjacent(&self, forward: bool) -> Option<Request> {
        let mut page = self.clone();
        page.start = if forward {
            if !self.more() {
                return None;
            }
            self.start + CHANGE_LIMIT
        } else {
            self.start.checked_sub(CHANGE_LIMIT)?
        };
        Some(page.load(false, page.filter.clone(), None))
    }

    fn apply_filter(&mut self, query: &str) {
        if query == self.filter {
            return;
        }
        self.start = 0;
        self.filter = query.to_owned();
        let needle = query.to_lowercase();
        #[cfg(windows)]
        let needle = needle.replace('\\', "/");
        self.matches = (!needle.is_empty()).then(|| {
            Arc::new(
                self.entries
                    .iter()
                    .enumerate()
                    .filter_map(|(i, file)| {
                        // Porcelain paths use forward slashes on all three systems.
                        file.path
                            .to_string_lossy()
                            .to_lowercase()
                            .contains(&needle)
                            .then_some(i)
                    })
                    .collect(),
            )
        });
        self.matched_staged = self.matches.as_ref().map_or(self.staged, |rows| {
            rows.partition_point(|&index| index < self.staged)
        });
    }

    fn selected_page(&mut self, preferred: Option<&File>, fallback: usize) {
        // A stage or unstage can move a path across both sections and pages.
        // Prefer the same version if the working file still has other edits.
        let index = preferred.and_then(|target| {
            let mut other = None;
            for i in 0..self.count() {
                let item = self.entry(i);
                if item.path == target.path {
                    if item.staged == target.staged {
                        return Some(i);
                    }
                    other = Some(i);
                }
            }
            other
        });
        self.start = index
            .unwrap_or(fallback)
            .min(self.count().saturating_sub(1))
            / CHANGE_LIMIT
            * CHANGE_LIMIT;
    }

    fn entry(&self, index: usize) -> &File {
        &self.entries[self.matches.as_ref().map_or(index, |rows| rows[index])]
    }

    pub(super) fn slice(&self) -> Vec<File> {
        (self.start..(self.start + CHANGE_LIMIT).min(self.count()))
            .map(|i| self.entry(i).clone())
            .collect()
    }
}

impl Load {
    pub(super) fn execute(&self, root: &Path) -> Result<ResultData, String> {
        let mut page = if self.reread {
            ChangePage::new(status(root)?)
        } else {
            self.page.clone()
        };
        let fallback = if self.page.filter == self.query {
            self.page.start
        } else {
            0
        };
        page.apply_filter(&self.query);
        page.selected_page(self.preferred.as_ref(), fallback);
        let selection = file_selection(
            root,
            page.slice(),
            None,
            self.preferred
                .as_ref()
                .map(|f| (f.path.as_path(), f.staged)),
        );
        Ok(ResultData::Overview(Overview {
            changes: Some(Box::new(page)),
            selection,
            ..Overview::default()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: impl Into<PathBuf>, staged: bool) -> File {
        File {
            path: path.into(),
            staged,
            status: 'M',
            stats: None,
        }
    }

    #[test]
    fn all_pages_are_reachable_and_share_the_status_read() {
        let mut page = ChangePage::new(
            (0..2001)
                .map(|i| file(format!("src/file-{i:04}.rs"), i < 1066))
                .collect(),
        );
        assert!(page.adjacent(false).is_none());
        assert_eq!(page.slice().len(), 1000);
        assert!(page.can_stage_all() && page.can_commit());
        for (next, start, end) in [
            (true, 1000, 1999),
            (true, 2000, 2000),
            (false, 1000, 1999),
            (false, 0, 999),
        ] {
            let Request::Changes(load) = page.adjacent(next).unwrap() else {
                unreachable!()
            };
            assert!(!load.reread && page.same_snapshot(&load.page));
            page = load.page;
            let files = page.slice();
            assert_eq!(page.start, start);
            assert_eq!(
                files[0].path,
                PathBuf::from(format!("src/file-{start:04}.rs"))
            );
            assert_eq!(
                files.last().unwrap().path,
                PathBuf::from(format!("src/file-{end:04}.rs"))
            );
            if start == 2000 {
                assert!(page.adjacent(true).is_none());
            }
        }
    }

    #[test]
    fn filter_is_literal_unicode_and_checks_bulk_scope_by_group() {
        let mut page = ChangePage::new(vec![
            file("staged/経路/Ä.txt", true),
            file("docs/[a].txt", false),
            file("docs/b.txt", false),
        ]);
        for (query, count, stage, commit) in [
            ("経路/ä", 1, false, true),
            ("[a]", 1, false, false),
            ("DOCS/", 2, true, false),
            ("*.txt", 0, false, false),
            ("", 3, true, true),
        ] {
            page.apply_filter(query);
            assert_eq!(
                (page.count(), page.can_stage_all(), page.can_commit()),
                (count, stage, commit),
                "{query}"
            );
        }
    }

    #[test]
    fn refresh_follows_a_moved_path_and_the_right_staging_group() {
        let target = file("src/a.rs", false);
        let mut entries = vec![file("src/a.rs", true)];
        entries.extend((1..1000).map(|i| file(format!("src/{i:04}.rs"), true)));
        let mut moved = ChangePage::new(entries.clone());
        moved.selected_page(Some(&target), 1000);
        assert_eq!(moved.start, 0);
        entries.push(target.clone());
        let mut both = ChangePage::new(entries);
        both.selected_page(Some(&target), 0);
        assert_eq!(both.start, 1000);
        both.apply_filter("a.rs");
        assert_eq!(both.slice(), [file("src/a.rs", true), target]);
        both.apply_filter("zzz");
        both.selected_page(None, 1000);
        assert!(both.slice().is_empty() && both.start == 0 && !both.more());
    }

    #[test]
    fn compact_paths_show_the_folder_that_distinguishes_same_name_files() {
        let files = ["east", "west", "central"].map(|dir| {
            file(
                format!(
                    "teams/{dir}/shared/reports/InternationalPricingRulesForRestrictedRoutes.java"
                ),
                false,
            )
        });
        let offsets = label_differences(&files);
        for ((file, offset), dir) in files.iter().zip(offsets).zip(["east", "west", "central"]) {
            let title = crate::ui::titles::fit(&qualified(file), offset, 160, |s| {
                s.chars().count() as f64 * 7.
            });
            assert!(title.contains(dir), "{title} did not show {dir}");
        }
    }
}
