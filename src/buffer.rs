mod graphemes;
pub(crate) use graphemes::cluster_edge;
use graphemes::cluster_range;
mod groups;
pub(crate) use groups::{BulkLines, MAX_RUNS, SKIP_GAP};
mod lines;
mod read;
mod saving;
mod word;
use fltk::{
    prelude::{DisplayExt, WidgetExt},
    text::{StyleTableEntryExt, TextEditor},
};
use fltk_sys::text::*;
use lines::Lines;
pub(crate) use saving::Snapshot;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    ffi::{CStr, CString, c_char, c_void},
    ops::Range,
    ptr::NonNull,
};

const LOCAL_CURSOR_BYTES: i32 = 4096;
const INDEXED_BYTES: i32 = 4 * 1024 * 1024;

#[cfg(pixel_scroll)]
unsafe extern "C" {
    fn airedit_local_insertion(editor: *mut Fl_Text_Editor);
    fn airedit_palette_key(editor: *mut Fl_Text_Editor) -> bool;
}

#[cfg(indexed_binding)]
unsafe extern "C" {
    fn airedit_count_lines(text: *const u8, length: i32) -> i32;
    fn airedit_wide_hit(editor: *mut Fl_Text_Editor, x: i32, y: i32, cursor: bool) -> i32;
    fn airedit_wide_pointer(editor: *mut Fl_Text_Editor, pos: i32, drag: bool) -> bool;
    fn airedit_paint_wide(editor: *mut Fl_Text_Editor);
    fn airedit_visible_rows(editor: *mut Fl_Text_Editor, first: *mut i32, last: *mut i32) -> bool;
    fn airedit_visible_bounds(editor: *mut Fl_Text_Editor, first: *mut i32, end: *mut i32) -> bool;
    fn airedit_paint_visible(
        editor: *mut Fl_Text_Editor,
        first: i32,
        colors: *const u8,
        length: i32,
    ) -> bool;
    fn airedit_shade_line(editor: *mut Fl_Text_Editor, line: i32, paper: u32);
    fn airedit_display_only(editor: *mut Fl_Text_Editor, locked: bool);
    fn airedit_bind_indexed(editor: *mut Fl_Text_Editor, next: *mut Fl_Text_Buffer, breaks: i32);
}

pub(crate) fn line_breaks(text: &[u8]) -> usize {
    #[cfg(indexed_binding)]
    if text.len() >= 64 * 1024
        && let Ok(len) = i32::try_from(text.len())
    {
        // SAFETY: the native call only reads this slice for the duration of the call.
        return unsafe { airedit_count_lines(text.as_ptr(), len) } as usize;
    }
    memchr::memchr_iter(b'\n', text).count()
}

/// Rewind a column by the bytes between two aligned positions on the
/// same line. A newline needs a new column calculation on the prior line.
fn previous_column(column: usize, bytes: &[u8]) -> Option<usize> {
    if memchr::memchr(b'\n', bytes).is_some() {
        return None;
    }
    column
        .checked_sub(std::str::from_utf8(bytes).ok()?.chars().count())
        .filter(|c| *c > 0)
}

struct EditState {
    native: NonNull<Fl_Text_Buffer>,
    bookmarks: RefCell<Vec<i32>>,
    record_text: Cell<bool>,
    groups: Option<RefCell<groups::Journal>>,
    saving: RefCell<Vec<std::rc::Weak<RefCell<saving::Tail>>>>,
    reflow: Cell<bool>,
    revision: Cell<u64>,
    // Exact newline count for large native views. None means the normal
    // toolkit setter must count again. Do not scan large pastes while typing.
    newlines: Cell<Option<i32>>,
    line_anchor: Cell<(i32, i32)>,
    line_index: RefCell<lines::Index>,
    cursor_anchor: Cell<(i32, i32, usize)>,
    changes: RefCell<Option<Vec<Change>>>,
    spans: RefCell<std::collections::VecDeque<(i32, i32, i32)>>,
}

pub(crate) struct ReplayAnchor {
    revision: u64,
    caret: i32,
    breaks: i32,
}

pub struct Change {
    pub start: i32,
    pub deleted: i32,
    pub inserted: i32,
    pub text: String,
}

/// Owns an FLTK gap buffer and the context used by its edit callback.
/// The editor borrows the buffer until it is rebound or detached.
pub struct Buffer {
    native: NonNull<Fl_Text_Buffer>,
    state: Box<EditState>,
    indent: Cell<crate::indent::Indent>,
    picked: Cell<Option<(u64, i32, i32)>>,
}

