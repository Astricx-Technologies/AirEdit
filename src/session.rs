mod drafts;
mod preload;
use crate::files::{self, DiskStamp, Format};
use crate::large::{self, DocumentData};
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::PathBuf,
};

pub(crate) const MAX_TABS: usize = 128;
const MAX_STATE_BYTES: u64 = 384 * 1024 * 1024;
// Decode draft payloads incrementally before retaining an entire JSON
// buffer plus Serde's unescaped scratch space becomes expensive.
const STREAM_DRAFTS_AT: u64 = 2 * 1024 * 1024;
const BUFFER_LIMIT: u64 = 32 * 1024 * 1024;

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum Theme {
    White,
    Slate,
    HighContrast,
    #[default]
    System,
    Custom,
}

impl Theme {
    pub const ALL: [Self; 5] = [
        Self::White,
        Self::Slate,
        Self::System,
        Self::HighContrast,
        Self::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::White => "White",
            Self::Slate => "Slate",
            Self::HighContrast => "High Contrast",
            Self::System => "System",
            Self::Custom => "Custom",
        }
    }
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum Profile {
    #[default]
    Native,
    Notepad,
    Sublime,
    Windows,
}

impl Profile {
    #[cfg(target_os = "windows")]
    pub const ALL: [Self; 4] = [Self::Native, Self::Notepad, Self::Sublime, Self::Windows];
    #[cfg(not(target_os = "windows"))]
    pub const ALL: [Self; 3] = [Self::Native, Self::Notepad, Self::Sublime];

    pub fn label(self) -> &'static str {
        match self {
            Self::Native => "Native",
            Self::Notepad => "Notepad++",
            Self::Sublime => "Sublime Text",
            Self::Windows => "Windows (Ctrl+P prints)",
        }
    }
}

