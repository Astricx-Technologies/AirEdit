//! Build a bounded page for the palette. The tree and filter stay on the worker.
use super::{Check, Entry};
use crate::icons::Control;
use std::ops::Range;

const PAGE: usize = 100;

#[derive(Clone, Default)]
pub(crate) struct Location {
    path: Vec<usize>,
    start: usize,
    pub query: String,
    select: Option<usize>,
}

impl Location {
    pub fn below(&self, parent: &Self) -> bool {
        self.path.len() > parent.path.len()
    }

    pub fn parent(&self) -> Option<Self> {
        let (&i, parent) = self.path.split_last()?;
        Some(Self {
            path: parent.to_vec(),
            start: i / PAGE * PAGE,
            select: Some(i),
            ..Default::default()
        })
    }

    pub fn filter(&mut self, query: String) {
        self.query = query;
        self.start = 0;
        self.select = None;
    }
}

#[derive(Clone)]
pub(crate) enum Target {
    Open(Location),
    Reveal {
        spans: [Option<Range<i32>>; 2],
        branch: bool,
    },
}

pub(crate) struct Item {
    pub title: String,
    pub detail: String,
    pub icon: Control,
    pub target: Target,
}

pub(crate) struct Page {
    pub title: String,
    pub items: Vec<Item>,
    pub selected: usize,
}

// The model bounds recursion at 64 levels. Reuse the current path buffers
// instead of building a path string for every field across every page.
#[derive(Default)]
struct Trail {
    path: Vec<usize>,
    title: String,
    lower: String,
}

impl Trail {
    fn enter(&mut self, index: usize, child: &Entry, match_path: bool) {
        self.path.push(index);
        if !self.title.is_empty() && !child.label.starts_with('[') {
            self.title.push('.');
            if match_path {
                self.lower.push('.');
            }
        }
        self.title.push_str(&child.label);
        if match_path {
            self.lower
                .push_str(child.search.split('\n').next().unwrap_or_default());
        }
    }

    fn search(
        &mut self,
        parent: &Entry,
        query: &str,
        visit: &mut impl FnMut(&Entry, &Self),
        cancelled: &impl Fn() -> bool,
    ) -> Check<()> {
        let match_path = query.contains(['.', '[']);
        let len = self.title.len();
        let bytes = self.lower.len();
        for (index, child) in parent.children.iter().enumerate() {
            if cancelled() {
                return Err("Search cancelled.");
            }
            self.enter(index, child, match_path);
            // A path match must reach this key. A match in an ancestor
            // alone should never admit every one of its descendants.
            let from = bytes.saturating_sub(query.len() - 1);
            if child.search.contains(query)
                || (match_path
                    && memchr::memmem::find(&self.lower.as_bytes()[from..], query.as_bytes())
                        .is_some())
            {
                visit(child, self);
            }
            if !child.children.is_empty() {
                self.search(child, query, visit, cancelled)?;
            }
            self.path.pop();
            self.title.truncate(len);
            self.lower.truncate(bytes);
        }
        Ok(())
    }
}

fn caption(path: &str) -> String {
    let Some((start, _)) = path.char_indices().rev().nth(45) else {
        return path.to_owned();
    };
    format!("…{}", &path[start..])
}

impl Entry {
    fn item(&self, path: &[usize], title: &str) -> Item {
        let (icon, target) = if self.children.is_empty() {
            let icon = match &self.spans {
                [None, _] => Control::Plus,
                [_, None] => Control::Minus,
                _ => Control::Compare,
            };
            (
                icon,
                Target::Reveal {
                    spans: self.spans.clone(),
                    branch: false,
                },
            )
        } else {
            (
                Control::Right,
                Target::Open(Location {
                    path: path.to_owned(),
                    ..Default::default()
                }),
            )
        };
        Item {
            title: caption(title),
            detail: self.detail.clone(),
            icon,
            target,
        }
    }

    pub fn page(&self, loc: &Location, cancelled: impl Fn() -> bool) -> Check<Page> {
        let mut branch = self;
        let mut trail = Trail::default();
        for &i in &loc.path {
            branch = branch.children.get(i).ok_or("The JSON path has changed.")?;
            trail.enter(i, branch, true);
        }
        let query = loc.query.trim().to_lowercase();
        let mut items = Vec::new();
        let mut path = loc.path.clone();
        let mut selected = None;
        let mut total = 0;
        if query.is_empty() {
            if let Some(parent) = loc.parent() {
                items.push(Item {
                    title: "Up one level".into(),
                    detail: String::new(),
                    icon: Control::Back,
                    target: Target::Open(parent),
                });
            }
            if branch.children.is_empty() {
                items.push(branch.item(&path, "Root"));
                total = 1;
            } else {
                total = branch.children.len();
                for (i, child) in branch
                    .children
                    .iter()
                    .enumerate()
                    .skip(loc.start)
                    .take(PAGE)
                {
                    if selected.is_none() || loc.select == Some(i) {
                        selected = Some(items.len());
                    }
                    path.push(i);
                    items.push(child.item(&path, &child.label));
                    path.pop();
                }
            }
        } else {
            // Scan the whole branch, including other pages. Keep only the
            // current page of hits. A superseded query can stop between nodes.
            trail.search(
                branch,
                &query,
                &mut |node, at| {
                    if total >= loc.start && items.len() < PAGE {
                        items.push(node.item(&at.path, &at.title));
                    }
                    total += 1;
                },
                &cancelled,
            )?;
            if branch.children.is_empty() && branch.search.contains(&query) {
                items.push(branch.item(&path, "Root"));
                total = 1;
            }
        }
        let step = |start, title: &str, icon| Item {
            title: title.into(),
            detail: format!("{}–{} of {total}", start + 1, total.min(start + PAGE)),
            icon,
            target: Target::Open(Location {
                start,
                select: None,
                ..loc.clone()
            }),
        };
        let mut selected = selected.unwrap_or_default();
        if loc.start > 0 {
            items.insert(
                0,
                step(loc.start.saturating_sub(PAGE), "Previous page", Control::Up),
            );
            selected += 1;
        }
        if loc.start + PAGE < total {
            items.push(step(loc.start + PAGE, "Next page", Control::Down));
        }
        if query.is_empty() && !branch.children.is_empty() && !loc.path.is_empty() {
            items.push(Item {
                title: "Select this branch".into(),
                detail: branch.detail.clone(),
                icon: Control::Reveal,
                target: Target::Reveal {
                    spans: branch.spans.clone(),
                    branch: true,
                },
            });
        }
        let mut title = "JSON changes".to_string();
        if !trail.title.is_empty() {
            title.push_str(&format!(" · {}", caption(&trail.title)));
        }
        if total > PAGE {
            title.push_str(&format!(
                " · {}–{} of {total}",
                loc.start + 1,
                total.min(loc.start + PAGE)
            ));
        } else if !query.is_empty() {
            title.push_str(&format!(
                " · {total} {}",
                if total == 1 { "match" } else { "matches" }
            ));
        } else if loc.path.is_empty() {
            title.push_str(" · Arrays by position");
        }
        Ok(Page {
            title,
            items,
            selected,
        })
    }
}
