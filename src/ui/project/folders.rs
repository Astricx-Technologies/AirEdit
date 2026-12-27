//! The navigator is in parent-first order, so every visible branch occupies
//! one contiguous interval. Only its children need to be re-evaluated.
use super::*;

impl Entries {
    fn append_visible(&mut self, first: usize, parent_depth: i32) {
        let mut hidden_depth = None;
        for index in Self::active_rows(self.items.len(), self.subset.as_deref()).skip(first) {
            let item = &self.items[index];
            if item.depth <= parent_depth {
                break;
            }
            if hidden_depth.is_some_and(|depth| item.depth > depth) {
                continue;
            }
            self.visible.push(index);
            self.widths.include(item);
            hidden_depth = (item.folder && self.closed.contains(&item.path)).then_some(item.depth);
            self.visible_folds += usize::from(hidden_depth.is_some());
        }
    }

    pub(super) fn update(&mut self) {
        self.moving = 0..0;
        self.visible.clear();
        self.widths = labels::Widths::default();
        self.visible_folds = 0;
        self.append_visible(0, -1);
        self.cursor = self.cursor.min(self.visible.len().saturating_sub(1));
    }

    pub(super) fn toggle_current_folder(&mut self) {
        let index = self.visible[self.cursor];
        let parent = &self.items[index];
        let depth = parent.depth;
        let start = self.cursor + 1;
        self.closing = !self.closed.remove(&parent.path);
        if self.closing {
            self.closed.insert(parent.path.clone());
            self.visible_folds += 1;
            let mut end = start;
            let mut remeasure = false;
            for &child in &self.visible[start..] {
                let item = &self.items[child];
                if item.depth <= depth {
                    break;
                }
                if item.folder && self.closed.contains(&item.path) {
                    self.visible_folds -= 1;
                }
                remeasure |= self.widths.remove(item);
                end += 1;
            }
            self.visible.drain(start..end);
            if remeasure {
                self.widths = labels::Widths::default();
                for &i in &self.visible {
                    self.widths.include(&self.items[i]);
                }
            }
            self.moving = start..self.visible.len();
        } else {
            self.visible_folds -= 1;
            // A filtered tree uses a sorted subset of the original indices.
            let first = self
                .subset
                .as_deref()
                .map_or(index + 1, |rows| rows.partition_point(|&i| i <= index));
            let old_len = self.visible.len();
            self.append_visible(first, depth);
            let added = self.visible.len() - old_len;
            self.visible[start..].rotate_right(added);
            self.moving = start..start + added;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{Entry, Index};

    fn workspace(filtered: bool) -> Entries {
        let root = Path::new("work");
        let index = Index {
            files: [
                "src/a/InternationalAccountService.java",
                "src/b/AccountPreview.java",
                "src/b/extra.txt",
                "docs/GeneralNotes.txt",
                "tests/case/InternationalAccountService.java",
                "tests/case/data/Account.txt",
                "tests/input.txt",
            ]
            .map(|name| Entry::new(root.join(name), Some(root)))
            .into(),
            limited: false,
        };
        let tree = ProjectTree::prepare(root, &index, &[7.; 128], || true).unwrap();
        let mut data = Entries {
            slots: tree.slots,
            items: Arc::new(tree.items),
            ..Entries::default()
        };
        if filtered {
            // Retain only ancestors of matching filenames.
            data.subset = Some(
                data.items
                    .iter()
                    .enumerate()
                    .filter_map(|(i, item)| {
                        data.items
                            .iter()
                            .any(|f| {
                                !f.folder
                                    && f.label.contains("Account")
                                    && f.path.starts_with(&item.path)
                            })
                            .then_some(i)
                    })
                    .collect(),
            );
        }
        data.update();
        data
    }

    fn toggle_and_check(data: &mut Entries, name: &str) {
        let path = Path::new("work").join(name);
        data.cursor = data.row_for(&path).unwrap();
        let mut rebuilt = Entries {
            cursor: data.cursor,
            items: data.items.clone(),
            subset: data.subset.clone(),
            closed: data.closed.clone(),
            ..Entries::default()
        };
        if !rebuilt.closed.remove(&path) {
            rebuilt.closed.insert(path.clone());
        }
        rebuilt.update();
        data.toggle_current_folder();
        assert_eq!(data.current().unwrap().path, path);
        assert_eq!(data.closed, rebuilt.closed);
        assert_eq!(data.visible, rebuilt.visible);
        assert_eq!(data.visible_folds, rebuilt.visible_folds);
        assert_eq!(data.widths, rebuilt.widths);
    }

    #[test]
    fn branch_updates_match_full_rebuild_with_nested_and_shared_widths() {
        for filtered in [false, true] {
            let mut data = workspace(filtered);
            for folder in [
                "src/a",
                "tests/case",
                "src",
                "tests",
                "",
                "",
                "src",
                "src/a",
                "tests",
                "tests/case",
                "tests/case/data",
                "tests/case",
                "tests/case",
            ] {
                toggle_and_check(&mut data, folder);
            }
            assert_eq!(data.visible_folds, 1);
            assert_eq!(data.row_for(Path::new("work/docs")).is_none(), filtered);
        }
    }

    #[test]
    fn left_reaches_a_workspace_opened_with_a_trailing_separator() {
        let mut data = workspace(false);
        let root = &mut Arc::get_mut(&mut data.items).unwrap()[0];
        root.path = PathBuf::from("work/");
        data.cursor = data.row_for(Path::new("work/src")).unwrap();
        assert_eq!(
            data.navigate(Key::Left, false, 1),
            Some(Navigation::Activate)
        );
        data.toggle_current_folder();
        assert_eq!(data.navigate(Key::Left, false, 1), Some(Navigation::Move));
        assert_eq!(data.cursor, 0);
    }

    #[test]
    fn opening_collapsed_ancestors_keeps_inner_branches_closed() {
        for filtered in [false, true] {
            let mut data = workspace(filtered);
            data.fold_all(true);
            for folder in ["", "src", "tests", "tests/case"] {
                toggle_and_check(&mut data, folder);
            }
            assert!(
                data.row_for(Path::new("work/src/a/InternationalAccountService.java"))
                    .is_none()
            );
            assert!(
                data.row_for(Path::new("work/tests/case/data/Account.txt"))
                    .is_none()
            );
            data.fold_all(false);
            assert!(!data.expandable());
            assert!(
                data.row_for(Path::new("work/tests/case/data/Account.txt"))
                    .is_some()
            );
        }
    }
}