#[derive(Deserialize, Serialize)]
pub struct Draft<T = String> {
    // Short-lived result from the session reader. It must never be written
    // into session.json, even if the disk file is later missing.
    #[serde(skip)]
    pub(crate) preloaded: Option<DocumentData>,
    #[serde(default)]
    pub indent: crate::indent::Indent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Box<crate::merge::Link>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<std::sync::Arc<String>>,
    #[serde(default)]
    pub sheet_clean: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<std::sync::Arc<crate::folder::Sheet>>,
    pub path: Option<PathBuf>,
    pub name: String,
    pub text: Option<T>,
    pub format: Format,
    pub stamp: Option<DiskStamp>,
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrap: Option<bool>,
    #[serde(default)]
    pub sql_dialect: crate::tools::SqlDialect,
    pub cursor: i32,
    #[serde(default)]
    pub large_page: Option<u64>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub bookmarks: Vec<i32>,
    #[serde(default)]
    pub read_only: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Workspace {
    pub name: String,
    pub root: Option<PathBuf>,
    pub paths: Vec<(PathBuf, i32)>,
    pub selected: PathBuf,
    pub split: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<WorkspaceLayout>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct WorkspaceLayout {
    pub explorer: bool,
    pub inspector: bool,
    pub compact: bool,
    pub minimap: bool,
    pub quick_actions: bool,
    pub pins: u16,
    pub order: Vec<usize>,
    pub comparison: Option<PathBuf>,
    pub find: Option<String>,
}

#[cfg(test)]
#[test]
fn workspace_layout_round_trips_without_changing_old_workspaces() {
    let mut group: Workspace = serde_json::from_str(
        r#"{"name":"daily","paths":[],"selected":"b","root":null,"split":null}"#,
    )
    .unwrap();
    assert!(group.layout.is_none());
    group.layout = Some(WorkspaceLayout {
        comparison: Some("a".into()),
        find: Some("invoice".into()),
        order: vec![1, 0],
        ..Default::default()
    });
    let restored: Workspace = serde_json::from_slice(&serde_json::to_vec(&group).unwrap()).unwrap();
    let layout = restored.layout.unwrap();
    assert_eq!(layout.find.as_deref(), Some("invoice"));
    assert_eq!(layout.order, [1, 0]);
    assert_eq!(layout.comparison, Some("a".into()));
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct WindowSettings {
    pub theme: Theme,
    pub custom_theme: Option<crate::theme::Custom>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub other_themes: Vec<crate::theme::Custom>,
    pub editor_font: Option<String>,
    pub editor_size: Option<i32>,
    pub compact: bool,
    pub project_width: Option<i32>,
    pub follow_active_file: Option<bool>,
    pub accent: Option<u32>,
    pub reduce_motion: bool,
    pub ligatures: Option<bool>,
    pub line_spacing: i32,
    pub minimap: bool,
    pub auto_indent: Option<bool>,
    pub pair_brackets: bool,
    pub show_whitespace: bool,
    pub disable_word_highlight: bool,
    pub disable_paste_hints: bool,
    pub indent_guides: bool,
    pub profile: Profile,
    pub shortcuts: Vec<(String, String)>,
    pub word_wrap: bool,
    #[serde(rename = "recent_first")]
    pub recent_tabs: bool,
    pub quick_actions: Option<bool>,
    pub toolbar_pins: u16,
    pub toolbar_order: Vec<usize>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Session<T = String> {
    // Keep the legacy top-level keys in session.json. Only these presentation
    // preferences may be shared with another instance.
    #[serde(flatten)]
    pub view: WindowSettings,
    pub library: crate::recipe::Library,
    pub recently_closed: Vec<PathBuf>,
    pub recent_files: Vec<PathBuf>,
    pub split_editor: bool,
    pub capture_key: Option<char>,
    pub snippets: Vec<(String, String)>,
    pub language_rules: Vec<crate::languages::ProjectRule>,
    pub root: Option<PathBuf>,
    pub active: usize,
    pub tabs: Vec<Draft<T>>,
    pub workspaces: Vec<Workspace>,
    pub history_paused: bool,
    pub recover_json: bool,
    pub ask_before_quit: bool,
    pub updates: crate::updates::Preferences,
}

pub(crate) type Restored = Session<files::Text>;

impl<T> Draft<T> {
    pub(crate) fn reopen(&mut self, path: &std::path::Path) -> io::Result<files::Loaded> {
        // Revalidate before attaching. A network sync or external save may
        // have happened while the platform created its menus and controls.
        if let Some(DocumentData::Text(file)) = self.preloaded.take()
            && file.path == path
            && file.format.encoding == self.format.encoding
            && DiskStamp::read(path)?.as_ref() == Some(&file.stamp)
        {
            return Ok(file);
        }
        files::load(path, Some(self.format.encoding))
    }

    pub(crate) fn reopen_page(
        &mut self,
        path: &std::path::Path,
        page: u64,
    ) -> io::Result<large::Opened> {
        let stamp = large::require_stamp(path)?;
        if let Some(DocumentData::Large(opened)) = self.preloaded.take()
            && opened.path == path
            && opened.stamp == stamp
            && opened.page.index == page.min(opened.page.last_index)
        {
            return Ok(opened);
        }
        large::open_page(path, &stamp, page)
    }
}

const MAX_VIEW: u64 = 512 * 1024;
#[test]
fn old_window_settings_and_new_pins_round_trip() {
    let mut view: WindowSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(view.toolbar_pins, 0);
    assert_eq!(view.quick_actions, None);
    view.quick_actions = Some(true);
    view.toolbar_pins = 0b1001101;
    let next: WindowSettings = serde_json::from_slice(&serde_json::to_vec(&view).unwrap()).unwrap();
    assert_eq!(next.toolbar_pins, 0b1001101);
    assert_eq!(next.quick_actions, Some(true));
}

impl WindowSettings {
    pub(crate) fn code_size(&self) -> i32 {
        self.editor_size
            .unwrap_or(crate::ui::EDITOR_SIZE)
            .clamp(10, 30)
    }

    pub fn read(input: impl Read) -> io::Result<Self> {
        let mut bytes = Vec::new();
        input.take(MAX_VIEW + 1).read_to_end(&mut bytes)?;
        if bytes.len() > MAX_VIEW as usize {
            return Err(files::invalid("Window preferences are too large."));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn in_directory(directory: PathBuf) -> io::Result<Self> {
        // Fresh and legacy profiles may predate the view-only cache.
        for name in ["window.json", "session.json"] {
            let path = directory.join(name);
            if let Some(file) = Self::open_regular(&path)?
                && file.metadata()?.len() <= MAX_VIEW
            {
                match Self::read(file) {
                    Ok(settings) => return Ok(settings),
                    Err(_) if name == "window.json" => continue,
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(Self::default())
    }

    fn open_regular(path: &std::path::Path) -> io::Result<Option<File>> {
        match fs::symlink_metadata(path) {
            Ok(meta) if !meta.is_file() => return Ok(None),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
            _ => {}
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let file = options.open(path)?;
        Ok(file.metadata()?.is_file().then_some(file))
    }

    fn independent(inherit: bool) -> io::Result<PreparedView> {
        // A child window uses the live view sent by its parent. A CLI window
        // reads saved preferences. Neither loads tabs or takes a recovery lock.
        let view = if inherit {
            Self::read(std::io::stdin().lock())?
        } else {
            state_dir()
                .map(Self::in_directory)
                .transpose()?
                .unwrap_or_default()
        };
        let font = crate::fonts::Registered::preload(
            view.editor_font.as_deref(),
            view.ligatures.unwrap_or_default(),
        );
        crate::startup_mark("window preferences prepared");
        Ok((view, font))
    }

    fn encoded(&self) -> io::Result<Vec<u8>> {
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() > MAX_VIEW as usize {
            return Err(files::invalid("Window preferences are too large."));
        }
        Ok(bytes)
    }

    pub fn send(&self, mut pipe: impl io::Write) -> io::Result<()> {
        // Send a complete, bounded settings document. The unbuffered pipe
        // would otherwise perform a system call for each JSON fragment.
        pipe.write_all(&self.encoded()?)
    }

    fn cache(&self, path: &std::path::Path) -> io::Result<()> {
        let bytes = self.encoded()?;
        let stamp = match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => Some(DiskStamp::from_metadata(&meta)),
            Ok(_) => return Err(files::invalid("Window preferences must be a regular file.")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        if let Some(file) = Self::open_regular(path)? {
            let mut existing = Vec::new();
            file.take(bytes.len() as u64 + 1)
                .read_to_end(&mut existing)?;
            if existing == bytes {
                return Ok(());
            }
        }
        files::write_checked(path, stamp.as_ref(), &bytes, true)
    }
}

#[derive(Clone)]
pub struct Storage {
    _lock: std::sync::Arc<File>,
    path: PathBuf,
    secondary: bool,
}

// Read preferences and prepare the font while the toolkit starts. Only
// primary windows move the recovery lock and documents back to the UI.
type PreparedView = (WindowSettings, Option<crate::fonts::Registered>);
type OpenedSession = (Storage, Restored, Option<crate::fonts::Registered>);
type Reader<T> = Option<std::thread::JoinHandle<io::Result<T>>>;

fn finish_read<T>(worker: Reader<T>, fallback: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    match worker {
        // Only retry if no thread started. A failed reader may have consumed
        // the settings pipe, so attempting to read again would lose the error.
        None => fallback(),
        Some(job) => job
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("Session reader stopped."))),
    }
}

pub enum Startup {
    Demo,
    Independent {
        inherit: bool,
        worker: Reader<PreparedView>,
    },
    Extra {
        recover: bool,
        inherit: bool,
        worker: Reader<OpenedSession>,
    },
    Primary(Reader<OpenedSession>),
}

impl Startup {
    pub fn extra(recover: bool, inherit: bool) -> Self {
        Self::Extra {
            recover,
            inherit,
            worker: std::thread::Builder::new()
                .name("window-recovery".into())
                .spawn(move || Storage::extra(recover, inherit))
                .ok(),
        }
    }
    pub fn begin(
        demo: bool,
        independent: bool,
        inherit: bool,
        notify: Option<crate::launch::Restoring>,
    ) -> Self {
        if demo {
            Self::Demo
        } else if independent {
            Self::Independent {
                inherit,
                worker: std::thread::Builder::new()
                    .name("window-preferences".into())
                    .spawn(move || WindowSettings::independent(inherit))
                    .ok(),
            }
        } else {
            Self::Primary(
                std::thread::Builder::new()
                    .name("session-reader".into())
                    .spawn(move || Storage::restore(notify))
                    .ok(),
            )
        }
    }

    pub fn finish(self, warnings: &mut Vec<String>) -> (Option<Storage>, Restored) {
        match self {
            Self::Demo => (None, Session::default()),
            Self::Independent { inherit, worker } => {
                let (view, font) = finish_read(worker, || WindowSettings::independent(inherit))
                    .unwrap_or_else(|err| {
                        warnings.push(format!("Using default settings. {err}"));
                        (WindowSettings::default(), None)
                    });
                if let Some(font) = font {
                    font.install();
                }
                (
                    None,
                    Session {
                        view,
                        ..Session::default()
                    },
                )
            }
            Self::Extra {
                recover,
                inherit,
                worker,
            } => match finish_read(worker, || Storage::extra(recover, inherit)) {
                Ok((storage, session, font)) => {
                    if let Some(font) = font {
                        font.install();
                    }
                    (Some(storage), session)
                }
                Err(error) => {
                    warnings.push(format!("{error} · This window has no recovery."));
                    (None, Session::default())
                }
            },
            Self::Primary(worker) => {
                let restored = finish_read(worker, || Storage::restore(None));
                match restored {
                    Ok((storage, session, font)) => {
                        if let Some(font) = font {
                            font.install();
                        }
                        (Some(storage), session)
                    }
                    Err(error) => {
                        warnings.push(format!("Recovery unavailable: {error}"));
                        (None, Session::default())
                    }
                }
            }
        }
    }
}

// A missing checkpoint is a first run. An existing entry which is not a
// regular file must surface an error, so the next autosave cannot replace
// it with an empty session. In particular, opening a FIFO can hang startup.
fn recovery_entry(path: &std::path::Path) -> io::Result<Option<DiskStamp>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(DiskStamp::from_metadata(&meta))),
        Ok(_) => Err(files::invalid(
            "Recovery data and its lock must be regular files.",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn open_recovery_file(path: &std::path::Path, lock: bool) -> io::Result<Option<File>> {
    if recovery_entry(path)?.is_none() && !lock {
        return Ok(None);
    }
    let mut options = OpenOptions::new();
    options.read(true).write(lock).create(lock);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Recheck at open if the entry was replaced since the metadata call.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x00200000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(files::invalid("Recovery requires a regular file."));
    }
    Ok(Some(file))
}

impl Storage {
    fn restore(notify: Option<crate::launch::Restoring>) -> io::Result<OpenedSession> {
        let storage = Self::open()?;
        let (mut session, prepared) = storage.load_for_startup()?;
        if let Some(notify) = notify {
            let _ = notify.send(
                session
                    .tabs
                    .iter()
                    .filter_map(|tab| tab.path.clone())
                    .collect(),
            );
        }
        let font = preload::run(&mut session.tabs, files::MAX_EDIT_BYTES, || {
            prepared.or_else(|| {
                crate::fonts::Registered::preload(
                    session.view.editor_font.as_deref(),
                    session.view.ligatures.unwrap_or_default(),
                )
            })
        });
        #[cfg(target_os = "macos")]
        if let Some(face) = font.as_ref()
            && session.view.editor_font.is_none()
            && let Some(tab) = session.tabs.get(session.active)
            && let Some(text) = tab.text.as_deref().or_else(|| {
                tab.preloaded.as_ref().map(|data| match data {
                    DocumentData::Text(file) => file.text.as_str(),
                    DocumentData::Large(opened) => opened.text.as_str(),
                })
            })
        {
            face.prepare_scripts(text, tab.cursor, &session.view);
        }
        crate::startup_mark("disk preloads finished");
        #[cfg(all(feature = "desktop-qa", indexed_binding))]
        if crate::PROFILE_START.get().is_some() {
            let count = session
                .tabs
                .iter()
                .filter(|d| d.preloaded.is_some())
                .count();
            eprintln!("Prepared {count} disk tabs");
        }
        Ok((storage, session, font))
    }

    // A long decode can outlast toolkit initialization, leaving Core Text
    // registration and the first glyph rasterization on the first paint.
    // Overlap those operations only for large checkpoints on multicore Macs.
    fn load_for_startup(&self) -> io::Result<(Restored, Option<crate::fonts::Registered>)> {
        use std::thread;
        if !cfg!(target_os = "macos")
            || !recovery_entry(&self.path)?
                .is_some_and(|stamp| (BUFFER_LIMIT..=MAX_STATE_BYTES).contains(&stamp.len()))
            || thread::available_parallelism().map_or(1, |n| n.get()) < 3
        {
            return Ok((self.load()?, None));
        }
        thread::scope(|scope| {
            let worker = thread::Builder::new()
                .name("font-prepare".into())
                .spawn_scoped(scope, || {
                    // This cache is only a hint. It cannot change preferences
                    // or assign the prepared face to the other ligature slot.
                    let cache = self.path.with_file_name("window.json");
                    let view = WindowSettings::open_regular(&cache)
                        .ok()?
                        .map(WindowSettings::read)
                        .transpose()
                        .ok()?
                        .unwrap_or_default();
                    crate::fonts::Registered::preload(
                        view.editor_font.as_deref(),
                        view.ligatures.unwrap_or_default(),
                    )
                })
                .ok();
            let loaded = self.load();
            let prepared = worker.and_then(|job| job.join().ok().flatten());
            Ok((loaded?, prepared))
        })
    }

    pub fn history_dir(&self) -> PathBuf {
        self.path.with_file_name("history")
    }

    pub fn scratchpad(&self) -> PathBuf {
        self.path.with_file_name("Scratchpad.md")
    }

    pub fn open() -> io::Result<Self> {
        let directory = state_dir()
            .ok_or_else(|| files::invalid("No per-user state directory is available."))?;
        Self::open_in(directory)
    }

    pub(crate) fn open_in(directory: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&directory)?;
        let lock = open_recovery_file(&directory.join("session.lock"), true)?
            .ok_or_else(|| files::invalid("Missing recovery lock."))?;
        lock.try_lock().map_err(io::Error::from)?;
        Ok(Self {
            _lock: std::sync::Arc::new(lock),
            path: directory.join("session.json"),
            secondary: false,
        })
    }

    fn extra(recover: bool, inherit: bool) -> io::Result<OpenedSession> {
        let base = state_dir().ok_or_else(|| files::invalid("Missing profile directory"))?;
        let (view, font) = WindowSettings::independent(inherit)?;
        let storage = Self::reserve_window(&base, recover)?;
        let session = if recover {
            storage.load()?
        } else {
            Session {
                view,
                ..Session::default()
            }
        };
        Ok((storage, session, font))
    }

    // Locks last until the last in-flight checkpoint completes. A new window
    // never reuses a draft, even after a crash or a damaged session file.
    fn reserve_window(base: &std::path::Path, recover: bool) -> io::Result<Self> {
        fs::create_dir_all(base)?;
        let mut candidates: Vec<_> = (1..=12).map(|n| base.join(format!("window-{n}"))).collect();
        if recover {
            candidates.sort_by_cached_key(|dir| {
                std::cmp::Reverse(
                    dir.join("session.json")
                        .symlink_metadata()
                        .and_then(|m| m.modified())
                        .ok(),
                )
            });
        }
        for dir in candidates {
            if !recover
                && let Err(e) = fs::create_dir(&dir)
                && e.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(e);
            }
            if !dir
                .symlink_metadata()
                .is_ok_and(|meta| meta.file_type().is_dir())
            {
                continue;
            }
            let Ok(mut store) = Self::open_in(dir) else {
                continue;
            };
            if recovery_entry(&store.path).is_ok_and(|entry| entry.is_some() == recover) {
                store.secondary = true;
                return Ok(store);
            }
        }
        Err(files::invalid(if recover {
            "No closed window has recoverable drafts"
        } else {
            "All additional recovery slots are in use. Recover a closed window and save its drafts"
        }))
    }

    pub fn load(&self) -> io::Result<Restored> {
        // Small and noncompact sessions use Serde directly. Bound the
        // fallback allocation even for unusually formatted profiles.
        self.read_session(BUFFER_LIMIT)
    }

    fn read_session(&self, buffer_limit: u64) -> io::Result<Restored> {
        let Some(file) = open_recovery_file(&self.path, false)? else {
            return Ok(Session::default());
        };
        let stamp = DiskStamp::from_metadata(&file.metadata()?);
        let length = stamp.len();
        if length > MAX_STATE_BYTES {
            return Err(files::invalid(
                "The saved session exceeds the recovery limit.",
            ));
        }
        let mut reader = file.take(length + 1);
        let try_blocks = length > buffer_limit.min(STREAM_DRAFTS_AT);
        let session: Restored = if try_blocks && let Some(session) = drafts::read(&mut reader)? {
            crate::startup_mark("draft blocks decoded");
            session
        } else {
            if try_blocks {
                // Retain the same handle and length check for older layouts.
                use std::io::Seek;
                reader.get_mut().rewind()?;
                reader.set_limit(length + 1);
            }
            if length <= buffer_limit {
                let mut bytes = Vec::with_capacity(length as usize + 1);
                reader.read_to_end(&mut bytes)?;
                serde_json::from_slice(&bytes)?
            } else {
                serde_json::from_reader(io::BufReader::with_capacity(128 * 1024, &mut reader))?
            }
        };
        if reader.limit() != 1 || recovery_entry(&self.path)?.as_ref() != Some(&stamp) {
            return Err(files::invalid(
                "The saved session changed while it was loading.",
            ));
        }
        // Never let a subsequent checkpoint replace an oversized profile
        // with only the subset of tabs the editor can open.
        if session.tabs.len() > MAX_TABS {
            return Err(files::invalid(
                "Too many tabs to restore. The saved session was left untouched.",
            ));
        }
        // The native text buffer accepts NUL-terminated strings. A corrupt
        // draft must not become an empty tab on the next checkpoint. Failing
        // the read keeps the original profile untouched for recovery.
        if session.tabs.iter().any(|tab| {
            tab.text
                .as_deref()
                .is_some_and(|text| text.as_bytes().contains(&0))
        }) {
            return Err(files::invalid(
                "A recovered draft contains a null character. The saved session was left untouched.",
            ));
        }
        Ok(session)
    }

    pub fn save(&self, session: &Session<impl Serialize>) -> io::Result<()> {
        self.save_state(
            session,
            MAX_STATE_BYTES,
            recovery_entry(&self.path)?.as_ref(),
        )
    }

    pub(crate) fn checkpoint(&self, session: Session<impl Serialize>) -> io::Result<()> {
        if self.secondary
            && !session
                .tabs
                .iter()
                .any(|d| d.text.is_some() || d.review.is_some() || d.sheet.is_some())
        {
            // Only retire this locked window's checkpoint once no drafts remain.
            if recovery_entry(&self.path)?.is_some() {
                fs::remove_file(&self.path)?;
            }
            return Ok(());
        }
        self.checkpoint_limited(session, MAX_STATE_BYTES)
    }

    fn checkpoint_limited(
        &self,
        mut session: Session<impl Serialize>,
        limit: u64,
    ) -> io::Result<()> {
        let stamp = recovery_entry(&self.path)?;
        let result = self.save_state(&session, limit, stamp.as_ref());
        if !matches!(&result, Err(error) if error.kind() == io::ErrorKind::FileTooLarge) {
            return result;
        }
        // Never let the new optional large originals crowd out unsaved text.
        // Retry against the same on-disk revision. Smaller originals, drafts,
        // pending review decisions and all user preferences remain intact.
        let mut removed = false;
        for tab in &mut session.tabs {
            if tab
                .original
                .as_ref()
                .is_some_and(|s| s.len() > crate::document::saved::SMALL)
            {
                tab.original = None;
                removed = true;
            }
        }
        if removed {
            self.save_state(&session, limit, stamp.as_ref())
        } else {
            result
        }
    }

    fn save_state(
        &self,
        session: &Session<impl Serialize>,
        limit: u64,
        stamp: Option<&DiskStamp>,
    ) -> io::Result<()> {
        use std::io::Write;
        if session.tabs.len() > MAX_TABS {
            return Err(files::invalid("Too many tabs for a recovery checkpoint."));
        }
        files::write_stream(&self.path, stamp, true, |file| {
            let mut writer = io::BufWriter::with_capacity(128 * 1024, file);
            serde_json::to_writer(&mut writer, session)?;
            writer.flush()?;
            if writer.get_ref().metadata()?.len() > limit {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    "This session has too much unsaved text to recover. Save your files.",
                ));
            }
            Ok(())
        })?;
        // Never make a successful recovery checkpoint depend on this cache.
        if !self.secondary
            && let Err(error) = session.view.cache(&self.path.with_file_name("window.json"))
        {
            eprintln!("Could not refresh independent window settings: {error}");
        }
        Ok(())
    }
}

static PORTABLE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
pub fn is_portable() -> bool {
    PORTABLE.get().is_some()
}
pub fn portable() -> io::Result<()> {
    let dir = env::current_exe()?.with_file_name("AirEditData");
    if dir.is_symlink() {
        return Err(files::invalid("Portable state cannot be a symlink."));
    }
    fs::create_dir_all(&dir)?;
    let _ = PORTABLE.set(dir);
    Ok(())
}
fn state_dir() -> Option<PathBuf> {
    if let Some(dir) = PORTABLE.get() {
        return Some(dir.clone());
    }
    for key in ["AIREDIT_STATE_DIR", "RUSTYPAD_STATE_DIR"] {
        if let Some(path) = env::var_os(key).filter(|path| !path.is_empty()) {
            return Some(PathBuf::from(path));
        }
    }
    if cfg!(target_os = "windows") {
        return Some(profile_dir(
            PathBuf::from(env::var_os("LOCALAPPDATA")?),
            true,
        ));
    }
    if cfg!(target_os = "macos") {
        return Some(profile_dir(
            PathBuf::from(env::var_os("HOME")?).join("Library/Application Support"),
            true,
        ));
    }
    let root = env::var_os("XDG_STATE_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))?;
    Some(profile_dir(root, false))
}

// Never copy or rename recovery data. Older installs must share the original
// session.lock and keep absolute scratchpad and local history paths intact.
fn profile_dir(root: PathBuf, desktop_case: bool) -> PathBuf {
    let (current, legacy) = if desktop_case {
        ("AirEdit", "RustyPad")
    } else {
        ("airedit", "rustypad")
    };
    let current = root.join(current);
    let legacy = root.join(legacy);
    if !current.exists() && legacy.is_dir() {
        legacy
    } else {
        current
    }
}

pub fn notes(root: &std::path::Path) -> Vec<PathBuf> {
    let mut notes = vec![root.join("Scratchpad.md")];
    let dir = root.join("Scratchpads");
    if !dir.is_symlink()
        && let Ok(entries) = fs::read_dir(dir)
    {
        notes.extend(
            entries
                .take(128)
                .flatten()
                .filter(|e| {
                    e.file_type().is_ok_and(|t| t.is_file())
                        && e.path().extension().is_some_and(|ext| ext == "md")
                })
                .map(|e| e.path()),
        );
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_checkpoint_preserves_the_last_complete_session() {
        use std::io::Write;
        const CHILD_DIR: &str = "AIREDIT_TEST_CRASH_PROFILE";
        if let Some(dir) = env::var_os(CHILD_DIR) {
            let storage = Storage::open_in(dir.into()).unwrap();
            let stamp = DiskStamp::read(&storage.path).unwrap().unwrap();
            files::write_stream(&storage.path, Some(&stamp), true, |out| {
                out.write_all(br#"{"tabs":[{"text":"incomplete"#)?;
                out.sync_all()?;
                // No unwinding, final checkpoint, or temporary file cleanup.
                std::process::exit(86)
            })
            .unwrap();
            panic!("The interrupted writer must not return");
        }
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open_in(dir.path().into()).unwrap();
        let state: Session = serde_json::from_value(serde_json::json!({
            "tabs":[{"name":"Draft","text":"line\nअक्षर","cursor":5,"pinned":true,"bookmarks":[1],
                     "format":{"encoding":"Utf8","line_ending":"Lf","mixed":false}}]
        }))
        .unwrap();
        storage.save(&state).unwrap();
        let expected = fs::read(&storage.path).unwrap();
        drop(storage);
        let result = std::process::Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "session::tests::interrupted_checkpoint_preserves_the_last_complete_session",
            ])
            .env(CHILD_DIR, dir.path())
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(86), "{result:?}");
        let storage = Storage::open_in(dir.path().into()).unwrap();
        assert_eq!(fs::read(&storage.path).unwrap(), expected);
        let restored = storage.load().unwrap();
        let draft = &restored.tabs[restored.active];
        assert_eq!(draft.text.as_deref(), Some("line\nअक्षर"));
        assert!(draft.pinned);
        assert_eq!(draft.cursor, 5);
        assert_eq!(draft.bookmarks, [1]);
    }

    #[test]
    fn preloading_is_bounded_transient_and_revalidates_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("日記.txt");
        let body = "private file data\r\n";
        fs::write(&path, body).unwrap();
        let clean = serde_json::json!({
            "path":path, "name":"日記.txt", "cursor":0,
            "format":{"encoding":"Utf8","line_ending":"CrLf","mixed":false}
        });
        let mut state: Session = serde_json::from_value(serde_json::json!({
            "tabs":vec![clean;5],
        }))
        .unwrap();
        state.tabs[0].text = Some("Recovered draft".into());
        state.tabs[1].large_page = Some(0);
        state.tabs[2].format.encoding = files::Encoding::Latin1;
        preload::run(&mut state.tabs, body.len() as u64, || ());
        assert_eq!(
            state
                .tabs
                .iter()
                .map(|tab| tab.preloaded.is_some())
                .collect::<Vec<_>>(),
            [false, false, false, true, false]
        );
        let json = serde_json::to_string(&state).unwrap();
        assert!(json.contains("Recovered draft"));
        assert!(!json.contains("private file data") && !json.contains("preloaded"));
        fs::write(&path, "新しいテキスト").unwrap();
        assert_eq!(
            state.tabs[3].reopen(&path).unwrap().text.as_str(),
            "新しいテキスト"
        );
        preload::run(&mut state.tabs, 1024, || ());
        fs::remove_file(&path).unwrap();
        assert!(state.tabs[3].reopen(&path).is_err());
        assert_eq!(state.tabs[0].text.as_deref(), Some("Recovered draft"));
    }

    #[cfg(unix)]
    #[test]
    fn nonregular_recovery_entries_cannot_hang_or_replace_existing_data() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let data = br#"{"editor_size":19}"#;
        let original = base.join("other.json");
        fs::write(&original, data).unwrap();
        let lock = base.join("session.lock");
        symlink(&original, &lock).unwrap();
        assert!(Storage::open_in(base.into()).is_err());
        fs::remove_file(lock).unwrap();
        let storage = Storage::open_in(base.into()).unwrap();
        assert!(storage.load().unwrap().tabs.is_empty());
        symlink(&original, &storage.path).unwrap();
        assert!(storage.load().is_err());
        assert!(storage.save(&Session::<String>::default()).is_err());
        assert_eq!(fs::read_link(&storage.path).unwrap(), original);
        assert_eq!(fs::read(&original).unwrap(), data);
        fs::remove_file(&storage.path).unwrap();
        let name = std::ffi::CString::new(storage.path.as_os_str().as_encoded_bytes()).unwrap();
        // The test owns this path in its private temporary directory.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(storage.load().is_err());
        assert!(storage.save(&Session::<String>::default()).is_err());
    }

    #[test]
    fn a_null_in_a_draft_cannot_silently_empty_the_recovered_tab() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open_in(dir.path().into()).unwrap();
        let mut data = serde_json::json!({"tabs":[{
            "name":"Plan", "text":"one\u{0}two", "cursor":0,
            "format":{"encoding":"Utf8","line_ending":"Lf","mixed":false}
        }]});
        let damaged = serde_json::to_vec(&data).unwrap();
        fs::write(&storage.path, &damaged).unwrap();
        for result in [storage.load(), storage.read_session(0)] {
            assert!(result.is_err_and(|e| e.to_string().contains("null character")));
        }
        assert_eq!(fs::read(&storage.path).unwrap(), damaged);
        data["tabs"][0]["text"] = serde_json::json!(r"one\u0000two");
        fs::write(&storage.path, serde_json::to_vec(&data).unwrap()).unwrap();
        assert_eq!(
            storage.load().unwrap().tabs[0].text.as_deref(),
            Some(r"one\u0000two")
        );
    }

    #[test]
    fn recovery_readers_preserve_utf8_escapes_and_reject_damaged_data() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open_in(dir.path().into()).unwrap();
        let session: Session = Session {
            snippets: vec![("पूर्व".into(), "中文\n\t\"שלום\" 🏔️".repeat(12000))],
            ..Session::default()
        };
        storage.save(&session).unwrap();
        assert_eq!(storage.load().unwrap().snippets, session.snippets);
        assert_eq!(storage.read_session(0).unwrap().snippets, session.snippets);
        let damaged = br#"{"tabs": ["#;
        fs::write(&storage.path, damaged).unwrap();
        assert!(storage.load().is_err());
        assert!(storage.read_session(0).is_err());
        assert_eq!(fs::read(&storage.path).unwrap(), damaged);
        assert!(Storage::open_in(dir.path().into()).is_err());
    }

    #[test]
    fn updates_default_on_for_legacy_profiles_and_belong_to_the_main_session() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open_in(dir.path().into()).unwrap();
        let legacy = r#"{"theme":"Slate","tabs":[{"name":"Untitled","text":"未保存","format":{"encoding":"Utf8","line_ending":"Lf","mixed":false},"cursor":0}]}"#;
        fs::write(&storage.path, legacy).unwrap();
        let mut state = storage.load().unwrap();
        assert_eq!(state.updates.delay(500), Some(0));
        state.updates.automatic = false;
        storage.save(&state).unwrap();
        assert_eq!(storage.load().unwrap().updates.delay(500), None);
        state.updates.automatic = true;
        state.updates.last_attempt = Some(500);
        storage.save(&state).unwrap();
        let restored = storage.load().unwrap();
        assert_eq!(restored.updates.delay(501), Some(86_399));
        assert!(restored.view.theme == Theme::Slate);
        assert_eq!(
            restored.tabs[0].text.as_deref(),
            state.tabs[0].text.as_deref()
        );
        let secondary = fs::read_to_string(dir.path().join("window.json")).unwrap();
        assert!(!secondary.contains("updates"));
        assert!(!secondary.contains("last_attempt"));
    }