impl Buffer {
    pub fn new<'a>(text: impl Into<Cow<'a, str>>, undo: bool) -> Self {
        Self::with_indent(text, undo, Default::default())
    }

    pub fn with_indent<'a>(
        text: impl Into<Cow<'a, str>>,
        undo: bool,
        indent: crate::indent::Indent,
    ) -> Self {
        Self::create(undo, indent, |buffer| buffer.set_text(text))
    }

    pub(crate) fn from_file(text: crate::files::Text, indent: crate::indent::Indent) -> Self {
        Self::create(true, indent, |buffer| {
            match text {
                crate::files::Text::Plain(text) => buffer.set_text(text),
                #[cfg(indexed_binding)]
                crate::files::Text::Prepared(data) => {
                    // SAFETY: create supplies a fresh, empty widget buffer,
                    // before enabling undo or registering any callbacks.
                    match unsafe { data.install(buffer.native) } {
                        Ok(breaks) => buffer.state.newlines.set(Some(breaks)),
                        Err(text) => buffer.set_text(text.as_str()),
                    }
                }
            }
        })
    }

    fn create(undo: bool, indent: crate::indent::Indent, initialize: impl FnOnce(&Self)) -> Self {
        let native = NonNull::new(unsafe { Fl_Text_Buffer_new() }).expect("allocate text buffer");
        let buffer = Self {
            native,
            indent: Cell::new(indent),
            picked: Cell::default(),
            state: Box::new(EditState {
                reflow: Cell::default(),
                native,
                bookmarks: RefCell::default(),
                record_text: Cell::default(),
                groups: undo.then(RefCell::default),
                saving: RefCell::default(),
                revision: Cell::default(),
                newlines: Cell::default(),
                line_anchor: Cell::default(),
                line_index: RefCell::default(),
                cursor_anchor: Cell::new((0, 1, 1)),
                changes: RefCell::default(),
                spans: RefCell::default(),
            }),
        };
        unsafe {
            Fl_Text_Buffer_canUndo(native.as_ptr(), 0);
            Fl_Text_Buffer_set_tab_distance(native.as_ptr(), indent.tab_width as i32);
        }
        initialize(&buffer);
        unsafe {
            Fl_Text_Buffer_canUndo(native.as_ptr(), undo.into());
            Fl_Text_Buffer_add_modify_callback(
                native.as_ptr(),
                Some(changed),
                buffer.state_pointer(),
            );
        }
        buffer
    }

    pub fn indent(&self) -> crate::indent::Indent {
        self.indent.get()
    }

    pub fn set_indent(&self, indent: crate::indent::Indent) {
        if self.indent.replace(indent).tab_width != indent.tab_width {
            // FLTK reports a full delete+insert when only layout changes.
            self.state.reflow.set(true);
            unsafe {
                Fl_Text_Buffer_set_tab_distance(self.native.as_ptr(), indent.tab_width as i32)
            };
            self.state.reflow.set(false);
        }
    }

    fn state_pointer(&self) -> *mut c_void {
        (&raw const *self.state).cast_mut().cast()
    }

    #[cfg(all(indexed_binding, feature = "desktop-qa"))]
    pub(crate) fn qa_import(&self, source: *const u8) -> bool {
        // Address comparison only. The reader pointer is never dereferenced.
        self.len() > 0
            && self.revision() == 0
            && self.state.newlines.get().is_some()
            && unsafe { Fl_Text_Buffer_address(self.native.as_ptr(), 0).cast::<u8>() == source }
    }

    pub fn revision(&self) -> u64 {
        self.state.revision.get()
    }

    // The logical document is still open, but the fresh gap buffer has no
    // edit journal. Every consumer must invalidate its pre-reload snapshot.
    pub(crate) fn resume_after_reload(&mut self, previous: u64) {
        debug_assert_eq!(self.revision(), 0);
        self.state.revision.set(previous.wrapping_add(1));
    }

    /// Replay the existing byte journal without storing another copy of edits.
    /// If a burst outruns the journal, only a fresh snapshot is safe.
    pub(crate) fn visit_edits(&self, previous: u64, mut visit: impl FnMut(i32, i32, i32)) -> bool {
        let count = self.revision().wrapping_sub(previous);
        let spans = self.state.spans.borrow();
        if count > spans.len() as u64 {
            return false;
        }
        for &(start, deleted, inserted) in spans.iter().skip(spans.len() - count as usize) {
            visit(start, deleted, inserted);
        }
        true
    }

    pub fn inserted_byte(&self, previous: u64, at: i32) -> bool {
        self.revision() == previous.wrapping_add(1)
            && self.state.spans.borrow().back() == Some(&(at, 0, 1))
            && matches!(
                unsafe { Fl_Text_Buffer_byte_at(self.native.as_ptr(), at) },
                b' '..=b'~'
            )
    }

    pub(crate) fn repaint_insertion(&self, editor: &mut TextEditor, previous: u64, start: i32) {
        use fltk::enums::Damage;
        if editor.insert_position() != start + 1
            || !self.inserted_byte(previous, start)
            || editor.damage_type() != (Damage::All | Damage::Scroll)
        {
            return;
        }
        Self::repaint_line(editor, self.line_range(start + 1));
    }

    pub(crate) fn replay_anchor(&self, editor: &TextEditor) -> Option<ReplayAnchor> {
        let breaks = self.state.newlines.get()?;
        if self.len() < INDEXED_BYTES
            || editor.damage()
            || self.selection().is_some()
            || !self.attached_to(editor)
        {
            return None;
        }
        Some(ReplayAnchor {
            revision: self.revision(),
            caret: editor.insert_position(),
            breaks,
        })
    }

    // Reuse the typing path only for a single edit on the original caret
    // line. A grouped replay, changed line count or a distant caret needs
    // the toolkit's full repaint. Never drop pre-existing damage.
    pub(crate) fn repaint_replay(&self, editor: &mut TextEditor, before: ReplayAnchor) {
        use fltk::enums::Damage;
        if self.revision() != before.revision.wrapping_add(1)
            || self.state.newlines.get() != Some(before.breaks)
            || editor.damage_type() != (Damage::All | Damage::Scroll)
            || !self.attached_to(editor)
        {
            return;
        }
        let Some(&(start, deleted, inserted)) = self.state.spans.borrow().back() else {
            return;
        };
        let end = start + inserted;
        if !(start..=start + deleted).contains(&before.caret)
            || editor.insert_position() != end
            || inserted.max(deleted) > LOCAL_CURSOR_BYTES
        {
            return;
        }
        // Do not scan a whole minified document to optimize a short edit.
        let lines = Lines::new(&self.native);
        if (start > LOCAL_CURSOR_BYTES
            && lines.breaks(self.align(start - LOCAL_CURSOR_BYTES), start) == 0)
            || (self.len() - end > LOCAL_CURSOR_BYTES
                && lines.breaks(end, self.align(end + LOCAL_CURSOR_BYTES)) == 0)
        {
            return;
        }
        let line = self.line_range(start);
        // No LF inserted plus unchanged hard line count also rules out
        // deleted line breaks. An empty line needs the usual erase pass.
        if !line.is_empty() && end <= line.end {
            Self::repaint_line(editor, line);
        }
    }

    fn repaint_line(editor: &mut TextEditor, line: Range<i32>) {
        use fltk::enums::Damage;
        editor.clear_damage();
        editor.set_damage_type(Damage::Child);
        editor.redisplay_range(line.start, line.end);
        #[cfg(pixel_scroll)]
        // SAFETY: this live editor belongs to the toolkit thread. The
        // viewport discards its one-shot hint if any scroll is required.
        unsafe {
            airedit_local_insertion(editor.as_widget_ptr().cast());
        }
    }

    #[cfg(pixel_scroll)]
    pub(crate) fn palette_key(&self, editor: &mut TextEditor) -> bool {
        if !self.attached_to(editor) || self.selection().is_some() {
            return false;
        }
        let revision = self.revision();
        let pos = editor.insert_position();
        // SAFETY: called only from this widget's last pre-dispatch hook.
        // FLTK's base key handler does not invoke that hook recursively.
        let handled = unsafe { airedit_palette_key(editor.as_widget_ptr().cast()) };
        if handled && self.attached_to(editor) {
            self.repaint_insertion(editor, revision, pos);
        }
        handled
    }

    /// Keep the last parse aligned while its replacement is in flight. The
    /// edit journal stores byte counts only, including for private documents.
    /// On failure the caller must discard the provisional colors.
    pub fn rebase_styles(&self, previous: u64, styles: &mut Vec<u8>) -> bool {
        let count = self.revision().wrapping_sub(previous);
        let spans = self.state.spans.borrow();
        if count > spans.len() as u64 {
            return false;
        }
        for &(start, deleted, inserted) in spans.iter().skip(spans.len() - count as usize) {
            if !shift_styles(styles, start as usize, deleted as usize, inserted as usize) {
                return false;
            }
        }
        styles.len() == self.len() as usize
    }

    /// Replay only byte lengths into the parallel style buffer while the view
    /// waits for a worker. Each view bounds its own style allocation.
    pub fn align_styles(&self, previous: u64, styles: &Buffer, max_bytes: usize) {
        let count = self.revision().wrapping_sub(previous) as usize;
        if count == 0 || styles.len() == 0 {
            return;
        }
        let spans = self.state.spans.borrow();
        if count > spans.len() || self.len() as usize > max_bytes {
            styles.set_text("");
            return;
        }
        for &(start, deleted, inserted) in spans.iter().skip(spans.len() - count) {
            if start + deleted > styles.len()
                || inserted as usize > max_bytes
                || (styles.len() - deleted) as usize + inserted as usize > max_bytes
            {
                styles.set_text("");
                return;
            }
            styles.replace(start..start + deleted, &"A".repeat(inserted as usize));
        }
    }

    pub fn track_changes(&self, record_text: Option<bool>) {
        self.state.record_text.set(record_text.unwrap_or(false));
        self.state.changes.replace(record_text.map(|_| Vec::new()));
    }

    pub fn take_changes(&self) -> Vec<Change> {
        self.state
            .changes
            .borrow_mut()
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    pub fn len(&self) -> i32 {
        unsafe { Fl_Text_Buffer_length(self.native.as_ptr()) }
    }

    pub fn align(&self, offset: i32) -> i32 {
        unsafe { Fl_Text_Buffer_utf8_align(self.native.as_ptr(), offset.clamp(0, self.len())) }
    }

    pub fn next_character(&self, position: i32) -> i32 {
        (position + 1..=self.len().min(position + 4))
            .find(|&offset| self.align(offset) > position)
            .unwrap_or(position)
    }

    pub fn delete_range(&self, position: i32, backwards: bool) -> Range<i32> {
        cluster_range(self.native, position, backwards)
    }

    /// FLTK handles ordinary keys, selection replacement and IME composition.
    /// Its default character bindings would split a joined emoji or conjunct.
    pub fn handle_cluster_key(editor: &mut TextEditor, readonly: bool) -> bool {
        use fltk::{app, enums::Key};
        let key = app::event_key();
        if !matches!(key, Key::Left | Key::Right | Key::BackSpace | Key::Delete)
            || (app::is_event_shift() && !matches!(key, Key::Left | Key::Right))
            || app::is_event_alt()
            || app::is_event_ctrl()
            || app::is_event_command()
            || app::compose_state() != 0
        {
            return false;
        }
        Self::cluster_action(editor, key, app::is_event_shift(), readonly)
    }

    pub(crate) fn cluster_action(
        editor: &mut TextEditor,
        key: fltk::enums::Key,
        extending: bool,
        readonly: bool,
    ) -> bool {
        use fltk::enums::Key;
        if readonly && matches!(key, Key::BackSpace | Key::Delete) {
            return true;
        }
        let Some(native) =
            NonNull::new(unsafe { Fl_Text_Editor_get_buffer(editor.as_widget_ptr().cast()) })
        else {
            return false;
        };
        let selected = unsafe { Fl_Text_Buffer_selected(native.as_ptr()) } != 0;
        let backwards = matches!(key, Key::Left | Key::BackSpace);
        if selected && !extending {
            if !matches!(key, Key::Left | Key::Right) {
                return false;
            }
            // Collapse at the requested edge regardless of which end is
            // active. FLTK would move a single code point from that end.
            // A selection from a mouse or a search can end inside a cluster.
            let ptr = native.as_ptr();
            let (mut start, mut end) = (0, 0);
            unsafe { Fl_Text_Buffer_selection_position(ptr, &mut start, &mut end) };
            let target = if backwards {
                cluster_range(native, start, false).start
            } else {
                cluster_range(native, end, true).end
            };
            unsafe { Fl_Text_Buffer_unselect(ptr) };
            editor.set_insert_position(target);
            editor.show_insert_position();
            return true;
        }
        let position = editor.insert_position();
        let range = cluster_range(native, position, backwards);
        // Never fall back to a scalar deletion at an edge or on a failed read.
        if range.is_empty() {
            return true;
        }
        if extending {
            // Use the opposite end as the anchor even when reversing direction.
            // Handle ASCII steps too so the toolkit's own previous selection
            // anchor cannot override ours at a mixed-script boundary.
            let ptr = native.as_ptr();
            let target = if backwards { range.start } else { range.end };
            let anchor = if selected {
                let (mut start, mut end) = (0, 0);
                unsafe { Fl_Text_Buffer_selection_position(ptr, &mut start, &mut end) };
                if position == start { end } else { start }
            } else if backwards {
                range.end
            } else {
                range.start
            };
            unsafe {
                if target == anchor {
                    Fl_Text_Buffer_unselect(ptr);
                } else {
                    Fl_Text_Buffer_select(ptr, anchor.min(target), anchor.max(target));
                }
            }
            editor.set_insert_position(target);
            editor.show_insert_position();
            return true;
        }
        if range.len() == 1 {
            return false;
        }
        if matches!(key, Key::Delete | Key::BackSpace) {
            unsafe { Fl_Text_Buffer_remove(native.as_ptr(), range.start, range.end) };
            editor.set_insert_position(range.start);
            editor.set_changed();
        } else {
            editor.set_insert_position(if backwards { range.start } else { range.end });
        }
        editor.show_insert_position();
        true
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn commit_input(editor: &mut TextEditor, text: &str) {
        let Some(ptr) =
            NonNull::new(unsafe { Fl_Text_Editor_get_buffer(editor.as_widget_ptr().cast()) })
        else {
            return;
        };
        let Ok(bytes) = CString::new(text) else {
            return;
        };
        // Borrow the editor's existing gap buffer for this event only. One
        // replacement preserves the previous selection as an undo unit.
        let (mut start, mut end) = (0, 0);
        unsafe {
            if Fl_Text_Buffer_selection_position(ptr.as_ptr(), &mut start, &mut end) == 0 {
                start = editor.insert_position();
                end = start;
            }
            Fl_Text_Buffer_unselect(ptr.as_ptr());
            Fl_Text_Buffer_replace(ptr.as_ptr(), start, end, bytes.as_ptr());
        }
        editor.set_insert_position(start + text.len() as i32);
        editor.set_changed();
        editor.show_insert_position();
    }

    pub fn word_at(&self, position: i32) -> Range<i32> {
        let position = self.align(position);
        unsafe {
            Fl_Text_Buffer_word_start(self.native.as_ptr(), position)
                ..Fl_Text_Buffer_word_end(self.native.as_ptr(), position)
        }
    }

    pub fn set_text<'a>(&self, text: impl Into<Cow<'a, str>>) {
        // FLTK copies into its own gap buffer. Reuse the reader's allocation
        // for the temporary C string when the caller is done with the text.
        let c_text = match text.into() {
            Cow::Owned(s) => CString::new(s.into_bytes()),
            Cow::Borrowed(s) => CString::new(s),
        };
        if let Ok(text) = c_text {
            unsafe { Fl_Text_Buffer_set_text(self.native.as_ptr(), text.as_ptr()) };
            if self.state.groups.is_some() && text.as_bytes().len() >= INDEXED_BYTES as usize {
                self.state
                    .newlines
                    .set(Some(line_breaks(text.as_bytes()) as i32));
            }
            if let Some(groups) = &self.state.groups {
                groups.take();
            }
        }
    }

    pub fn range(&self, range: Range<i32>) -> String {
        let start = self.align(range.start);
        let end = self.align(range.end);
        if start >= end {
            return String::new();
        }
        let memory = unsafe { Fl_Text_Buffer_text_range(self.native.as_ptr(), start, end) };
        copy_owned_text(memory)
    }

    pub fn replace(&self, range: Range<i32>, text: &str) {
        if let Ok(text) = CString::new(text) {
            self.replace_cstr(range, &text);
        }
    }

    /// Bulk Find prepares the C string off the UI thread, reusing its allocation.
    pub(crate) fn replace_cstr(&self, range: Range<i32>, text: &CStr) {
        unsafe {
            Fl_Text_Buffer_replace(
                self.native.as_ptr(),
                self.align(range.start),
                self.align(range.end),
                text.as_ptr(),
            )
        };
    }

    pub fn selection(&self) -> Option<Range<i32>> {
        Self::selected_range(self.native)
    }

    pub(crate) fn attached_selection(editor: &TextEditor) -> Option<Range<i32>> {
        // Borrow the attached buffer only for this event. Only the offsets
        // cross the message queue, never the native pointer.
        let ptr =
            NonNull::new(unsafe { Fl_Text_Editor_get_buffer(editor.as_widget_ptr().cast()) })?;
        Self::selected_range(ptr)
    }

    fn selected_range(ptr: NonNull<Fl_Text_Buffer>) -> Option<Range<i32>> {
        let (mut start, mut end) = (0, 0);
        let found =
            unsafe { Fl_Text_Buffer_selection_position(ptr.as_ptr(), &mut start, &mut end) };
        (found != 0).then_some(start..end)
    }

    pub fn select(&self, range: Range<i32>) {
        unsafe {
            Fl_Text_Buffer_select(
                self.native.as_ptr(),
                self.align(range.start),
                self.align(range.end),
            )
        };
    }

    pub fn unselect(&self) {
        unsafe { Fl_Text_Buffer_unselect(self.native.as_ptr()) };
    }

    pub fn bookmarks(&self) -> Vec<i32> {
        self.state.bookmarks.borrow().clone()
    }

    pub fn set_bookmarks(&self, mut lines: Vec<i32>) {
        lines.retain(|line| *line > 0);
        lines.truncate(128);
        lines.sort_unstable();
        lines.dedup();
        self.state.bookmarks.replace(lines);
    }

    pub fn start_of_line(&self, index: i32) -> i32 {
        Lines::new(&self.native).at_index(&mut self.state.line_index.borrow_mut(), index)
    }

    pub fn position_at(&self, line: i32, column: usize) -> i32 {
        let start = self.start_of_line(line.saturating_sub(1));
        Lines::new(&self.native).at_column(start, column)
    }

    pub fn line_start(&self, position: i32) -> i32 {
        Lines::new(&self.native).start(position)
    }

    pub fn line_range(&self, position: i32) -> Range<i32> {
        let lines = Lines::new(&self.native);
        lines.start(position)..lines.end(position)
    }

    pub fn line_and_column(&self, position: i32) -> (i32, usize) {
        let position = self.align(position);
        let (previous, row, column) = self.state.cursor_anchor.get();
        // Count only the new UTF-8 characters on a run of adjacent edits. This also
        // avoids allocating a copy of a multi-megabyte line on every keystroke.
        if position == previous {
            return (row, column);
        }
        if position < previous
            && previous - position <= LOCAL_CURSOR_BYTES
            && let Some(column) = previous_column(column, self.range(position..previous).as_bytes())
        {
            self.state.cursor_anchor.set((position, row, column));
            return (row, column);
        }
        if position > previous && position - previous <= LOCAL_CURSOR_BYTES {
            let added = self.range(previous..position);
            let breaks = memchr::memchr_iter(b'\n', added.as_bytes()).count() as i32;
            let column = if let Some((_, last)) = added.rsplit_once('\n') {
                self.state
                    .line_anchor
                    .set((position - last.len() as i32, row + breaks - 1));
                last.chars().count() + 1
            } else {
                column + added.chars().count()
            };
            self.state
                .cursor_anchor
                .set((position, row + breaks, column));
            return (row + breaks, column);
        }
        let lines = Lines::new(&self.native);
        let start = lines.start(position);
        let next_line = lines.row(
            &mut self.state.line_index.borrow_mut(),
            self.state.line_anchor.get(),
            start,
        );
        self.state.line_anchor.set((start, next_line));
        let column = lines.column(start, position);
        self.state
            .cursor_anchor
            .set((position, next_line + 1, column));
        (next_line + 1, column)
    }

    fn native_undo(&self, redo: bool) -> Option<i32> {
        let mut position = 0;
        let result = unsafe {
            if redo {
                Fl_Text_Buffer_redo(self.native.as_ptr(), &mut position)
            } else {
                Fl_Text_Buffer_undo(self.native.as_ptr(), &mut position)
            }
        };
        if result == 0 {
            return None;
        }
        // The C shim in fltk-sys 1.5.23 ignores the cursor pointer on
        // undo. The synchronous modify callback records the same byte
        // position as FLTK's cursor hint, including replacement edits.
        Some(
            self.state
                .spans
                .borrow()
                .back()
                .map_or(position, |&(at, _, inserted)| at + inserted),
        )
    }

    // Identity only. The underlying pointer is never dereferenced or owned.
    pub fn attachment(editor: &TextEditor) -> usize {
        unsafe { Fl_Text_Editor_get_buffer(editor.as_widget_ptr().cast()) as usize }
    }

    pub fn attached_to(&self, editor: &TextEditor) -> bool {
        Self::attachment(editor) == self.native.as_ptr() as usize
    }

    // Only a complete snapshot of the same revision can seed the next
    // binding, including after a bulk edit invalidates the incremental count.
    pub(crate) fn remember_newlines(&self, revision: u64, bytes: usize, count: usize) {
        if bytes >= INDEXED_BYTES as usize
            && self.revision() == revision
            && self.len() as usize == bytes
            && count <= bytes
        {
            self.state.newlines.set(Some(count as i32));
        }
    }

    /// Bind a temporary read-only display without transferring ownership
    /// to the toolkit. Detach before the last owner of the buffer goes away.
    pub(crate) fn attach_display(display: &fltk::text::TextDisplay, buffer: Option<&Self>) {
        let data = buffer.map_or(std::ptr::null_mut(), |b| b.native.as_ptr());
        // SAFETY: both objects belong to the UI thread, as for attach below.
        unsafe { Fl_Text_Display_set_buffer(display.as_widget_ptr().cast(), data) };
    }

    pub(crate) fn display_only(editor: &mut TextEditor, locked: bool) {
        #[cfg(indexed_binding)]
        // SAFETY: the caller owns a live toolkit widget on the UI thread.
        // This updates only the widget's public output flag.
        unsafe {
            airedit_display_only(editor.as_widget_ptr().cast(), locked);
        }
        #[cfg(not(indexed_binding))]
        if locked {
            editor.deactivate();
        } else {
            editor.activate();
        }
    }

    pub fn attach(editor: &TextEditor, buffer: Option<&Buffer>) {
        let data = buffer.map_or(std::ptr::null_mut(), |buffer| buffer.native.as_ptr());
        let native = editor.as_widget_ptr().cast();
        unsafe {
            let old = Fl_Text_Editor_get_buffer(native);
            if old != data {
                crate::motion::reset_viewport(editor);
                #[cfg(target_os = "macos")]
                crate::ui::composition::cancel(editor);
                #[cfg(feature = "desktop-qa")]
                let started = std::time::Instant::now();
                // Both buffers are borrowed on FLTK's event thread. This is
                // the same widget/buffer pair used by the normal C setter.
                #[cfg(indexed_binding)]
                {
                    let breaks = buffer.and_then(|b| b.state.newlines.get());
                    if breaks.is_some()
                        || (!old.is_null() && Fl_Text_Buffer_length(old) >= INDEXED_BYTES)
                    {
                        airedit_bind_indexed(native, data, breaks.unwrap_or(-1));
                    } else {
                        Fl_Text_Editor_set_buffer(native, data);
                    }
                }
                #[cfg(not(indexed_binding))]
                Fl_Text_Editor_set_buffer(native, data);
                #[cfg(feature = "desktop-qa")]
                if started.elapsed().as_millis() >= 1 {
                    eprintln!(
                        "Native buffer {} {:.3} ms",
                        if data.is_null() { "detach" } else { "bind" },
                        started.elapsed().as_secs_f64() * 1e3
                    );
                }
            }
        }
    }

    /// Only called on the UI thread while drawing the attached editor.
    #[cfg(indexed_binding)]
    pub(crate) fn paint_viewport(
        &self,
        editor: &TextEditor,
        language: &crate::languages::Language,
        decorate: impl FnOnce(usize, &str, &mut [u8]),
    ) {
        if self.len() <= crate::syntax::MAX_STYLED_BYTES as i32
            || (language.name == "Plain Text" && self.picked.get().is_none())
            || !self.attached_to(editor)
        {
            return;
        }
        let raw = editor.as_widget_ptr().cast();
        let (mut first, mut end) = (0, 0);
        // SAFETY: The editor and both out parameters live for this call.
        if !unsafe { airedit_visible_bounds(raw, &mut first, &mut end) } {
            return;
        }
        // Short lookback for multi-line comments. No full-file scans or retained text.
        let from = self.align((first - crate::syntax::viewport::LOOKBACK as i32).max(0));
        // Include context at both edges to preserve whole-word boundaries
        // when a match straddles a soft wrap just outside the viewport.
        let through = if self.picked.get().is_some() {
            self.align((end + word::MAX_WORD + 4).min(self.len()))
        } else {
            end
        };
        let text = self.range(from..through);
        let skip = (first - from) as usize;
        if text.len() != (through - from) as usize || !text.is_char_boundary(skip) {
            return;
        }
        let mut bytes = crate::syntax::viewport::colors(&text, language);
        self.mark_word_in(from, &text, &mut bytes);
        bytes.truncate((end - from) as usize);
        decorate(first as usize, &text[skip..bytes.len()], &mut bytes[skip..]);
        bytes.push(0);
        // SAFETY: Synchronous draw with exactly one style per visible byte.
        // Native code rechecks bounds and copies the styles before returning.
        unsafe {
            airedit_paint_visible(raw, first, bytes[skip..].as_ptr(), end - first);
        }
    }

    pub(crate) fn hit(editor: &TextEditor, x: i32, y: i32, kind: fltk::text::PositionType) -> i32 {
        Self::viewport_hit(editor, x, y, kind).unwrap_or_else(|| editor.xy_to_position(x, y, kind))
    }

    // Reading-position restoration can skip a probe when the accelerated
    // binding is unavailable. Avoid an unbounded native prefix search in
    // response to a settings change on an exceptionally wide line.
    pub(crate) fn viewport_hit(
        editor: &TextEditor,
        x: i32,
        y: i32,
        kind: fltk::text::PositionType,
    ) -> Option<i32> {
        #[cfg(indexed_binding)]
        if editor.scroll_col() != 0 {
            // SAFETY: queries the live native layout on the UI thread.
            let pos = unsafe {
                airedit_wide_hit(
                    editor.as_widget_ptr().cast(),
                    x,
                    y,
                    matches!(kind, fltk::text::PositionType::Cursor),
                )
            };
            if pos >= 0 {
                return Some(pos);
            }
        }
        (editor.scroll_col() < 4096).then(|| editor.xy_to_position(x, y, kind))
    }

    pub(crate) fn wide_pointer(editor: &mut TextEditor, event: fltk::enums::Event) -> Option<i32> {
        #[cfg(indexed_binding)]
        {
            use fltk::{app, enums::Event};
            if (event == Event::Drag
                || (event == Event::Push && app::event_mouse_button() == app::MouseButton::Left))
                && editor.scroll_col() != 0
            {
                let (x, y) = app::event_coords();
                let raw = editor.as_widget_ptr().cast();
                // SAFETY: only resolves a pointer inside this live text widget.
                // The native handler receives a checked byte offset in its buffer.
                unsafe {
                    let pos = airedit_wide_hit(raw, x, y, true);
                    if pos >= 0 && airedit_wide_pointer(raw, pos, event == Event::Drag) {
                        return Some(pos);
                    }
                }
            }
        }
        #[cfg(not(indexed_binding))]
        let _ = (editor, event);
        None
    }

    #[cfg(indexed_binding)]
    pub(crate) fn paint_wide(editor: &TextEditor) {
        // SAFETY: runs on an attached editor during its native draw pass.
        unsafe { airedit_paint_wide(editor.as_widget_ptr().cast()) };
    }

    #[cfg(indexed_binding)]
    pub(crate) fn shade_line(editor: &TextEditor, line: usize, paper: fltk::enums::Color) {
        // Called from the editor's draw callback with an active FLTK surface.
        unsafe { airedit_shade_line(editor.as_widget_ptr().cast(), line as i32, paper.bits()) };
    }

    fn visible_rows(editor: &TextEditor) -> (i32, i32) {
        #[cfg(indexed_binding)]
        {
            let (mut first, mut last) = (0, 0);
            // SAFETY: only reads layout offsets during the widget draw callback.
            if unsafe { airedit_visible_rows(editor.as_widget_ptr().cast(), &mut first, &mut last) }
            {
                return (first, last);
            }
        }
        // Ask about column zero even if it is far off the left edge.
        let x = editor.x() + editor.linenumber_width() + 3 - editor.scroll_col();
        let at = |y| editor.xy_to_position(x, y, fltk::text::PositionType::Cursor);
        (at(editor.y() + 1), at(editor.y() + editor.h() - 5))
    }

    pub fn visible_text(editor: &TextEditor) -> (i32, String) {
        let (start, end) = Self::visible_rows(editor);
        let native = unsafe { Fl_Text_Editor_get_buffer(editor.as_widget_ptr().cast()) };
        let Some(ptr) = NonNull::new(native) else {
            return (0, String::new());
        };
        let lines = Lines::new(&ptr);
        let from = lines.start(start);
        let to = lines.end(end.max(from)).min(from + 48 * 1024);
        unsafe {
            let to = Fl_Text_Buffer_utf8_align(native, to);
            (
                from,
                copy_owned_text(Fl_Text_Buffer_text_range(native, from, to)),
            )
        }
    }

    pub fn display_lines(editor: &TextEditor) -> (i32, Vec<Range<i32>>) {
        let (start, end) = Self::visible_rows(editor);
        let native = unsafe { Fl_Text_Editor_get_buffer(editor.as_widget_ptr().cast()) };
        let Some(ptr) = NonNull::new(native) else {
            return (1, Vec::new());
        };
        let length = unsafe { Fl_Text_Buffer_length(native) };
        let scan = Lines::new(&ptr);
        let mut start = scan.start(start);
        // FLTK tracks the absolute line incrementally, including wrapped rows.
        // Counting from byte zero here rescans the entire prefix on each frame.
        let first = editor.get_absolute_top_line_number().max(1);
        let mut lines = Vec::new();
        loop {
            let next = scan.end(start);
            lines.push(start..next);
            if next >= length || next >= end {
                break;
            }
            start = next + 1;
        }
        (first, lines)
    }

    pub fn attach_styles(&self, editor: &TextEditor, entries: &[StyleTableEntryExt]) {
        let mut colors: Vec<_> = entries.iter().map(|entry| entry.color.bits()).collect();
        let mut fonts: Vec<_> = entries.iter().map(|entry| entry.font.bits()).collect();
        let mut sizes: Vec<_> = entries.iter().map(|entry| entry.size).collect();
        let mut attrs: Vec<_> = entries.iter().map(|entry| entry.attr as u32).collect();
        let mut backgrounds: Vec<_> = entries.iter().map(|entry| entry.bgcolor.bits()).collect();
        unsafe {
            Fl_Text_Editor_set_highlight_data(
                editor.as_widget_ptr().cast(),
                self.native.as_ptr().cast(),
                colors.as_mut_ptr(),
                fonts.as_mut_ptr(),
                sizes.as_mut_ptr(),
                attrs.as_mut_ptr(),
                backgrounds.as_mut_ptr(),
                entries.len() as i32,
            );
        }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        unsafe {
            Fl_Text_Buffer_remove_modify_callback(
                self.native.as_ptr(),
                Some(changed),
                self.state_pointer(),
            );
            Fl_Text_Buffer_delete(self.native.as_ptr());
        }
    }
}

