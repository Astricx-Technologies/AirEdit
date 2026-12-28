//! A shortcut has one key equivalent. The same value drives event matching,
//! native menus, tooltips and the visible keycaps.
use super::{Action, CompareCommand, Profile};
use fltk::{
    app,
    enums::{Key, Shortcut},
};
use std::sync::LazyLock;

pub(crate) const ENTER: &str = if cfg!(target_os = "macos") {
    "Return"
} else {
    "Enter"
};
pub(crate) const ESC: &str = "Esc";
pub(crate) const SHIFT_ENTER: &str = if cfg!(target_os = "macos") {
    "⇧Return"
} else {
    "Shift+Enter"
};

#[test]
fn windows_print_preset_keeps_quick_open() {
    let map = Keymap::new(false, Profile::Windows);
    assert!(map.resolve(Shortcut::Ctrl | 'p') == Some(Action::Print));
    assert!(map.resolve(Shortcut::Ctrl | Shortcut::Shift | 'o') == Some(Action::QuickOpen));
    assert_eq!(map.hints(Action::QuickOpen).next(), Some("Ctrl+Shift+O"));
}

const MAC: bool = cfg!(target_os = "macos");
const MODIFIERS: Shortcut = Shortcut::Ctrl
    .union(Shortcut::Meta)
    .union(Shortcut::Alt)
    .union(Shortcut::Shift);

// Leave Command/Ctrl+Shift+F to Find in Files, Option to text input
// on macOS and Ctrl+Alt (AltGr) to international keyboard layouts.
fn format_modifiers(mac: bool) -> Shortcut {
    Shortcut::Shift | if mac { Shortcut::Ctrl } else { Shortcut::Alt }
}

struct Binding {
    action: Action,
    keys: Shortcut,
    label: String,
}

struct Keymap(Vec<Binding>);

impl Keymap {
    fn current(profile: Profile) -> &'static Self {
        static DEFAULT: LazyLock<Keymap> = LazyLock::new(|| Keymap::new(MAC, Profile::Native));
        static WINDOWS: LazyLock<Keymap> = LazyLock::new(|| Keymap::new(MAC, Profile::Windows));
        static NOTEPAD: LazyLock<Keymap> = LazyLock::new(|| Keymap::new(MAC, Profile::Notepad));
        match profile {
            Profile::Native | Profile::Sublime => &DEFAULT,
            Profile::Notepad => &NOTEPAD,
            Profile::Windows => &WINDOWS,
        }
    }

    fn new(mac: bool, profile: Profile) -> Self {
        use Action::*;
        let primary = if mac { Shortcut::Meta } else { Shortcut::Ctrl };
        let shift = primary | Shortcut::Shift;
        let alt = primary | Shortcut::Alt;
        let mut bindings = Vec::with_capacity(64);
        let mut bind = |action, keys| {
            bindings.push(Binding {
                action,
                keys,
                label: label(keys, mac),
            });
        };
        // Preferred key first. Alternate keys are also listed in Settings.
        bind(New, primary | 'n');
        bind(Private, shift | 'n');
        bind(SearchAll, shift | 'k');
        bind(Open, primary | 'o');
        bind(Save, primary | 's');
        bind(SaveAll, if mac { alt | 's' } else { shift | Key::F12 });
        bind(SaveAs, shift | 's');
        bind(Close, primary | 'w');
        bind(ReopenTab, shift | 't');
        bind(
            if profile == super::Profile::Windows && !mac {
                Print
            } else {
                QuickOpen
            },
            primary | 'p',
        );
        bind(FilterFiles, shift | 'e');
        bind(ToggleInspector, shift | 'i');
        bind(QuickOpen, shift | 'o');
        bind(BrowsePath, shift | 'j');
        bind(PasteSpecial, shift | 'v');
        bind(Commands, shift | 'p');
        bind(Settings, primary | ',');
        bind(Tabs, shift | 'a');
        if mac {
            bind(Back, primary | '[');
            bind(Forward, primary | ']');
        } else {
            bind(Back, Shortcut::Alt | Key::Left);
            bind(Forward, Shortcut::Alt | Key::Right);
        }
        bind(NextTab, primary | '`');
        bind(PreviousTab, shift | '`');
        bind(NextTab, Shortcut::Ctrl | Key::Tab);
        bind(PreviousTab, Shortcut::Ctrl | Shortcut::Shift | Key::Tab);
        if mac {
            bind(NextTab, Shortcut::Ctrl | '`');
            bind(PreviousTab, Shortcut::Ctrl | Shortcut::Shift | '`');
        }
        bind(Quit, primary | 'q');
        bind(Find, primary | 'f');
        bind(Replace, if mac { alt | 'f' } else { primary | 'h' });
        bind(FolderFind, shift | 'f');
        bind(NextPane, Shortcut::from_key(Key::F6));
        bind(PreviousPane, Shortcut::Shift | Key::F6);
        bind(
            Compare(CompareCommand::Previous),
            Shortcut::from_key(Key::F7),
        );
        bind(Compare(CompareCommand::Next), Shortcut::from_key(Key::F8));
        bind(Compare(CompareCommand::CopyLeft), Shortcut::Shift | Key::F7);
        bind(
            Compare(CompareCommand::CopyRight),
            Shortcut::Shift | Key::F8,
        );
        bind(NextMatch, Shortcut::from_key(Key::F3));
        bind(PreviousMatch, Shortcut::Shift | Key::F3);
        bind(HideFind, Shortcut::from_key(Key::Escape));
        bind(GoToLine, primary | if mac { 'l' } else { 'g' });
        bind(Undo, primary | 'z');
        bind(Redo, shift | 'z');
        if !mac {
            bind(Redo, primary | 'y');
        }
        bind(ToggleComment, primary | '/');
        let format = format_modifiers(mac);
        bind(FormatDocument, format | 'f');
        bind(FormatSelection, format | 's');
        bind(Tool(crate::tools::Tool::JsonFormat), format | 'j');
        bind(Tool(crate::tools::Tool::SqlFormat), format | 'q');
        bind(Tool(crate::tools::Tool::XmlFormat), format | 'x');
        bind(SelectIndentation, format | 'i');
        bind(
            if profile == super::Profile::Notepad {
                Duplicate
            } else {
                AddNextCursor
            },
            primary | 'd',
        );
        bind(AddAllCursors, shift | 'd');
        bind(AddCursorAbove, alt | Key::Up);
        bind(AddCursorBelow, alt | Key::Down);
        bind(FontIncrease, primary | '+');
        bind(FontIncrease, primary | '=');
        bind(FontDecrease, primary | '-');
        bind(FontReset, primary | '0');
        for slot in 1..=9 {
            bind(
                Slot(slot),
                (if mac { alt } else { shift }) | char::from(b'0' + slot),
            );
        }
        Self(bindings)
    }

    #[cfg(test)]
    fn hints(&self, action: Action) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter(move |b| b.action == action)
            .map(|b| b.label.as_str())
    }

    fn resolve(&self, keys: Shortcut) -> Option<Action> {
        self.0.iter().find(|b| b.keys == keys).map(|b| b.action)
    }
}

