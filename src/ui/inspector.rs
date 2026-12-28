//! Optional, window-local document inspector. The active editor owns every
//! value and command. Never read a file or traverse a buffer to refresh it.
#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
mod checks;
mod painting;
use super::*;
use crate::{document::Document, files::Format, indent::Indent, motion::Slide};
use painting::{paint, paint_field};
use std::path::{Path, PathBuf};

const FIELDS: [(Action, &str); 7] = [
    (Action::SelectLanguage, "Language"),
    (Action::SelectEncoding, "Encoding"),
    (Action::SelectLineEnding, "Line endings"),
    (Action::SelectIndentation, "Indentation"),
    (Action::ToggleReadOnly, "Read-only"),
    (Action::ToggleWrap, "Word wrap"),
    (Action::Counts, "Word and character counts"),
];
const ROWS: usize = FIELDS.len();
const MIN_HEIGHT: i32 = 348;
const MIN_WIDTH: i32 = 232;
const MAX_WIDTH: i32 = 272;
const EDITOR_SPACE: i32 = 510;

fn panel_width(space: i32, height: i32) -> i32 {
    if space < EDITOR_SPACE + MIN_WIDTH || height < MIN_HEIGHT {
        return 0;
    }
    (space / 4).clamp(MIN_WIDTH, MAX_WIDTH)
}

#[derive(PartialEq)]
struct Settings {
    icon: FileIcon,
    format: Format,
    indent: Indent,
    read_only: bool,
    wrap: bool,
    wrap_available: bool,
    styling_limited: bool,
}

struct Identity {
    name: String,
    path: Option<PathBuf>,
    private: bool,
}

impl Identity {
    fn new(name: &str, path: Option<&Path>, private: bool) -> Self {
        if private {
            return Self {
                name: "Private tab".into(),
                path: None,
                private,
            };
        }
        Self {
            name: name.to_owned(),
            path: path.map(Path::to_owned),
            private,
        }
    }

    fn matches(&self, doc: &Document) -> bool {
        self.private == doc.private
            && (self.private || (self.name == doc.name && self.path == doc.path))
    }

    fn short_location(&self) -> String {
        let Some(folder) = self.path.as_deref().and_then(Path::parent) else {
            return self.location();
        };
        // The closest two folders distinguish similarly named files. Keep the
        // original path available on hover even when the row is abbreviated.
        if let Some(base) = folder.parent().and_then(Path::parent)
            && base.parent().is_some()
            && let Ok(suffix) = folder.strip_prefix(base)
        {
            return Path::new("…").join(suffix).to_string_lossy().into_owned();
        }
        self.location()
    }

    fn location(&self) -> String {
        if self.private {
            "No recovery or history".into()
        } else if let Some(path) = &self.path {
            path.parent().unwrap_or(path).to_string_lossy().into_owned()
        } else {
            "No file on disk".into()
        }
    }
}

#[derive(Default)]
struct Summary {
    identity: Option<Identity>,
    icon: Option<FileIcon>,
    bytes: i32,
    dirty: bool,
    status: String,
}

pub(super) struct Panel {
    open: bool,
    slide: Slide,
    background: Frame,
    summary: Rc<RefCell<Summary>>,
    close: Button,
    rows: [Button; ROWS],
    settings: Option<Settings>,
    language: String,
    profile: Profile,
}

