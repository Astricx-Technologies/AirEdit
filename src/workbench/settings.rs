use super::*;
mod appearance_controls;
use crate::session::Theme;
use appearance_controls as controls;
use std::cell::Cell;

type ShortcutRow = (String, Control, Vec<&'static str>);
const KEY_ROW: i32 = 32;
const NAV_STEP: i32 = 37;
const NAV_GAP: i32 = 4;
const GLOBAL_KEY: &str = "Global scratchpad shortcut…";

#[derive(Clone)]
pub struct SettingsState {
    pub reveal: Rc<Cell<Option<Setting>>>,
    pub region: Rc<Cell<(i32, i32, i32, i32)>>,
    pub offset: Rc<std::cell::Cell<i32>>,
    pub editing: Rc<std::cell::Cell<[bool; 7]>>,
    pub theme: Rc<std::cell::Cell<Theme>>,
    pub font: Rc<RefCell<String>>,
    pub size: Rc<std::cell::Cell<i32>>,
    pub compact: Rc<std::cell::Cell<bool>>,
    pub accent: Rc<std::cell::Cell<Option<u32>>>,
    pub spacing: Rc<std::cell::Cell<i32>>,
    pub ligatures: Rc<std::cell::Cell<bool>>,
    pub reduce_motion: Rc<std::cell::Cell<bool>>,
    pub updates: Rc<Cell<bool>>,
    pub capture_key: Rc<Cell<Option<char>>>,
    pub capture_unavailable: Rc<Cell<bool>>,
    key_rows: Rc<RefCell<Vec<ShortcutRow>>>,
    update_hints: Rc<Cell<bool>>,
    pub ask_before_quit: Rc<Cell<bool>>,
    pub recover_json: Rc<Cell<bool>>,
    pub clip_history: Rc<Cell<bool>>,
    pub update_status: Rc<Cell<&'static str>>,
    pub minimap: Rc<std::cell::Cell<bool>>,
}

#[cfg(any(windows, target_os = "macos"))]
impl SettingsState {
    pub(crate) fn accessible_label(&self, name: String) -> String {
        if let Some((color, _)) = ACCENTS.iter().find(|(_, label)| *label == name) {
            let selected = self.accent.get().unwrap_or(ACCENTS[0].0) == *color;
            return format!("{name} accent{}", if selected { ", selected" } else { "" });
        }
        let state = match name.as_str() {
            GLOBAL_KEY if self.capture_unavailable.get() => return format!("{name}, unavailable"),
            GLOBAL_KEY => {
                return format!(
                    "{name}, {}",
                    self.capture_key.get().map_or("off", crate::capture::label)
                );
            }
            "Editor font" => return format!("{name}, {}", self.font.borrow().trim()),
            "Decrease font size" | "Increase font size" | "Reset" => {
                return format!("{name}, {} points", self.size.get());
            }
            "Decrease line height" | "Increase line height" => {
                return format!(
                    "{name}, {:.2} times",
                    1.0 + self.spacing.get() as f32 / self.size.get() as f32
                );
            }
            "Compact" | "Comfortable" if self.compact.get() == (name == "Compact") => {
                return format!("{name}, selected");
            }
            "System" | "Light" | "Dark"
                if matches!(
                    (name.as_str(), self.theme.get()),
                    ("Light", Theme::White) | ("Dark", Theme::Slate) | ("System", Theme::System)
                ) =>
            {
                return format!("{name}, selected");
            }
            "Font ligatures" => Some(self.ligatures.get()),
            "Reduce motion" => Some(self.reduce_motion.get()),
            "Check for Updates…" if !self.update_status.get().is_empty() => {
                return format!("{name} {}", self.update_status.get());
            }
            "Check daily for updates" => Some(self.updates.get()),
            QUIT_PROMPT => Some(self.ask_before_quit.get()),
            JSON_RECOVERY => Some(self.recover_json.get()),
            CLIP_HISTORY => Some(self.clip_history.get()),
            "Minimap" => Some(self.minimap.get()),
            _ => OPTIONS[0]
                .iter()
                .position(|(label, _, _)| *label == name)
                .map(|index| self.editing.get()[index]),
        };
        if let Some(on) = state {
            format!("{name}, {}", if on { "on" } else { "off" })
        } else {
            name
        }
    }
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            reveal: Default::default(),
            offset: Default::default(),
            region: Default::default(),
            editing: Default::default(),
            theme: Rc::new(std::cell::Cell::new(Theme::White)),
            font: Rc::new(RefCell::new("JetBrains Mono".into())),
            size: Rc::new(std::cell::Cell::new(15)),
            compact: Rc::new(std::cell::Cell::new(false)),
            accent: Rc::new(std::cell::Cell::new(None)),
            spacing: Rc::new(std::cell::Cell::new(0)),
            ligatures: Default::default(),
            reduce_motion: Rc::new(std::cell::Cell::new(false)),
            updates: Default::default(),
            capture_key: Default::default(),
            capture_unavailable: Default::default(),
            key_rows: Default::default(),
            update_hints: Default::default(),
            ask_before_quit: Default::default(),
            recover_json: Default::default(),
            clip_history: Default::default(),
            update_status: Default::default(),
            minimap: Rc::new(std::cell::Cell::new(false)),
        }
    }
}

const ACCENTS: [(u32, &str); 8] = [
    (0x007aff, "Blue"),
    (0x8c51da, "Purple"),
    (0xe74591, "Pink"),
    (0xef5149, "Red"),
    (0xf59031, "Orange"),
    (0xf6bd23, "Yellow"),
    (0x40b861, "Green"),
    (0x15aaae, "Teal"),
];

#[cfg(test)]
#[test]
fn selected_labels_reach_contrast_target_with_each_accent() {
    for theme in [Theme::White, Theme::Slate, Theme::HighContrast] {
        let p = crate::appearance::Palette::new(theme);
        for (value, name) in ACCENTS {
            let accent = Color::from_hex(value);
            for (preferred, bg) in [
                (accent, p.focus),
                (accent, p.paper),
                (Color::White, accent),
                (accent, Color::color_average(p.paper, accent, 0.81)),
            ] {
                let ink = appearance::legible(preferred, bg);
                let contrast = |c| crate::appearance::luminance(c) + 0.05;
                let a = contrast(ink);
                let b = contrast(bg);
                assert!(a.max(b) / a.min(b) >= 4.5, "{name} on {}", theme.label());
            }
        }
    }
}

