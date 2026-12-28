use crate::appearance::rgb_luminance as luminance;
use crate::session::Theme;
use fltk::{enums::Color, image::SvgImage, prelude::ImageExt};
use std::{borrow::Cow, cell::RefCell, collections::HashMap};

#[cfg(all(windows, indexed_binding))]
pub(crate) fn window_icons(window: &fltk::window::Window, previous: u32) -> u32 {
    use fltk::prelude::*;
    use std::ffi::c_void;
    unsafe extern "C" {
        fn airedit_window_icons(window: *mut c_void, hwnd: *mut c_void, previous: u32) -> u32;
    }
    let handle = if window.shown() {
        window.raw_handle()
    } else {
        std::ptr::null_mut()
    };
    // SAFETY: Both handles refer to the live UI-thread window. FLTK copies
    // the icon resources synchronously and the binding retains no pointers.
    unsafe { airedit_window_icons(window.as_widget_ptr().cast(), handle, previous) }
}

macro_rules! controls {
    ($($control:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        pub enum Control { $($control),+ }

        #[cfg(debug_assertions)]
        impl Control {
            pub const ALL: &'static [Self] = &[$(Self::$control),+];
        }
    };
}

controls! {
    NewFile,
    OpenFolder,
    Save,
    Warning,
    Compare,
    CollapseAll,
    ExpandAll,
    Reveal,
    Check,
    Copy,
    SelectAll,
    Cut,
    Clipboard,
    Search,
    SearchFolder,
    Split,
    Branch,
    Gear,
    Back,
    Forward,
    Commands,
    CommandKey,
    Close,
    Plus,
    Minus,
    Left,
    Right,
    Up,
    Down,
    GoToEnd,
    Appearance,
    Case,
    Regex,
    Checkbox,
    CheckedBox,
    EmptyBox,
    Unsaved,
    Pin,
    Palette,
    Code,
    Document,
    Languages,
    Keyboard,
    Sliders,
    Density,
    Font,
    FontSize,
    LineHeight,
    Ligatures,
    Motion,
    Minimap,
    Wrap,
    Indent,
    Pairing,
    Guides,
    Whitespace,
    History,
    Print,
    Lock,
    Bookmark,
    Window,
    Undo,
    Redo,
    Reload,
    Spelling,
    Table,
    Note,
    Delete,
    Workflow,
    Edit,
    Import,
    Export,
    Cursor,
    Play,
    Record,
    Stop,
    Comment,
    Replace,
    ReplaceAll,
    Sort,
    Tree,
    Database,
    Binary,
    Notes,
    Focus,
    Text,
    Count,
    Tabs,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Size {
    Indicator = 10,
    Small = 13,
    Compact = 16,
    Standard = 18,
    FileTab = 20,
}

impl Size {
    pub const fn pixels(self) -> i32 {
        self as i32
    }
}

macro_rules! hugeicon {
    ($name:literal) => {
        include_str!(concat!("../assets/icons/hugeicons/", $name, ".svg"))
    };
}

impl Control {
    fn asset(self, theme: Theme, active: bool) -> &'static str {
        match self {
            Self::NewFile => hugeicon!("FileAdd"),
            Self::OpenFolder => hugeicon!("FolderOpen"),
            Self::Save => hugeicon!("FloppyDisk"),
            Self::Warning => hugeicon!("Alert02"),
            Self::Compare => hugeicon!("ArrowLeftRight"),
            Self::CollapseAll => hugeicon!("UnfoldLess"),
            Self::ExpandAll => hugeicon!("UnfoldMore"),
            Self::Reveal => hugeicon!("FocusPoint"),
            Self::Check => hugeicon!("Tick02"),
            Self::Copy => hugeicon!("Copy01"),
            Self::SelectAll => hugeicon!("TextSelection"),
            Self::Cut => hugeicon!("Scissors"),
            Self::Clipboard => hugeicon!("Clipboard"),
            Self::Search => hugeicon!("Search01"),
            Self::SearchFolder => hugeicon!("FolderSearch"),
            Self::Split => hugeicon!("SidebarLeft"),
            Self::Branch => hugeicon!("GitMerge"),
            Self::Gear => hugeicon!("Settings01"),
            Self::Back => hugeicon!("ArrowLeft02"),
            Self::Forward => hugeicon!("ArrowRight02"),
            Self::Commands => hugeicon!("Menu02"),
            Self::CommandKey => hugeicon!("Command"),
            Self::Close => hugeicon!("Cancel01"),
            Self::Plus => hugeicon!("PlusSign"),
            Self::Minus => hugeicon!("MinusSign"),
            Self::Left => hugeicon!("ArrowLeft01"),
            Self::Right => hugeicon!("ArrowRight01"),
            Self::Up => hugeicon!("ArrowUp01"),
            Self::Down => hugeicon!("ArrowDown01"),
            Self::GoToEnd => hugeicon!("ArrowDownEnd"),
            Self::Appearance => match theme {
                Theme::Slate => hugeicon!("Moon02"),
                Theme::HighContrast => hugeicon!("Contrast"),
                _ => hugeicon!("Sun01"),
            },
            Self::Case => hugeicon!("CaseSensitive"),
            Self::Regex => hugeicon!("Asterisk"),
            Self::CheckedBox => hugeicon!("CheckmarkSquare01"),
            Self::EmptyBox => hugeicon!("Square"),
            Self::Checkbox if active => hugeicon!("CheckmarkSquare01"),
            Self::Checkbox => hugeicon!("Square"),
            Self::Unsaved => hugeicon!("CircleSmall"),
            Self::Pin => hugeicon!("Pin"),
            Self::Palette => hugeicon!("Palette"),
            Self::Code => hugeicon!("CodeSimple"),
            Self::Document => hugeicon!("File01"),
            Self::Languages => hugeicon!("Languages"),
            Self::Keyboard => hugeicon!("Keyboard"),
            Self::Sliders => hugeicon!("SlidersHorizontal"),
            Self::Density => hugeicon!("Layout01"),
            Self::Font => hugeicon!("TextFont"),
            Self::FontSize => hugeicon!("CaseUpper"),
            Self::LineHeight => hugeicon!("ParagraphSpacing"),
            Self::Ligatures => hugeicon!("Ligature"),
            Self::Motion => hugeicon!("Motion01"),
            Self::Minimap => hugeicon!("PanelRight"),
            Self::Wrap if active => include_str!("../assets/icons/wrap-enabled.svg"),
            Self::Wrap => hugeicon!("LineWrap"),
            Self::Indent => hugeicon!("ListIndentIncrease"),
            Self::Pairing => hugeicon!("Brackets"),
            Self::Guides => hugeicon!("AlignTop"),
            Self::Whitespace => hugeicon!("LetterSpacing"),
            Self::History => hugeicon!("Clock01"),
            Self::Print => hugeicon!("Printer"),
            Self::Lock => hugeicon!("Lock"),
            Self::Bookmark => hugeicon!("Bookmark01"),
            Self::Window => hugeicon!("AppWindow"),
            Self::Undo => hugeicon!("Undo"),
            Self::Redo => hugeicon!("Redo"),
            Self::Reload => hugeicon!("Reload"),
            Self::Spelling => hugeicon!("SpellCheck"),
            Self::Table => hugeicon!("GridTable"),
            Self::Note => hugeicon!("NoteEdit"),
            Self::Delete => hugeicon!("Delete02"),
            Self::Workflow => hugeicon!("Workflow"),
            Self::Edit => hugeicon!("FileEdit"),
            Self::Import => hugeicon!("FileImport"),
            Self::Export => hugeicon!("FileExport"),
            Self::Cursor => hugeicon!("CursorAddSelection01"),
            Self::Play => hugeicon!("Play"),
            Self::Record => hugeicon!("Record"),
            Self::Stop => hugeicon!("Stop"),
            Self::Comment => hugeicon!("Comment01"),
            Self::Replace => hugeicon!("SearchReplace"),
            Self::ReplaceAll => hugeicon!("ReplaceAll"),
            Self::Sort => hugeicon!("SortingAZ01"),
            Self::Tree => hugeicon!("Hierarchy"),
            Self::Database => hugeicon!("Database"),
            Self::Binary => hugeicon!("Binary"),
            Self::Notes => hugeicon!("NotebookText"),
            Self::Focus => hugeicon!("MaximizeScreen"),
            Self::Text => hugeicon!("TextAlignLeft"),
            Self::Count => hugeicon!("FileDigit"),
            Self::Tabs => hugeicon!("Files01"),
        }
    }

    pub fn draw(self, center: (i32, i32), size: Size, theme: Theme, color: Color, active: bool) {
        let (r, g, b) = color.to_rgb();
        let asset = self.asset(theme, active);
        draw(asset, Treatment::Tint([r, g, b]), center, size);
    }
}

macro_rules! file_icons {
    ($($kind:ident => $name:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
        pub enum FileIcon {
            #[default]
            Document,
            C, Cpp, CSharp,
            $($kind),+
        }

        impl FileIcon {
            #[cfg(test)]
            const ALL: &'static [Self] = &[Self::Document, Self::C, Self::Cpp, Self::CSharp, $(Self::$kind),+];

            fn asset(self, theme: Theme) -> &'static str {
                match self {
                    Self::C => include_str!("../assets/icons/devicon/c.svg"),
                    Self::Cpp => include_str!("../assets/icons/devicon/cplusplus.svg"),
                    Self::CSharp => include_str!("../assets/icons/devicon/csharp.svg"),
                    Self::Document => include_str!("../assets/icons/material/document.svg"),
                    Self::Toml if theme == Theme::White => {
                        include_str!("../assets/icons/material/toml_light.svg")
                    }
                    $(Self::$kind => include_str!(concat!("../assets/icons/material/", $name, ".svg"))),+
                }
            }
        }
    };
}

file_icons! {
    Rust => "rust",
    Java => "java",
    Jsp => "jsp",
    Python => "python",
    JavaScript => "javascript",
    TypeScript => "typescript",
    React => "react",
    ReactTypeScript => "react_ts",
    Json => "json",
    Markdown => "markdown",
    Yaml => "yaml",
    Toml => "toml",
    Go => "go",
    Swift => "swift",
    Html => "html",
    Css => "css",
    Xml => "xml",
    Database => "database",
    Shell => "console",
    PowerShell => "powershell",
    Ruby => "ruby",
    Php => "php",
    Perl => "perl",
    Lua => "lua",
    Kotlin => "kotlin",
    Scala => "scala",
    Groovy => "groovy",
    Docker => "docker",
    Gradle => "gradle",
    Make => "makefile",
    Git => "git",
    Log => "log",
    Settings => "settings",
    License => "license",
    Readme => "readme",
    Pdf => "pdf",
    Image => "image",
    Svg => "svg",
}

impl FileIcon {
    pub fn for_name(name: &str) -> Self {
        let name = name.to_ascii_lowercase();
        match name.split('.').next().unwrap_or("") {
            "dockerfile" | "containerfile" => return Self::Docker,
            "makefile" | "gnumakefile" => return Self::Make,
            "readme" => return Self::Readme,
            "license" | "licence" | "copying" => return Self::License,
            _ => {}
        }
        match name.as_str() {
            ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitconfig" => return Self::Git,
            ".env" | ".editorconfig" => return Self::Settings,
            ".bashrc" | ".bash_profile" | ".zshrc" | ".zprofile" => return Self::Shell,
            _ => {}
        }
        let extension = name.rsplit_once('.').map_or("", |(_, ext)| ext);
        match extension {
            "jsp" | "jspx" => Self::Jsp,
            "jsx" => Self::React,
            "tsx" => Self::ReactTypeScript,
            "sqlite" | "db" => Self::Database,
            "log" => Self::Log,
            "conf" | "config" | "ini" | "properties" => Self::Settings,
            "pdf" => Self::Pdf,
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" => Self::Image,
            "svg" => Self::Svg,
            _ => crate::languages::detect(&name).icon,
        }
    }

    pub fn draw(self, center: (i32, i32), size: Size, theme: Theme, paper: Color) {
        let (r, g, b) = paper.to_rgb();
        draw(
            self.asset(theme),
            Treatment::Contrast([r, g, b]),
            center,
            size,
        );
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum PaletteIcon {
    Control(Control),
    File(FileIcon),
}

impl PaletteIcon {
    pub fn draw(self, center: (i32, i32), theme: Theme, color: Color, paper: Color) {
        match self {
            Self::Control(icon) => icon.draw(center, Size::Standard, theme, color, false),
            Self::File(icon) => icon.draw(center, Size::FileTab, theme, paper),
        }
    }
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Treatment {
    Tint([u8; 3]),
    Contrast([u8; 3]),
}

#[derive(Eq, Hash, PartialEq)]
struct CacheKey {
    asset: (*const u8, usize),
    size: Size,
}

// Each bundled asset at each fixed size has a small set of hot colors.
// Retain normal, muted, selected and hover variants. Importing a new
// palette can replace a stale color without evicting unrelated icons.
const COLOR_SLOTS: usize = 4;

#[derive(Default)]
struct Variants<T>(Vec<(Treatment, T)>);

impl<T> Variants<T> {
    fn image(&mut self, treatment: Treatment, render: impl FnOnce() -> T) -> &mut T {
        if let Some(index) = self.0.iter().position(|(color, _)| *color == treatment) {
            if index != 0 {
                self.0[..=index].rotate_right(1);
            }
        } else {
            if self.0.len() == COLOR_SLOTS {
                self.0.pop();
            }
            self.0.insert(0, (treatment, render()));
        }
        &mut self.0[0].1
    }
}

thread_local! {
    // Creation, drawing and eviction of FLTK images stay on the UI thread.
    static IMAGES: RefCell<HashMap<CacheKey, Variants<Option<SvgImage>>>> = RefCell::default();
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
pub(crate) fn qa_cache_state(ink: Color) -> (usize, usize, bool) {
    let (r, g, b) = ink.to_rgb();
    let expected = Treatment::Tint([r, g, b]);
    IMAGES.with_borrow(|images| {
        (
            images.values().map(|v| v.0.len()).sum(),
            images.len() * COLOR_SLOTS,
            images
                .values()
                .any(|v| matches!(v.0.first(), Some((color, Some(_))) if *color == expected)),
        )
    })
}

fn draw(asset: &'static str, treatment: Treatment, center: (i32, i32), size: Size) {
    IMAGES.with_borrow_mut(|cache| {
        let image = cache
            .entry(CacheKey {
                asset: (asset.as_ptr(), asset.len()),
                size,
            })
            .or_default()
            .image(treatment, || {
                let data = match treatment {
                    Treatment::Tint(color) => {
                        Cow::Owned(control_svg(asset, color, size, cfg!(windows)))
                    }
                    Treatment::Contrast(background) => adjust_file_colors(asset, background),
                };
                let mut image = SvgImage::from_data(&data).ok()?;
                let pixels = size.pixels();
                image.scale(pixels, pixels, true, true);
                Some(image)
            });
        if let Some(image) = image {
            let (w, h) = (image.w(), image.h());
            image.draw(center.0 - w / 2, center.1 - h / 2, w, h);
        }
    });
}

// FLTK rasterizes the vector for the monitor's actual scale. A 1.5-unit
// stroke on a 24-unit canvas can leave only two half-covered pixels on GDI.
// Keep compact controls legible without enlarging the icons or hit targets.
fn control_svg(asset: &str, color: [u8; 3], size: Size, windows: bool) -> String {
    let glyph = asset.replace("currentColor", &hex(color));
    match (size, windows) {
        (Size::Small | Size::Indicator, _) | (Size::Compact, true) => {
            glyph.replace("stroke-width=\"1.5\"", "stroke-width=\"2\"")
        }
        (Size::Standard, true) => glyph.replace("stroke-width=\"1.5\"", "stroke-width=\"1.8\""),
        _ => glyph,
    }
}

#[test]
fn windows_small_controls_keep_the_vector_and_have_a_visible_stroke() {
    let icon = hugeicon!("GitMerge");
    for (size, width) in [
        (Size::Small, "2"),
        (Size::Compact, "2"),
        (Size::Standard, "1.8"),
    ] {
        let svg = control_svg(icon, [32, 48, 60], size, true);
        assert!(svg.contains(&format!("stroke-width=\"{width}\"")));
        assert!(svg.contains("viewBox=\"0 0 24 24\""));
        assert!(!svg.contains("currentColor"));
    }
    assert!(control_svg(icon, [0; 3], Size::Compact, false).contains("stroke-width=\"1.5\""));
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn adjust_file_colors(asset: &str, background: [u8; 3]) -> Cow<'_, str> {
    // Only bundled Material SVGs use this path. Look for complete #RRGGBB
    // literals without compiling a regex on the first window paint.
    let mut result = String::new();
    let mut copied = 0;
    for (hash, _) in asset.match_indices('#') {
        let end = hash + 7;
        let Some(rgb) = asset.get(hash + 1..end) else {
            continue;
        };
        if !rgb.as_bytes().iter().all(u8::is_ascii_hexdigit)
            || asset[end..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
        {
            continue;
        }
        let [_, r, g, b] = u32::from_str_radix(rgb, 16)
            .expect("six hex digits")
            .to_be_bytes();
        let adjusted = contrast_color([r, g, b], background);
        if adjusted == [r, g, b] {
            continue;
        }
        if copied == 0 {
            result.reserve(asset.len());
        }
        result.push_str(&asset[copied..hash]);
        result.push_str(&hex(adjusted));
        copied = end;
    }
    if copied == 0 {
        return Cow::Borrowed(asset);
    }
    result.push_str(&asset[copied..]);
    Cow::Owned(result)
}

fn contrast_color(color: [u8; 3], background: [u8; 3]) -> [u8; 3] {
    let background = luminance(background) + 0.05;
    // Choose the endpoint with the higher contrast. Mid-gray
    // backgrounds can fail even with pure white.
    let target = if background / 0.05 > 1.05 / background {
        0
    } else {
        255
    };
    for percent in (0..100).step_by(5) {
        let blend = color
            .map(|channel| ((u16::from(channel) * (100 - percent) + target * percent) / 100) as u8);
        let value = luminance(blend) + 0.05;
        if value.max(background) / value.min(background) >= 4.0 {
            return blend;
        }
    }
    [target as u8; 3]
}

pub const LICENSES: &str = concat!(
    "Hugeicons\n\n",
    include_str!("../assets/licenses/Hugeicons.txt"),
    "\n\nMaterial Icon Theme\n\n",
    include_str!("../assets/licenses/Material-Icon-Theme.txt"),
    "\n\nDevicon\n\n",
    include_str!("../assets/licenses/Devicon.txt"),
    "\n\nJetBrains Mono and AirEdit Mono (modified operator shaping)\n\n",
    include_str!("../assets/licenses/JetBrains-Mono-OFL.txt"),
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revisiting_a_color_keeps_it_hot_when_a_new_theme_replaces_the_oldest() {
        let mut variants = Variants::default();
        let tint = |n| Treatment::Tint([n; 3]);
        for n in 0..COLOR_SLOTS as u8 {
            variants.image(tint(n), || Some(n));
        }
        assert_eq!(*variants.image(tint(0), || panic!("cache miss")), Some(0));
        variants.image(Treatment::Contrast([0; 3]), || None);
        assert_eq!(*variants.image(tint(1), || Some(42)), Some(42));
        assert_eq!(
            *variants.image(tint(0), || panic!("lost hot color")),
            Some(0)
        );
        assert_eq!(
            *variants.image(Treatment::Contrast([0; 3]), || panic!(
                "retried failed raster"
            )),
            None
        );
        assert_eq!(variants.0.len(), COLOR_SLOTS);
    }

    #[test]
    fn file_icons_stay_visible_on_custom_gray_surfaces() {
        for shade in 0..=255 {
            let background = [shade; 3];
            let bg = luminance(background) + 0.05;
            for color in [[255, 202, 40], [41, 118, 219], background] {
                let adjusted = contrast_color(color, background);
                let fg = luminance(adjusted) + 0.05;
                assert!(
                    fg.max(bg) / fg.min(bg) >= 4.0,
                    "{color:?} on {background:?}"
                );
            }
        }
    }

    #[test]
    fn identifies_files_by_name_and_uses_a_generic_fallback() {
        for (name, expected) in [
            ("README.MD", FileIcon::Readme),
            ("Dockerfile.dev", FileIcon::Docker),
            ("build.gradle.kts", FileIcon::Gradle),
            (".gitignore", FileIcon::Git),
            ("View.TSX", FileIcon::ReactTypeScript),
            ("main.rs", FileIcon::Rust),
            ("stack.c", FileIcon::C),
            ("stack.hpp", FileIcon::Cpp),
            ("Stack.CS", FileIcon::CSharp),
            ("migration.sql", FileIcon::Database),
            ("Untitled", FileIcon::Document),
            ("sample.unknown", FileIcon::Document),
        ] {
            assert_eq!(FileIcon::for_name(name), expected, "{name}");
        }
        assert_ne!(
            FileIcon::Toml.asset(Theme::White),
            FileIcon::Toml.asset(Theme::Slate)
        );
    }

    #[test]
    fn all_bundled_file_icons_keep_the_same_contrast_and_geometry() {
        let pattern = regex::Regex::new(r"#[0-9a-fA-F]{6}\b").unwrap();
        for (theme, paper) in [
            (Theme::White, [252, 252, 253]),
            (Theme::Slate, [16, 19, 25]),
        ] {
            for icon in FileIcon::ALL {
                let asset = icon.asset(theme);
                let expected = pattern.replace_all(asset, |matched: &regex::Captures<'_>| {
                    let value = u32::from_str_radix(&matched[0][1..], 16).unwrap();
                    let [_, r, g, b] = value.to_be_bytes();
                    let adjusted = contrast_color([r, g, b], paper);
                    if adjusted == [r, g, b] {
                        matched[0].to_owned()
                    } else {
                        hex(adjusted)
                    }
                });
                assert_eq!(
                    adjust_file_colors(asset, paper),
                    expected,
                    "{icon:?} in {}",
                    theme.label()
                );
            }
        }
        let untouched = "#fff #ffff00ff #ff0000_name #abcxyz #00ff00é #zzz #";
        assert!(matches!(
            adjust_file_colors(untouched, [255; 3]),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn adjusts_only_file_colors_that_need_more_contrast() {
        let yellow = [255, 202, 40];
        let white = [255, 255, 255];
        let slate = [22, 30, 39];
        let adjusted = contrast_color(yellow, white);
        assert_ne!(adjusted, yellow);
        assert!((luminance(white) + 0.05) / (luminance(adjusted) + 0.05) >= 4.0);
        assert_eq!(contrast_color(yellow, slate), yellow);
    }
}
