//! Present a stable set of local matches, extend it with file results,
//! and validate the chosen location before selecting any text.
use super::*;
use crate::universal::{Target, TextMatch};

impl Editor {
    fn search_command_visible(&self, action: Action) -> bool {
        if self.palette.search.showing_local && matches!(action, Action::Compare(_)) {
            // Compare can finish a calculation between batches. Do not
            // insert or remove a command under a pointer or queued Return.
            self.palette
                .results
                .iter()
                .any(|choice| matches!(choice, Choice::Hit(Target::Command(a), _) if *a == action))
        } else {
            self.offers_command(action)
        }
    }

    pub(super) fn show_search_hits(&mut self, hits: Vec<Hit>, partial: bool) {
        let mut rows = Vec::with_capacity(hits.len());
        let mut choices = Vec::with_capacity(hits.len());
        for hit in hits {
            let (icon, shortcut) = match &hit.target {
                Target::Setting(setting) => (PaletteIcon::Control(setting.icon), ""),
                Target::Command(a) if !self.search_command_visible(*a) => continue,
                Target::Command(a) => (
                    PaletteIcon::Control(crate::ui::action_icon(*a)),
                    a.hint(self.ui.profile.get()),
                ),
                Target::History(..) => (PaletteIcon::Control(Control::History), ""),
                Target::File(path, _) => (
                    PaletteIcon::File(FileIcon::for_name(
                        &path.file_name().unwrap_or_default().to_string_lossy(),
                    )),
                    "",
                ),
                Target::Live(id, _) => {
                    let icon = self
                        .documents
                        .iter()
                        .find(|d| d.id == *id)
                        .map(|d| FileIcon::for_name(&d.name))
                        .unwrap_or(FileIcon::Document);
                    (PaletteIcon::File(icon), "")
                }
            };
            rows.push(Row {
                sample: hit.marked.map(Sample::Match),
                icon: Some(icon),
                shortcut,
                title: hit.title,
                detail: hit.detail,
            });
            choices.push(Choice::Hit(hit.target, hit.line));
        }
        let movement = self.palette.movement;
        // If the user requested a result outside the local prefix before
        // seeing it, wrapping at the temporary end would open the wrong file.
        if partial && (movement < 0 || movement as usize >= choices.len()) {
            return;
        }
        let extending = self.palette.search.showing_local;
        self.palette.search.showing_local = partial;
        self.palette.results = choices;
        if !partial {
            self.append_paged_search(&mut rows);
        }
        if extending {
            self.palette.position = self.palette.position.min(rows.len().saturating_sub(1));
            self.ui.extend_search_rows(rows, self.palette.position);
            return;
        }
        self.palette.position = 0;
        self.palette.waiting = false;
        let skipped = self.palette.search.skipped;
        self.ui.set_rows(
            rows,
            0,
            if skipped > 0 {
                "No matches. Some oversized tabs were searched by name only."
            } else {
                "No matches in the search limits"
            },
        );
        let movement = std::mem::take(&mut self.palette.movement);
        if movement != 0 {
            self.move_palette(movement);
        }
        // Never run an unseen command on a delayed Return. Navigation is safe.
        if std::mem::take(&mut self.palette.enter_when_ready)
            && matches!(self.palette.results.get(self.palette.position),Some(Choice::Hit(target,_)) if !matches!(target,Target::Command(_)))
        {
            self.pick_palette(usize::MAX);
        }
    }
    // A paged log contributes its loaded text immediately. Scanning a
    // multi-gigabyte file requires an explicit selection, never typing
    // or a Return that arrived while the results were still pending.
    fn append_paged_search(&mut self, rows: &mut Vec<Row>) {
        let (scope, term) = Scope::parse(&self.palette.search.query);
        if term.is_empty()
            || !matches!(
                scope,
                Scope::All | Scope::Open | Scope::Recent | Scope::Folder
            )
        {
            return;
        }
        let mut labels = None;
        let no_matches = rows.is_empty();
        for input in &self.palette.search.inputs {
            if rows.len() >= crate::universal::RESULTS {
                break;
            }
            let doc = &self.documents[input.index];
            if doc.large.is_none() {
                continue;
            }
            // Avoid listing unrelated logs after ordinary global matches.
            if scope == Scope::All
                && !no_matches
                && input.index != self.active
                && !self.palette.results.iter().any(|item| {
                    matches!(item,
                    Choice::Hit(Target::Live(id,_), _) if *id == doc.id)
                })
            {
                continue;
            }
            let names = labels.get_or_insert_with(|| self.tab_labels());
            rows.push(Row {
                sample: None,
                icon: Some(PaletteIcon::Control(Control::Search)),
                shortcut: "",
                title: "Find in entire file".into(),
                detail: names[input.index].clone(),
            });
            self.palette
                .results
                .push(Choice::FindPaged(doc.id, term.to_owned()));
        }
    }