    #[test]
    fn child_settings_use_the_live_view_and_reject_oversize_before_writing() {
        let mut view = WindowSettings {
            theme: Theme::Slate,
            editor_size: Some(17),
            editor_font: Some("Cascadia Mono".into()),
            profile: Profile::Sublime,
            shortcuts: vec![("New Window".into(), "⌘8".into())],
            ..Default::default()
        };
        let mut data = Vec::new();
        view.send(&mut data).unwrap();
        let saved = WindowSettings::read(data.as_slice()).unwrap();
        assert!(saved.theme == Theme::Slate && saved.profile == Profile::Sublime);
        assert_eq!(saved.editor_size, view.editor_size);
        assert_eq!(saved.editor_font, view.editor_font);
        assert_eq!(saved.shortcuts, view.shortcuts);
        data.clear();
        view.editor_font = Some("x".repeat(MAX_VIEW as usize));
        assert!(view.send(&mut data).is_err());
        assert!(data.is_empty());
    }

    #[test]
    fn worker_failure_does_not_read_the_inheritance_pipe_twice() {
        let failure = std::thread::spawn(|| Err::<(), _>(io::Error::other("truncated view")));
        let err = finish_read(Some(failure), || panic!("tried to reread input")).unwrap_err();
        assert_eq!(err.to_string(), "truncated view");
        assert_eq!(finish_read(None, || Ok(17)).unwrap(), 17);

        let worker = std::thread::spawn(|| Err(files::invalid("missing view")));
        let mut warnings = Vec::new();
        let (storage, session) = Startup::Independent {
            inherit: true,
            worker: Some(worker),
        }
        .finish(&mut warnings);
        assert!(storage.is_none() && session.tabs.is_empty());
        assert_eq!(warnings, ["Using default settings. missing view"]);
    }

