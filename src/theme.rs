use crate::session::Theme;
use serde::{Deserialize, Serialize};
use std::{fs::File, io::Read, path::Path};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct HexColor(pub u32);

impl TryFrom<String> for HexColor {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value
            .strip_prefix('#')
            .filter(|hex| hex.len() == 6)
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .map(Self)
            .ok_or("Use a six-digit #RRGGBB color.")
    }
}

impl From<HexColor> for String {
    fn from(value: HexColor) -> Self {
        format!("#{:06X}", value.0)
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Colors {
    pub background: Option<HexColor>,
    pub chrome: Option<HexColor>,
    pub text: Option<HexColor>,
    pub muted: Option<HexColor>,
    pub border: Option<HexColor>,
    pub accent: Option<HexColor>,
    pub selection: Option<HexColor>,
    pub active_line: Option<HexColor>,
    pub find: Option<HexColor>,
    pub removed: Option<HexColor>,
    pub syntax: Option<[HexColor; 8]>,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Base {
    #[default]
    Light,
    Dark,
    HighContrast,
}

impl Base {
    pub fn theme(self) -> Theme {
        match self {
            Self::Light => Theme::White,
            Self::Dark => Theme::Slate,
            Self::HighContrast => Theme::HighContrast,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Custom {
    pub name: String,
    #[serde(default)]
    pub base: Base,
    #[serde(default)]
    pub colors: Colors,
}

// Keep the most recently selected theme in the original session slot so
// an older version can still restore it. Names identify the other imports.
pub const MAX_CUSTOM: usize = 16;

pub fn remember(
    current: &mut Option<Custom>,
    others: &mut Vec<Custom>,
    next: Custom,
) -> Result<(), &'static str> {
    if current.as_ref().is_some_and(|c| c.name == next.name) {
        *current = Some(next);
        return Ok(());
    }
    if let Some(i) = others.iter().position(|c| c.name == next.name) {
        others.remove(i);
    } else if others.len() + usize::from(current.is_some()) >= MAX_CUSTOM {
        return Err("You can keep 16 imported themes. Remove one before adding another.");
    }
    if let Some(previous) = current.replace(next) {
        others.insert(0, previous);
    }
    Ok(())
}

impl Custom {
    pub fn snapshot(name: String, p: crate::appearance::Palette) -> Self {
        let hex = |color: fltk::enums::Color| {
            let (r, g, b) = color.to_rgb();
            HexColor(u32::from_be_bytes([0, r, g, b]))
        };
        Self {
            name,
            base: match p.theme {
                Theme::Slate => Base::Dark,
                Theme::HighContrast => Base::HighContrast,
                _ => Base::Light,
            },
            colors: Colors {
                background: Some(hex(p.paper)),
                chrome: Some(hex(p.chrome)),
                text: Some(hex(p.ink)),
                muted: Some(hex(p.muted)),
                border: Some(hex(p.line)),
                accent: Some(hex(p.accent)),
                selection: Some(hex(p.selection)),
                active_line: Some(hex(p.highlight)),
                find: Some(hex(p.find)),
                removed: Some(hex(p.removed)),
                syntax: Some(p.syntax.map(hex)),
            },
        }
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|file| file.take(16 * 1024 + 1).read_to_end(&mut bytes))
            .map_err(|error| error.to_string())?;
        if bytes.len() > 16 * 1024 {
            return Err("Theme files are limited to 16 KiB.".into());
        }
        let mut theme: Self = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
        theme.name = theme.name.trim().to_owned();
        if theme.name.is_empty()
            || theme.name.chars().count() > 32
            || theme.name.chars().any(char::is_control)
        {
            return Err("Use a theme name between 1 and 32 characters.".into());
        }
        Ok(theme)
    }
}

pub fn system() -> Theme {
    #[cfg(windows)]
    if high_contrast() {
        return Theme::HighContrast;
    }
    if prefers_dark() {
        Theme::Slate
    } else {
        Theme::White
    }
}

#[cfg(target_os = "macos")]
pub fn reduced_motion() -> bool {
    use std::ffi::{c_char, c_void};
    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }
    unsafe {
        let send = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void,
        >(objc_msgSend);
        let send_bool = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool,
        >(objc_msgSend);
        let workspace = send(
            objc_getClass(c"NSWorkspace".as_ptr()),
            sel_registerName(c"sharedWorkspace".as_ptr()),
        );
        send_bool(
            workspace,
            sel_registerName(c"accessibilityDisplayShouldReduceMotion".as_ptr()),
        )
    }
}

#[cfg(target_os = "windows")]
pub fn reduced_motion() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(
            action: u32,
            parameter: u32,
            value: *mut std::ffi::c_void,
            flags: u32,
        ) -> i32;
    }
    let mut enabled = 1_i32;
    unsafe {
        SystemParametersInfoW(0x1042, 0, std::ptr::addr_of_mut!(enabled).cast(), 0) != 0
            && enabled == 0
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn reduced_motion() -> bool {
    std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .output()
        .is_ok_and(|output| output.status.success() && output.stdout.starts_with(b"false"))
}

#[cfg(target_os = "macos")]
fn prefers_dark() -> bool {
    use std::ffi::{CStr, c_char, c_void};
    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }
    unsafe {
        let send = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void,
        >(objc_msgSend);
        let app = send(
            objc_getClass(c"NSApplication".as_ptr()),
            sel_registerName(c"sharedApplication".as_ptr()),
        );
        let appearance = send(app, sel_registerName(c"effectiveAppearance".as_ptr()));
        let name = send(appearance, sel_registerName(c"name".as_ptr()));
        let name = send(name, sel_registerName(c"UTF8String".as_ptr())).cast::<c_char>();
        !name.is_null() && CStr::from_ptr(name).to_string_lossy().contains("Dark")
    }
}

#[cfg(target_os = "windows")]
fn prefers_dark() -> bool {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            key: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut u32,
            size: *mut u32,
        ) -> i32;
    }
    let key: Vec<_> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let value: Vec<_> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut light = 1;
    let mut size = 4;
    let result = unsafe {
        RegGetValueW(
            (0x80000001_u32 as i32) as isize,
            key.as_ptr(),
            value.as_ptr(),
            0x10,
            std::ptr::null_mut(),
            &mut light,
            &mut size,
        )
    };
    result == 0 && light == 0
}