#[test]
fn column_retreat_counts_scalars_and_rejects_line_or_character_splits() {
    assert_eq!(previous_column(5, "a雪🙂é".as_bytes()), Some(1));
    assert_eq!(previous_column(9, "\te\u{301}".as_bytes()), Some(6));
    assert_eq!(previous_column(5, b"\nx"), None);
    assert_eq!(previous_column(5, &[0x80]), None);
    assert_eq!(previous_column(1, b"x"), None);
    assert_eq!(previous_column(1, b"ab"), None);
}

fn copy_owned_text(memory: *const c_char) -> String {
    if memory.is_null() {
        return String::new();
    }
    // FLTK allocates returned text with malloc and transfers ownership to the caller.
    unsafe {
        let text = CStr::from_ptr(memory).to_string_lossy().into_owned();
        libc::free(memory.cast_mut().cast());
        text
    }
}

unsafe extern "C" fn changed(
    position: i32,
    inserted: i32,
    deleted: i32,
    _: i32,
    removed: *const c_char,
    data: *mut c_void,
) {
    if inserted != 0 || deleted != 0 {
        let state = unsafe { &*data.cast::<EditState>() };
        if state.reflow.get() {
            return;
        }
        state.revision.set(state.revision.get().wrapping_add(1));
        {
            let mut spans = state.spans.borrow_mut();
            if spans.len() == 32 {
                spans.pop_front();
            }
            spans.push_back((position, deleted, inserted));
        }
        // FLTK supplies the deleted bytes only for the duration of this callback.
        let removed = if deleted > 0 && !removed.is_null() {
            unsafe { std::slice::from_raw_parts(removed.cast::<u8>(), deleted as usize) }
        } else {
            &[]
        };
        if let Some(count) = state.newlines.get() {
            let next = (inserted <= LOCAL_CURSOR_BYTES
                && deleted <= LOCAL_CURSOR_BYTES
                && removed.len() == deleted as usize)
                .then(|| {
                    let gained = Lines::new(&state.native).breaks(position, position + inserted);
                    count - memchr::memchr_iter(b'\n', removed).count() as i32 + gained
                });
            state.newlines.set(next);
        }
        if let Some(groups) = &state.groups {
            groups.borrow_mut().record(position, deleted, inserted);
        }
        state.saving.borrow_mut().retain(|weak| {
            if let Some(tail) = weak.upgrade() {
                tail.borrow_mut().edit(position, deleted, inserted, removed);
                true
            } else {
                false
            }
        });
        let (cursor, row, column) = state.cursor_anchor.get();
        if position < cursor {
            // Backspace and replacement can preserve the anchor at the start
            // of the splice. The unchanged prefix never needs to be copied.
            let distance = cursor - position;
            let anchor = (distance <= LOCAL_CURSOR_BYTES)
                .then(|| removed.get(..distance as usize))
                .flatten()
                .and_then(|bytes| previous_column(column, bytes))
                .map(|col| (position, row, col));
            state.cursor_anchor.set(anchor.unwrap_or((0, 1, 1)));
        }
        state.line_index.borrow_mut().invalidate_from(position);
        let (offset, line) = state.line_anchor.get();
        if position < offset {
            // Preserve a distant row reference across small earlier edits.
            // It need only be a byte boundary with a known LF count.
            if position + deleted <= offset
                && inserted <= LOCAL_CURSOR_BYTES
                && deleted <= LOCAL_CURSOR_BYTES
                && removed.len() == deleted as usize
            {
                let lost = memchr::memchr_iter(b'\n', removed).count() as i32;
                let gained = Lines::new(&state.native).breaks(position, position + inserted);
                state
                    .line_anchor
                    .set((offset + inserted - deleted, line + gained - lost));
            } else {
                state.line_anchor.set((0, 0));
            }
        }
        if !state.bookmarks.borrow().is_empty() {
            let lost = memchr::memchr_iter(b'\n', removed).count() as i32;
            let native = state.native.as_ptr();
            let lines = Lines::new(&state.native);
            let gained = lines.breaks(position, position + inserted);
            if lost != gained {
                // The prefix up to position survived the edit. Reuse its cached line.
                let first = 1 + lines.row(
                    &mut state.line_index.borrow_mut(),
                    state.line_anchor.get(),
                    position,
                );
                let at_start = position == 0
                    || unsafe { Fl_Text_Buffer_byte_at(native, position - 1) } == b'\n';
                shift_marks(
                    &mut state.bookmarks.borrow_mut(),
                    first,
                    at_start,
                    lost,
                    gained,
                );
            }
        }
        if let Some(changes) = state.changes.borrow_mut().as_mut() {
            let text = if inserted > 0 && state.record_text.get() {
                copy_owned_text(unsafe {
                    Fl_Text_Buffer_text_range(state.native.as_ptr(), position, position + inserted)
                })
            } else {
                String::new()
            };
            changes.push(Change {
                start: position,
                inserted,
                deleted,
                text,
            });
        }
    }
}