fn label(keys: Shortcut, mac: bool) -> String {
    let mut label = String::new();
    for (modifier, symbol, word) in [
        (Shortcut::Ctrl, "⌃", "Ctrl+"),
        (Shortcut::Alt, "⌥", "Alt+"),
        (Shortcut::Shift, "⇧", "Shift+"),
        (Shortcut::Meta, "⌘", "Meta+"),
    ] {
        if keys.contains(modifier) {
            label.push_str(if mac { symbol } else { word });
        }
    }
    match keys.key() {
        Key::Left => label.push('←'),
        Key::Right => label.push('→'),
        Key::Up => label.push('↑'),
        Key::Down => label.push('↓'),
        Key::F3 => label.push_str("F3"),
        Key::F6 => label.push_str("F6"),
        Key::F7 => label.push_str("F7"),
        Key::F8 => label.push_str("F8"),
        Key::F12 => label.push_str("F12"),
        Key::Tab => label.push_str("Tab"),
        Key::Escape => label.push_str(ESC),
        key => label.push(
            key.to_char()
                .expect("printable shortcut")
                .to_ascii_uppercase(),
        ),
    }
    label
}

// Remapping is confined to the UI thread. Chord labels have stable lifetimes
// for menu widgets without retaining arbitrary strings from old sessions.
static CHORDS: LazyLock<Vec<(Shortcut, String)>> = LazyLock::new(|| {
    let primary = if MAC { Shortcut::Meta } else { Shortcut::Ctrl };
    [primary, primary | Shortcut::Shift, format_modifiers(MAC)]
        .into_iter()
        .flat_map(|mods| {
            ('a'..='z')
                .filter(move |key| {
                    mods == format_modifiers(MAC)
                        || !matches!(
                            key,
                            'a' | 'c' | 'v' | 'x' | 'z' | 'y' | 'q' | 'w' | 'h' | 'm'
                        )
                })
                .chain(('1'..='9').filter(move |_| mods != format_modifiers(MAC)))
                .map(move |key| {
                    let keys = mods | key;
                    (keys, label(keys, MAC))
                })
        })
        .collect()
});
thread_local! {
    static CUSTOM: std::cell::RefCell<Vec<(Action,usize)>> = const {std::cell::RefCell::new(Vec::new())};
    static REV: std::cell::Cell<u64> = const {std::cell::Cell::new(0)};
}
#[cfg(target_os = "macos")]
pub fn revision() -> u64 {
    REV.get()
}

pub fn commands() -> impl Iterator<Item = (Action, &'static str)> {
    Action::COMMANDS
        .iter()
        .copied()
        .chain([(Action::Commands, "Command Palette")])
        .filter(|(a, _)| !matches!(a, Action::Undo | Action::Redo | Action::Close))
}

