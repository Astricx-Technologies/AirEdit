//! UI Automation for FLTK's owner-drawn Windows client. The native window
//! exists only after show(), so attach an AccessKit Adapter to that HWND.
//! Keep one tree per modal loop. Never access a widget from a COM thread.
use super::Editor;
use accesskit::{
    Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Rect, Role,
    TextPosition, TextSelection, Tree, TreeUpdate,
};
use accesskit_windows::{Adapter, HWND, LPARAM, LRESULT, WPARAM};
use fltk::{app, button::Button, input::Input, prelude::*, window::Window};
use std::{cell::RefCell, collections::HashMap, ffi::c_void, rc::Rc, sync::mpsc};

const ROOT: NodeId = NodeId(0);
const BUTTON: u64 = 10;
const FIELD: u64 = 1 << 40;
const TAB_LIST: NodeId = NodeId(2);
const TAB: u64 = 1 << 48;
const RUN: u64 = 100;
const LIMIT: i32 = 8192;

type Procedure = unsafe extern "system" fn(*mut c_void, u32, usize, isize, usize, usize) -> isize;
#[link(name = "comctl32")]
unsafe extern "system" {
    fn SetWindowSubclass(hwnd: *mut c_void, proc: Procedure, id: usize, data: usize) -> i32;
    fn RemoveWindowSubclass(hwnd: *mut c_void, proc: Procedure, id: usize) -> i32;
    fn DefSubclassProc(hwnd: *mut c_void, msg: u32, w: usize, l: isize) -> isize;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn GetFocus() -> *mut c_void;
}

type Client = Rc<RefCell<Adapter>>;
thread_local! {
    static WINDOWS: RefCell<HashMap<usize, Client>> = RefCell::new(HashMap::new());
}

struct Activate;
impl ActivationHandler for Activate {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        app::awake();
        None
    }
}

struct Requests(mpsc::SyncSender<ActionRequest>);
impl ActionHandler for Requests {
    fn do_action(&mut self, request: ActionRequest) {
        if self.0.try_send(request).is_ok() {
            app::awake();
        }
    }
}