const NAV: [(&str, Control); 7] = [
    ("Appearance", Control::Appearance),
    ("Editor", Control::Code),
    ("Files & Encoding", Control::Document),
    ("Languages", Control::Languages),
    ("Keyboard Shortcuts", Control::Keyboard),
    ("Git", Control::Branch),
    ("Advanced", Control::Sliders),
];

const APPEARANCE: [(&str, Control); 10] = [
    ("Theme", Control::Appearance),
    ("Accent color", Control::Palette),
    ("UI density", Control::Density),
    ("Font", Control::Font),
    ("Font size", Control::FontSize),
    ("Line height", Control::LineHeight),
    ("Ligatures", Control::Ligatures),
    ("Reduce motion", Control::Motion),
    ("Minimap", Control::Minimap),
    ("Additional themes", Control::Palette),
];
const CLIP_HISTORY: &str = "Automatic clipboard history";
const QUIT_PROMPT: &str = "Ask before quitting with unsaved edits";
const JSON_RECOVERY: &str = "Recover JSON Tools input";
type OptionRow = (&'static str, Action, Control);
const OPTIONS: [&[OptionRow]; NAV.len() - 1] = [
    &[
        ("Word wrap", Action::ToggleWrap, Control::Wrap),
        ("Auto indentation", Action::ToggleIndent, Control::Indent),
        (
            "Pair brackets and quotes",
            Action::TogglePairing,
            Control::Pairing,
        ),
        ("Highlight matches", Action::ToggleMatches, Control::Search),
        ("Smart paste", Action::TogglePasteHints, Control::Clipboard),
        ("Indentation guides", Action::ToggleGuides, Control::Guides),
        (
            "Visible whitespace",
            Action::ToggleWhitespace,
            Control::Whitespace,
        ),
    ],
    &[
        (
            "Open with Encoding…",
            Action::OpenEncoded,
            Control::Document,
        ),
        ("Open Folder…", Action::OpenFolder, Control::OpenFolder),
        (JSON_RECOVERY, Action::ToggleJsonRecovery, Control::Pairing),
        (QUIT_PROMPT, Action::ToggleQuitPrompt, Control::Save),
        (
            CLIP_HISTORY,
            Action::ToggleClipboardHistory,
            Control::Clipboard,
        ),
    ],
    &[
        (
            "Select language for the open document…",
            Action::SelectLanguage,
            Control::Languages,
        ),
        ("Open JSON Tools", Action::JsonTools, Control::Pairing),
    ],
    &[
        (
            "Change shortcut profile…",
            Action::SelectProfile,
            Control::Keyboard,
        ),
        ("Remap a shortcut…", Action::Remap, Control::Keyboard),
        (
            "Reset custom shortcuts…",
            Action::ResetBindings,
            Control::History,
        ),
        (GLOBAL_KEY, Action::CaptureKey, Control::Note),
        ("Open command palette", Action::Commands, Control::Commands),
    ],
    &[
        ("Git History", Action::GitHistory, Control::History),
        ("Git Changes", Action::GitChanges, Control::Branch),
    ],
    &[
        ("Check for Updates…", Action::CheckUpdates, Control::Reload),
        (
            "Check daily for updates",
            Action::ToggleUpdates,
            Control::History,
        ),
        (
            "Import custom theme…",
            Action::ImportTheme,
            Control::Palette,
        ),
        (
            "Third-party Icon Licenses",
            Action::IconLicenses,
            Control::Document,
        ),
    ],
];

/// A search result points at a control, never directly to the action it changes.
#[derive(Clone, Copy, Debug)]
pub struct Setting {
    section: usize,
    row: Option<usize>,
    pub name: &'static str,
    pub icon: Control,
}

impl Setting {
    pub fn category(self) -> &'static str {
        NAV[self.section].0
    }

    pub fn all() -> impl Iterator<Item = Self> {
        NAV.into_iter()
            .enumerate()
            .flat_map(|(section, (name, icon))| {
                let rows = match section {
                    0 => APPEARANCE.len(),
                    n => OPTIONS[n - 1].len(),
                };
                std::iter::once(Self {
                    section,
                    row: None,
                    name,
                    icon,
                })
                .chain((0..rows).map(move |row| {
                    let (name, icon) = if section == 0 {
                        APPEARANCE[row]
                    } else {
                        let (name, _, icon) = OPTIONS[section - 1][row];
                        (name, icon)
                    };
                    Self {
                        section,
                        row: Some(row),
                        name,
                        icon,
                    }
                }))
            })
    }
}