pub fn name(action: Action) -> &'static str {
    commands()
        .find(|(a, _)| *a == action)
        .map_or("Reserved key", |(_, name)| name)
}

pub(crate) fn custom_key(action: Action) -> Option<usize> {
    CUSTOM.with_borrow(|v| v.iter().find(|(a, _)| *a == action).map(|(_, i)| *i))
}
fn custom(action: Action) -> Option<&'static (Shortcut, String)> {
    custom_key(action).map(|i| &CHORDS[i])
}

fn assigned(key: Shortcut) -> Option<Action> {
    CUSTOM.with_borrow(|v| v.iter().find(|(_, i)| CHORDS[*i].0 == key).map(|(a, _)| *a))
}

fn owner(key: Shortcut) -> Option<Action> {
    assigned(key)
        .or_else(|| Keymap::current(Profile::Native).resolve(key))
        .or_else(|| Keymap::current(Profile::Notepad).resolve(key))
}

pub fn key_label(index: usize) -> &'static str {
    &CHORDS[index].1
}

pub fn key_name(index: usize) -> String {
    let chord = &CHORDS[index];
    label(chord.0, false)
        .replace("Meta+", "Command+")
        .replace('+', " + ")
}

pub fn matches_key(index: usize, lower: &str) -> bool {
    if lower.is_empty() || key_label(index).to_lowercase().contains(lower) {
        return true;
    }
    let query = lower
        .replace("cmd", "command")
        .replace("control", "ctrl")
        .replace(['+', ' '], "");
    !query.is_empty()
        && key_name(index)
            .to_lowercase()
            .replace(['+', ' '], "")
            .contains(&query)
}

pub fn options() -> Vec<(usize, &'static str, Option<&'static str>)> {
    let mut choices: Vec<_> = CHORDS
        .iter()
        .enumerate()
        .map(|(i, (keys, label))| (i, label.as_str(), owner(*keys).map(name)))
        .collect();
    choices.sort_by_key(|(_, _, owner)| owner.is_some());
    choices
}

pub fn key_owner(index: usize) -> Option<Action> {
    owner(CHORDS[index].0)
}

pub fn bind(action: Action, index: Option<usize>) -> Result<(), &'static str> {
    assign(action, index, false)
}

fn assign(action: Action, index: Option<usize>, restoring: bool) -> Result<(), &'static str> {
    if !commands().any(|(a, _)| a == action) {
        return Err("Reserved key");
    }
    if let Some(i) = index {
        let Some((key, _)) = CHORDS.get(i) else {
            return Err("Unknown key");
        };
        if let Some(other) = owner(*key)
            && other != action
            // These chords were previously available in the shortcut picker.
            // Preserve an older custom assignment, never a second claimant.
            && !(restoring && matches!(other, Action::BrowsePath | Action::FilterFiles | Action::ToggleInspector) && assigned(*key).is_none())
        {
            return Err(name(other));
        }
        if *key == ((if MAC { Shortcut::Meta } else { Shortcut::Ctrl }) | 'd') {
            return Err("Shortcut profile");
        }
    }
    CUSTOM.with_borrow_mut(|v| {
        v.retain(|(a, _)| *a != action);
        if let Some(i) = index {
            v.push((action, i));
        }
    });
    REV.set(REV.get().wrapping_add(1));
    Ok(())
}

pub fn restore(entries: &[(String, String)]) {
    CUSTOM.with_borrow_mut(|v| v.clear());
    REV.set(REV.get().wrapping_add(1));
    for (command, key) in entries.iter().take(CHORDS.len()) {
        // Existing profiles used the longer label before direct PDF export.
        let command = match command.as_str() {
            "Print or Save as PDF…" => name(Action::Print),
            other => other,
        };
        if let Some((a, _)) = commands().find(|(_, n)| *n == command)
            && let Some(index) = CHORDS.iter().position(|(_, n)| n == key)
        {
            let _ = assign(a, Some(index), true);
        }
    }
}
pub fn saved() -> Vec<(String, String)> {
    CUSTOM.with_borrow(|v| {
        v.iter()
            .map(|(action, i)| (name(*action).to_string(), CHORDS[*i].1.clone()))
            .collect()
    })
}

impl Action {
    pub fn default_hint(self, profile: Profile) -> &'static str {
        self.available_defaults(profile).next().unwrap_or("")
    }

    fn available_defaults(self, profile: Profile) -> impl Iterator<Item = &'static str> {
        Keymap::current(profile)
            .0
            .iter()
            .filter(move |b| b.action == self && assigned(b.keys).is_none_or(|a| a == self))
            .map(|b| b.label.as_str())
    }

    pub fn hint(self, profile: Profile) -> &'static str {
        self.hints(profile).next().unwrap_or("")
    }

    pub fn hints(self, profile: Profile) -> impl Iterator<Item = &'static str> {
        let replacement = custom(self);
        replacement.map(|c| c.1.as_str()).into_iter().chain(
            self.available_defaults(profile)
                .filter(move |_| replacement.is_none()),
        )
    }

    #[cfg(target_os = "macos")]
    pub fn menu_shortcut(self, profile: Profile) -> Shortcut {
        if let Some(chord) = custom(self) {
            return chord.0;
        }
        Keymap::current(profile)
            .0
            .iter()
            .find(|b| b.action == self && assigned(b.keys).is_none())
            .map_or(Shortcut::None, |b| b.keys)
    }

    pub fn tooltip(self, name: &str, profile: Profile) -> String {
        match self.hint(profile) {
            "" => name.to_owned(),
            hint => format!("{name} ({hint})"),
        }
    }
}

