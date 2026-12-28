use fltk::{app, enums::Font};
use std::{io::Write, sync::OnceLock};

static DEFAULT_CODE_FONT: OnceLock<String> = OnceLock::new();
static NO_LIGATURES_FONT: OnceLock<String> = OnceLock::new();
static PLATFORM_CODE_FONT: OnceLock<String> = OnceLock::new();

pub fn initialize() {
    let fallback = match std::env::consts::OS {
        "macos" => "Menlo".into(),
        "windows" => "Consolas".into(),
        _ => app::get_font(Font::Courier),
    };
    let _ = PLATFORM_CODE_FONT.set(fallback.clone());
    #[cfg(target_os = "macos")]
    use_native_interface_fonts();
    #[cfg(target_os = "windows")]
    {
        let fonts = app::get_font_names();
        let system = windows_ui_family(&fonts);
        Font::set_font(Font::Helvetica, &format!(" {system}"));
        Font::set_font(Font::HelveticaBold, &format!("B{system}"));
    }
}

// GDI exposes the optical sizes as distinct families on some machines.
// Never request a family solely because a different face starts with it.
#[cfg(any(windows, test))]
fn windows_ui_family(available: &[String]) -> &'static str {
    ["Segoe UI Variable Text", "Segoe UI Variable"]
        .into_iter()
        .find(|family| {
            available
                .iter()
                .any(|name| name.trim().eq_ignore_ascii_case(family))
        })
        .unwrap_or("Segoe UI")
}

#[test]
fn windows_uses_installed_text_face_and_ignores_display_only_variants() {
    let mut faces = vec![
        " Segoe UI Variable Display".to_owned(),
        "Segoe UI Variable Small".to_owned(),
    ];
    assert_eq!(windows_ui_family(&faces), "Segoe UI");
    faces.push(" Segoe UI Variable".into());
    assert_eq!(windows_ui_family(&faces), "Segoe UI Variable");
    faces.push(" Segoe UI Variable Text".into());
    assert_eq!(windows_ui_family(&faces), "Segoe UI Variable Text");
}

// Pango snapshots Fontconfig's families when it creates the first font map.
// Register both variants before toolkit initialization so a later ligature
// toggle can resolve either face without rebuilding that map.
#[cfg(target_os = "linux")]
pub fn register_linux_faces() {
    for ligatures in [false, true] {
        let _ = bundled(ligatures);
    }
}

// Keep each registered file alive for the lifetime of the UI thread.
thread_local! {
    static FILES: std::cell::RefCell<Vec<tempfile::NamedTempFile>>=const {std::cell::RefCell::new(Vec::new())};
}

/// Same JetBrains Mono outlines, with a distinct family name for the
/// locally prepared contextual substitutions. See assets/fonts/README.md.
pub fn bundled_name(ligatures: bool) -> &'static str {
    if ligatures {
        "AirEdit Mono"
    } else {
        "JetBrains Mono"
    }
}

fn bundled_bytes(ligatures: bool) -> &'static [u8] {
    if ligatures {
        include_bytes!("../assets/fonts/AirEditMono-Regular.ttf")
    } else {
        include_bytes!("../assets/fonts/JetBrainsMonoNL-Regular.ttf")
    }
}

fn slot(ligatures: bool) -> &'static OnceLock<String> {
    if ligatures {
        &DEFAULT_CODE_FONT
    } else {
        &NO_LIGATURES_FONT
    }
}

pub struct Registered {
    family: String,
    ligatures: bool,
    file: tempfile::NamedTempFile,
}

impl Registered {
    // On macOS, the pinned Font::load_font reads the TTF name then calls
    // CTFontManagerRegisterFontsForURL with process scope. Font slots and
    // the temporary file lifetime remain the responsibility of the UI thread.
    pub fn preload(preference: Option<&str>, ligatures: bool) -> Option<Self> {
        // When recovery outlasts toolkit startup, drawing a sample competes
        // with attaching the first document. Let the normal UI path load it.
        if cfg!(target_os = "macos") && preference.is_none() && PLATFORM_CODE_FONT.get().is_none() {
            let font = load(ligatures)?;
            #[cfg(target_os = "macos")]
            prepare_face(&font.family);
            Some(font)
        } else {
            None
        }
    }

