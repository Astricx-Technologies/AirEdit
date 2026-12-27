use super::*;
use std::ops::Range;

pub enum SmartInput {
    Newline,
    Tab(bool),
    Delimiter(char),
}

use crate::languages::Language;
use fltk::text::TextEditor;

fn language_for(name: &str) -> &'static Language {
    crate::languages::named(name).unwrap_or(&crate::languages::ALL[0])
}

// Weak so a closed private document is never kept alive by a widget callback.
#[derive(Clone)]
pub(crate) struct InputTarget {
    buffer: std::rc::Weak<Buffer>,
    language: &'static Language,
    allow_history: bool,
}

impl InputTarget {
    pub fn new(buffer: &std::rc::Rc<Buffer>, language: &str) -> Self {
        Self {
            buffer: std::rc::Rc::downgrade(buffer),
            language: language_for(language),
            allow_history: false,
        }
    }

    pub(crate) fn for_document(doc: &crate::document::Document) -> Self {
        Self {
            allow_history: !doc.private && doc.large.is_none(),
            ..Self::new(&doc.buffer, doc.language())
        }
    }

    // Validate the pane, not the last tab focused by the message loop. A
    // delayed menu click or a private split must not read a different buffer.
    pub(crate) fn capture_selection(&self, editor: &TextEditor, clips: &crate::clipboard::History) {
        if self.allow_history
            && let Some(buffer) = self.buffer.upgrade().filter(|b| b.attached_to(editor))
            && let Some(range) = buffer.selection()
        {
            clips.capture(range.len(), || buffer.range(range));
        }
    }

    #[cfg(indexed_binding)]
    pub(crate) fn paint_viewport(
        &self,
        editor: &TextEditor,
        decorate: impl FnOnce(usize, &str, &mut [u8]),
    ) {
        if let Some(buffer) = self.buffer.upgrade() {
            buffer.paint_viewport(editor, self.language, decorate);
        }
    }

    #[cfg(pixel_scroll)]
    pub(crate) fn palette_key(&self, editor: &mut TextEditor) -> bool {
        self.buffer
            .upgrade()
            .is_some_and(|buffer| buffer.palette_key(editor))
    }

    pub(crate) fn matches_revision(&self, editor: &TextEditor, revision: u64) -> bool {
        self.buffer
            .upgrade()
            .is_some_and(|b| b.revision() == revision && b.attached_to(editor))
    }

    // Process a single caret during the native key callback. Queueing just
    // Enter/Tab/pairs would let the next native printable key overtake them.
    pub fn apply(&self, editor: &mut TextEditor, input: &SmartInput) -> Result<bool, &'static str> {
        let Some(buffer) = self.buffer.upgrade().filter(|b| b.attached_to(editor)) else {
            return Ok(false);
        };
        let pos = editor.insert_position();
        let range = buffer.selection().unwrap_or(pos..pos);
        if let Some(edit) = input.edit(&buffer, self.language, &[range])? {
            if !edit.range.is_empty() || !edit.text.is_empty() {
                buffer.unselect();
                buffer.replace(edit.range, &edit.text);
                editor.set_changed();
            }
            let primary = &edit.selections[0];
            editor.set_insert_position(primary.end);
            if !primary.is_empty() {
                buffer.select(primary.clone());
            }
            editor.show_insert_position();
        }
        Ok(true)
    }
}

impl SmartInput {
    pub(crate) fn from_key((indent, pairing): (bool, bool)) -> Option<Self> {
        use fltk::{app, enums::Key};
        if app::compose_state() != 0
            || app::is_event_command()
            || app::is_event_ctrl()
            || app::is_event_alt()
        {
            return None;
        }
        match app::event_key() {
            Key::Tab => Some(Self::Tab(app::is_event_shift())),
            Key::Enter | Key::KPEnter if indent => Some(Self::Newline),
            _ if pairing && app::event_length() == 1 => app::event_text()
                .chars()
                .next()
                .filter(|c| "()[]{}'\"`".contains(*c))
                .map(Self::Delimiter),
            _ => None,
        }
    }