// FLTK may report a shifted symbol, the physical key, or only event text.
// Do not interpret AltGr text, unmodified typing or OS shortcuts as commands.
pub(crate) fn resolve(profile: Profile, key: Key, state: Shortcut, text: &str) -> Option<Action> {
    let keys = normalize(key, state, text);
    assigned(keys).or_else(|| {
        Keymap::current(profile)
            .resolve(keys)
            .filter(|a| custom(*a).is_none())
    })
}

fn normalize(mut key: Key, state: Shortcut, text: &str) -> Shortcut {
    let mut mods = state & MODIFIERS;
    if (0..128).contains(&key.bits()) {
        key = Key::from_char((key.bits() as u8).to_ascii_lowercase() as char);
    }
    if key == Key::from_char('~') || matches!(text, "`" | "~") {
        key = Key::from_char('`');
    }
    if key == Key::from_char('+') || (key == Key::from_char('=') && mods.contains(Shortcut::Shift))
    {
        key = Key::from_char('+');
        mods.remove(Shortcut::Shift);
    }
    mods | key
}

pub fn event_action(profile: Profile) -> Option<Action> {
    let key = app::event_key();
    let mods = app::event_state() & MODIFIERS;
    if !mods.intersects(Shortcut::Ctrl | Shortcut::Meta)
        && mods != format_modifiers(MAC)
        && !matches!(key, Key::F3 | Key::F6 | Key::Escape)
        && (MAC || mods != Shortcut::Alt || !matches!(key, Key::Left | Key::Right))
    {
        return None;
    }
    let action = if !mods.contains(Shortcut::Alt)
        && (0..128).contains(&key.bits())
        && !key.to_char()?.is_ascii_alphanumeric()
    {
        resolve(profile, key, mods, &app::event_text())
    } else {
        resolve(profile, key, mods, "")
    };
    // The comparison widget owns these commands. Never dispatch a remapped
    // copy from the root window, an unrelated document or a text field.
    match action {
        Some(a @ (Action::NextTab | Action::PreviousTab))
            if key == Key::Tab && mods.contains(Shortcut::Ctrl) =>
        {
            Some(Action::StepTab(a == Action::PreviousTab))
        }
        other => other.filter(|a| !matches!(a, Action::Compare(_))),
    }
}

pub fn shortcut(profile: Profile, find_open: bool) -> Option<Action> {
    match event_action(profile)? {
        Action::HideFind if !find_open => None,
        // Text inputs own their undo stacks. The editor handles these locally.
        Action::Undo | Action::Redo => None,
        action => Some(action),
    }
}

/// Keep global commands available even in panes that consume typing.
/// Only Compare routes undo to an editable source document.
pub fn workbench_shortcut(compare: bool) -> Option<Action> {
    match event_action(Profile::Native)? {
        Action::AddNextCursor | Action::HideFind => None,
        Action::Undo | Action::Redo if !compare => None,
        action => Some(action),
    }
}

impl CompareCommand {
    pub const COPY: [Self; 2] = [Self::CopyLeft, Self::CopyRight];

    pub fn resolve(key: Key, state: Shortcut) -> Option<Self> {
        if !matches!(key, Key::F7 | Key::F8)
            && !(state & MODIFIERS).intersects(Shortcut::Meta | Shortcut::Ctrl | Shortcut::Alt)
        {
            return None;
        }
        // Compare has the same defaults and custom keymap in every profile.
        match resolve(Profile::Native, key, state, "")? {
            Action::Compare(command) => Some(command),
            _ => None,
        }
    }

    pub fn hint(self) -> &'static str {
        Action::Compare(self).hint(Profile::Native)
    }
}

/// FLTK keeps the pointer for the lifetime of its hover timer. Limit storage
/// to one immutable string per direction and offered chord, including reset.
pub fn transfer_hint(side: usize) -> &'static std::ffi::CStr {
    use std::sync::OnceLock;
    static HINTS: LazyLock<Vec<[OnceLock<std::ffi::CString>; 2]>> =
        LazyLock::new(|| (0..=CHORDS.len()).map(|_| Default::default()).collect());
    let action = Action::Compare(CompareCommand::COPY[side]);
    let slot = CUSTOM.with_borrow(|v| {
        v.iter()
            .find(|(a, _)| *a == action)
            .map_or(0, |(_, i)| i + 1)
    });
    HINTS[slot][side].get_or_init(|| {
        let label = ["Copy to Left", "Copy to Right"][side];
        std::ffi::CString::new(action.tooltip(label, Profile::Native)).unwrap()
    })
}