// Style codes occupy one byte per UTF-8 byte. Only inherit a style
// inside a continuous run. Token boundaries are ambiguous until parsed.
fn shift_styles(styles: &mut Vec<u8>, start: usize, deleted: usize, inserted: usize) -> bool {
    let len = styles.len();
    if start > len
        || deleted > len - start
        || (len - deleted).saturating_add(inserted) > crate::syntax::MAX_STYLED_BYTES
    {
        return false;
    }
    let end = start + deleted;
    let color = if start > 0 && styles.get(end) == Some(&styles[start - 1]) {
        styles[start - 1]
    } else {
        crate::syntax::NORMAL
    };
    let new_len = len - deleted + inserted;
    if new_len > len {
        styles.resize(new_len, color);
    }
    if inserted != deleted {
        styles.copy_within(end..len, start + inserted);
        styles.truncate(new_len);
    }
    styles[start..start + inserted].fill(color);
    true
}

fn shift_marks(marks: &mut Vec<i32>, first: i32, at_start: bool, lost: i32, gained: i32) {
    for mark in marks.iter_mut() {
        if *mark > first + lost || (at_start && *mark == first + lost) {
            *mark = mark.saturating_add(gained - lost);
        } else if *mark > first {
            *mark = (*mark).min(first + gained);
        }
    }
    marks.dedup();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provisional_styles_follow_utf8_splices_and_undo() {
        let mut colors = b"BBAFFFFADD".to_vec();
        let n = "ह".len();
        assert!(shift_styles(&mut colors, 4, 0, n));
        assert_eq!(colors, b"BBAFFFFFFFADD");
        assert!(shift_styles(&mut colors, 4, n, 0));
        assert_eq!(colors, b"BBAFFFFADD");
        assert!(shift_styles(&mut colors, 0, 2, 4));
        assert_eq!(colors, b"AAAAAFFFFADD");
        assert!(shift_styles(&mut colors, 10, 2, 0));
        assert_eq!(colors, b"AAAAAFFFFA");
        assert!(!shift_styles(&mut colors, 12, 0, 0));
        assert!(!shift_styles(&mut colors, 7, 4, 0));
        assert!(!shift_styles(&mut colors, 0, 0, usize::MAX));
    }

    #[test]
    fn bookmarks_move_with_multiline_edits_and_undo() {
        let mut marks = vec![2, 3];
        shift_marks(&mut marks, 2, true, 0, 1);
        assert_eq!(marks, [3, 4]);
        shift_marks(&mut marks, 2, true, 1, 0);
        assert_eq!(marks, [2, 3]);
        shift_marks(&mut marks, 1, true, 1, 0);
        assert_eq!(marks, [1, 2]);
        shift_marks(&mut marks, 1, false, 0, 2);
        assert_eq!(marks, [1, 4]);
        shift_marks(&mut marks, 1, true, 3, 0);
        assert_eq!(marks, [1]);
    }
}
