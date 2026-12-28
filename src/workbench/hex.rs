//! On-demand read-only tab. A scroll burst or a changed query can replace
//! pending work. At most one worker and one queued request belong to a tab.
use super::*;
use bytes::{Reply, Request};
use fltk::{
    enums::{Event, Key},
    input::Input,
    widget::Widget,
};
use sheet::{Layout, Sheet};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
mod bytes;
mod controls;
mod sheet;

pub(crate) enum EventKind {
    Input,
    Scroll(f64),
    Thumb(f64),
    Select(u64, bool),
    Arrow(Key, bool, bool),
    Copy,
    Dump,
    Command(Action),
    Finished(Box<Complete>),
}

pub(crate) struct Complete(std::io::Result<Reply>);

#[derive(Clone, Copy)]
struct Channel {
    id: u64,
    sender: app::Sender<Message>,
}
impl Channel {
    fn send(self, kind: EventKind) {
        self.sender.send(Message::Inspect(self.id, kind))
    }
}

pub(crate) struct View {
    path: PathBuf,
    sheet: Rc<RefCell<Sheet>>,
    channel: Channel,
    canvas: Frame,
    bar: Scrollbar,
    toolbar: controls::Toolbar,
    size: i32,
    worker: Option<Arc<AtomicBool>>,
    queued: Option<Request>,
    searching: bool,
    last_query: Option<(Vec<u8>, u64)>,
}

impl Drop for View {
    fn drop(&mut self) {
        self.cancel()
    }
}

impl View {
    fn cancel(&mut self) {
        self.queued = None;
        self.searching = false;
        if let Some(flag) = &self.worker {
            flag.store(true, Ordering::Relaxed)
        }
    }