unsafe extern "system" fn handle(
    hwnd: *mut c_void,
    msg: u32,
    w: usize,
    l: isize,
    id: usize,
    _: usize,
) -> isize {
    let client = WINDOWS.with_borrow(|map| map.get(&id).cloned());
    if let Some(client) = client {
        match msg {
            0x003d => {
                // WM_GETOBJECT. Release all borrows before calling back into UIA.
                let result = client.try_borrow_mut().ok().and_then(|mut adapter| {
                    adapter.handle_wm_getobject(WPARAM(w), LPARAM(l), &mut Activate)
                });
                if let Some(r) = result {
                    let result: LRESULT = r.into();
                    return result.0;
                }
            }
            0x0007 | 0x0008 => {
                // WM_SETFOCUS / WM_KILLFOCUS
                let events = client
                    .try_borrow_mut()
                    .ok()
                    .and_then(|mut a| a.update_window_focus_state(msg == 7));
                if let Some(events) = events {
                    events.raise();
                }
            }
            0x0082 => {
                // WM_NCDESTROY
                WINDOWS.with_borrow_mut(|map| map.remove(&id));
                unsafe {
                    RemoveWindowSubclass(hwnd, handle, id);
                }
            }
            _ => {}
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}

struct Host {
    id: usize,
    adapter: Client,
    actions: mpsc::Receiver<ActionRequest>,
}

impl Host {
    fn attach(window: &Window) -> Option<Self> {
        if !window.shown() {
            return None;
        }
        let hwnd = window.raw_handle();
        let id = hwnd as usize;
        let (tx, actions) = mpsc::sync_channel(16);
        let adapter = Rc::new(RefCell::new(Adapter::new(
            HWND(hwnd),
            unsafe { GetFocus() == hwnd },
            Requests(tx),
        )));
        // The subclass holds no Rust pointers. Its map entry is removed
        // either here on drop or by Windows during window destruction.
        if unsafe { SetWindowSubclass(hwnd, handle, id, 0) } == 0 {
            return None;
        }
        WINDOWS.with_borrow_mut(|map| map.insert(id, adapter.clone()));
        Some(Self {
            id,
            adapter,
            actions,
        })
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if WINDOWS
            .with_borrow_mut(|map| map.remove(&self.id))
            .is_some()
        {
            unsafe {
                RemoveWindowSubclass(self.id as _, handle, self.id);
            }
        }
    }
}

fn bounds(widget: &impl WidgetExt, scale: f64) -> Rect {
    let (x, y) = (widget.x(), widget.y());
    Rect::new(
        x as f64 * scale,
        y as f64 * scale,
        (x + widget.w()) as f64 * scale,
        (y + widget.h()) as f64 * scale,
    )
}

#[derive(PartialEq)]
struct Content {
    role: Role,
    label: String,
    text: String,
    anchor: usize,
    caret: usize,
    read_only: bool,
    base: i32,
    revision: u64,
    document: u64,
}

impl Content {
    fn control(role: Role, label: String) -> Self {
        Self {
            role,
            label,
            text: String::new(),
            anchor: 0,
            caret: 0,
            read_only: false,
            base: 0,
            revision: 0,
            document: 0,
        }
    }
    fn input(field: &dyn InputExt, label: String) -> Self {
        let mut result = Self::control(Role::TextInput, label);
        let text = field.value();
        let caret = (field.position().max(0) as usize).min(text.len());
        let boundary = |mut i: usize| {
            while !text.is_char_boundary(i) {
                i -= 1;
            }
            i
        };
        let first = boundary(caret.saturating_sub(LIMIT as usize / 2));
        let last = boundary((first + LIMIT as usize).min(text.len()));
        result.anchor = (field.mark().max(0) as usize).clamp(first, last) - first;
        result.caret = caret - first;
        result.text = text[first..last].into();
        result
    }
    fn editor(editor: &Editor) -> Self {
        let doc = editor.document();
        if doc.private {
            return Self::control(Role::Label, "Private tab".into());
        }
        let folder = editor.folder_state.view.as_ref();
        if let Some((_, name)) = folder.and_then(|v| v.focused_result()) {
            return Self::control(Role::ListItem, name);
        }
        if let Some(grid) = editor.grids.get(&doc.id)
            && let Some(source) = editor
                .documents
                .iter()
                .find(|d| d.id == grid.source && !d.private)
            && let Some((_, name)) = grid.focused_cell(source.buffer.revision())
        {
            return Self::control(Role::Cell, name);
        }
        let page = editor.pages.get(&doc.id);
        let comparison = page.and_then(|p| p.comparison.as_ref());
        let git = page.and_then(|p| p.git.as_ref());
        let hex = page.and_then(|p| p.hex.as_ref());
        if let Some((_, name)) = editor.ui.focused_inspector() {
            return Self::control(Role::Button, name);
        }
        if let Some((_, name)) = hex.and_then(|v| v.focused_cell()) {
            return Self::control(Role::Cell, name);
        }
        if let Some((field, label)) = editor
            .ui
            .focused_field()
            .or_else(|| hex?.focused_field())
            .or_else(|| folder?.focused_field())
            .or_else(|| comparison?.focused_field())
        {
            return Self::input(field, label);
        }
        if let Some((field, label)) = git.and_then(|v| v.focused_field()) {
            return Self::input(field, label.to_owned());
        }
        if let Some((_, name)) = editor.ui.focused_file().or_else(|| git?.focused_row()) {
            return Self::control(Role::ListItem, name);
        }
        let control = || {
            let name = app::focus().map(|w| w.label()).unwrap_or_default();
            if name.is_empty() {
                Self::control(Role::Label, "AirEdit".into())
            } else {
                Self::control(Role::Button, editor.preferences.accessible_label(name))
            }
        };
        let (doc, buffer, cursor, label) = if editor.ui.editor.has_focus() && page.is_none() {
            (
                doc,
                editor.editor_buffer(),
                editor.ui.editor.insert_position(),
                doc.name.clone(),
            )
        } else if let Some(json) = page.and_then(|p| p.json_pad.as_ref()) {
            let side = json.selected();
            if !json.pane(side).has_focus() {
                return control();
            }
            let (buffer, cursor) = json.active();
            let name = if side == 0 {
                "JSON input"
            } else {
                "JSON output, read only"
            };
            return Self::text(buffer, cursor, name.to_owned(), side != 0, doc.id);
        } else if let Some(view) = comparison {
            if view.unified() {
                let valid = view.source().ids.into_iter().enumerate().all(|(side, id)| {
                    editor
                        .documents
                        .iter()
                        .any(|d| d.id == id && !d.private && view.matches(side, &d.buffer))
                });
                if valid && let Some((_, name)) = view.focused_unified() {
                    return Self::control(Role::ListItem, name);
                }
                return control();
            }
            let Some(side) = (0..2).find(|&i| view.editor(i).has_focus()) else {
                return control();
            };
            let id = view.source().ids[side];
            let Some(doc) = editor
                .documents
                .iter()
                .find(|d| d.id == id && !d.private && view.matches(side, &d.buffer))
            else {
                return Self::control(Role::Label, "Compare".into());
            };
            let label = format!(
                "Compare {}, {}, {}",
                ["left", "right"][side],
                doc.name,
                view.accessible_change(side)
            );
            (
                doc,
                doc.buffer.as_ref(),
                view.editor(side).insert_position(),
                label,
            )
        } else {
            return control();
        };
        Self::text(
            buffer,
            cursor,
            label,
            doc.read_only || doc.large.is_some(),
            doc.id,
        )
    }
    fn text(
        buffer: &crate::buffer::Buffer,
        cursor: i32,
        label: String,
        read_only: bool,
        document: u64,
    ) -> Self {
        let selected = buffer.selection().unwrap_or(cursor..cursor);
        let start = buffer.align(
            (cursor - LIMIT / 2)
                .max(0)
                .min((buffer.len() - LIMIT).max(0)),
        );
        let end = buffer.align((start + LIMIT).min(buffer.len()));
        let relative = |pos: i32| (pos.clamp(start, end) - start) as usize;
        let (anchor, focus) = if selected.start == cursor {
            (selected.end, selected.start)
        } else {
            (selected.start, selected.end)
        };
        Self {
            role: Role::MultilineTextInput,
            label,
            text: buffer.range(start..end),
            anchor: relative(anchor),
            caret: relative(focus),
            read_only,
            base: start,
            revision: buffer.revision(),
            document,
        }
    }
}

// Each line has its own TextRun. UIA indices count selectable characters;
// AirEdit counts bytes. Keep the mapping to answer selection requests.
#[derive(Default)]
struct SelectionMap {
    document: u64,
    revision: u64,
    lines: Vec<Vec<i32>>,
}

impl SelectionMap {
    fn offset(&self, pos: TextPosition) -> Option<i32> {
        let line = pos.node.0.checked_sub(RUN)? as usize;
        self.lines.get(line)?.get(pos.character_index).copied()
    }
    // Resolve the target again on the UI thread. Never apply an old range
    // to another pane, a reloaded buffer, or an editor behind a modal.
    fn target<'a>(
        &self,
        editor: &'a Editor,
    ) -> Option<(&'a crate::buffer::Buffer, fltk::text::TextEditor)> {
        let doc = editor.document();
        if doc.private || self.document == 0 {
            return None;
        }
        if let Some(page) = editor.pages.get(&doc.id) {
            if let Some(json) = &page.json_pad {
                let view = json.pane(json.selected());
                return (doc.id == self.document && view.has_focus())
                    .then(|| (json.active().0, view));
            }
            let compare = page.comparison.as_ref()?;
            if compare.unified() {
                return None;
            }
            let side = (0..2).find(|&i| compare.editor(i).has_focus())?;
            let id = compare.source().ids[side];
            let source = editor.documents.iter().find(|d| d.id == id && !d.private)?;
            return (id == self.document && compare.matches(side, &source.buffer))
                .then(|| (source.buffer.as_ref(), compare.editor(side)));
        }
        (editor.ui.editor.has_focus() && doc.id == self.document)
            .then(|| (editor.editor_buffer(), editor.ui.editor.clone()))
    }

    fn append(&mut self, update: &mut TreeUpdate, field: NodeId, value: &Content, bounds: Rect) {
        let mut node = Node::new(value.role);
        node.set_label(value.label.as_str());
        node.set_bounds(bounds);
        if value.read_only {
            node.set_read_only();
        }
        self.lines.clear();
        self.document = value.document;
        self.revision = value.revision;
        if matches!(value.role, Role::TextInput | Role::MultilineTextInput) {
            let mut base = 0;
            let mut selection = [TextPosition {
                node: NodeId(RUN),
                character_index: 0,
            }; 2];
            let trailing = value.text.is_empty() || value.text.ends_with('\n');
            for (i, line) in value
                .text
                .split_inclusive('\n')
                .chain(trailing.then_some(""))
                .enumerate()
            {
                let id = NodeId(RUN + i as u64);
                let mut run = Node::new(Role::TextRun);
                run.set_value(line);
                run.set_bounds(bounds);
                let super::accessible_text::Run {
                    offsets,
                    lengths,
                    words,
                } = super::accessible_text::run(line);
                run.set_character_lengths(lengths);
                run.set_word_lengths(words);
                for (pos, byte) in selection.iter_mut().zip([value.anchor, value.caret]) {
                    if (base..=base + line.len()).contains(&byte) {
                        *pos = TextPosition {
                            node: id,
                            character_index: offsets.partition_point(|&x| x < byte - base),
                        };
                    }
                }
                self.lines.push(
                    offsets
                        .into_iter()
                        .map(|j| value.base + (base + j) as i32)
                        .collect(),
                );
                base += line.len();
                node.push_child(id);
                update.nodes.push((id, run));
            }
            if self.document != 0 {
                node.add_action(Action::SetTextSelection);
            }
            node.set_text_selection(TextSelection {
                anchor: selection[0],
                focus: selection[1],
            });
        }
        update.nodes.push((field, node));
    }
}

#[derive(Default)]
pub(crate) struct Bridge {
    host: Option<Host>,
    selection: SelectionMap,
    // Reuse the text runs on paint, hover and caret blink. A focus change
    // gets a fresh node so UIA can announce switching documents or fields.
    last: Option<(usize, Content, Rect)>,
    generation: u64,
}

impl Bridge {
    fn sync(
        &mut self,
        window: &Window,
        editor: Option<&Editor>,
        buttons: &[Button],
        content: impl FnOnce() -> Content,
    ) {
        if self.host.is_none() {
            self.host = Host::attach(window);
        }
        let Some(host) = &self.host else { return };
        while let Ok(req) = host.actions.try_recv() {
            let Some(editor) = editor else {
                if req.action == Action::Click
                    && let Some(index) = req.target.0.checked_sub(BUTTON)
                    && let Some(button) = buttons.get(index as usize)
                    && button.visible()
                    && button.active()
                {
                    button.clone().do_callback();
                    return;
                }
                continue;
            };
            if req.action == Action::Click && req.target.0 >= TAB {
                let id = req.target.0 - TAB;
                if editor.documents.iter().any(|d| d.id == id) {
                    editor.sender.send(crate::actions::Message::Tab(id));
                }
            }
            if req.target == NodeId(FIELD + self.generation)
                && req.action == Action::SetTextSelection
                && let Some((buffer, mut view)) = self.selection.target(editor)
                && self
                    .last
                    .as_ref()
                    .is_some_and(|(key, _, _)| *key == view.as_widget_ptr() as usize)
                && view.visible_r()
                && buffer.revision() == self.selection.revision
                && let Some(ActionData::SetTextSelection(s)) = req.data
                && let (Some(a), Some(b)) = (
                    self.selection.offset(s.anchor),
                    self.selection.offset(s.focus),
                )
                && a.max(b) <= buffer.len()
            {
                buffer.select(a.min(b)..a.max(b));
                view.set_insert_position(b);
                view.show_insert_position();
            }
        }
        let events = host.adapter.borrow_mut().update_if_active(|| {
            let mut root = Node::new(if editor.is_some() {
                Role::Window
            } else {
                Role::Dialog
            });
            let focused = app::focus();
            let scale = f64::from(app::screen_scale(window.screen_num()));
            let rect = focused.as_ref().map_or(Rect::ZERO, |w| bounds(w, scale));
            let widget = focused.map_or(0, |w| w.as_widget_ptr() as usize);
            let value = content();
            if self.last.as_ref().is_none_or(|(key, old, _)| {
                widget != *key || value.document != old.document || value.role != old.role
            }) {
                self.generation += 1;
            }
            let field = NodeId(FIELD + self.generation);
            root.set_label(if editor.is_some() {
                window.label()
            } else {
                value.label.clone()
            });
            let mut update = TreeUpdate {
                tree: self.last.is_none().then(|| Tree::new(ROOT)),
                focus: field,
                nodes: Vec::new(),
            };
            if let Some(editor) = editor {
                let mut tabs = Node::new(Role::TabList);
                tabs.set_label("Open documents");
                for doc in &editor.documents {
                    let mut tab = Node::new(Role::Tab);
                    let id = NodeId(TAB + doc.id);
                    tab.set_selected(doc.id == editor.document().id);
                    let name = if doc.private {
                        "Private tab"
                    } else {
                        &doc.name
                    };
                    tab.set_label(if editor.is_tab_dirty(doc) {
                        format!("{name}, unsaved")
                    } else {
                        name.to_owned()
                    });
                    tab.add_action(Action::Click);
                    tabs.push_child(id);
                    update.nodes.push((id, tab));
                }
                root.push_child(TAB_LIST);
                update.nodes.push((TAB_LIST, tabs));
            }
            root.push_child(field);
            let current = (widget, value, rect);
            if self.last.as_ref() != Some(&current) {
                self.selection.append(&mut update, field, &current.1, rect);
                self.last = Some(current);
            }
            for (i, button) in buttons.iter().enumerate() {
                let id = NodeId(BUTTON + i as u64);
                let mut node = Node::new(Role::Button);
                node.set_label(button.label());
                node.set_bounds(bounds(button, scale));
                node.add_action(Action::Click);
                if button.has_focus() {
                    update.focus = id;
                }
                root.push_child(id);
                update.nodes.push((id, node));
            }
            update.nodes.push((ROOT, root));
            update
        });
        if let Some(events) = events {
            events.raise();
        }
    }

    pub(crate) fn update(&mut self, editor: &Editor) {
        self.sync(&editor.ui.window, Some(editor), &[], || {
            Content::editor(editor)
        });
    }
}

pub(crate) struct Dialog<'a> {
    bridge: Bridge,
    title: &'a str,
    detail: &'a str,
    field: Option<&'a Input>,
    private: bool,
    buttons: Vec<Button>,
}