    #[test]
    fn separate_recovery_requires_explicit_reopen_and_keeps_other_windows_locked() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path();
        let primary = Storage::open_in(base.into()).unwrap();
        let first = Storage::reserve_window(base, false).unwrap();
        let path = first.path.clone();
        fs::write(&path,r#"{"tabs":[{"name":"Notes","cursor":0,"text":"draft","path":null,"format":{"encoding":"Utf8","line_ending":"Lf","mixed":false}}]}"#).unwrap();
        assert!(Storage::reserve_window(base, true).is_err());
        drop(first);
        let second = Storage::reserve_window(base, false).unwrap();
        assert_ne!(second.path, path);
        let resumed = Storage::reserve_window(base, true).unwrap();
        assert_eq!(resumed.path, path);
        assert_eq!(
            resumed.load().unwrap().tabs[0].text.as_deref(),
            Some("draft")
        );
        resumed.checkpoint(Session::<String>::default()).unwrap();
        assert!(!path.exists());
        assert!(primary.load().unwrap().tabs.is_empty());
        drop(resumed);
        assert_eq!(Storage::reserve_window(base, false).unwrap().path, path);
    }
    #[test]
    fn independent_window_reads_only_preferences_even_with_a_locked_large_session() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().to_owned();
        let storage = Storage::open_in(base.clone()).unwrap();
        let mut session: Session = Session::default();
        session.view.theme = Theme::Slate;
        session.view.editor_size = Some(18);
        session.view.project_width = Some(358);
        session.view.follow_active_file = Some(false);
        session.view.ligatures = Some(true);
        session
            .view
            .shortcuts
            .push(("Open".into(), "Ctrl+U".into()));
        session.capture_key = Some('J');
        session
            .snippets
            .push(("confidential".into(), "z".repeat(MAX_VIEW as usize)));
        session.recent_files.push("confidential.md".into());
        storage.save(&session).unwrap();
        let text = fs::read_to_string(base.join("window.json")).unwrap();
        for key in [
            "tabs",
            "confidential",
            "capture_key",
            "root",
            "workspaces",
            "library",
            "snippets",
        ] {
            assert!(!text.contains(key));
        }
        let view = WindowSettings::in_directory(base).unwrap();
        assert!(view.theme == Theme::Slate);
        assert_eq!(view.editor_size, Some(18));
        assert_eq!(view.ligatures, Some(true));
        assert_eq!(view.shortcuts, session.view.shortcuts);
        assert_eq!(view.project_width, Some(358));
        assert_eq!(view.follow_active_file, Some(false));
        let legacy = WindowSettings::read(br#"{"compact":true}"#.as_slice()).unwrap();
        assert!(
            legacy.compact && legacy.project_width.is_none() && legacy.follow_active_file.is_none()
        );
        assert_eq!(storage.load().unwrap().snippets, session.snippets);
        assert!(WindowSettings::read(vec![b' '; MAX_VIEW as usize + 1].as_slice()).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn bad_window_cache_falls_back_without_following_links() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().to_owned();
        let cache = base.join("window.json");
        fs::write(base.join("session.json"), r#"{"editor_size":17}"#).unwrap();
        fs::write(&cache, "{").unwrap();
        assert_eq!(
            WindowSettings::in_directory(base.clone())
                .unwrap()
                .editor_size,
            Some(17)
        );
        let other = base.join("other.json");
        fs::rename(&cache, &other).unwrap();
        fs::write(&other, r#"{"editor_size":25}"#).unwrap();
        std::os::unix::fs::symlink(&other, &cache).unwrap();
        assert_eq!(
            WindowSettings::in_directory(base).unwrap().editor_size,
            Some(17)
        );
        assert!(WindowSettings::default().cache(&cache).is_err());
        assert_eq!(fs::read_to_string(other).unwrap(), r#"{"editor_size":25}"#);
    }

    #[test]
    fn existing_profiles_keep_drafts_history_and_the_same_lock() {
        for desktop in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().to_owned();
            let current = root.join(if desktop { "AirEdit" } else { "airedit" });
            assert_eq!(profile_dir(root.clone(), desktop), current);
            let old = root.join(if desktop { "RustyPad" } else { "rustypad" });
            fs::create_dir_all(old.join("history")).unwrap();
            fs::write(old.join("session.json"),r#"{"theme":"Slate","editor_size":18,"tabs":[{"name":"Untitled","text":"Draft 日本語","format":{"encoding":"Utf8","line_ending":"Lf","mixed":false},"cursor":0}]}"#).unwrap();
            fs::write(old.join("Scratchpad.md"), "Keep").unwrap();
            let storage = Storage::open_in(profile_dir(root.clone(), desktop)).unwrap();
            assert!(Storage::open_in(old.clone()).is_err());
            assert_eq!(storage.history_dir(), old.join("history"));
            assert_eq!(fs::read_to_string(storage.scratchpad()).unwrap(), "Keep");
            let session = storage.load().unwrap();
            assert!(session.view.theme == Theme::Slate);
            assert_eq!(session.view.editor_size, Some(18));
            assert_eq!(session.tabs[0].text.as_deref(), Some("Draft 日本語"));
            assert!(!current.exists());
        }
    }
}