    // Run at most once, after loading the active document. Never wait for
    // fallback fonts before returning the recovery lock to the UI thread.
    #[cfg(target_os = "macos")]
    pub(crate) fn prepare_scripts(
        &self,
        text: &str,
        cursor: i32,
        view: &crate::session::WindowSettings,
    ) {
        // The window cache may have suggested a different font file.
        if self.ligatures != view.ligatures.unwrap_or_default() {
            return;
        }
        let size = view.code_size();
        let sample = fallback_sample(text, cursor);
        if sample.is_empty() || std::thread::available_parallelism().map_or(1, |n| n.get()) < 3 {
            return;
        }
        unsafe extern "C" {
            fn airedit_prepare_scripts(
                name: *const std::ffi::c_char,
                size: i32,
                sample: *const u8,
                len: isize,
            );
        }
        let Ok(name) = std::ffi::CString::new(self.family.as_str()) else {
            return;
        };
        let _ = std::thread::Builder::new()
            .name("script-fonts".into())
            .spawn(move || {
                // SAFETY: only the owned family and fixed sample go to Core
                // Text. It has its own bitmap and never touches the widgets.
                unsafe {
                    airedit_prepare_scripts(
                        name.as_ptr(),
                        size,
                        sample.as_ptr(),
                        sample.len() as isize,
                    )
                }
            });
    }

    // The preparation hint can predate the latest saved document.
    // Always cache the actual face loaded from the bundled font bytes.
    pub fn install(self) {
        FILES.with_borrow_mut(|files| files.push(self.file));
        let _ = slot(self.ligatures).set(self.family);
    }
}

fn bundled(ligatures: bool) -> Option<&'static String> {
    let slot = slot(ligatures);
    if slot.get().is_none()
        && let Some(font) = load(ligatures)
    {
        font.install();
    }
    slot.get()
}