    fn start(&mut self, task: Request) {
        self.cancel();
        // If a command supersedes an uncached scroll, resume from the rows
        // the user actually saw, even if the command returns no data.
        if !matches!(task, Request::Scroll(_)) {
            let mut s = self.sheet.borrow_mut();
            if (s.top, s.fraction) != s.drawn {
                (s.top, s.fraction) = s.drawn;
                drop(s);
                self.refresh();
            }
        }
        self.searching = matches!(task, Request::Find { .. });
        self.note(match task {
            Request::Find { .. } => "Searching file…   Esc to cancel",
            Request::Reload(_) => "Reading file…",
            Request::Copy(_) => "Copying selection…",
            _ => "",
        });
        if self.worker.is_some() {
            self.queued = Some(task);
            return;
        }
        let path = self.path.clone();
        let expected = self.sheet.borrow().block.as_ref().map(|b| b.stamp.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        self.worker = Some(cancel.clone());
        let channel = self.channel;
        if let Err(err) = std::thread::Builder::new()
            .name("hex-reader".into())
            .spawn(move || {
                let result = bytes::read(&path, expected.as_ref(), task, &cancel);
                channel.send(EventKind::Finished(Box::new(Complete(result))))
            })
        {
            self.worker = None;
            self.searching = false;
            self.note(&err.to_string());
        }
    }

    fn finish(&mut self, complete: Complete, active: bool) {
        let Some(token) = self.worker.take() else {
            return;
        };
        if let Some(next) = self.queued.take() {
            self.start(next);
            return;
        }
        if token.load(Ordering::Relaxed) {
            return;
        }
        self.searching = false;
        match complete.0 {
            Err(e) => {
                let mut s = self.sheet.borrow_mut();
                (s.top, s.fraction) = s.drawn;
                drop(s);
                self.refresh();
                self.note(&e.to_string())
            }
            Ok(Reply::NoMatch) => self.note("No matches in this file."),
            Ok(Reply::Copied(text)) => {
                if active {
                    app::copy(&text);
                    self.note("Copied hexadecimal bytes.")
                } else {
                    self.note("Copy cancelled when leaving the viewer.")
                }
            }
            Ok(Reply::Loaded(block, selection)) => {
                let mut s = self.sheet.borrow_mut();
                s.note.clear();
                s.block = Some(block);
                self.toolbar.describe(s.len());
                let width = self.canvas.w();
                s.layout = Layout::measure(width, self.canvas.h(), self.size, s.len());
                if let Some(span) = selection {
                    let row = s.top / s.layout.cols;
                    s.first(row);
                    if let Some((_, pos)) = &mut self.last_query {
                        *pos = span.start
                    }
                    s.reveal(span.start, false);
                    s.anchor = span.end.saturating_sub(1);
                }
                drop(s);
                self.refresh();
            }
        }
    }

    fn note(&mut self, value: &str) {
        self.sheet.borrow_mut().note = value.to_owned();
        self.canvas.redraw()
    }

    fn refresh(&mut self) {
        let mut s = self.sheet.borrow_mut();
        s.present();
        let max = s.max_row();
        let track = max.min(i32::MAX as u64 - 1) as f64;
        let scale = track / max.max(1) as f64;
        self.bar.set_bounds(0., track);
        self.bar.set_value((s.top / s.layout.cols) as f64 * scale);
        let height = (self.bar.h() - 2 * self.bar.w()).max(24);
        let fraction = s.layout.rows as f32 / (max + s.layout.rows) as f32;
        self.bar.set_slider_size(fraction.max(22. / height as f32));
        ui::set_visible(&mut self.bar, max > 0);
        self.canvas.redraw();
    }

    fn moved(&mut self, by_key: bool) {
        if self.sheet.borrow().block.is_none() {
            return;
        }
        self.cancel();
        if by_key {
            self.last_query = None;
        }
        self.note("");
        self.refresh();
        if by_key {
            self.focus()
        }
        let s = self.sheet.borrow();
        if s.block
            .as_ref()
            .is_some_and(|b| b.slice(s.visible()).is_none())
        {
            let top = s.top;
            drop(s);
            self.start(Request::Scroll(top));
        }
    }

    pub fn set_code_size(&mut self, size: i32) {
        self.size = size
    }

    pub(super) fn place(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let inset = self.toolbar.place(x, y, w);
        self.canvas
            .resize(x, y + inset, (w - 12).max(1), (h - inset).max(1));
        self.bar
            .resize(x + w - 12, y + inset + 28, 12, (h - inset - 28).max(1));
        let mut s = self.sheet.borrow_mut();
        let layout = Layout::measure(self.canvas.w(), self.canvas.h(), self.size, s.len());
        let current = s.visible().contains(&s.cursor);
        let row = s.top / layout.cols;
        let changed = layout.cols != s.layout.cols || layout.rows != s.layout.rows;
        s.layout = layout;
        if changed {
            s.first(row);
            if current {
                let pos = s.cursor;
                s.reveal(pos, true);
            }
        }
        let missing = s
            .block
            .as_ref()
            .is_some_and(|b| b.slice(s.visible()).is_none());
        let top = s.top;
        drop(s);
        if missing && self.worker.is_none() {
            self.start(Request::Scroll(top))
        }
        appearance::scrollbars(
            [self.bar.clone()],
            self.toolbar.colors.get().paper,
            self.toolbar.colors.get(),
        );
        self.refresh()
    }

    pub fn focus(&mut self) {
        let _ = self.canvas.take_focus();
    }
    pub fn targets(&self) -> [Widget; 2] {
        [
            self.canvas.as_base_widget(),
            self.toolbar.input.as_base_widget(),
        ]
    }
    pub fn update_shortcuts(&mut self) {
        self.toolbar.shortcuts()
    }
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    #[cfg(any(target_os = "macos", windows))]
    pub fn focused_field(&self) -> Option<(&Input, String)> {
        (self.toolbar.input.has_focus()
            && crate::editor::focus::in_focus_order(&self.toolbar.input))
        .then(|| {
            (
                &self.toolbar.input,
                if self.toolbar.text() {
                    "Find UTF-8 text"
                } else {
                    "Find hex bytes"
                }
                .to_owned(),
            )
        })
    }

    #[cfg(any(target_os = "macos", windows))]
    pub fn focused_cell(&self) -> Option<(usize, String)> {
        (self.canvas.has_focus() && crate::editor::focus::in_focus_order(&self.canvas)).then(|| {
            let s = self.sheet.borrow();
            let pos = if s.note.is_empty() {
                s.selected_info()
            } else {
                s.note.clone()
            };
            (
                self.canvas.as_widget_ptr() as usize,
                format!("Hex viewer, read only, {} bytes, {pos}", s.len()),
            )
        })
    }

    pub fn status(&self) -> String {
        let s = self.sheet.borrow();
        if !s.note.is_empty() {
            return s.note.clone();
        }
        if s.len() == 0 {
            return "Hex viewer   ·   Read only".into();
        }
        format!("{}   ·   Read only", s.selected_info())
    }
    pub fn current(&self) -> (u64, u64) {
        let s = self.sheet.borrow();
        (s.cursor, s.len())
    }

    pub fn jump(&mut self, value: &str) {
        let len = self.sheet.borrow().len();
        match bytes::offset(value, len) {
            Ok(pos) => {
                self.last_query = None;
                self.start(Request::Jump(pos));
            }
            Err(msg) => self.note(msg),
        }
        self.focus()
    }
    fn find(&mut self, reverse: bool) {
        let needle = match bytes::query(&self.toolbar.input.value(), self.toolbar.text()) {
            Ok(v) => v,
            Err(msg) => {
                self.note(msg);
                self.toolbar.focus();
                return;
            }
        };
        if self.sheet.borrow().block.is_none() {
            return;
        }
        let cursor = self.sheet.borrow().cursor;
        let repeat = self
            .last_query
            .as_ref()
            .is_some_and(|(q, pos)| q == &needle && cursor == *pos);
        let start = if reverse {
            cursor
        } else {
            cursor + u64::from(repeat)
        };
        self.last_query = Some((needle.clone(), cursor));
        self.start(Request::Find {
            needle,
            start,
            reverse,
        })
    }

    pub fn action(&mut self, action: Action) -> bool {
        match action {
            Action::Find | Action::Replace => self.toolbar.focus(),
            Action::HideFind => {
                if self.searching {
                    self.cancel();
                    self.last_query = None;
                    self.note("");
                }
                self.focus()
            }
            Action::LargeReload | Action::ReloadFile => {
                let pos = self.sheet.borrow().cursor;
                self.last_query = None;
                self.start(Request::Reload(pos));
            }
            Action::NextMatch | Action::PreviousMatch => self.find(action == Action::PreviousMatch),
            Action::LargeEnd => self.navigate(Key::End, false, true),
            Action::LargeNext => self.navigate(Key::PageDown, false, false),
            Action::LargePrevious => self.navigate(Key::PageUp, false, false),
            Action::Save | Action::SaveAs | Action::ReplaceAll | Action::ReplaceOne => {
                self.note("Read-only file. Use Text Dump to export the visible rows.")
            }
            _ => return false,
        }
        true
    }

    fn navigate(&mut self, key: Key, extend: bool, primary: bool) {
        let mut s = self.sheet.borrow_mut();
        if s.len() == 0 {
            return;
        }
        let cols = s.layout.cols;
        let page = s.layout.rows * cols;
        let cursor = s.cursor;
        let pos = match key {
            Key::Left => cursor.saturating_sub(1),
            Key::Right => cursor.saturating_add(1),
            Key::Up if primary => 0,
            Key::Down if primary => s.len() - 1,
            Key::Up => cursor.saturating_sub(cols),
            Key::Down => cursor.saturating_add(cols),
            Key::PageUp => cursor.saturating_sub(page),
            Key::PageDown => cursor.saturating_add(page),
            Key::Home if primary => 0,
            Key::End if primary => s.len() - 1,
            Key::Home => cursor / cols * cols,
            Key::End => cursor / cols * cols + cols - 1,
            _ => return,
        };
        s.reveal(pos, extend);
        drop(s);
        self.moved(true);
    }

    pub fn handle(&mut self, kind: EventKind, active: bool) -> Option<String> {
        match kind {
            EventKind::Finished(result) => self.finish(*result, active),
            _ if !active => {}
            EventKind::Select(pos, extend) => {
                self.sheet.borrow_mut().reveal(pos, extend);
                self.moved(true)
            }
            EventKind::Arrow(key, extend, primary) => self.navigate(key, extend, primary),
            EventKind::Thumb(fraction) => {
                let row = (fraction * self.sheet.borrow().max_row() as f64).round() as u64;
                self.sheet.borrow_mut().first(row);
                self.moved(false);
            }
            EventKind::Scroll(points) => {
                self.sheet.borrow_mut().scroll(points);
                self.moved(false);
            }
            EventKind::Input => {
                self.last_query = None;
                if self.searching {
                    self.cancel()
                }
                if self.worker.is_none()
                    || self
                        .worker
                        .as_ref()
                        .is_some_and(|c| c.load(Ordering::Relaxed))
                {
                    self.note("")
                }
            }
            EventKind::Copy => {
                let span = self.sheet.borrow().selection();
                if !span.is_empty() {
                    self.start(Request::Copy(span))
                }
            }
            EventKind::Dump => {
                let s = self.sheet.borrow();
                let range = s.displayed();
                let data = s.block.as_ref()?.slice(range.clone())?;
                if !data.is_empty() {
                    return Some(bytes::dump(data, range.start, s.layout.digits));
                }
            }
            EventKind::Command(_) => unreachable!("Handled by editor"),
        }
        None
    }
}

pub(crate) fn create(
    window: &Window,
    colors: &Colors,
    sender: app::Sender<Message>,
    id: u64,
    path: PathBuf,
    size: i32,
) -> Page {
    let (mut group, mut paper) = start(window);
    surface(&mut paper, colors);
    let sheet = Rc::new(RefCell::new(Sheet::new(size)));
    let channel = Channel { id, sender };
    let toolbar = controls::Toolbar::new(channel, colors, &path);
    let canvas = controls::canvas(channel, colors, sheet.clone());
    let mut bar = Scrollbar::new(0, 0, 0, 0, None);
    bar.set_type(ScrollbarType::Vertical);
    bar.set_linesize(3);
    bar.set_callback(move |b| channel.send(EventKind::Thumb(b.value() / b.maximum().max(1.))));
    end(window, &mut group);
    let mut view = View {
        path,
        sheet,
        channel,
        canvas,
        bar,
        toolbar,
        size,
        worker: None,
        queued: None,
        searching: false,
        last_query: None,
    };
    view.start(Request::Reload(0));
    Page {
        group,
        icon: PaletteIcon::Control(Control::Binary),
        git: None,
        comparison: None,
        utility: None,
        json_pad: None,
        hex: Some(Box::new(view)),
        visual_choice: None,
        layout: Box::new(move |x, y, w, h| paper.resize(x, y, w, h)),
    }
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
impl View {
    pub fn qa_query(&mut self, q: &str, text: bool) {
        self.toolbar.input.set_value(q);
        self.toolbar.mode.set_value(i32::from(text));
        self.handle(EventKind::Input, true);
    }
    pub fn qa_check(&self, span: std::ops::Range<u64>, cols: Option<u64>) -> Result<(), String> {
        let s = self.sheet.borrow();
        if s.selection() != span
            || cols.is_some_and(|n| n != s.layout.cols)
            || !s.visible().contains(&span.start)
            || s.block
                .as_ref()
                .is_none_or(|b| b.slice(s.visible()).is_none() || b.data.len() > 65536)
        {
            return Err(format!(
                "Hex expected {span:?} in {cols:?} columns, got {:?} in {}, showing {:?}, note {:?}",
                s.selection(),
                s.layout.cols,
                s.visible(),
                s.note
            ));
        }
        Ok(())
    }
    pub fn qa_hold(&mut self, fraction: f64) -> Result<(), String> {
        let previous = self.sheet.borrow().displayed();
        self.handle(EventKind::Thumb(fraction), true);
        let s = self.sheet.borrow();
        if !self.qa_busy()
            || s.displayed() != previous
            || s.visible() == previous
            || s.block.as_ref().is_none_or(|b| b.slice(previous).is_none())
        {
            return Err("Hex viewer did not retain drawable rows during a cache miss".into());
        }
        Ok(())
    }
    pub fn qa_scroll(&self, end: bool, partial: f64) -> Result<(), String> {
        let s = self.sheet.borrow();
        if (if end {
            s.displayed().end != s.len()
        } else {
            s.displayed().start != 0
        }) || s.drawn != (s.top, partial)
            || s.fraction != partial
            || s.displayed() != s.visible()
            || s.block
                .as_ref()
                .is_none_or(|b| b.slice(s.visible()).is_none())
        {
            return Err(format!(
                "Wrong scroll viewport {:?} at {:?}",
                s.displayed(),
                s.drawn
            ));
        }
        Ok(())
    }
    pub fn qa_click(&self, ascii: bool) -> (i32, i32) {
        let s = self.sheet.borrow();
        let (x, w) = s.layout.position(3, ascii);
        (
            self.canvas.x() + x + w / 2,
            self.canvas.y() + 28 + s.layout.pitch / 2,
        )
    }
    pub fn qa_next(&self) -> (i32, i32) {
        let btn = &self.toolbar.buttons[1];
        (btn.x() + btn.w() / 2, btn.y() + btn.h() / 2)
    }
    pub fn qa_busy(&self) -> bool {
        self.worker.is_some()
    }
    pub fn qa_notice(&self) -> String {
        self.sheet.borrow().note.clone()
    }
}