    fn edit(
        &self,
        buffer: &Buffer,
        language: &Language,
        ranges: &[Range<i32>],
    ) -> Result<Option<crate::indent::Edit>, &'static str> {
        let Some(first) = ranges.first() else {
            return Ok(None);
        };
        let mut start = first.start;
        let end = ranges.last().unwrap().end;
        if ranges.len() > 1 && end - start > 2 << 20 {
            return Err("This cursor group spans over 2 MiB. Select fewer lines.");
        }
        if matches!(self, Self::Delimiter(_)) && end - start > 2 << 20 {
            return Err("Pair brackets and quotes around up to 2 MiB at a time.");
        }
        if let Self::Tab(outdent) = *self
            && (outdent || ranges.iter().any(|r| !r.is_empty()))
        {
            return crate::indent::rows(buffer, ranges, outdent);
        }
        // One native replacement keeps all carets in the same undo step.
        let mut text = String::new();
        let mut selections = Vec::with_capacity(ranges.len());
        let mut prev = start;
        let mut changed = false;
        for (index, range) in ranges.iter().enumerate() {
            let (take, insert) = self.plan(language, buffer, range, (index != 0).then_some(prev));
            let from = range.start - take as i32;
            if index == 0 {
                start = from;
                prev = from;
            }
            if prev < from {
                text.push_str(&buffer.range(prev..from));
            }
            let pos = start + text.len() as i32 + insert.caret as i32;
            selections.push(pos..pos);
            changed |= !insert.text.is_empty();
            text.push_str(&insert.text);
            prev = range.end;
        }
        if buffer.len() as usize - (end - start) as usize + text.len()
            > crate::files::MAX_EDIT_BYTES as usize
        {
            return Err("The edit would exceed 128 MiB.");
        }
        // Stepping past existing closers moves carets without dirtying the file.
        if !changed {
            text.clear();
        }
        Ok(Some(crate::indent::Edit {
            range: if changed { start..end } else { start..start },
            text,
            selections,
        }))
    }

    fn plan(
        &self,
        language: &crate::languages::Language,
        buffer: &crate::buffer::Buffer,
        range: &Range<i32>,
        previous: Option<i32>,
    ) -> (usize, crate::languages::Insertion) {
        // Don't copy or scan a multi-megabyte minified line on every key.
        let limit = if !matches!(self, Self::Delimiter(_)) {
            8192
        } else {
            256
        };
        let before = buffer.range(range.start - limit..range.start);
        let mut parts = before.rsplit('\n');
        let left = parts.next().unwrap_or("");
        let complete = range.start as usize == left.len() || before.contains('\n');
        let insert = match *self {
            Self::Newline if !complete => crate::languages::Insertion::plain("\n"),
            Self::Newline => {
                let right = buffer.range(range.end..range.end + 256);
                language.newline(left, &right, parts.next().unwrap_or(""), buffer.indent())
            }
            Self::Tab(_) => {
                let first_on_line =
                    previous.is_none_or(|pos| pos < range.start - left.len() as i32);
                let (take, text) = buffer.indent().tab(left, complete && first_on_line);
                return (take, crate::languages::Insertion::plain(&text));
            }
            Self::Delimiter(c) => {
                let right = buffer.range(range.end..range.end + 256);
                language.delimiter(c, left, &buffer.range(range.clone()), &right)
            }
        };
        (0, insert)
    }
}

impl Editor {
    pub(super) fn toggle_editing_options(&mut self, action: Action) {
        let (name, enabled) = if action == Action::ToggleIndent {
            self.auto_indent = !self.auto_indent;
            ("Auto indentation", self.auto_indent)
        } else {
            self.pair_brackets = !self.pair_brackets;
            ("Bracket and quote pairing", self.pair_brackets)
        };
        self.ui
            .set_editing_options(self.auto_indent, self.pair_brackets);
        self.ui
            .notice(&format!("{name} {}", if enabled { "on" } else { "off" }));
        self.schedule_checkpoint();
    }