impl Panel {
    pub(super) fn new(colors: &Colors, sender: Sender<Message>) -> Self {
        let summary = Rc::new(RefCell::new(Summary::default()));
        let mut background = Frame::new(0, 0, 0, 0, None);
        background.hide();
        background.set_frame(FrameType::NoBox);
        let info = summary.clone();
        let palette = colors.clone();
        background.draw(move |frame| paint(frame, &info.borrow(), palette.get()));
        let mut close = action_button(
            "",
            Some(Control::Close),
            ButtonLook::Quiet,
            Action::ToggleInspector,
            sender,
            colors,
        );
        close.hide();
        let rows = FIELDS.map(|(action, name)| {
            let mut b = Button::new(0, 0, 0, 0, name);
            appearance::custom_button(&mut b);
            b.hide();
            let colors = colors.clone();
            let motion = Rc::new(Cell::new(crate::motion::Hover::new()));
            b.draw(move |b| paint_field(b, name, action, colors.get(), &motion));
            b.set_callback(move |_| {
                sender.send(Message::Do(action));
                if !appearance::keyboard_focus()
                    && matches!(
                        action,
                        Action::ToggleReadOnly | Action::ToggleWrap | Action::Counts
                    )
                {
                    sender.send(Message::FocusContent);
                }
            });
            b
        });
        let mut panel = Self {
            open: false,
            slide: Slide::default(),
            background,
            summary,
            rows,
            close,
            settings: None,
            language: String::new(),
            profile: Profile::Native,
        };
        for button in panel.buttons_mut() {
            button.handle(move |button, event| {
                if matches!(
                    event,
                    Event::Enter | Event::Leave | Event::Focus | Event::Unfocus
                ) {
                    appearance::redraw_region(button, 0);
                }
                if event != Event::KeyDown
                    || !button.has_focus()
                    || app::event_state().intersects(
                        fltk::enums::Shortcut::Ctrl
                            | fltk::enums::Shortcut::Meta
                            | fltk::enums::Shortcut::Alt,
                    )
                {
                    return false;
                }
                match app::event_key() {
                    Key::Enter | Key::KPEnter => button.do_callback(),
                    Key::Escape => sender.send(Message::Do(Action::ToggleInspector)),
                    Key::Up | Key::Down | Key::Tab => sender.send(Message::MoveInspector(
                        app::event_key() == Key::Up
                            || (app::event_key() == Key::Tab && app::is_event_shift()),
                    )),
                    _ => return false,
                }
                true
            });
        }
        panel.update_shortcuts(Profile::Native);
        panel
    }

    fn buttons(&self) -> impl Iterator<Item = &Button> {
        self.rows.iter().chain(std::iter::once(&self.close))
    }

    fn buttons_mut(&mut self) -> impl Iterator<Item = &mut Button> {
        self.rows.iter_mut().chain(std::iter::once(&mut self.close))
    }

    pub(super) fn update_shortcuts(&mut self, profile: Profile) {
        self.profile = profile;
        let label = "Close File Inspector";
        name_icon_button(
            &mut self.close,
            label,
            &Action::ToggleInspector.tooltip(label, profile),
        );
        for (row, (action, _)) in self.rows.iter_mut().zip(FIELDS) {
            row.set_tooltip(&action.tooltip(&row.label(), profile));
        }
    }

    fn refresh(&mut self, doc: &Document, icon: FileIcon, language: &str, wrap: bool) {
        let settings = Settings {
            icon,
            format: doc.format,
            indent: doc.buffer.indent(),
            read_only: doc.read_only,
            wrap,
            styling_limited: doc.buffer.len() as usize > crate::syntax::MAX_STYLED_BYTES,
            wrap_available: doc.buffer.len() as u64 <= crate::large::AUTO_PAGE_BYTES,
        };
        let mut summary = self.summary.borrow_mut();
        let bytes = doc.buffer.len();
        let dirty = doc.dirty();
        let changed = summary.identity.as_ref().is_none_or(|id| !id.matches(doc));
        let header_changed = changed || summary.icon != Some(icon);
        if header_changed || summary.bytes != bytes || summary.dirty != dirty {
            if changed {
                let identity = Identity::new(&doc.name, doc.path.as_deref(), doc.private);
                let location = identity.location();
                self.background.set_tooltip(&format!(
                    "{}\n{}\nSize in memory as UTF-8 with LF line endings",
                    identity.name, location
                ));
                summary.identity = Some(identity);
            }
            summary.icon = Some(icon);
            summary.bytes = bytes;
            summary.dirty = dirty;
            let state = if dirty {
                "Modified"
            } else if doc.path.is_some() && !doc.private {
                "Saved"
            } else {
                "Draft"
            };
            summary.status = format!("{state}  ·  {}", buffer_size(bytes));
            // This frame backs overlapping controls. Repainting the frame
            // alone can erase the switches until a later window redraw.
            // Invalidate just the identity block or the live size strip.
            if self.background.visible()
                && let Some(mut window) = self.background.window()
            {
                let (top, height) = if header_changed { (36, 68) } else { (81, 18) };
                window.set_damage_area(
                    fltk::enums::Damage::All,
                    self.background.x() + 1,
                    self.background.y() + top,
                    self.background.w() - 1,
                    height,
                );
            }
        }
        if self.settings.as_ref() == Some(&settings) && self.language == language {
            return;
        }
        self.language = language.to_owned();
        let on = |yes| if yes { "On" } else { "Off" };
        let values = [
            language,
            doc.format.encoding_label(),
            if doc.format.mixed {
                "Mixed"
            } else {
                doc.format.line_ending.label()
            },
            &settings.indent.label(),
            on(doc.read_only),
            on(wrap),
            "",
        ];
        for ((row, (action, title)), value) in self.rows.iter_mut().zip(FIELDS).zip(values) {
            let text = format!("{title} {value}");
            row.set_label(text.trim_end());
            row.set_tooltip(&action.tooltip(&row.label(), self.profile));
            if action == Action::SelectLanguage && settings.styling_limited {
                row.set_tooltip(
                    "Above 256 KiB, syntax colors are limited to the visible area. Language settings still apply.",
                );
            }
            if action == Action::ToggleWrap && !settings.wrap_available {
                row.set_tooltip("Word wrap is available up to 32 MiB");
                row.deactivate();
            } else if doc.read_only
                && matches!(
                    action,
                    Action::SelectLanguage
                        | Action::SelectEncoding
                        | Action::SelectLineEnding
                        | Action::SelectIndentation
                )
            {
                row.deactivate();
            } else {
                row.activate();
            }
            row.redraw();
        }
        self.settings = Some(settings);
    }