pub(super) fn create(
    window: &Window,
    colors: &Colors,
    sender: app::Sender<Message>,
    state: SettingsState,
    profile: Rc<Cell<crate::session::Profile>>,
    library: &crate::recipe::Library,
) -> Page {
    let (mut group, paper) = start(window);
    let mut shade = paper;
    let mut paper = Frame::new(0, 0, 0, 0, None);
    let bounds = Rc::new(std::cell::Cell::new((0, 0, 0, 0)));
    let hit = bounds.clone();
    // A single native alpha tile over a freshly painted client. On partial
    // widget updates the pixels behind the sheet are already tinted.
    let backdrop = colors.clone();
    let mut tint =
        fltk::image::RgbImage::new(&[22, 38, 63, 43], 1, 1, fltk::enums::ColorDepth::Rgba8).ok();
    shade.draw(move |f| {
        if backdrop.get().theme == Theme::HighContrast
            || !f
                .window()
                .is_some_and(|w| w.damage_type().contains(fltk::enums::Damage::All))
            || !d::can_do_alpha_blending()
        {
            return;
        }
        if let Some(image) = &mut tint {
            if (image.w(), image.h()) != (f.w(), f.h()) {
                image.scale(f.w(), f.h(), false, true);
            }
            image.draw(f.x(), f.y(), f.w(), f.h());
        }
    });
    shade.super_handle_first(false);
    shade.handle(move |_, event| {
        use fltk::enums::Event;
        if event == Event::Push {
            let (x, y, w, h) = hit.get();
            if !(x..x + w).contains(&app::event_x()) || !(y..y + h).contains(&app::event_y()) {
                sender.send(Message::DismissSettings);
            }
        }
        matches!(
            event,
            Event::Push | Event::Released | Event::MouseWheel | Event::Drag | Event::Move
        )
    });
    let surface_colors = colors.clone();
    paper.draw(move |card| {
        let p = surface_colors.get();
        let (x, y, w, h) = (card.x(), card.y(), card.w(), card.h());
        d::set_draw_color(Color::color_average(p.ink, p.paper, 0.085));
        appearance::fill_rounded(x - 2, y + 3, w + 4, h + 2, 12);
        d::set_draw_color(p.line);
        appearance::fill_rounded(x - 1, y - 1, w + 2, h + 2, 11);
        d::set_draw_color(p.paper);
        appearance::fill_rounded(x, y, w, h, 10);
    });
    let mut bar = ui::label("");
    let title_colors = colors.clone();
    bar.draw(move |header| {
        let p = title_colors.get();
        let (x, y, w, h) = (header.x(), header.y(), header.w(), header.h());
        Control::Gear.draw(
            (x + 24, y + h / 2),
            crate::icons::Size::Standard,
            p.theme,
            p.muted,
            false,
        );
        text(
            "Settings",
            (x + 42, y, w - 90, h),
            Font::HelveticaBold,
            15,
            p.ink,
        );
        d::set_draw_color(p.line);
        d::draw_line(x, y + h - 1, x + w - 1, y + h - 1);
    });
    let mut search = button(
        "Search settings",
        Some(Control::Search),
        ButtonLook::Quiet,
        colors,
    );
    search.set_tooltip(
        &Action::Find.tooltip("Find a setting and jump to its control", profile.get()),
    );
    search.set_callback(move |_| sender.send(Message::SearchSettings));
    let mut dismiss = button("", Some(Control::Close), ButtonLook::Quiet, colors);
    ui::name_icon_button(&mut dismiss, "Close settings", "Close settings (Esc)");
    dismiss.set_callback(move |_| sender.send(Message::DismissSettings));
    let mut nav_surface = Frame::new(0, 0, 0, 0, None);
    let palette = colors.clone();
    nav_surface.draw(move |frame| {
        let p = palette.get();
        d::set_draw_color(p.chrome);
        appearance::fill_rounded(frame.x(), frame.y(), frame.w(), frame.h(), 8);
        d::draw_rectf(frame.x(), frame.y(), frame.w(), frame.h() - 8);
        d::draw_rectf(frame.x() + 8, frame.y() + 8, frame.w() - 8, frame.h() - 8);
        d::set_draw_color(p.line);
        d::draw_line(
            frame.x() + frame.w() - 1,
            frame.y(),
            frame.x() + frame.w() - 1,
            frame.y() + frame.h(),
        );
    });
    let mut viewport = fltk::group::Scroll::new(0, 0, 0, 0, None);
    // All settings controls fit the minimum window width. Section entrance
    // motion must not flash a second scrollbar during horizontal offsets.
    viewport.set_type(fltk::group::ScrollType::Vertical);
    viewport.set_scrollbar_size(9);
    crate::motion::PixelWheel::bind(&mut viewport);
    viewport.set_frame(FrameType::FlatBox);
    let mut appearance = Group::new(0, 0, 0, 0, None);
    let selection = Rc::new(std::cell::Cell::new(0));
    let mut labels: Vec<_> = APPEARANCE
        .into_iter()
        .map(|(title, icon)| {
            let mut label = ui::label(title);
            let colors = colors.clone();
            label.super_draw(false);
            label.draw(move |label| {
                let p = colors.get();
                option_icon(icon, label.x() + 9, label.y() + label.h() / 2, p, false);
                text(
                    title,
                    (label.x() + 24, label.y(), label.w() - 24, label.h()),
                    Font::HelveticaBold,
                    13,
                    p.ink,
                );
            });
            label
        })
        .collect();
    let mut themes = Vec::new();
    let mut previews = Vec::new();
    for (theme, name) in [
        (Theme::System, "System"),
        (Theme::White, "Light"),
        (Theme::Slate, "Dark"),
    ] {
        let mut enabled = action(
            name,
            None,
            ButtonLook::Outline,
            colors,
            sender,
            Action::Theme(theme),
        );
        let active = state.theme.clone();
        let palette = colors.clone();
        enabled.draw(move |widget| {
            controls::segment(
                widget,
                palette.get(),
                active.get() == theme,
                theme == Theme::System,
                theme == Theme::Slate,
            );
        });
        themes.push(enabled);
        let mut preview = action(
            "",
            Some(Control::Appearance),
            ButtonLook::Quiet,
            colors,
            sender,
            Action::Theme(theme),
        );
        let active = state.theme.clone();
        let palette = colors.clone();
        ui::name_icon_button(&mut preview, name, name);
        preview.draw(move |widget| {
            controls::preview(widget, palette.get(), theme, active.get() == theme);
        });
        previews.push(preview);
    }
    let mut accents: Vec<_> = ACCENTS
        .into_iter()
        .map(|(value, name)| {
            let mut swatch = action(
                "",
                Some(Control::Unsaved),
                ButtonLook::Quiet,
                colors,
                sender,
                Action::Accent(value),
            );
            ui::name_icon_button(&mut swatch, name, name);
            let accent = state.accent.clone();
            let palette = colors.clone();
            swatch.draw(move |widget| {
                let p = palette.get();
                let x = widget.x() + widget.w() / 2 - 8;
                let y = widget.y() + widget.h() / 2 - 8;
                let selected = accent.get().unwrap_or(0x007aff) == value;
                let focused = appearance::focused(widget);
                // Redraw the whole swatch on focus loss, including the old ring.
                d::set_draw_color(p.paper);
                d::draw_rectf(widget.x(), widget.y(), widget.w(), widget.h());
                if selected || focused {
                    appearance::disc(x + 8, y + 8, 12, if focused { p.ink } else { p.accent });
                    appearance::disc(x + 8, y + 8, if selected { 10 } else { 11 }, p.paper);
                }
                appearance::disc(x + 8, y + 8, 8, Color::from_hex(value));
            });
            swatch
        })
        .collect();
    let density = state.compact.clone();
    let palette = colors.clone();
    let mut compact = action(
        "Compact",
        None,
        ButtonLook::Outline,
        colors,
        sender,
        Action::Density(true),
    );
    let mut comfortable = action(
        "Comfortable",
        None,
        ButtonLook::Outline,
        colors,
        sender,
        Action::Density(false),
    );
    for (widget, value) in [(&mut compact, true), (&mut comfortable, false)] {
        let density = density.clone();
        let palette = palette.clone();
        widget.draw(move |widget| {
            controls::segment(widget, palette.get(), density.get() == value, value, !value);
        });
    }
    let mut font = action(
        "Editor font",
        None,
        ButtonLook::Menu,
        colors,
        sender,
        Action::SelectFont,
    );
    let family = state.font.clone();
    let palette = colors.clone();
    font.draw(move |widget| {
        let p = palette.get();
        let (x, y, w, h) = (widget.x(), widget.y(), widget.w(), widget.h());
        let focused = appearance::focused(widget);
        controls::surface((x, y, w, h), 6, if focused { p.accent } else { p.line });
        let inset = if focused { 2 } else { 1 };
        controls::surface(
            (x + inset, y + inset, w - 2 * inset, h - 2 * inset),
            5,
            if appearance::hovered(widget) {
                p.chrome
            } else {
                p.paper
            },
        );
        d::set_font(Font::Helvetica, 13);
        let name = family.borrow();
        text(
            &ui::title_prefix(name.trim(), w - 32),
            (x + 10, y, w - 30, h),
            Font::Helvetica,
            13,
            p.ink,
        );
        Control::Down.draw(
            (widget.x() + widget.w() - 12, widget.y() + widget.h() / 2),
            crate::icons::Size::Compact,
            p.theme,
            p.muted,
            false,
        );
    });
    let size_state = state.size.clone();
    let mut size = ui::label("");
    let palette = colors.clone();
    size.draw(move |frame| {
        controls::value(frame, &format!("{} pt", size_state.get()), palette.get());
    });
    let mut lower = action(
        "−",
        None,
        ButtonLook::Outline,
        colors,
        sender,
        Action::FontDecrease,
    );
    let mut higher = action(
        "+",
        None,
        ButtonLook::Outline,
        colors,
        sender,
        Action::FontIncrease,
    );
    let mut reset = action(
        "Reset",
        None,
        ButtonLook::Quiet,
        colors,
        sender,
        Action::FontReset,
    );
    let mut spacing = ui::label("");
    let line_space = state.spacing.clone();
    let font_size = state.size.clone();
    let palette = colors.clone();
    spacing.draw(move |frame| {
        let value = 1.0 + f64::from(line_space.get()) / f64::from(font_size.get());
        controls::value(frame, &format!("{value:.2}×"), palette.get());
    });
    let mut tighter = action(
        "−",
        None,
        ButtonLook::Outline,
        colors,
        sender,
        Action::LineSpacing(-1),
    );
    let mut taller = action(
        "+",
        None,
        ButtonLook::Outline,
        colors,
        sender,
        Action::LineSpacing(1),
    );
    for (stepper, label, increase, value, min, max) in [
        (&mut lower, "Decrease font size", false, &state.size, 10, 30),
        (&mut higher, "Increase font size", true, &state.size, 10, 30),
        (
            &mut tighter,
            "Decrease line height",
            false,
            &state.spacing,
            0,
            9,
        ),
        (
            &mut taller,
            "Increase line height",
            true,
            &state.spacing,
            0,
            9,
        ),
    ] {
        stepper.set_label(label);
        if min == 0 {
            stepper.set_tooltip(label);
        }
        let v = value.clone();
        let palette = colors.clone();
        stepper.draw(move |button| {
            let enabled = if increase {
                v.get() < max
            } else {
                v.get() > min
            };
            controls::step(button, palette.get(), increase, enabled);
        });
    }
    let mut sample = ui::label("");
    let palette = colors.clone();
    let (pt, space) = (state.size.clone(), state.spacing.clone());
    sample.draw(move |frame| controls::code_sample(frame, pt.get(), space.get(), palette.get()));
    let mut separators: Vec<_> = (0..4)
        .map(|_| {
            let mut rule = ui::label("");
            let palette = colors.clone();
            rule.draw(move |line| {
                d::set_draw_color(palette.get().line);
                d::draw_rectf(line.x(), line.y(), line.w(), 1);
            });
            rule
        })
        .collect();
    let mut toggles: Vec<_> = [
        (
            "Font ligatures",
            Action::ToggleLigatures,
            state.ligatures.clone(),
        ),
        (
            "Reduce motion",
            Action::ToggleMotion,
            state.reduce_motion.clone(),
        ),
        ("Minimap", Action::ToggleMinimap, state.minimap.clone()),
    ]
    .into_iter()
    .map(|(name, handler, checked)| {
        let mut toggle = action(
            "",
            Some(Control::Checkbox),
            ButtonLook::Quiet,
            colors,
            sender,
            handler,
        );
        let hint = if handler == Action::ToggleLigatures {
            "Ligatures for the bundled font. Installed fonts use their own defaults."
        } else {
            name
        };
        ui::name_icon_button(&mut toggle, name, &handler.tooltip(hint, profile.get()));
        let palette = colors.clone();
        let animated = Rc::new(std::cell::Cell::new(crate::motion::Hover::at(
            checked.get(),
        )));
        toggle.draw(move |toggle| {
            let p = palette.get();
            let (x, y) = (toggle.x() + 2, toggle.y() + 3);
            crate::motion::Hover::retarget(&animated, toggle, checked.get());
            let focused = appearance::focused(toggle);
            d::set_draw_color(if focused { p.accent } else { p.paper });
            appearance::fill_rounded(x - 2, y - 2, 43, 26, 13);
            d::set_draw_color(p.paper);
            appearance::fill_rounded(x - 1, y - 1, 41, 24, 12);
            appearance::settings_switch(x, y, animated.get().value(), p);
        });
        toggle
    })
    .collect();
    let mut more = action(
        "Theme options…",
        Some(Control::Appearance),
        ButtonLook::Quiet,
        colors,
        sender,
        Action::SelectTheme,
    );
    appearance.end();

    // Give each section its own scroll child. Resizing a shared parent on
    // navigation makes FLTK scale the rows (including hidden sections)
    // against stale bounds. The shortcut list must move with its controls.

    let mut other: Vec<_> = OPTIONS
        .into_iter()
        .enumerate()
        .map(|(section, rows)| {
            let mut column = Group::new(0, 0, 0, 0, None);
            let buttons: Vec<_> = rows
                .iter()
                .copied()
                .enumerate()
                .map(|(row, (name, action_id, icon))| {
                    let mut item = action(name, None, ButtonLook::Quiet, colors, sender, action_id);
                    if !action_id.hint(profile.get()).is_empty() || item.tooltip().is_some() {
                        item.set_tooltip(&action_id.tooltip(name, profile.get()));
                    }
                    let palette = colors.clone();
                    let editing = state.editing.clone();
                    let capture_key = state.capture_key.clone();
                    let capture_unavailable = state.capture_unavailable.clone();
                    let update_status = state.update_status.clone();
                    let switch = match action_id {
                        Action::ToggleUpdates => {
                            item.set_tooltip("Check astricx.com once a day. Downloads are always manual.");
                            Some((state.updates.clone(), "Checks astricx.com. You install updates manually."))
                        }
                        Action::ToggleClipboardHistory => {
                            item.set_tooltip("Remember up to 20 copies and cuts from regular editor tabs in this window. Private tabs are excluded. Turn off to clear.");
                            Some((state.clip_history.clone(), "This window only. Excludes private tabs."))
                        }
                        Action::ToggleQuitPrompt => {
                            item.set_tooltip("Ask before leaving edits in recovery. Only Save writes changes to your files.");
                            Some((state.ask_before_quit.clone(), "Confirm before leaving edits in recovery."))
                        }
                        Action::ToggleJsonRecovery => {
                            item.set_tooltip("Store edited input locally and reopen it as an unsaved JSON tab after quitting or a crash. Output is excluded.");
                            Some((state.recover_json.clone(), "Keep edited input in local session drafts."))
                        }
                        _ => None,
                    };
                    let profile = profile.clone();
                    let animation = Rc::new(std::cell::Cell::new(crate::motion::Hover::at(
                        if let Some((checked, _)) = &switch {
                            checked.get()
                        } else {
                            section == 0 && editing.get()[row]
                        },
                    )));
                    item.draw(move |b| {
                        let p = palette.get();
                        let (x, y, w, h) = (b.x(), b.y(), b.w(), b.h());
                        let hover = appearance::hovered(b);
                        d::set_draw_color(if hover { p.chrome } else { p.paper });
                        appearance::fill_rounded(x, y, w, h, 7);
                        d::set_draw_color(p.line);
                        d::draw_line(x + 40, y + h - 1, x + w - 12, y + h - 1);
                        option_icon(
                            icon,
                            x + 21,
                            y + h / 2,
                            p,
                            false,
                        );
                        if section == 0 {
                            let description = [
                                "Keep long lines within the editor width.",
                                "Carry indentation to the next line.",
                                "Insert the closing character as you type.",
                                "Mark matching words when you double-click.",
                                "Offer a local preview after a structured paste.",
                                "Show vertical lines between indentation levels.",
                                "Mark spaces and tabs in the editor.",
                            ][row];
                            text(
                                name,
                                (x + 40, y + 6, w - 106, 22),
                                Font::HelveticaBold,
                                14,
                                p.ink,
                            );
                            text(
                                description,
                                (x + 40, y + 28, w - 106, 20),
                                Font::Helvetica,
                                12,
                                p.muted,
                            );
                            let enabled = editing.get()[row];
                            crate::motion::Hover::retarget(&animation, b, enabled);
                            appearance::settings_switch(x + w - 52, y + (h - 22) / 2, animation.get().value(), p);
                        } else if let Some((checked, description)) = &switch {
                            text(
                                name,
                                (x + 40, y + 3, w - 102, 21),
                                Font::Helvetica,
                                14,
                                p.ink,
                            );
                            text(
                                description,
                                (x + 40, y + 23, w - 102, 19),
                                Font::Helvetica,
                                12,
                                p.muted,
                            );
                            crate::motion::Hover::retarget(&animation, b, checked.get());
                            appearance::settings_switch(x + w - 52, y + (h - 22) / 2, animation.get().value(), p);
                        } else {
                            // The global binding runs capture. A remap of the
                            // selector command opens this picker and is listed below.
                            let value = match action_id {
                                Action::SelectProfile => Some(profile.get().label()),
                                Action::CaptureKey if capture_unavailable.get() => Some("Unavailable"),
                                Action::CaptureKey if capture_key.get().is_none() => Some("Off"),
                                _ => None,
                            };
                            let used = if let Some(value) = value {
                                d::set_font(Font::Helvetica, 13);
                                d::set_draw_color(p.muted);
                                let width = d::width(value).ceil() as i32 + 6;
                                d::draw_text2(value, x + w - 40 - width, y, width, h,
                                    Align::Inside | Align::Right);
                                width
                            } else {
                                let key = if action_id == Action::CaptureKey {
                                    capture_key.get().map_or("", crate::capture::label)
                                } else {
                                    action_id.hint(profile.get())
                                };
                                ui::draw_shortcut(key, x + w - 40, y + h / 2, p)
                            };
                            let status = update_status.get();
                            let feedback = action_id == Action::CheckUpdates && !status.is_empty();
                            if feedback {
                                text(
                                    status,
                                    (x + 40, y + 23, w - 83 - used, 19),
                                    Font::Helvetica,
                                    12,
                                    p.muted,
                                );
                            }
                            text(
                                name,
                                (
                                    x + 40,
                                    if feedback { y + 3 } else { y },
                                    (w - 85 - used).max(1),
                                    if feedback { 21 } else { h },
                                ),
                                Font::Helvetica,
                                14,
                                p.ink,
                            );
                            Control::Right.draw(
                                (x + w - 22, y + h / 2),
                                crate::icons::Size::Small,
                                p.theme,
                                p.muted,
                                false,
                            );
                        }
                        if appearance::focused(b) {
                            d::set_draw_color(p.accent);
                            d::draw_rounded_rect(x + 1, y + 1, w - 2, h - 2, 6);
                        }
                    });
                    item
                })
                .collect();
            column.end();
            column.hide();
            (column, buttons)
        })
        .collect();
    let mut section_title = ui::label("");
    let selected = selection.clone();
    let palette = colors.clone();
    section_title.draw(move |frame| {
        let p = palette.get();
        text(
            NAV[selected.get()].0,
            (frame.x(), frame.y(), frame.w(), frame.h()),
            Font::HelveticaBold,
            19,
            p.ink,
        );
    });
    section_title.hide();
    state.refresh_shortcuts(profile.get(), library);
    let mut shortcuts = shortcut_reference(colors, state.key_rows.clone());
    shortcuts.hide();
    viewport.end();
    // Slide the selection behind the labels, independently of keyboard focus.
    let marker = Rc::new(std::cell::Cell::new(0_f32));
    let generation = Rc::new(std::cell::Cell::new(0_u64));
    let mut navigation: Vec<_> = NAV
        .into_iter()
        .enumerate()
        .map(|(index, (title, icon))| {
            let mut button = button(title, None, ButtonLook::Quiet, colors);
            let selected = selection.clone();
            let palette = colors.clone();
            let track = marker.clone();
            button.draw(move |button| {
                let p = palette.get();
                let (x, y, w, h) = (button.x(), button.y(), button.w(), NAV_STEP - NAV_GAP);
                let current = selected.get() == index;
                d::set_draw_color(p.chrome);
                d::draw_rectf(x, y, w, NAV_STEP);
                if !current && appearance::hovered(button) {
                    d::set_draw_color(Color::color_average(p.focus, p.chrome, 0.55));
                    appearance::fill_rounded(x, y, w, h, 7);
                }
                // Paint across the inter-row gap too. Round the marker once in
                // sidebar coordinates so adjacent clips share a single edge.
                let delta =
                    (track.get() * NAV_STEP as f32).round() as i32 - index as i32 * NAV_STEP;
                if delta > -h && delta < NAV_STEP {
                    d::push_clip(x, y, w, NAV_STEP);
                    d::set_draw_color(p.focus);
                    appearance::fill_rounded(x, y + delta, w, h, 7);
                    d::pop_clip();
                }
                if appearance::focused(button) {
                    d::set_draw_color(p.accent);
                    d::draw_rounded_rect(x + 1, y + 1, w - 2, h - 2, 5);
                }
                option_icon(icon, x + 18, y + h / 2, p, current);
                text(
                    title,
                    (x + 34, y, w - 40, h),
                    Font::Helvetica,
                    13,
                    if current {
                        appearance::legible(p.accent, p.focus)
                    } else {
                        p.ink
                    },
                );
            });
            let (mut appearance, mut group, picked) =
                (appearance.clone(), group.clone(), selection.clone());
            let mut columns: Vec<_> = other.iter().map(|(group, _)| group.clone()).collect();
            let mut heading = section_title.clone();
            let mut reference = shortcuts.clone();
            let mut scroll = viewport.clone();
            let revision = generation.clone();
            let highlight = marker.clone();
            let nav = nav_surface.clone();
            button.set_callback(move |_| {
                scroll.scroll_to(0, 0);
                let changed = picked.replace(index) != index;
                if icon == Control::Keyboard {
                    reference.show();
                } else {
                    reference.hide();
                }
                if index == 0 {
                    heading.hide();
                } else {
                    heading.show();
                }
                if changed {
                    revision.set(revision.get().wrapping_add(1));
                }
                if crate::motion::reduced() {
                    highlight.set(index as f32);
                }
                if changed && !crate::motion::reduced() {
                    let token = revision.get();
                    let revision = revision.clone();
                    let highlight = highlight.clone();
                    let initial = highlight.get();
                    let nav = nav.clone();
                    let mut view = scroll.clone();
                    let began = std::time::Instant::now();
                    let origin = scroll.x();
                    app::add_timeout3(0., move |timer| {
                        if view.was_deleted() || token != revision.get() {
                            return;
                        }
                        if origin != view.x() || view.xposition() > 0 || crate::motion::reduced() {
                            highlight.set(index as f32);
                            appearance::redraw_region(&nav, 0);
                            if view.xposition() < 0 {
                                view.scroll_to(0, view.yposition());
                                view.redraw();
                            }
                            return;
                        }
                        let fraction = crate::motion::spring(began.elapsed().as_secs_f32() / 0.19);
                        highlight.set(initial + (index as f32 - initial) * fraction);
                        appearance::redraw_region(&nav, 0);
                        let offset = (10. * (1. - fraction)).round() as i32;
                        // The title, action group and shortcut list are siblings.
                        // Move the viewport contents together so FLTK never
                        // interprets a single moving child as a scroll offset.
                        if view.xposition() != -offset {
                            view.scroll_to(-offset, view.yposition());
                            view.redraw();
                        }
                        if fraction < 1. {
                            app::repeat_timeout3(crate::motion::FRAME, timer)
                        }
                    });
                }
                if index == 0 {
                    appearance.show();
                } else {
                    appearance.hide();
                }
                for (position, column) in columns.iter_mut().enumerate() {
                    if position + 1 == index {
                        column.show();
                    } else {
                        column.hide();
                    }
                }
                scroll.redraw();
                group.redraw();
            });
            button
        })
        .collect();
    // A section list is one Tab stop. Within a section follow the visual
    // order and skip the duplicate theme thumbnails. FLTK groups normally
    // cycle through siblings before letting the parent handle Tab.
    let mut controls = themes.clone();
    controls.extend(accents.iter().cloned());
    controls.extend([
        compact.clone(),
        comfortable.clone(),
        font.clone(),
        lower.clone(),
        higher.clone(),
        reset.clone(),
        tighter.clone(),
        taller.clone(),
    ]);
    controls.extend(toggles.iter().cloned());
    controls.push(more.clone());
    // Use the first interactive widget in each appearance row. The other
    // categories already have exactly one button per row.
    let appearance_targets: [Button; APPEARANCE.len()] = [
        themes[0].clone(),
        accents[0].clone(),
        compact.clone(),
        font.clone(),
        lower.clone(),
        tighter.clone(),
        toggles[0].clone(),
        toggles[1].clone(),
        toggles[2].clone(),
        more.clone(),
    ];
    let mut panels = vec![controls];
    panels.extend(other.iter().map(|(_, buttons)| buttons.clone()));
    let traversal = Rc::new(SettingsFocus {
        segmented: [
            themes.clone(),
            accents.clone(),
            vec![compact.clone(), comfortable.clone()],
        ],
        search: search.clone(),
        close: dismiss.clone(),
        sections: navigation.clone(),
        selected: selection.clone(),
        panels,
        viewport: viewport.clone(),
    });
    for panel in std::iter::once(&mut appearance).chain(other.iter_mut().map(|(column, _)| column))
    {
        let keys = traversal.clone();
        panel.super_handle_first(false);
        panel.handle(move |_, event| keys.handle(event));
    }
    let destinations = traversal.clone();
    let mut scroll = viewport.clone();
    let reference = shortcuts.clone();
    let mut sections = navigation.clone();
    let selected = selection.clone();
    let close_button = dismiss.clone();
    group.super_handle_first(false);
    group.handle(move |_, event| {
        use fltk::enums::{Event, Key};
        appearance::record_input(event);
        if event != Event::KeyDown {
            return false;
        }
        if traversal.handle(event) {
            return true;
        }
        let key = app::event_key();
        if matches!(key, Key::Up | Key::Down)
            && (close_button.has_focus() || sections.iter().any(|item| item.has_focus()))
        {
            let current = selected.get();
            let next = if key == Key::Down {
                (current + 1).min(sections.len() - 1)
            } else {
                current.saturating_sub(1)
            };
            let _ = sections[next].take_focus();
            if current != next {
                sections[next].do_callback();
            }
            return true;
        }
        if !reference.visible() {
            return false;
        }
        let y = scroll.yposition();
        let page = scroll.h() - 32;
        let max = (y + reference.y() + reference.h() - scroll.y() - scroll.h()).max(0);
        let target = match key {
            Key::PageUp => y - page,
            Key::PageDown => y + page,
            Key::Home => 0,
            Key::End => max,
            _ => return false,
        };
        scroll.scroll_to(0, target.clamp(0, max));
        true
    });
    let colors = colors.clone();
    end(window, &mut group);
    Page {
        group,
        icon: PaletteIcon::Control(Control::Gear),
        git: None,
        json_pad: None,
        utility: None,
        comparison: None,
        hex: None,
        visual_choice: None,
        layout: Box::new(move |x, y, w, h| {
            shade.resize(0, 0, w, h);
            let y = y + state.offset.get();
            let (cw, ch) = ((w - 48).min(846), (h - 54).min(578));
            let (x, y, w, h) = (x + (w - cw) / 2, y + (h - ch) / 2, cw, ch);
            if paper.w() > 0 {
                appearance::redraw_region(&paper, 6);
            }
            bounds.set((x, y, w, h));
            paper.resize(x, y, w, h);
            appearance::redraw_region(&paper, 6);
            bar.resize(x + 1, y, w - 2, 44);
            search.resize(x + w - 191, y + 7, 145, 30);
            dismiss.resize(x + w - 39, y + 8, 28, 28);
            let y = y + 12;
            let h = h - 19;
            let width = if w > 730 { 197 } else { 176 };
            nav_surface.resize(x + 1, y + 32, width - 1, h - 26);
            for (index, item) in navigation.iter_mut().enumerate() {
                item.resize(
                    x + 9,
                    y + 44 + index as i32 * NAV_STEP,
                    width - 18,
                    NAV_STEP,
                );
            }
            let p = colors.get();
            viewport.set_color(p.paper);
            viewport.resize(x + width, y + 32, w - width - 1, h - 26);
            state
                .region
                .set((viewport.x(), viewport.y(), viewport.w(), viewport.h()));
            appearance::scrollbars([viewport.scrollbar(), viewport.hscrollbar()], p.paper, p);
            let left = x + width - viewport.xposition();
            let y = y - viewport.yposition();
            let w = width + (w - width - 10).max(490);
            appearance.resize(left, y + 32, w - width, 524);
            let control_x = left + 174;
            let right = left + w - width - 20;
            let available = right - control_x;
            let start_y = y + 45;
            let offsets = [4, 131, 170, 222, 259, 296, 349, 386, 423, 473];
            for (item, offset) in labels.iter_mut().zip(offsets) {
                item.resize(left + 22, start_y + offset, 151, 29);
            }
            for (line, offset) in separators.iter_mut().zip([120, 210, 337, 462]) {
                line.resize(left + 25, start_y + offset, right - left - 25, 1);
            }
            let segment = available / 3;
            for (index, (button, preview)) in themes.iter_mut().zip(&mut previews).enumerate() {
                let start_x = control_x + index as i32 * segment;
                button.resize(start_x, start_y + offsets[0], segment, 29);
                let gap = 6;
                let inset = if index == 0 { 0 } else { gap };
                preview.resize(
                    start_x + inset,
                    start_y + 43,
                    segment - inset - if index == 2 { 0 } else { gap },
                    67,
                );
            }
            for (index, swatch) in accents.iter_mut().enumerate() {
                swatch.resize(control_x + index as i32 * 39, start_y + offsets[1], 33, 29);
            }
            compact.resize(control_x, start_y + offsets[2], 110, 29);
            comfortable.resize(control_x + 110, start_y + offsets[2], 124, 29);
            let sample_width = available * 45 / 100;
            let field = available - sample_width - 16;
            sample.resize(
                right - sample_width,
                start_y + offsets[3],
                sample_width,
                102,
            );
            font.resize(control_x, start_y + offsets[3], field, 28);
            for (minus, display, plus, offset) in [
                (&mut lower, &mut size, &mut higher, offsets[4]),
                (&mut tighter, &mut spacing, &mut taller, offsets[5]),
            ] {
                minus.resize(control_x, start_y + offset, 30, 28);
                display.resize(control_x + 30, start_y + offset, 64, 28);
                plus.resize(control_x + 94, start_y + offset, 30, 28);
            }
            reset.resize(control_x + 129, start_y + offsets[4], 54, 28);
            for (toggle, offset) in toggles.iter_mut().zip(&offsets[6..9]) {
                toggle.resize(right - 44, start_y + offset, 44, 28);
            }
            more.resize(control_x, start_y + offsets[9], 155, 28);
            section_title.resize(left + 29, start_y + 1, w - width - 60, 32);

            let update_hints = state.update_hints.take();
            if update_hints {
                for (button, label, action) in [
                    (&mut lower, "Decrease font size", Action::FontDecrease),
                    (&mut higher, "Increase font size", Action::FontIncrease),
                    (&mut reset, "Reset font size", Action::FontReset),
                ] {
                    button.set_tooltip(&action.tooltip(label, profile.get()));
                }
            }
            for (section, (column, buttons)) in other.iter_mut().enumerate() {
                column.resize(left, y + 32, w - width, section_height(section));
                for (index, button) in buttons.iter_mut().enumerate() {
                    if update_hints {
                        let (name, action, _) = OPTIONS[section][index];
                        if !matches!(
                            action,
                            Action::ToggleUpdates
                                | Action::ToggleQuitPrompt
                                | Action::ToggleJsonRecovery
                                | Action::ToggleClipboardHistory
                        ) {
                            button.set_tooltip(&action.tooltip(name, profile.get()));
                        }
                    }
                    let height = option_height(section);
                    button.resize(
                        left + 16,
                        y + 32 + SECTION_HEADING + index as i32 * height,
                        w - width - 35,
                        height,
                    );
                }
            }
            // The reference list follows every shortcut command, including
            // optional actions. A fixed y offset overlapped the final button.
            let last = other[3].1.last().expect("shortcut controls");
            shortcuts.resize(
                left + 28,
                last.y() + last.h() + 12,
                w - width - 60,
                state.key_rows.borrow().len() as i32 * KEY_ROW + 16,
            );
            if let Some(item) = state.reveal.take() {
                let mut section = destinations.sections[item.section].clone();
                section.do_callback();
                appearance::reveal_focus();
                match item.row {
                    Some(row) => {
                        let button = if item.section == 0 {
                            &appearance_targets[row]
                        } else {
                            &destinations.panels[item.section][row]
                        };
                        destinations.focus(button.clone(), true);
                    }
                    None => {
                        let _ = section.take_focus();
                    }
                }
            }
        }),
    }
}