#[test]
fn compare_transfer_requires_exact_shift_modifier() {
    use CompareCommand::*;
    for (side, key) in [Key::F7, Key::F8].into_iter().enumerate() {
        assert_eq!(
            CompareCommand::resolve(key, Shortcut::empty()),
            Some([Previous, Next][side])
        );
        assert_eq!(
            CompareCommand::resolve(key, Shortcut::Shift),
            Some([CopyLeft, CopyRight][side])
        );
        for modifier in [Shortcut::Alt, Shortcut::Meta, Shortcut::Ctrl] {
            assert_eq!(
                CompareCommand::resolve(key, modifier | Shortcut::Shift),
                None
            );
        }
    }
    assert_eq!(CompareCommand::resolve(Key::F6, Shortcut::Shift), None);
}

#[test]
fn comparison_keys_follow_remaps_restores_conflicts_and_reset() {
    use CompareCommand::*;
    restore(&[]);
    let commands = [Previous, Next, CopyLeft, CopyRight, Swap, IgnoreWhitespace];
    let keys: Vec<_> = options()
        .into_iter()
        .filter(|row| row.2.is_none())
        .take(commands.len())
        .collect();
    assert_eq!(keys.len(), commands.len());
    let initial = [transfer_hint(0), transfer_hint(1)];
    for (cmd, (i, hint, _)) in commands.into_iter().zip(&keys) {
        bind(Action::Compare(cmd), Some(*i)).unwrap();
        assert_eq!(cmd.hint(), *hint);
        assert_eq!(
            bind(Action::QuickOpen, Some(*i)),
            Err(name(Action::Compare(cmd)))
        );
    }
    let snapshot = saved();
    restore(&snapshot);
    for (cmd, (i, hint, _)) in commands.into_iter().zip(&keys) {
        let chord = CHORDS[*i].0;
        assert_eq!(CompareCommand::resolve(chord.key(), chord), Some(cmd));
        for profile in Profile::ALL {
            assert_eq!(Action::Compare(cmd).hint(profile), *hint);
        }
    }
    for (side, key) in [Key::F7, Key::F8].into_iter().enumerate() {
        assert_eq!(CompareCommand::resolve(key, Shortcut::empty()), None);
        assert_eq!(CompareCommand::resolve(key, Shortcut::Shift), None);
        assert!(
            transfer_hint(side)
                .to_str()
                .unwrap()
                .contains(keys[2 + side].1)
        );
    }
    restore(&[]);
    assert_eq!(initial, [transfer_hint(0), transfer_hint(1)]);
    for mac in [true, false] {
        let map = Keymap::new(mac, Profile::Native);
        for (command, key, pc, apple) in [
            (CopyLeft, Key::F7, "Shift+F7", "⇧F7"),
            (CopyRight, Key::F8, "Shift+F8", "⇧F8"),
        ] {
            assert!(map.resolve(Shortcut::Shift | key) == Some(Action::Compare(command)));
            assert_eq!(
                map.hints(Action::Compare(command)).next(),
                Some(if mac { apple } else { pc })
            );
        }
    }
}