    pub(super) fn advance(&mut self, project: &project::Project) -> bool {
        let before = self.slide.fraction;
        if self.slide.advance() {
            project.request_frame()
        }
        before != self.slide.fraction
    }

    fn place(&mut self, right: i32, y: i32, w: i32, h: i32) -> i32 {
        let shown = (self.slide.fraction * w as f32).round() as i32;
        let x = right - shown;
        set_visible(&mut self.background, shown > 0);
        for b in self.buttons_mut() {
            set_visible(b, shown > 0);
        }
        if shown == 0 {
            return right;
        }
        self.background.resize(x, y, w, h);
        self.close.resize(x + w - 33, y + 5, 26, 26);
        for (i, b) in self.rows.iter_mut().enumerate() {
            let (top, height) = row_bounds(i, h);
            b.resize(x + 10, y + top, w - 20, height);
        }
        x
    }
}

fn buffer_size(bytes: i32) -> String {
    match bytes {
        1 => "1 byte".into(),
        0..=1023 => format!("{bytes} bytes"),
        1024..=1048575 => format!("{:.1} KiB", bytes as f64 / 1024.),
        _ => format!("{:.1} MiB", bytes as f64 / 1048576.),
    }
}

fn row_bounds(index: usize, height: i32) -> (i32, i32) {
    let line = ((height - 165) / ROWS as i32).clamp(26, 34);
    let gap = if index >= 6 {
        20
    } else if index >= 4 {
        10
    } else {
        0
    };
    (132 + index as i32 * line + gap, line)
}

impl Ui {
    pub(crate) fn inspector_open(&self) -> bool {
        self.inspector.open
    }

    pub(crate) fn set_inspector_open(&mut self, open: bool) {
        if self.inspector.open == open {
            return;
        }
        self.inspector.open = open;
        if self.wrap_modes().contains(&true) || !self.window.shown() {
            // Changing a wrapped pane's width reflows the buffer. Do that once.
            self.inspector.slide.settle(open);
        } else if self.inspector.slide.start(open) {
            self.project.request_frame();
        }
        self.layout();
        self.window.redraw();
        if open && self.review_mode().is_some() {
            self.notice("File Inspector will return after file review.");
        } else if open
            && self.inspector_width(
                self.editor_at(false).x(),
                self.window.h() - FOOTER - self.dock_height(),
            ) == 0
        {
            self.notice("File Inspector will appear when there’s more room.");
        }
    }

    pub(crate) fn inspect_document(&mut self, doc: &Document, icon: FileIcon, language: &str) {
        self.inspector
            .refresh(doc, icon, language, self.word_wrap[0]);
    }

