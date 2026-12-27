use super::*;

pub(super) struct Parked {
    pub id: u64,
    folding: folding::View,
    styles: Buffer,
    rendered: Vec<u8>,
    syntax: Option<(u64, String, u64, Vec<u8>)>,
    pending_parse: bool,
}

// A path outside the project can include personal directories. Show
// just the nearest parent there. Keep the full path in the tab tooltip.
pub(super) fn pane_directory(doc: &Document, root: Option<&std::path::Path>) -> String {
    let Some(dir) = doc
        .path
        .as_deref()
        .filter(|_| !doc.private)
        .and_then(std::path::Path::parent)
    else {
        return String::new();
    };
    if let Some(path) = root.and_then(|root| dir.strip_prefix(root).ok()) {
        path.iter()
            .map(|part| part.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" / ")
    } else {
        dir.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

impl Editor {
    fn park(&mut self) -> Parked {
        // Retire the active line, bracket pair and Find marks before switching
        // views, even if the parser already finished. Review marks stay visible.
        if self.document().review.is_none()
            && let Some(styles) = self.syntax_styles()
        {
            self.update_rendered_styles(self.fold_styles(styles));
        }
        Parked {
            id: self.document().id,
            folding: std::mem::replace(&mut self.folding, folding::View::new()),
            styles: std::mem::replace(&mut self.styles, Buffer::new("", false)),
            rendered: std::mem::take(&mut self.rendered_styles),
            pending_parse: self.syntax_timer || self.syntax_worker || self.syntax_base.is_none(),
            syntax: self.syntax_base.take(),
        }
    }

    pub(super) fn bind_editor_styles(&self) {
        let mut entries = self.ui.colors.get().spaced_editor_styles(
            EDITOR_FONT,
            self.editor_size,
            self.preferences.spacing.get(),
        );
        entries.resize(syntax::RUN_STYLE_OFFSET as usize, entries[0]);
        entries.extend_from_within(..);
        self.ui.bind_styles(&self.styles, &entries);
        if let Some(other) = &self.parked_pane {
            other
                .styles
                .attach_styles(self.ui.editor_at(!self.ui.active_on_right()), &entries);
        }
    }

    // Use the existing worker. At most one extra bounded snapshot is needed
    // when a split opens before the inactive document's first parse.
    pub(super) fn highlight_other_pane(&mut self) {
        let Some(other) = &mut self.parked_pane else {
            return;
        };
        if self.syntax_worker || !other.pending_parse {
            return;
        }
        let Some(doc) = self.documents.iter().find(|doc| doc.id == other.id) else {
            return;
        };
        if !doc.can_highlight() {
            return;
        }
        self.syntax_worker = self.highlighter.send(syntax::Request {
            id: doc.id,
            language: doc.language().to_owned(),
            revision: doc.buffer.revision(),
            map_tab_width: None,
            text: doc.buffer.text(),
        });
    }

    pub(super) fn style_other_pane(
        &mut self,
        id: u64,
        language: String,
        revision: u64,
        styles: Vec<u8>,
        regions: Vec<FoldRegion>,
    ) {
        let Some(other) = self.parked_pane.as_mut().filter(|other| other.id == id) else {
            return;
        };
        let Some(doc) = self.documents.iter_mut().find(|doc| doc.id == id) else {
            return;
        };
        if doc.buffer.revision() != revision
            || doc.language() != language
            || doc.buffer.len() as usize != styles.len()
        {
            return;
        }
        other.pending_parse = false;
        // Keep review/conflict decorations until the active editor can
        // rebuild them. Never rebind either source or move its caret.
        if doc.review.is_none() {
            let rendered = other.folding.project_styles(&styles);
            if rendered != other.rendered {
                other
                    .styles
                    .set_text(std::str::from_utf8(&rendered).expect("ASCII styles"));
                other.rendered = rendered;
            }
            if let Some(display) = other.folding.refresh_open_regions(&mut doc.folds, regions) {
                self.ui.set_other_folds(display);
            }
            self.ui
                .editor_at(!self.ui.active_on_right())
                .clone()
                .redraw();
        }
        other.syntax = Some((id, language, revision, styles));
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(super) fn qa_split_brackets(&self) -> Result<(), String> {
        let other = self.parked_pane.as_ref().ok_or("No second document")?;
        if other.rendered.contains(&syntax::BRACKET) {
            return Err("Inactive pane retained the previous caret's bracket pair".into());
        }
        if self
            .rendered_styles
            .iter()
            .filter(|&&s| s == syntax::BRACKET)
            .count()
            != 2
        {
            return Err("Active pane did not show its bracket pair".into());
        }
        Ok(())
    }

    pub(super) fn qa_both_panes_styled(&self) -> bool {
        let colored = |styles: &[u8]| {
            styles
                .iter()
                .any(|&s| (syntax::NORMAL + 1..syntax::NORMAL + 8).contains(&s))
        };
        self.syntax_base
            .as_ref()
            .is_some_and(|(_, _, _, s)| colored(s))
            && self
                .parked_pane
                .as_ref()
                .is_some_and(|p| !p.pending_parse && colored(&p.rendered))
    }

    pub(super) fn toggle_split(&mut self) {
        if self.ui.split() {
            self.close_split();
            return;
        }
        if self.pages.contains_key(&self.document().id) {
            return;
        }
        self.ui.set_split(true);
        // Split must never surface a private draft by guessing a peer.
        // An explicit tab click can still pair two different documents.
        let target = if self.document().private {
            None
        } else {
            self.documents.iter().rposition(|doc| {
                doc.id != self.document().id && !doc.private && !self.pages.contains_key(&doc.id)
            })
        };
        if let Some(index) = target {
            self.open_other(index);
        } else {
            self.ui.bind_other_pane(Some(self.editor_buffer()));
            self.bind_editor_styles();
            self.set_linked_pane_state();
            self.sync_word_wrap();
        }
        self.pane_names();
        let _ = self.ui.editor.take_focus();
        self.schedule_checkpoint();
    }

    pub(super) fn open_other(&mut self, index: usize) {
        self.clear_multicursor();
        self.sync_folds();
        self.documents[self.active].cursor = self.cursor_position();
        let right = self.ui.active_on_right();
        self.ui.set_linked(false);
        self.parked_pane = Some(self.park());
        self.ui.focus_pane(!right);
        self.active = index;
        self.bind_active();
        self.focus_pane(right);
    }

    fn set_linked_pane_state(&mut self) {
        let mode = self.document().large.is_some();
        self.ui.set_line_number_width(if mode { 16 } else { 72 });
        self.ui
            .set_pane_read_only(mode || self.document().read_only);
        self.ui.set_folds(self.folding.display().clone());
    }

    pub(super) fn focus_pane(&mut self, right: bool) {
        if !self.ui.split() || self.ui.active_on_right() == right {
            return;
        }
        self.clear_multicursor();
        let cursor = self.cursor_position();
        self.documents[self.active].cursor = cursor;
        if let Some(parked) = self.parked_pane.take()
            && let Some(index) = self.tab_index(parked.id)
        {
            let previous = self.park();
            self.ui.focus_pane(right);
            self.active = index;
            self.sync_find_privacy();
            self.folding = parked.folding;
            self.styles = parked.styles;
            self.rendered_styles = parked.rendered;
            self.syntax_base = parked.syntax;
            self.parked_pane = Some(previous);
            self.reset_large_find();
            self.show_document_status();
            self.refresh_review();
            self.schedule_disk_check();
            self.ui
                .select_project_path(self.documents[self.active].path.as_deref());
            self.find.clear();
            if self.ui.find_open() {
                self.refresh_find(false);
            }
            self.refresh_tabs();
            self.update_status();
            self.schedule_highlight();
        } else {
            self.ui.focus_pane(right);
            self.pane_names();
        }
        self.last_position = None;
    }

    pub(super) fn rebind_parked(&mut self, index: usize) {
        let doc = &self.documents[index];
        let pane = self.parked_pane.as_mut().expect("parked document");
        pane.id = doc.id;
        pane.folding = folding::View::new();
        pane.styles.set_text("");
        pane.rendered.clear();
        pane.syntax = None;
        pane.pending_parse = true;
        self.ui.set_other_folds(pane.folding.display().clone());
        self.sync_word_wrap();
        self.ui.reload_other(&self.documents[index]);
        self.pane_names();
        self.highlight_other_pane();
    }

    pub(super) fn parked_position(&self) -> (i32, Option<std::ops::Range<i32>>, (i32, i32)) {
        let other = self.ui.editor_at(!self.ui.active_on_right());
        let pane = self.parked_pane.as_ref().expect("parked document");
        let doc = &self.documents[self.tab_index(pane.id).expect("open split")];
        (
            pane.folding.display().to_source(other.insert_position()),
            pane.folding.source_selection(&doc.buffer),
            (other.scroll_row(), other.scroll_col()),
        )
    }

    pub(super) fn close_split(&mut self) {
        self.sync_folds();
        // Read both live views before detaching either buffer. A linked split
        // has just one document and the pane we keep owns its viewport.
        self.documents[self.active].cursor = self.cursor_position();
        self.documents[self.active].viewport =
            Some((self.ui.editor.scroll_row(), self.ui.editor.scroll_col()));
        if let Some(other) = self.parked_pane.as_ref().and_then(|p| self.tab_index(p.id)) {
            let (cursor, _, viewport) = self.parked_position();
            self.documents[other].cursor = cursor;
            self.documents[other].viewport = Some(viewport);
        }
        self.ui.bind_buffer(None);
        self.ui.bind_other_pane(None);
        self.ui.set_split(false);
        self.ui.set_linked(true);
        self.parked_pane.take();
        self.bind_active();
        let _ = self.ui.editor.take_focus();
        self.schedule_checkpoint();
    }

    pub(super) fn pane_names(&mut self) {
        if !self.ui.split() || self.pages.contains_key(&self.document().id) {
            return;
        }
        let current = self.document();
        let parked = self
            .parked_pane
            .as_ref()
            .and_then(|pane| self.documents.iter().find(|doc| doc.id == pane.id))
            .unwrap_or(current);
        let label = |doc: &Document, cursor: Option<i32>| {
            let position = if let Some(page) = &doc.large {
                format!("Page {}", page.index + 1)
            } else if let Some(cursor) = cursor {
                let (row, col) = doc.buffer.line_and_column(cursor);
                format!("Ln {row}, Col {col}")
            } else {
                String::new()
            };
            let tab = self
                .tab_index(doc.id)
                .and_then(|index| self.ui.tab_info(index, doc.id));
            crate::ui::PaneInfo {
                id: doc.id,
                icon: tabs::document_icon(doc),
                name: tab.map_or_else(|| doc.name.clone(), |tab| tab.label.clone()),
                difference: tab.map_or(0, |tab| tab.difference),
                dirty: doc.dirty(),
                position,
                directory: pane_directory(doc, self.root.as_deref()),
                location: if doc.private {
                    crate::ui::PRIVATE_NOTICE.into()
                } else {
                    doc.path
                        .as_deref()
                        .map_or_else(|| doc.name.clone(), |path| path.display().to_string())
                },
            }
        };
        // Never walk back and forth through a shared buffer to compute
        // two line numbers. Linked views only show the focused position.
        let other = self.parked_pane.as_ref().map(|pane| {
            pane.folding.display().to_source(
                self.ui
                    .editor_at(!self.ui.active_on_right())
                    .insert_position(),
            )
        });
        self.ui.set_pane_names(
            label(current, Some(self.cursor_position())),
            label(parked, other),
        );
    }
}