impl<'a> Dialog<'a> {
    pub(crate) fn new(
        title: &'a str,
        detail: &'a str,
        field: Option<&'a Input>,
        private: bool,
    ) -> Self {
        Self {
            bridge: Bridge::default(),
            title,
            detail,
            field,
            private,
            buttons: Vec::new(),
        }
    }
    pub(crate) fn with_buttons(mut self, buttons: &[Button]) -> Self {
        self.buttons = buttons.to_vec();
        self
    }
    pub(crate) fn update(&mut self, window: &Window) {
        self.bridge.sync(window, None, &self.buttons, || {
            if !self.private
                && let Some(input) = self.field
            {
                return Content::input(input, self.detail.to_owned());
            }
            let body = if self.private {
                "Private tab".to_owned()
            } else {
                format!(
                    "{}, {}",
                    self.title,
                    self.detail.chars().take(360).collect::<String>()
                )
            };
            Content::control(Role::Label, body)
        });
    }
}

#[test]
fn selection_offsets_round_trip_utf8_and_a_trailing_empty_line() {
    let mut map = SelectionMap::default();
    let id = NodeId(FIELD);
    let mut update = TreeUpdate {
        tree: None,
        focus: id,
        nodes: Vec::new(),
    };
    let mut value = Content::control(Role::MultilineTextInput, "Notes".into());
    value.text = "ह🙂\nZ\n".into();
    value.base = 12;
    value.anchor = 3;
    value.caret = value.text.len();
    map.append(&mut update, id, &value, Rect::ZERO);
    let range = update.nodes.last().unwrap().1.text_selection().unwrap();
    assert_eq!(map.offset(range.anchor), Some(15));
    assert_eq!(map.offset(range.focus), Some(22));
    assert_eq!(range.focus.node, NodeId(RUN + 2));
    assert_eq!(
        map.offset(TextPosition {
            node: NodeId(RUN),
            character_index: 2
        }),
        Some(19)
    );
}