#[cfg(target_os = "macos")]
fn use_native_interface_fonts() {
    use std::ffi::{CStr, c_char, c_void};

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    // Use the face selected by AppKit so UI labels match the platform while
    // the editor keeps its separate, user-configurable monospace font.
    unsafe {
        let object = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void,
        >(objc_msgSend);
        let system_font = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(*mut c_void, *mut c_void, f64) -> *mut c_void,
        >(objc_msgSend);
        let font_class = objc_getClass(c"NSFont".as_ptr());
        for (slot, selector) in [
            (Font::Helvetica, c"systemFontOfSize:"),
            (Font::HelveticaBold, c"boldSystemFontOfSize:"),
        ] {
            let font = system_font(font_class, sel_registerName(selector.as_ptr()), 13.);
            let name = object(font, sel_registerName(c"fontName".as_ptr()));
            let name = object(name, sel_registerName(c"UTF8String".as_ptr())).cast::<c_char>();
            if !name.is_null()
                && let Ok(face) = CStr::from_ptr(name).to_str()
            {
                Font::set_font(slot, face);
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn prepare_face(family: &str) {
    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        fn airedit_prepare_face(name: *const std::ffi::c_char);
    }
    let Ok(name) = std::ffi::CString::new(family) else {
        return;
    };
    // SAFETY: the session reader owns the terminated name through this call.
    unsafe { airedit_prepare_face(name.as_ptr()) }
}

// Inspect at most 6 KiB around the restored caret. Only fixed representatives
// of writing systems reach the worker, in a fixed order without repetitions.
#[cfg(any(target_os = "macos", test))]
fn fallback_sample(text: &str, cursor: i32) -> String {
    let cursor = (cursor.max(0) as usize).min(text.len());
    let mut start = cursor.saturating_sub(2048);
    let mut end = (cursor + 4096).min(text.len());
    // A boundary is always within three bytes in valid UTF-8.
    while !text.is_char_boundary(start) {
        start += 1;
    }
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let near = &text[start..end];
    if near.is_ascii() {
        return String::new();
    }
    let mut probes = std::collections::BTreeSet::new();
    for ch in near.chars() {
        let probe = match ch as u32 {
            0x0590..=0x05ff => 'א',
            0x0600..=0x06ff => 'م',
            0x0900..=0x097f => 'क',
            0x0980..=0x09ff => 'ক',
            0x0a00..=0x0a7f => 'ਕ',
            0x0a80..=0x0aff => 'ક',
            0x0b00..=0x0b7f => 'କ',
            0x0b80..=0x0bff => 'க',
            0x0c00..=0x0c7f => 'క',
            0x0c80..=0x0cff => 'ಕ',
            0x0d00..=0x0d7f => 'ക',
            0x0e00..=0x0e7f => 'ก',
            0x3040..=0x30ff => 'あ',
            0x3400..=0x9fff => '文',
            0xac00..=0xd7af => '가',
            0x1f300..=0x1faff => '\u{1f600}',
            _ => continue,
        };
        probes.insert(probe);
    }
    probes.into_iter().collect()
}

#[test]
fn script_probes_are_fixed_deduplicated_and_independent_of_the_words() {
    assert_eq!(fallback_sample("main.rs – Malmö • 150 ₽", 0), "");
    assert_eq!(fallback_sample("東京 東京 हिन्दी", 0), "क文");
    assert_eq!(fallback_sample("दिल्ली\n上海", 0), "क文");
    assert_eq!(
        fallback_sample("العربية עברית 한국어 日本語 あ", 0),
        "אمあ文가"
    );
    let indic = "नमस्ते বাংলা ਪੰਜਾਬ ગુજરાત ଓଡ଼ିଶା தமிழ் తెలంగాణ ಕನ್ನಡ കേരളം";
    assert_eq!(fallback_sample(indic, 0), "कকਕકକகకಕക");
    assert_eq!(fallback_sample("\u{1f4dd}\u{1f4dd}", 3), "\u{1f600}");
}

#[test]
fn fallback_lookup_stays_near_the_caret_and_respects_utf8_edges() {
    let middle = format!("{}文{}", "a".repeat(4095), "a".repeat(8192));
    // A partial scalar at either edge must be skipped.
    assert!(fallback_sample(&middle, -5).is_empty());
    assert_eq!(fallback_sample(&middle, 4096), "文");
    assert!(fallback_sample(&middle, 4096 + 2048).is_empty());
    assert!(fallback_sample(&middle, i32::MAX).is_empty());
    assert!(fallback_sample("", 12).is_empty());
}

fn load(ligatures: bool) -> Option<Registered> {
    let mut file = tempfile::Builder::new()
        .prefix("airedit-")
        .suffix(".ttf")
        .tempfile()
        .ok()?;
    file.write_all(bundled_bytes(ligatures)).ok()?;
    let family = Font::load_font(file.path()).ok()?;
    Some(Registered {
        family,
        ligatures,
        file,
    })
}

fn visible_face(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && !name.starts_with(['.', '@'])
        && ![
            "JetBrains Mono",
            "JetBrainsMono",
            "AirEdit Mono",
            "AirEditMono",
        ]
        .iter()
        .any(|family| name.starts_with(family))
}

// FLTK may append a style to the family on Linux, while macOS often
// returns PostScript names. Keep regular coding faces near the top.
fn picker_order(name: &str) -> (bool, String) {
    let normalized = name.trim().to_lowercase();
    let family = [" regular", "-regular", " book", " roman"]
        .iter()
        .find_map(|suffix| normalized.strip_suffix(suffix))
        .unwrap_or(&normalized);
    let preferred = matches!(
        family,
        "menlo"
            | "monaco"
            | "consolas"
            | "cascadia mono"
            | "cascadia code"
            | "dejavu sans mono"
            | "liberation mono"
            | "sfmono"
            | "noto sans mono"
            | "ubuntu mono"
            | "fira code"
            | "source code pro"
            | "ibm plex mono"
    );
    (!preferred, normalized)
}

#[test]
fn picker_orders_regular_code_faces_before_decorative_fonts() {
    for name in [
        "Menlo-Regular",
        "DejaVu Sans Mono Book",
        " Consolas",
        "Noto Sans Mono Regular",
    ] {
        assert!(picker_order(name) < picker_order("C059 Bold"));
        assert!(picker_order(name) < picker_order("DejaVu Sans Mono Bold"));
    }
}

// Font::by_name silently returns Helvetica for a privately registered
// family missing from the system list. Keep previews in the two unused
// built-in screen slots so they remain independent of the active editor.
fn bundled_sample(ligatures: bool) -> Font {
    let sample = if ligatures {
        Font::ScreenBold
    } else {
        Font::Screen
    };
    let Some(family) = bundled(ligatures) else {
        return Font::Courier;
    };
    if app::get_font(sample) != *family {
        Font::set_font(sample, family);
    }
    sample
}

pub fn choices(ligatures: bool) -> (Font, Vec<(String, Font)>) {
    let default = bundled_sample(ligatures);
    app::App {}.load_system_fonts();
    let mut faces = app::fonts()
        .into_iter()
        .enumerate()
        .filter(|(id, name)| {
            ![Font::Courier, Font::Screen, Font::ScreenBold]
                .iter()
                .any(|slot| slot.bits() as usize == *id)
                && visible_face(name)
        })
        .map(|(id, name)| (name, Font::by_index(id)))
        .collect::<Vec<_>>();
    faces.sort_by_cached_key(|(name, _)| picker_order(name));
    faces.dedup_by(|a, b| a.0.trim().eq_ignore_ascii_case(b.0.trim()));
    (default, faces)
}

#[test]
fn font_picker_hides_internal_vertical_and_duplicate_fonts() {
    for name in [
        ".AppleSystemUIFont",
        " .internal",
        "@MS Gothic",
        "",
        "   ",
        "JetBrainsMonoNL-Regular",
        "AirEdit Mono",
    ] {
        assert!(!visible_face(name));
    }
    for name in ["Menlo-Regular", " DejaVu Sans Mono", "Noto Sans Devanagari"] {
        assert!(visible_face(name));
    }
}

pub fn apply_code_font(preference: Option<&str>, ligatures: bool) {
    let family = preference.or_else(|| {
        bundled(ligatures)
            .or_else(|| PLATFORM_CODE_FONT.get())
            .map(String::as_str)
    });
    if let Some(family) = family {
        Font::set_font(Font::Courier, family);
    }
}