    pub(super) fn indent_target(&self) -> Option<(usize, Option<fltk::text::TextEditor>)> {
        let active = self.document();
        if let Some(page) = self.pages.get(&active.id) {
            let view = page.comparison.as_ref()?;
            let side = view.selected.get();
            let id = view.source().ids[side];
            let index = self.documents.iter().position(|d| {
                d.id == id && !d.read_only && d.large.is_none() && view.matches(side, &d.buffer)
            })?;
            return Some((index, Some(view.editor(side))));
        }
        (!active.read_only && active.large.is_none()).then_some((self.active, None))
    }

    pub(super) fn use_project_indent(&mut self) {
        if self.style_pending {
            self.ui
                .notice("AirEdit is already reading project settings.");
            return;
        }
        let Some((id, path, initial)) = self.indent_target().and_then(|(idx, _)| {
            let doc = &self.documents[idx];
            let path = doc.path.as_ref().filter(|_| !doc.private)?;
            Some((doc.id, path.clone(), doc.buffer.indent()))
        }) else {
            self.ui
                .notice("Choose a saved, editable file to use project indentation.");
            return;
        };
        self.style_pending = true;
        let sender = self.sender;
        std::thread::spawn(move || {
            let result = crate::project_style::project_indent(&path);
            sender.send(Message::ProjectIndentReady(Box::new(
                crate::project_style::IndentResult {
                    id,
                    path,
                    initial,
                    result,
                },
            )));
        });
    }

    pub(super) fn project_indent_ready(&mut self, result: crate::project_style::IndentResult) {
        self.style_pending = false;
        // Only a display preference is changing. Typing can continue while we
        // read the project, but a newer manual choice or pane switch must win.
        if !self.indent_target().is_some_and(|(idx, _)| {
            let doc = &self.documents[idx];
            doc.id == result.id
                && !doc.private
                && doc.path.as_ref() == Some(&result.path)
                && doc.buffer.indent() == result.initial
        }) {
            return;
        }
        match result.result {
            Ok(rules) => {
                self.apply_indent(result.id, rules, false);
                self.ui.notice(&format!(
                    "Project indentation · {} · Tab width {}",
                    rules.label(),
                    rules.tab_width
                ));
            }
            Err(error) => self.ui.notice(&error),
        }
    }

    pub(super) fn change_indent(&mut self, id: u64, indent: crate::indent::Indent) {
        self.apply_indent(id, indent, true);
    }

    fn apply_indent(&mut self, id: u64, indent: crate::indent::Indent, focus_editor: bool) {
        let Some((index, pane)) = self
            .indent_target()
            .filter(|(i, _)| self.documents[*i].id == id)
        else {
            self.ui
                .notice("The active document changed. Choose indentation again.");
            return;
        };
        let buffer = &self.documents[index].buffer;
        let mut focus = pane.clone().unwrap_or_else(|| self.ui.editor.clone());
        if buffer.indent() != indent {
            // Reflow may move FLTK's insertion point on every attached display.
            let mut views = Vec::new();
            let mut remember = |editor: &fltk::text::TextEditor| {
                views.push((
                    editor.clone(),
                    editor.insert_position(),
                    editor.scroll_row().max(1),
                    editor.scroll_col(),
                ));
            };
            if pane.is_none() {
                remember(&self.ui.editor);
                if self.ui.split() && self.parked_pane.is_none() {
                    remember(self.ui.editor_at(!self.ui.active_on_right()));
                }
            }
            for view in self
                .pages
                .values()
                .filter_map(|page| page.comparison.as_ref())
            {
                for side in 0..2 {
                    if view.matches(side, buffer) {
                        remember(&view.editor(side));
                    }
                }
            }
            if pane.is_none() {
                self.editor_buffer().set_indent(indent);
                self.ui.set_pane_indent(indent);
            }
            buffer.set_indent(indent);
            for (mut editor, pos, row, x) in views {
                editor.set_insert_position(pos);
                crate::motion::scroll_to(&mut editor, row, x);
                editor.redraw();
            }
            if pane.is_none() {
                self.refresh_minimap();
            }
            self.update_status();
            self.schedule_checkpoint();
        }
        if focus_editor {
            let _ = focus.take_focus();
        }
    }