    fn inspector_width(&self, left: i32, bottom: i32) -> i32 {
        if self.workbench_active
            || self.writing.get()
            || self.large_mode
            || self.review_mode().is_some()
        {
            return 0;
        }
        panel_width(self.window.w() - left, bottom - self.tab_height)
    }

    pub(super) fn place_inspector(&mut self, left: i32, bottom: i32) -> i32 {
        if self.inspector.slide.fraction == 0. && !self.inspector.background.visible() {
            return self.window.w();
        }
        let width = self.inspector_width(left, bottom);
        let release = width == 0 && self.inspector.buttons().any(|b| b.has_focus());
        let end = self.inspector.place(
            self.window.w(),
            self.tab_height,
            width,
            bottom - self.tab_height,
        );
        if release && !self.workbench_active {
            let _ = self.editor.take_focus();
        }
        end
    }

    pub(super) fn document_right(&self) -> i32 {
        if self.inspector.background.visible() {
            self.inspector.background.x()
        } else {
            self.window.w()
        }
    }

    pub(crate) fn inspector_target(&self) -> Option<(fltk::widget::Widget, bool)> {
        if !self.inspector.open || !self.inspector.background.visible() {
            return None;
        }
        let target = self.inspector.buttons().find(|b| b.active())?;
        Some((
            target.as_base_widget(),
            self.inspector.buttons().any(|b| b.has_focus()),
        ))
    }

    pub(crate) fn move_inspector_focus(&self, reverse: bool) {
        let mut buttons: Vec<_> = self
            .inspector
            .buttons()
            .filter(|b| b.visible_r() && b.active_r())
            .cloned()
            .collect();
        if reverse {
            buttons.reverse();
        }
        if let Some(at) = buttons.iter().position(|b| b.has_focus()) {
            appearance::reveal_focus();
            let next = (at + 1) % buttons.len();
            let _ = buttons[next].take_focus();
        }
    }

    #[cfg(any(target_os = "macos", windows))]
    pub(crate) fn focused_inspector(&self) -> Option<(usize, String)> {
        self.inspector
            .buttons()
            .find(|b| b.visible_r() && b.has_focus())
            .map(|b| {
                (
                    b.as_widget_ptr() as usize,
                    format!("File Inspector, {}", b.label()),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_paths_keep_the_nearest_folders_and_never_expose_private_metadata() {
        let path = Path::new("work")
            .join("workspace")
            .join("users")
            .join("sample")
            .join("reference.txt");
        let file = Identity::new("reference.txt", Some(&path), false);
        assert_eq!(
            file.short_location(),
            Path::new("…")
                .join("users")
                .join("sample")
                .to_string_lossy()
        );
        assert_eq!(file.location(), path.parent().unwrap().to_string_lossy());
        let private = Identity::new("reference.txt", Some(&path), true);
        assert_eq!(private.name, "Private tab");
        assert!(private.path.is_none());
        assert_eq!(private.short_location(), "No recovery or history");
        assert_eq!(private.short_location(), private.location());
    }

    #[test]
    fn adaptive_inspector_preserves_editor_space_and_access_to_every_control() {
        for space in 0..1800 {
            let w = panel_width(space, MIN_HEIGHT);
            if space < MIN_WIDTH + EDITOR_SPACE {
                assert_eq!(w, 0);
            } else {
                assert!((MIN_WIDTH..=MAX_WIDTH).contains(&w));
                assert!(space - w >= EDITOR_SPACE);
            }
        }
        assert_eq!(panel_width(1200, MIN_HEIGHT - 1), 0);
        for h in MIN_HEIGHT..=1080 {
            let mut end = 130;
            for n in 0..ROWS {
                let (top, row) = row_bounds(n, h);
                assert!(top >= end && row >= 26);
                end = top + row;
            }
            assert!(end <= h);
        }
    }

    #[test]
    fn byte_labels_keep_the_normalized_buffer_unit() {
        assert_eq!(buffer_size(1), "1 byte");
        assert_eq!(buffer_size("न".len() as i32), "3 bytes");
        assert_eq!(buffer_size(3072), "3.0 KiB");
        assert_eq!(buffer_size(16 << 20), "16.0 MiB");
    }
}