const SECTION_HEADING: i32 = 52;
fn option_height(section: usize) -> i32 {
    match section {
        0 => 62,
        3 => 38,
        _ => 46,
    }
}

// Leave room for the title and the bottom inset. FLTK measures the visible
// group's bounds when deciding whether this section needs a scrollbar.
fn section_height(section: usize) -> i32 {
    SECTION_HEADING + OPTIONS[section].len() as i32 * option_height(section) + 12
}

struct SettingsFocus {
    segmented: [Vec<Button>; 3],
    search: Button,
    close: Button,
    sections: Vec<Button>,
    selected: Rc<Cell<usize>>,
    panels: Vec<Vec<Button>>,
    viewport: fltk::group::Scroll,
}

impl SettingsFocus {
    fn handle(&self, event: fltk::enums::Event) -> bool {
        use fltk::enums::{Event, Key};
        if event != Event::KeyDown
            || app::is_event_command()
            || app::is_event_ctrl()
            || app::is_event_alt()
        {
            return false;
        }
        let section = self.selected.get();
        let controls = &self.panels[section];
        let key = app::event_key();
        if section == 0 && matches!(key, Key::Left | Key::Right) {
            for group in &self.segmented {
                if let Some(i) = group.iter().position(|item| item.has_focus()) {
                    let next = if key == Key::Left {
                        i.saturating_sub(1)
                    } else {
                        (i + 1).min(group.len() - 1)
                    };
                    if i != next {
                        appearance::record_input(event);
                        self.focus(group[next].clone(), true);
                        group[next].clone().do_callback();
                    }
                    return true;
                }
            }
        }
        if matches!(key, Key::Enter | Key::KPEnter) {
            if let Some(item) = controls
                .iter()
                .chain([&self.search, &self.close])
                .find(|item| item.has_focus())
            {
                item.clone().do_callback();
                return true;
            }
            return false;
        }
        if key != Key::Tab {
            return false;
        }
        appearance::record_input(event);
        let count = controls.len() + 3;
        let current = if self.search.has_focus() {
            0
        } else if self.close.has_focus() {
            1
        } else {
            controls
                .iter()
                .position(|b| b.has_focus())
                .map_or(2, |index| index + 3)
        };
        let next = if app::is_event_shift() {
            (current + count - 1) % count
        } else {
            (current + 1) % count
        };
        let target = match next {
            0 => self.search.clone(),
            1 => self.close.clone(),
            2 => self.sections[section].clone(),
            _ => controls[next - 3].clone(),
        };
        self.focus(target, next >= 3);
        true
    }