    // Fold projections and multi-cursor sets have logical offsets owned by
    // the controller. Never reinterpret them in a newly focused document.
    pub(super) fn smart_input(&mut self, input: SmartInput) {
        let doc = self.document();
        if doc.read_only || doc.large.is_some() || self.pages.contains_key(&doc.id) {
            return;
        }
        let (ranges, primary) = crate::multicursor::ordered(self.cursor_ranges());
        let language = language_for(doc.language());
        // Decide Tab semantics for the entire selection, even if only one
        // cursor selects text. Shift+Tab targets lines at every cursor.
        let rows = match input {
            SmartInput::Tab(outdent) if outdent || ranges.iter().any(|r| !r.is_empty()) => {
                Some(outdent)
            }
            _ => None,
        };
        let mut size = doc.buffer.len() as usize;
        let plan = crate::multicursor::prepare(
            &ranges,
            |end, next| {
                self.separate_cursor_runs(end, next)
                    && (rows.is_none() || doc.buffer.line_start(next) > end)
            },
            |group| {
                let edit = if let Some(outdent) = rows {
                    crate::indent::rows(&doc.buffer, group, outdent)?
                } else {
                    input.edit(&doc.buffer, language, group)?
                };
                if let Some(ref e) = edit {
                    size = size - e.range.len() + e.text.len();
                    if size as u64 > crate::files::MAX_EDIT_BYTES {
                        return Err("The edit would exceed 128 MiB.");
                    }
                }
                Ok(edit)
            },
        );
        let plan = match plan {
            Ok(plan) => plan,
            Err(error) => {
                self.ui.notice(error);
                return;
            }
        };
        if !plan.runs.is_empty() {
            self.unselect();
            doc.buffer.replace_runs(&plan.runs, None);
        }
        if self.multi_state.count() != 0 {
            self.after_cursor_edit(plan.positions, primary);
        } else if let Some(primary) = plan.positions.into_iter().next() {
            self.move_cursor(primary.end);
            if !primary.is_empty() {
                self.select(primary);
            }
        }
    }

    pub(super) fn column_selection(&mut self, start: i32, end: i32) {
        // Drag coordinates refer to the displayed buffer. Walk it from the
        // anchor so a fold or cursor limit never selects unseen source rows.
        let buffer = self.editor_buffer();
        let start = buffer.align(start);
        let end = buffer.align(end);
        let mut line = buffer.line_range(start);
        let last = buffer.line_range(end);
        let anchor = buffer.grapheme_column(line.start..start);
        let head = buffer.grapheme_column(last.start..end);
        let columns = anchor.min(head)..anchor.max(head);
        let mut carets = Vec::new();
        loop {
            let view = buffer.grapheme_span(line.clone(), columns.clone());
            let source = self.source_position(view.start)..self.source_position(view.end);
            let caret = crate::multicursor::Caret::from(source);
            carets.push(if head < anchor {
                caret.reversed()
            } else {
                caret
            });
            if line.start == last.start {
                break;
            }
            if carets.len() == crate::multicursor::LIMIT {
                self.ui.notice("Showing the first 1,000 cursors.");
                break;
            }
            let next = if line.start < last.start {
                line.end + 1
            } else {
                line.start - 1
            };
            line = buffer.line_range(next);
        }
        self.present_carets(carets, None);
    }

    fn line_block(&self) -> Range<i32> {
        let buffer = &self.document().buffer;
        let position = self.cursor_position();
        let selection = self.selection().unwrap_or(position..position);
        let last = if selection.is_empty() {
            selection.end
        } else {
            selection.end - 1
        };
        buffer.line_range(selection.start).start..buffer.line_range(last).end
    }

