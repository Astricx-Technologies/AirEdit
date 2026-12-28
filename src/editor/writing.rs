use super::palette::Choice;
use super::*;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct State {
    pub(super) snippets: Vec<(String, String)>,
    back: VecDeque<(u64, i32)>,
    forward: VecDeque<(u64, i32)>,
    navigating: bool,
}
impl State {
    pub(super) fn forget_locations(&mut self, id: u64) {
        self.back.retain(|p| p.0 != id);
        self.forward.retain(|p| p.0 != id);
    }

    fn directions(&self, here: Option<(u64, i32)>) -> [bool; 2] {
        [&self.back, &self.forward].map(|stack| stack.iter().rev().any(|&p| Some(p) != here))
    }

    pub(super) fn new(snippets: Vec<(String, String)>) -> Self {
        Self {
            snippets: snippets
                .into_iter()
                .take(32)
                .filter(|(n, t)| {
                    !n.trim().is_empty()
                        && n.len() <= 80
                        && !n.chars().any(char::is_control)
                        && t.len() <= 65536
                        && !t.contains('\0')
                })
                .collect(),
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Layout {
    Essential,
    Developer,
    Data,
}
impl Editor {
    pub(super) fn layout_choices(&mut self) {
        use Layout::*;
        self.choices(
            "Choose a layout",
            vec![
                (
                    "Essential · Focus on text".into(),
                    Choice::Layout(Essential),
                ),
                (
                    "Developer · Navigator and minimap".into(),
                    Choice::Layout(Developer),
                ),
                (
                    "Data · Compact view and table tools".into(),
                    Choice::Layout(Data),
                ),
            ],
        )
    }
    pub(super) fn use_layout(&mut self, layout: Layout) {
        if self.ui.writing.get() {
            self.toggle_writing()
        }
        let developer = matches!(layout, Layout::Developer);
        let show_tree = developer && self.root.is_some();
        if show_tree && self.index.files.is_empty() && !self.index_loading {
            self.start_index()
        }
        self.ui.set_project_open(show_tree);
        if developer != self.preferences.minimap.get() {
            self.action(Action::ToggleMinimap)
        }
        self.action(Action::Density(matches!(layout, Layout::Data)));
        if matches!(layout, Layout::Data) {
            self.choices(
                "Data tools",
                vec![
                    (
                        "Data Lens · Preview selection or document".into(),
                        Choice::Action(Action::DataLens),
                    ),
                    (
                        "Edit CSV or TSV as Table".into(),
                        Choice::Action(Action::Table),
                    ),
                    ("Browse JSON Tree".into(), Choice::Action(Action::JsonTree)),
                    ("JSON Tools".into(), Choice::Action(Action::JsonTools)),
                    (
                        "Compare Two New Inputs".into(),
                        Choice::Action(Action::NewComparison),
                    ),
                    ("Paste Special".into(), Choice::Action(Action::PasteSpecial)),
                ],
            )
        }
    }
}
impl Editor {
    pub(super) fn toggle_writing(&mut self) {
        let on = !self.ui.writing.get();
        if on
            && (self.ui.split()
                || self.document().large.is_some()
                || self.pages.contains_key(&self.document().id)
                || self.document().private)
        {
            self.ui
                .notice("Use a single text pane for distraction-free writing.");
            return;
        }
        self.ui.writing.set(on);
        self.sync_word_wrap();
        self.ui.layout();
        self.ui.window.redraw();
        self.ui
            .notice(if on { "Writing · Esc to exit" } else { "" });
        let _ = self.ui.editor.take_focus();
    }
    fn navigation_point(&self) -> Option<(u64, i32)> {
        let doc = self.document();
        if doc.private
            || doc.large.is_some()
            || self.pages.contains_key(&doc.id)
            || !self.ui.editor.has_buffer()
        {
            return None;
        }
        Some((doc.id, self.cursor_position()))
    }
    pub(super) fn sync_location_actions(&mut self) {
        let enabled = self.writing.directions(self.navigation_point());
        self.ui.set_location_actions(enabled);
    }

    pub(super) fn remember_position(&mut self) {
        if !self.writing.navigating
            && let Some(point) = self.navigation_point()
            && self.writing.back.back() != Some(&point)
        {
            self.writing.back.push_back(point);
            if self.writing.back.len() > 128 {
                self.writing.back.pop_front();
            }
            self.writing.forward.clear();
        }
    }
    pub(super) fn navigate(&mut self, forward: bool) {
        let here = self.navigation_point();
        let (from, to) = if forward {
            (&mut self.writing.forward, &mut self.writing.back)
        } else {
            (&mut self.writing.back, &mut self.writing.forward)
        };
        while let Some((id, pos)) = from.pop_back() {
            if here == Some((id, pos)) {
                continue;
            }
            if let Some(i) = self
                .documents
                .iter()
                .position(|d| d.id == id && !d.private && d.large.is_none())
            {
                if let Some(point) = here {
                    to.push_back(point);
                    if to.len() > 128 {
                        to.pop_front();
                    }
                }
                self.writing.navigating = true;
                self.activate(i);
                self.writing.navigating = false;
                self.unselect();
                self.move_cursor(pos);
                self.sync_location_actions();
                let _ = self.ui.editor.take_focus();
                return;
            }
        }
        self.sync_location_actions();
        self.ui.notice("No more locations in this direction.");
    }
    pub(super) fn toggle_bookmark(&mut self) {
        let Some((_, pos)) = self.navigation_point() else {
            self.ui.notice("Open a text document first.");
            return;
        };
        let line = self.document().buffer.line_and_column(pos).0;
        let mut entries = self.document().buffer.bookmarks();
        if let Some(i) = entries.iter().position(|n| *n == line) {
            entries.remove(i);
            self.ui.notice("Bookmark removed.");
        } else if entries.len() < 128 {
            entries.push(line);
            self.ui.notice(&format!(
                "Bookmarked line {line} · Go to Bookmark to return"
            ));
        } else {
            self.ui.notice("This document has 128 bookmarks.");
        }
        self.document().buffer.set_bookmarks(entries);
        self.schedule_checkpoint();
    }
    pub(super) fn bookmarks(&mut self) {
        let entries = self
            .documents
            .iter()
            .filter(|d| !d.private)
            .flat_map(|d| {
                d.buffer.bookmarks().into_iter().map(move |line| {
                    (
                        format!("{}   ·   Line {}", d.name, line),
                        Choice::Hit(crate::universal::Target::Live(d.id, None), line),
                    )
                })
            })
            .take(1024)
            .collect::<Vec<_>>();
        if entries.is_empty() {
            self.ui
                .notice("Use Toggle Line Bookmark to save a location.");
        } else {
            self.choices("Bookmarks", entries);
        }
    }
    pub(super) fn remember_text(&mut self, action: Action) {
        if action == Action::ClearClips {
            self.close_palette();
            self.ui.clips.clear();
            self.ui.notice("Local clipboard history cleared.");
            return;
        }
        let Some(range) = self
            .selection()
            .filter(|r| !r.is_empty() && r.len() <= crate::clipboard::MAX_BYTES)
        else {
            self.ui.notice("Select up to 64 KiB of text first.");
            return;
        };
        let text = self.document().buffer.range(range);
        if action == Action::Clip {
            app::copy(&text);
            self.ui.clips.remember(text);
            self.ui.notice("Copied · Local history clears on exit.");
            return;
        }
        if self.storage.is_none() {
            self.ui.notice("Save snippets in the main session.");
            return;
        }
        let Some(name) = self.ui.prompt(
            "Save snippet",
            "Name · Stored as local plain text",
            "",
            "Save",
        ) else {
            return;
        };
        let name = name.trim();
        if name.is_empty() || name.chars().any(char::is_control) || name.len() > 80 {
            self.ui.notice("Use a short single-line name.");
            return;
        }
        let items = &mut self.writing.snippets;
        if let Some((_, value)) = items.iter_mut().find(|(n, _)| n == name) {
            if !self
                .ui
                .confirm_change("Replace saved snippet?", name, "Replace", true)
            {
                return;
            }
            *value = text;
        } else if items.len() >= 32 {
            self.ui.notice("You can store up to 32 snippets.");
            return;
        } else {
            items.push((name.into(), text));
        }
        self.schedule_checkpoint();
        self.ui
            .notice("Saved · Insert Snippet or New Tab from Template");
    }
    pub(super) fn saved_texts(&mut self, action: Action) {
        if action == Action::Clips {
            if self.pages.contains_key(&self.document().id)
                || self.document().read_only
                || self.document().large.is_some()
            {
                self.ui
                    .notice("Choose an editable tab to paste from history.");
                return;
            }
            self.ui.notice("");
        }
        let entries = if action == Action::Clips {
            self.ui
                .clips
                .previews()
                .into_iter()
                .enumerate()
                .map(|(i, label)| (label, Choice::Text(action, i)))
                .collect::<Vec<_>>()
        } else {
            self.writing
                .snippets
                .iter()
                .enumerate()
                .map(|(i, (n, _))| (n.clone(), Choice::Text(action, i)))
                .collect()
        };
        if entries.is_empty() {
            self.ui.notice(if action == Action::Clips {
                if self.preferences.clip_history.get() {
                    "Copy or cut up to 64 KiB in a regular tab first."
                } else {
                    "Use Copy Selection to Local Clipboard History or turn on automatic history in Files & Encoding."
                }
            } else {
                "Save a selection as a snippet first."
            });
            return;
        }
        self.choices(
            match action {
                Action::Clips => "Clipboard History · This window",
                Action::Snippets => "Insert Snippet",
                _ => "New Tab from Template",
            },
            entries,
        );
    }
    pub(super) fn insert_text(&mut self, action: Action, i: usize) {
        let item = if action == Action::Clips {
            self.ui.clips.get(i)
        } else {
            self.writing.snippets.get(i).map(|(_, v)| v.clone())
        };
        let Some(text) = item else {
            return;
        };
        if action == Action::Templates {
            self.open_draft("Untitled".into(), &text);
            return;
        }
        let pos = self.cursor_position();
        let range = self.selection().unwrap_or(pos..pos);
        let d = self.document();
        if self.pages.contains_key(&d.id)
            || d.read_only
            || d.large.is_some()
            || d.buffer.len() as usize - range.len() + text.len()
                > crate::files::MAX_EDIT_BYTES as usize
        {
            self.ui
                .notice("Choose a writable document with room to insert text.");
            return;
        }
        if self.multi_state.count() > 0 {
            self.edit_cursors(crate::multicursor::Edit::Insert(text, 0));
            return;
        }
        if self.review_replacement(range.clone()) {
            return;
        }
        let end = range.start + text.len() as i32;
        let Ok(text) = std::ffi::CString::new(text) else {
            return;
        };
        self.unselect();
        self.document().buffer.apply_review(
            &[(range.start as usize..range.end as usize, text)],
            end as usize,
        );
        self.move_cursor(end);
    }

    pub(super) fn compare_text_report(&mut self, action: Action) {
        let Some(view) = self
            .pages
            .get(&self.document().id)
            .and_then(|p| p.comparison.as_ref())
        else {
            self.ui.notice("Open a file comparison first.");
            return;
        };
        let src = view.source();
        if !view.is_current() || src.before.len() + src.after.len() > 512 << 10 {
            self.ui
                .notice("Choose an up-to-date comparison up to 512 KiB combined.");
            return;
        }
        let (a, b, sender) = (src.before.clone(), src.after.clone(), self.sender);
        std::thread::spawn(move || {
            let (Some(a), Some(b)) = (a.flat(), b.flat()) else {
                return;
            };
            let (name, text) = if action == Action::WordDiff {
                let diff = similar::TextDiff::configure()
                    .timeout(std::time::Duration::from_millis(250))
                    .diff_words(a, b);
                let mut out = String::from("[-removed-]   {+added+}\n\n");
                for c in diff.iter_all_changes() {
                    let (l, r) = match c.tag() {
                        similar::ChangeTag::Equal => ("", ""),
                        similar::ChangeTag::Delete => ("[-", "-]"),
                        similar::ChangeTag::Insert => ("{+", "+}"),
                    };
                    out.push_str(l);
                    out.push_str(c.value());
                    out.push_str(r);
                }
                ("Word differences.txt", out)
            } else {
                let left = a.lines().collect::<std::collections::BTreeSet<_>>();
                let right = b.lines().collect::<std::collections::BTreeSet<_>>();
                let mut out = String::from("Only on the left\n");
                for value in left.difference(&right) {
                    out.push_str(value);
                    out.push('\n');
                }
                out.push_str("\nOnly on the right\n");
                for value in right.difference(&left) {
                    out.push_str(value);
                    out.push('\n');
                }
                ("List differences.txt", out)
            };
            sender.send(Message::Report(name.into(), Ok(text)));
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn navigation_skips_the_current_position_and_forgets_closed_files() {
        let mut state = super::State::default();
        let here = Some((7, 18));
        state.back.push_back((7, 18));
        assert_eq!(state.directions(here), [false, false]);
        state.back.push_front((8, 19));
        state.forward.extend([(8, 20), (7, 17)]);
        assert_eq!(state.directions(here), [true, true]);
        state.forget_locations(8);
        assert_eq!(state.directions(here), [false, true]);
        state.forget_locations(7);
        assert_eq!(state.directions(None), [false, false]);
    }
}