    pub(in crate::editor::palette) fn find_whole_log(&mut self, id: u64, term: &str) {
        let Some(index) = self
            .documents
            .iter()
            .position(|doc| doc.id == id && !doc.private && doc.large.is_some())
        else {
            self.ui.notice("That log is no longer open in pages.");
            return;
        };
        self.activate(index);
        if self.document().id != id {
            return;
        }
        self.clear_multicursor();
        self.find.clear();
        self.reset_large_find();
        // Search Everywhere is always a case-insensitive literal lookup,
        // even if a previous Find used regular expressions.
        self.find.options = Default::default();
        self.ui.find.set_value(term);
        self.ui.show_find(false);
        self.search_large(false);
    }

    fn reveal_search_result(&mut self, line: i32, found: Option<TextMatch>) {
        if line == 0 {
            return;
        }
        let Some(found) = found else {
            self.jump_to_line(line);
            return;
        };
        let doc = self.document();
        if found.revision.is_some_and(|r| r != doc.buffer.revision())
            || found.range.end > doc.buffer.len()
            || doc.buffer.align(found.range.start) != found.range.start
            || doc.buffer.align(found.range.end) != found.range.end
            || !doc
                .buffer
                .matches_range(found.range.clone(), &found.original)
        {
            if doc.large.is_some() {
                self.ui
                    .notice("Page changed. Search again on the current page.");
                return;
            }
            self.jump_to_line(line);
            self.ui
                .notice("Text changed. Search again for the exact match.");
            return;
        }
        self.select_search_match(found.range);
    }

    pub(in crate::editor::palette) fn open_hit(&mut self, target: Target, line: i32) {
        match target {
            Target::Live(id, found) => {
                if let Some(i) = self.documents.iter().position(|d| d.id == id) {
                    self.activate(i);
                    self.reveal_search_result(line, found);
                } else {
                    self.ui.notice("That tab is closed. Search again.");
                }
            }
            Target::File(path, found) => {
                if line > 0 {
                    self.open_result(path, line, found.map(|hit| *hit))
                } else {
                    self.open(path)
                }
            }
            Target::Setting(item) => {
                self.preferences.reveal.set(Some(item));
                self.open_settings();
            }
            Target::Command(a) if self.offers_command(a) => self.action(a),
            Target::Command(_) => self.ui.notice("This command is no longer available."),
            Target::History(version, found) => match crate::history::read(&version) {
                Ok(source) => {
                    if !self.room_for_draft(source.len()) {
                        return;
                    }
                    let id = self.next_id();
                    let mut doc = Document::untitled(id, version.label, &source, false);
                    doc.read_only = true;
                    doc.private = true;
                    self.documents.push(doc);
                    self.activate(self.documents.len() - 1);
                    self.reveal_search_result(line, found);
                }
                Err(e) => self.error("History unavailable", e),
            },
        }
    }
}