    fn focus(&self, mut target: Button, reveal: bool) {
        if reveal {
            let mut viewport = self.viewport.clone();
            let reveal = |start: i32, size: i32, view: i32, visible: i32| {
                if start < view {
                    start - view
                } else {
                    (start + size - view - visible).max(0)
                }
            };
            let dx = reveal(target.x(), target.w(), viewport.x(), viewport.w() - 10);
            let dy = reveal(target.y(), target.h(), viewport.y(), viewport.h() - 10);
            if dx != 0 || dy != 0 {
                viewport.scroll_to(
                    (viewport.xposition() + dx).max(0),
                    (viewport.yposition() + dy).max(0),
                );
            }
        }
        let _ = target.take_focus();
    }
}

fn option_icon(icon: Control, x: i32, y: i32, palette: crate::appearance::Palette, selected: bool) {
    icon.draw(
        (x, y),
        crate::icons::Size::Compact,
        palette.theme,
        if selected {
            appearance::legible(palette.accent, palette.focus)
        } else {
            palette.muted
        },
        false,
    );
}

impl SettingsState {
    pub(crate) fn lists_shortcut(&self, name: &str, key: &str) -> bool {
        self.key_rows
            .borrow()
            .iter()
            .any(|(label, _, keys)| label == name && keys.contains(&key))
    }