pub const CLIPBOARD: [(&str, &str); 4] = if MAC {
    [
        ("Copy", "⌘C"),
        ("Select All", "⌘A"),
        ("Cut", "⌘X"),
        ("Paste", "⌘V"),
    ]
} else {
    [
        ("Copy", "Ctrl+C"),
        ("Select All", "Ctrl+A"),
        ("Cut", "Ctrl+X"),
        ("Paste", "Ctrl+V"),
    ]
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paste_special_remaps_without_claiming_ordinary_paste() {
        restore(&[]);
        let profile = Profile::Native;
        let primary = if MAC { Shortcut::Meta } else { Shortcut::Ctrl };
        let key = Key::from_char('v');
        let shift = primary | Shortcut::Shift;
        assert!(resolve(profile, key, primary, "v").is_none());
        assert!(resolve(profile, key, shift, "V") == Some(Action::PasteSpecial));
        let index = options()
            .into_iter()
            .find(|(_, _, owner)| owner.is_none())
            .unwrap()
            .0;
        bind(Action::PasteSpecial, Some(index)).unwrap();
        assert!(resolve(profile, key, shift, "V").is_none());
        assert!(resolve(profile, key, primary, "v").is_none());
        bind(Action::PasteSpecial, None).unwrap();
        assert!(resolve(profile, key, shift, "V") == Some(Action::PasteSpecial));
    }

    #[test]
    fn old_print_binding_still_prints_after_pdf_export_was_added() {
        restore(&[]);
        let (_, label, _) = options().into_iter().find(|row| row.2.is_none()).unwrap();
        restore(&[("Print or Save as PDF…".into(), label.into())]);
        assert_eq!(Action::Print.hint(Profile::Native), label);
        assert!(Action::ExportPdf.hint(Profile::Native).is_empty());
        assert_eq!(saved(), vec![("Print…".into(), label.into())]);
        restore(&[]);
    }

    #[test]
    fn a_saved_chord_takes_priority_over_the_new_path_default() {
        restore(&[]);
        let profile = Profile::Native;
        let key = Action::BrowsePath.hint(profile);
        let index = CHORDS.iter().position(|(_, label)| label == key).unwrap();
        assert!(bind(Action::Save, Some(index)).is_err());
        let previous = vec![(name(Action::Save).to_owned(), key.to_owned())];
        restore(&previous);
        assert_eq!(Action::Save.hint(profile), key);
        assert_eq!(Action::BrowsePath.hint(profile), "");
        let chord = CHORDS[index].0;
        assert!(resolve(profile, chord.key(), chord, "") == Some(Action::Save));
        #[cfg(target_os = "macos")]
        assert_eq!(Action::BrowsePath.menu_shortcut(profile), Shortcut::None);
        assert_eq!(saved(), previous);
        bind(Action::Save, None).unwrap();
        assert_eq!(Action::BrowsePath.hint(profile), key);
        assert!(resolve(profile, chord.key(), chord, "") == Some(Action::BrowsePath));
    }

    #[test]
    fn inspector_honors_existing_assignments_and_remapping() {
        restore(&[]);
        let profile = Profile::Native;
        let inspector = Action::ToggleInspector;
        let chord = inspector.hint(profile);
        assert!(!chord.is_empty());
        let index = CHORDS.iter().position(|(_, label)| label == chord).unwrap();
        let key = CHORDS[index].0;
        assert!(bind(Action::Save, Some(index)).is_err());
        let previous = vec![(name(Action::Save).to_owned(), chord.to_owned())];
        restore(&previous);
        assert_eq!(saved(), previous);
        assert!(inspector.hint(profile).is_empty());
        assert!(resolve(profile, key.key(), key, "") == Some(Action::Save));
        bind(Action::Save, None).unwrap();
        assert!(resolve(profile, key.key(), key, "") == Some(inspector));
        let (new, label, _) = options().into_iter().find(|row| row.2.is_none()).unwrap();
        bind(inspector, Some(new)).unwrap();
        let pairs = saved();
        restore(&[]);
        restore(&pairs);
        assert_eq!(inspector.hint(profile), label);
        assert!(inspector.tooltip("Inspector", profile).contains(label));
        restore(&[]);
        assert_eq!(inspector.hint(profile), chord);
    }

    #[test]
    fn saved_filter_binding_and_new_project_actions_round_trip() {
        restore(&[]);
        let profile = Profile::Native;
        let key = Action::FilterFiles.hint(profile);
        restore(&[(name(Action::Save).to_owned(), key.to_owned())]);
        assert_eq!(Action::Save.hint(profile), key);
        assert!(Action::FilterFiles.hint(profile).is_empty());
        restore(&[]);
        for action in [Action::NewProjectFile, Action::NewProjectFolder] {
            let (index, label, _) = options().into_iter().find(|row| row.2.is_none()).unwrap();
            bind(action, Some(index)).unwrap();
            let keys = saved();
            restore(&[]);
            restore(&keys);
            assert_eq!(action.hint(profile), label);
        }
        restore(&[]);
    }

    #[test]
    fn remaps_reach_matching_hints_and_survive_only_valid_restores() {
        restore(&[]);
        let profile = Profile::Native;
        let primary = if MAC { Shortcut::Meta } else { Shortcut::Ctrl };
        let (i, label, _) = options().into_iter().find(|row| row.2.is_none()).unwrap();
        let keys = CHORDS[i].0;
        bind(Action::QuickOpen, Some(i)).unwrap();
        assert_eq!(Action::QuickOpen.hint(profile), label);
        assert!(bind(Action::Save, Some(i)).is_err());
        assert!(resolve(profile, Key::from_char('p'), primary, "").is_none());
        let mut snapshot = saved();
        snapshot.push(("Save".into(), label.into()));
        restore(&snapshot);
        assert!(resolve(profile, keys.key(), keys, "") == Some(Action::QuickOpen));
        #[cfg(target_os = "macos")]
        assert_eq!(Action::QuickOpen.menu_shortcut(profile), keys);
        bind(Action::QuickOpen, None).unwrap();
        assert!(saved().is_empty());
        assert!(resolve(profile, Key::from_char('p'), primary, "") == Some(Action::QuickOpen));
    }

    #[test]
    fn every_binding_round_trips_on_both_keyboard_layouts() {
        for mac in [true, false] {
            for profile in Profile::ALL {
                let map = Keymap::new(mac, profile);
                let mut unique = std::collections::HashSet::new();
                for b in &map.0 {
                    assert!(unique.insert(b.keys), "duplicate binding {}", b.label);
                    assert!(!b.label.is_empty());
                    assert!(map.hints(b.action).any(|s| s == b.label));
                    let keys = normalize(b.keys.key(), b.keys | Shortcut::CapsLock, "");
                    assert!(
                        map.resolve(keys) == Some(b.action),
                        "unreachable {}",
                        b.label
                    );
                    assert!(
                        Action::COMMANDS
                            .iter()
                            .any(|(action, _)| *action == b.action)
                            || matches!(
                                b.action,
                                Action::Commands
                                    | Action::HideFind
                                    | Action::Slot(_)
                                    | Action::Quit
                            )
                    );
                }
                assert_eq!(
                    map.0
                        .iter()
                        .filter(|b| matches!(b.action, Action::Slot(_)))
                        .count(),
                    9
                );
                let quit = if mac { "⌘Q" } else { "Ctrl+Q" };
                assert_eq!(map.hints(Action::Quit).next(), Some(quit));
                assert_eq!(map.hints(Action::OpenFolder).next(), None);
            }
        }
    }

    #[test]
    fn formatting_shortcut_search_conflict_and_reset() {
        use crate::tools::Tool;
        restore(&[]);
        let document = Action::FormatDocument;
        let json = Action::Tool(Tool::JsonFormat);
        let profile = Profile::Native;
        let default = document.default_hint(profile);
        let find = |ch| {
            CHORDS
                .iter()
                .position(|(key, _)| *key == (format_modifiers(MAC) | ch))
                .unwrap()
        };
        let used = find('j');
        assert!(matches_key(
            used,
            if MAC {
                "ctrl+shift+j"
            } else {
                "alt + shift + j"
            }
        ));
        assert!(matches_key(used, &json.hint(profile).to_lowercase()));
        assert_eq!(bind(document, Some(used)), Err("Format JSON"));
        assert_eq!(document.hint(profile), default);
        let free = find('b');
        bind(document, Some(free)).unwrap();
        assert_eq!(document.default_hint(profile), default);
        assert!(resolve(profile, Key::from_char('b'), format_modifiers(MAC), "") == Some(document));
        assert!(resolve(profile, Key::from_char('f'), format_modifiers(MAC), "").is_none());
        assert!(bind(json, Some(find('f'))).is_err());
        bind(document, None).unwrap();
        assert_eq!(document.hint(profile), default);
    }

    #[test]
    fn formatting_chords_keep_text_input_and_search_shortcuts_free() {
        use crate::tools::Tool;
        for mac in [true, false] {
            let primary = if mac { Shortcut::Meta } else { Shortcut::Ctrl };
            let mods = if mac { Shortcut::Ctrl } else { Shortcut::Alt } | Shortcut::Shift;
            for profile in [Profile::Native, Profile::Notepad, Profile::Sublime] {
                let map = Keymap::new(mac, profile);
                for (action, key) in [
                    (Action::FormatDocument, 'f'),
                    (Action::FormatSelection, 's'),
                    (Action::Tool(Tool::JsonFormat), 'j'),
                    (Action::Tool(Tool::SqlFormat), 'q'),
                    (Action::Tool(Tool::XmlFormat), 'x'),
                    (Action::SelectIndentation, 'i'),
                ] {
                    let hint = format!(
                        "{}{}",
                        if mac { "⌃⇧" } else { "Alt+Shift+" },
                        key.to_ascii_uppercase()
                    );
                    assert_eq!(map.hints(action).next(), Some(hint.as_str()));
                    let key_code = Key::from_char(key.to_ascii_uppercase());
                    assert!(map.resolve(normalize(key_code, mods, "")) == Some(action));
                    assert!(map.resolve(Shortcut::Ctrl | Shortcut::Alt | key).is_none());
                    if mac {
                        assert!(map.resolve(Shortcut::Shift | Shortcut::Alt | key).is_none());
                    }
                }
                assert!(map.resolve(primary | Shortcut::Shift | 'f') == Some(Action::FolderFind));
                assert!(map.resolve(primary | Shortcut::Shift | 's') == Some(Action::SaveAs));
            }
        }
    }

    #[test]
    fn platform_shortcuts_display_and_run_the_expected_commands() {
        for mac in [true, false] {
            let map = Keymap::new(mac, Profile::Native);
            let primary = if mac { Shortcut::Meta } else { Shortcut::Ctrl };
            let shift = primary | Shortcut::Shift;
            for (action, keys, apple, pc) in [
                (
                    Action::Back,
                    if mac {
                        primary | '['
                    } else {
                        Shortcut::Alt | Key::Left
                    },
                    "⌘[",
                    "Alt+←",
                ),
                (
                    Action::Forward,
                    if mac {
                        primary | ']'
                    } else {
                        Shortcut::Alt | Key::Right
                    },
                    "⌘]",
                    "Alt+→",
                ),
                (Action::QuickOpen, primary | 'p', "⌘P", "Ctrl+P"),
                (Action::BrowsePath, shift | 'j', "⇧⌘J", "Ctrl+Shift+J"),
                (Action::PasteSpecial, shift | 'v', "⇧⌘V", "Ctrl+Shift+V"),
                (Action::Commands, shift | 'p', "⇧⌘P", "Ctrl+Shift+P"),
                (Action::Tabs, shift | 'a', "⇧⌘A", "Ctrl+Shift+A"),
                (Action::ReopenTab, shift | 't', "⇧⌘T", "Ctrl+Shift+T"),
                (Action::SaveAs, shift | 's', "⇧⌘S", "Ctrl+Shift+S"),
                (Action::ToggleComment, primary | '/', "⌘/", "Ctrl+/"),
                (
                    Action::Replace,
                    if mac {
                        primary | Shortcut::Alt | 'f'
                    } else {
                        primary | 'h'
                    },
                    "⌥⌘F",
                    "Ctrl+H",
                ),
                (
                    Action::GoToLine,
                    primary | if mac { 'l' } else { 'g' },
                    "⌘L",
                    "Ctrl+G",
                ),
                (
                    Action::AddCursorAbove,
                    primary | Shortcut::Alt | Key::Up,
                    "⌥⌘↑",
                    "Ctrl+Alt+↑",
                ),
                (
                    Action::AddCursorBelow,
                    primary | Shortcut::Alt | Key::Down,
                    "⌥⌘↓",
                    "Ctrl+Alt+↓",
                ),
                (
                    Action::FilterFiles,
                    primary | Shortcut::Shift | 'e',
                    "⇧⌘E",
                    "Ctrl+Shift+E",
                ),
                (Action::NextPane, Shortcut::from_key(Key::F6), "F6", "F6"),
                (
                    Action::PreviousPane,
                    Shortcut::Shift | Key::F6,
                    "⇧F6",
                    "Shift+F6",
                ),
                (
                    Action::PreviousMatch,
                    Shortcut::Shift | Key::F3,
                    "⇧F3",
                    "Shift+F3",
                ),
                (
                    Action::Slot(3),
                    primary | if mac { Shortcut::Alt } else { Shortcut::Shift } | '3',
                    "⌥⌘3",
                    "Ctrl+Shift+3",
                ),
            ] {
                assert!(map.resolve(keys) == Some(action), "{apple} or {pc}");
                assert_eq!(map.hints(action).next(), Some(if mac { apple } else { pc }));
            }
            assert!(map.resolve(shift | 'o') == Some(Action::QuickOpen));
            assert!(map.resolve(Shortcut::Ctrl | Key::Tab) == Some(Action::NextTab));
            assert!(map.resolve(Shortcut::Ctrl | 'y') == (!mac).then_some(Action::Redo));
            assert!(map.resolve(Shortcut::Ctrl | Shortcut::Alt | 'p').is_none());
            assert!(map.resolve(Shortcut::from_char('p')).is_none());
            assert!(
                map.resolve(if mac { Shortcut::Ctrl } else { Shortcut::Meta } | 'p')
                    .is_none()
            );
        }
    }

    #[test]
    fn profile_switch_moves_the_hint_and_binding_together() {
        for mac in [true, false] {
            for profile in Profile::ALL {
                let map = Keymap::new(mac, profile);
                let (bound, unbound) = if profile == Profile::Notepad {
                    (Action::Duplicate, Action::AddNextCursor)
                } else {
                    (Action::AddNextCursor, Action::Duplicate)
                };
                let primary = if mac { Shortcut::Meta } else { Shortcut::Ctrl };
                assert!(map.resolve(primary | 'd') == Some(bound));
                assert_eq!(
                    map.hints(bound).next(),
                    Some(if mac { "⌘D" } else { "Ctrl+D" })
                );
                assert_eq!(map.hints(unbound).next(), None);
            }
        }
    }

    #[test]
    fn shifted_keys_and_tab_navigation_preserve_plain_typing() {
        for mac in [true, false] {
            let map = Keymap::new(mac, Profile::Native);
            let primary = if mac { Shortcut::Meta } else { Shortcut::Ctrl };
            let shift = primary | Shortcut::Shift;
            let run = |key, state, text| map.resolve(normalize(Key::from_char(key), state, text));
            assert!(run('P', shift, "P") == Some(Action::Commands));
            for key in ['=', '+'] {
                assert!(run(key, shift, "+") == Some(Action::FontIncrease));
                assert!(run(key, primary, "") == Some(Action::FontIncrease));
            }
            for key in ['`', '~'] {
                assert!(run(key, primary, "") == Some(Action::NextTab));
                assert!(run(key, shift, "~") == Some(Action::PreviousTab));
                assert!(run(key, Shortcut::Shift, "~").is_none());
            }
            assert!(run(' ', shift, "~") == Some(Action::PreviousTab));
            assert!(map.resolve(Shortcut::Meta | Key::Tab).is_none());
        }
    }
}
