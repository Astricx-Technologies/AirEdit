//! Transient paste and selection controls. The read-only editor exists only
//! after the user asks for a preview. It never becomes a document tab.
use super::*;
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Event {
    Preview,
    Next,
    Apply,
    Undo,
    Dismiss,
    Expire,
}

pub(crate) struct Card {
    pub group: Group,
    surface: Frame,
    pad: Option<CodePad>,
    secondary: Button,
    primary: Button,
    option: Option<Button>,
    pub receipt: bool,
    last: (i32, i32, i32, i32),
}

const DISMISS_WIDTH: i32 = 76;
const ACTION_WIDTH: i32 = 124;
const ACTIONS_INSET: i32 = ACTION_WIDTH + 4 + DISMISS_WIDTH + 8;

impl Card {
    pub const MIN_HINT_WIDTH: i32 = 420;

    pub fn create(
        window: &Window,
        colors: &Colors,
        sender: app::Sender<Message>,
        token: u64,
        labels: (&str, &str),
        mode: Event,
        content: Option<(&str, &str)>,
    ) -> Self {
        let (title, option) = labels;
        let preview = content.is_some();
        let receipt = mode == Event::Undo;
        let (mut group, mut surface) = start(window);
        let theme = colors.clone();
        let valid_json = title.ends_with("Valid JSON");
        let label = if valid_json { "Format preview" } else { title }.to_owned();
        surface.draw(move |f| {
            let p = theme.get();
            let (x, y, w, h) = (f.x(), f.y(), f.w(), f.h());
            let r = if preview { 0 } else { 11 };
            d::set_draw_color(p.line);
            appearance::fill_rounded(x, y, w, h, r);
            d::set_draw_color(if preview { p.chrome } else { p.paper });
            appearance::fill_rounded(x + 1, y + 1, w - 2, h - 2, r);
            let icon = if receipt {
                Control::Check
            } else if valid_json || label.contains("JSON") {
                Control::Pairing
            } else {
                Control::Clipboard
            };
            icon.draw(
                (x + 22, y + 22),
                crate::icons::Size::Standard,
                p.theme,
                p.accent,
                false,
            );
            text(
                &label,
                (
                    x + 40,
                    y,
                    if preview {
                        w - 50
                    } else {
                        (w - 46 - ACTIONS_INSET).max(1)
                    },
                    44,
                ),
                Font::HelveticaBold,
                13,
                p.ink,
            );
            if preview {
                if valid_json && w >= 294 {
                    let green = Color::from_rgb(11, 160, 109);
                    let ink = appearance::legible(green, p.chrome);
                    d::set_draw_color(Color::color_average(green, p.paper, 0.13));
                    appearance::fill_rounded(x + w - 122, y + 10, 110, 25, 7);
                    Control::Check.draw(
                        (x + w - 107, y + 22),
                        crate::icons::Size::Compact,
                        p.theme,
                        ink,
                        false,
                    );
                    text(
                        "Valid JSON",
                        (x + w - 94, y + 10, 82, 25),
                        Font::Helvetica,
                        12,
                        ink,
                    );
                }
                d::set_draw_color(p.line);
                appearance::fill_rounded(x + 12, y + 46, w - 24, h - 108, 8);
                d::set_draw_color(p.paper);
                appearance::fill_rounded(x + 13, y + 47, w - 26, h - 110, 7);
            }
        });
        let pad = content.map(|(value, styles)| {
            let mut pane = CodePad::with_wrap(
                colors,
                Rc::new(crate::buffer::Buffer::new(value, false)),
                false,
            );
            pane.styles.set_text(styles);
            pane.apply_theme(colors.get());
            pane.protect(colors, sender);
            pane
        });
        let control = |name: &str, event: Event, primary: bool| {
            let mut item = button(
                name,
                None,
                if primary {
                    ButtonLook::Primary
                } else {
                    ButtonLook::Quiet
                },
                colors,
            );
            item.set_callback(move |_| sender.send(Message::Lens(token, event)));
            item
        };
        let option = (!option.is_empty()).then(|| {
            let label = option
                .strip_prefix("JSON · ")
                .or_else(|| option.strip_prefix("TSV → "))
                .unwrap_or(option);
            let mut choice = control(&format!("{label}  ⌄"), Event::Next, false);
            choice.set_tooltip("Try the next preview option");
            choice
        });
        let secondary = control(
            if preview { "Cancel" } else { "Dismiss" },
            Event::Dismiss,
            false,
        );
        let primary = control(
            if receipt {
                "Undo"
            } else if preview {
                "Apply"
            } else {
                "Preview format"
            },
            mode,
            preview,
        );
        end(window, &mut group);
        Self {
            group,
            surface,
            pad,
            secondary,
            primary,
            option,
            receipt,
            last: Default::default(),
        }
    }
    pub fn place(&mut self, editor: &fltk::text::TextEditor, bounds: Option<(i32, i32, i32, i32)>) {
        let (left, top, width, height) = (editor.x(), editor.y(), editor.w(), editor.h());
        // A split or a sidebar can narrow the editor while a hint is open.
        if self.pad.is_none() && !self.receipt && width < Self::MIN_HINT_WIDTH {
            self.group.hide();
            self.last = Default::default();
            return;
        }
        let area = if self.pad.is_some() {
            let w = (width * 43 / 100).clamp(344, 620).min(width.max(1));
            bounds.unwrap_or((left + width - w, top, w, height))
        } else {
            let w = (width - 16).clamp(1, 450);
            let (_, y) = editor.position_to_xy(editor.insert_position());
            (
                left + if self.receipt {
                    (width - w) / 2
                } else {
                    (width - w - 6).clamp(3, 52)
                },
                if self.receipt {
                    top + height - 60
                } else if y + 82 > top + height {
                    (y - 55).max(top + 4)
                } else {
                    (y + 32).max(top + 4)
                },
                w,
                46,
            )
        };
        if self.last == area {
            return;
        }
        let entering = self.last.2 == 0;
        self.last = area;
        let (x, y, w, h) = area;
        self.group.resize(x, y, w, h);
        self.surface.resize(x, y, w, h);
        if let Some(pad) = &mut self.pad {
            pad.editor
                .resize(x + 18, y + 54, (w - 36).max(1), (h - 124).max(1));
            self.primary.resize(x + w - 118, y + h - 45, 102, 29);
            self.secondary.resize(x + w - 205, y + h - 45, 82, 29);
            if let Some(option) = self.option.as_mut() {
                option.resize(x + 12, y + h - 45, (w - 229).clamp(1, 166), 29);
            }
        } else {
            self.primary
                .resize(x + w - ACTIONS_INSET, y + 8, ACTION_WIDTH, 30);
            self.secondary
                .resize(x + w - 8 - DISMISS_WIDTH, y + 8, DISMISS_WIDTH, 30);
        }
        if entering {
            self.group.show();
            if self.pad.is_some() {
                crate::motion::enter(&self.group, 34, 0);
            } else {
                crate::motion::enter(&self.group, 0, 7);
            }
        }
    }
    pub fn close(mut self, window: &mut Window) {
        self.pad.take();
        self.group.hide();
        window.remove(&self.group);
        app::delete_widget(self.group);
    }
}