    pub(super) fn toggle_comment(&mut self) {
        let doc = self.document();
        let Some(language) = crate::languages::named(doc.language()) else {
            self.ui
                .notice("Comments are unavailable for this language.");
            return;
        };
        let range = self.line_block();
        let source = doc.buffer.range(range.clone());
        match language.toggle_comment(&doc.name, &source) {
            Ok(text) if text != source => {
                self.clear_multicursor();
                self.replace_lines(range, &text, 0..text.len() as i32);
            }
            Ok(_) => {}
            Err(message) => self.ui.notice(message),
        }
    }

    pub(super) fn move_lines(&mut self, up: bool) {
        self.clear_multicursor();
        let block = self.line_block();
        let buffer = &self.document().buffer;
        let text = buffer.range(block.clone());
        let (range, moved, selection) = if up && block.start > 0 {
            let before = buffer.line_range(block.start - 1);
            let before_text = buffer.range(before.clone());
            (
                before.start..block.end,
                format!("{text}\n{before_text}"),
                0..text.len() as i32,
            )
        } else if !up && block.end < buffer.len() {
            let after = buffer.line_range(block.end + 1);
            let after_text = buffer.range(after.clone());
            let start = after_text.len() as i32 + 1;
            (
                block.start..after.end,
                format!("{after_text}\n{text}"),
                start..start + text.len() as i32,
            )
        } else {
            return;
        };
        self.replace_lines(range, &moved, selection);
    }

    fn replace_lines(&mut self, range: Range<i32>, text: &str, selection: Range<i32>) {
        let buffer = &self.document().buffer;
        if buffer.len() as usize - range.len() + text.len() > crate::files::MAX_EDIT_BYTES as usize
        {
            self.ui.notice("The edit would exceed 128 MiB.");
            return;
        }
        self.unselect();
        buffer.replace(range.clone(), text);
        self.select(range.start + selection.start..range.start + selection.end);
        self.move_cursor(range.start + selection.end);
    }

    pub(super) fn mark_brackets(&self, styles: &mut [u8]) {
        let position = self.cursor_position();
        let buffer = &self.document().buffer;
        let source = |offset: i32| buffer.range(offset..offset + 1).as_bytes().first().copied();
        let Some((start, bracket)) = [position - 1, position]
            .into_iter()
            .filter(|&offset| offset >= 0)
            .filter_map(|offset| source(offset).map(|ch| (offset, ch)))
            .find(|(offset, ch)| b"()[]{}".contains(ch) && !ignored(styles, *offset as usize))
        else {
            return;
        };
        let (peer, forward) = match bracket {
            b'(' => (b')', true),
            b'[' => (b']', true),
            b'{' => (b'}', true),
            b')' => (b'(', false),
            b']' => (b'[', false),
            _ => (b'{', false),
        };
        let (from, to) = if forward {
            (start + 1, (start + 65_536).min(buffer.len()))
        } else {
            ((start - 65_536).max(0), start)
        };
        let text = buffer.range(from..to);
        let from = buffer.align(from);
        let bytes = text.bytes().enumerate();
        let found = if forward {
            find_pair(bytes, from, bracket, peer, styles)
        } else {
            find_pair(bytes.rev(), from, bracket, peer, styles)
        };
        if let Some(found) = found
            && (start as usize) < styles.len()
        {
            styles[start as usize] = syntax::BRACKET;
            styles[found] = syntax::BRACKET;
        }
    }
}

fn ignored(styles: &[u8], offset: usize) -> bool {
    styles
        .get(offset)
        .is_none_or(|style| matches!(style, b'C' | b'D' | b'K' | b'L'))
}

fn find_pair(
    bytes: impl Iterator<Item = (usize, u8)>,
    offset: i32,
    starting: u8,
    closing: u8,
    styles: &[u8],
) -> Option<usize> {
    let mut depth = 1;
    for (index, ch) in bytes {
        let index = offset as usize + index;
        if ch == starting && !ignored(styles, index) {
            depth += 1;
        }
        if ch == closing && !ignored(styles, index) {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}