#[cfg(target_os = "macos")]
pub fn apply_window(window: &fltk::window::Window, theme: Theme) {
    use fltk::prelude::WindowExt;
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization, NSAppearanceNameAccessibilityHighContrastDarkAqua,
        NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSColorSpace, NSWindow,
    };
    if !window.shown() {
        return;
    }
    // FLTK owns this live Cocoa window. Always borrow it on the UI thread.
    let Some(native) = (unsafe { window.raw_handle().cast::<NSWindow>().as_ref() }) else {
        return;
    };
    let name = unsafe {
        match theme {
            Theme::Slate => NSAppearanceNameDarkAqua,
            Theme::HighContrast => NSAppearanceNameAccessibilityHighContrastDarkAqua,
            _ => NSAppearanceNameAqua,
        }
    };
    // Our theme tokens and rasterized SVGs use sRGB. Matching the window
    // color space avoids allocating a wide-gamut backing surface on Retina.
    native.setColorSpace(Some(&NSColorSpace::sRGBColorSpace()));
    native.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
}

#[cfg(windows)]
fn high_contrast() -> bool {
    #[repr(C)]
    struct Contrast {
        size: u32,
        flags: u32,
        scheme: *mut u16,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        #[link_name = "SystemParametersInfoW"]
        fn query(action: u32, bytes: u32, data: *mut std::ffi::c_void, flags: u32) -> i32;
    }
    let mut info = Contrast {
        size: size_of::<Contrast>() as u32,
        flags: 0,
        scheme: std::ptr::null_mut(),
    };
    // SPI_GETHIGHCONTRAST writes a caller-sized HIGHCONTRASTW.
    unsafe {
        query(0x42, info.size, std::ptr::addr_of_mut!(info).cast(), 0) != 0 && info.flags & 1 != 0
    }
}