    // Refresh the shared rows only when bindings change. Replacing the
    // Settings page would reset scroll position and keyboard focus.
    pub(crate) fn refresh_shortcuts(
        &self,
        profile: crate::session::Profile,
        library: &crate::recipe::Library,
    ) {
        let mut rows = Vec::new();
        for &(action, name) in Action::COMMANDS {
            let hints: Vec<_> = action.hints(profile).collect();
            if !hints.is_empty() {
                rows.push((name.to_owned(), ui::action_icon(action), hints));
            }
        }
        let (zoom, column) = if cfg!(target_os = "macos") {
            ("⌘Scroll", "⌥⇧Drag")
        } else {
            ("Ctrl+Scroll", "Alt+Shift+Drag")
        };
        rows.push(("Adjust Editor Font Size".into(), Control::Text, vec![zoom]));
        rows.push(("Edit a Column".into(), Control::Cursor, vec![column]));
        for ((name, hint), icon) in ui::popup::editing_actions() {
            rows.push((name.into(), icon, vec![hint]));
        }
        for (name, icon, hint) in [
            ("Close Find", Control::Close, Action::HideFind.hint(profile)),
            ("Quit AirEdit", Control::Close, Action::Quit.hint(profile)),
        ] {
            if !hint.is_empty() {
                rows.push((name.into(), icon, vec![hint]));
            }
        }
        for slot in 1..=9 {
            if let Some(index) = library.slot(slot) {
                rows.push((
                    library.macros[index].name.clone(),
                    Control::Keyboard,
                    vec![Action::Slot(slot).hint(profile)],
                ));
            }
        }
        self.key_rows.replace(rows);
        self.update_hints.set(true);
    }
}

// One scrollable reference, independent of the number of shortcuts.
fn shortcut_reference(colors: &Colors, rows: Rc<RefCell<Vec<ShortcutRow>>>) -> Frame {
    const ROW: i32 = KEY_ROW;
    let mut frame = Frame::new(0, 0, 0, 0, None);
    frame.set_label("Shortcut reference");
    frame.super_draw(false);
    let palette = colors.clone();
    frame.draw(move |frame| {
        let p = palette.get();
        let x = frame.x();
        let w = frame.w();
        for (index, (name, icon, keys)) in rows.borrow().iter().enumerate() {
            let y = frame.y() + index as i32 * ROW;
            if !d::not_clipped(x, y, w, ROW) {
                continue;
            }
            option_icon(*icon, x + 9, y + ROW / 2, p, false);
            let mut right = x + w - 3;
            for key in keys.iter().rev() {
                right -= ui::draw_shortcut(key, right, y + ROW / 2, p) + 6;
            }
            text(
                name,
                (x + 28, y, right - x - 34, ROW),
                Font::Helvetica,
                13,
                p.ink,
            );
        }
    });
    frame
}