#[cfg(windows)]
pub fn apply_window(window: &fltk::window::Window, theme: Theme) {
    use fltk::prelude::*;
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: *mut std::ffi::c_void,
            attribute: u32,
            value: *const i32,
            size: u32,
        ) -> i32;
    }
    if !window.shown() {
        return;
    }
    let dark = i32::from(matches!(theme, Theme::Slate | Theme::HighContrast));
    // DWMWA_USE_IMMERSIVE_DARK_MODE. Older builds ignore unsupported attributes.
    unsafe {
        DwmSetWindowAttribute(window.raw_handle() as _, 20, &dark, size_of::<i32>() as u32);
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn apply_window(_window: &fltk::window::Window, _theme: Theme) {}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn prefers_dark() -> bool {
    use std::{env, fs, process::Command};
    if let Ok(theme) = env::var("GTK_THEME") {
        return theme.to_ascii_lowercase().contains("dark");
    }
    let desktop = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if desktop.to_ascii_lowercase().contains("kde") {
        let config = env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
            });
        return config
            .and_then(|path| fs::read_to_string(path.join("kdeglobals")).ok())
            .is_some_and(|text| {
                text.lines().any(|line| {
                    line.strip_prefix("ColorScheme=")
                        .is_some_and(|name| name.to_ascii_lowercase().contains("dark"))
                })
            });
    }
    Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
        .is_ok_and(|output| {
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("prefer-dark")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn harbor() -> Custom {
        serde_json::from_str(include_str!("../assets/themes/harbor.json")).unwrap()
    }

    #[test]
    fn bundled_theme_files_import_and_fit_in_the_library() {
        let mut current = None;
        let mut others = vec![];
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/themes");
        for name in ["Harbor", "Parchment", "Iris"] {
            let path = folder.join(format!("{}.json", name.to_lowercase()));
            let palette = Custom::load(&path).unwrap();
            assert_eq!(palette.name, name);
            remember(&mut current, &mut others, palette).unwrap();
        }
        assert_eq!(others.len(), 2);
    }

    #[test]
    fn legacy_import_survives_switching_and_reopening() {
        let mut saved: crate::session::WindowSettings =
            serde_json::from_value(serde_json::json!({"theme":"Custom", "custom_theme":harbor()}))
                .unwrap();
        assert!(saved.other_themes.is_empty());
        let mut second = harbor();
        second.name = "Moon".into();
        remember(&mut saved.custom_theme, &mut saved.other_themes, second).unwrap();
        let encoded = serde_json::to_vec(&saved).unwrap();
        let restored: crate::session::WindowSettings = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(restored.custom_theme.unwrap().name, "Moon");
        assert_eq!(restored.other_themes[0].name, "Harbor");
    }

    #[test]
    fn full_library_allows_replacement_without_evicting_other_names() {
        let mut current = None;
        let mut others = vec![];
        for i in 0..MAX_CUSTOM {
            let mut item = harbor();
            item.name = i.to_string();
            remember(&mut current, &mut others, item).unwrap();
        }
        assert!(remember(&mut current, &mut others, harbor()).is_err());
        assert_eq!(current.as_ref().unwrap().name, "15");
        let mut item = harbor();
        item.name = "3".into();
        item.colors.text = Some(HexColor(0xabcdef));
        remember(&mut current, &mut others, item).unwrap();
        assert_eq!(current.unwrap().colors.text.unwrap().0, 0xabcdef);
        assert!(!others.iter().any(|c| c.name == "3"));
        assert_eq!(others.len(), MAX_CUSTOM - 1);
    }

    #[test]
    fn exported_palette_reimports_with_the_same_syntax_and_selection() {
        let palette = crate::appearance::Palette::custom(&harbor());
        let theme = Custom::snapshot("New".into(), palette);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("theme.json");
        let data = serde_json::to_vec_pretty(&theme).unwrap();
        crate::files::write_checked(&path, None, &data, false).unwrap();
        assert!(crate::files::write_checked(&path, None, b"existing", false).is_err());
        let reloaded = crate::appearance::Palette::custom(&Custom::load(&path).unwrap());
        assert_eq!(reloaded.syntax, palette.syntax);
        assert_eq!(reloaded.selection, palette.selection);
        assert_eq!(reloaded.paper, palette.paper);
    }
}
