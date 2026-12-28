#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod actions;
mod appearance;
mod assistance;
mod benchmark;
mod buffer;
mod capture;
mod clipboard;
mod directory_diff;
mod document;
mod editor;
mod evidence;
mod files;
mod folder;
mod folder_ui;
mod fonts;
mod history;
mod icons;
mod indent;
mod json_index;
mod language_service;
mod languages;
mod large;
mod launch;
mod merge;
mod motion;
mod multicursor;
mod paste;
mod print;
mod project_style;
mod recipe;
mod search;
mod session;
mod spelling;
mod syntax;
mod theme;
mod tools;
mod ui;
mod universal;
mod updates;
mod workbench;
mod workspace;

use actions::Message;
use editor::Editor;
use fltk::{app, prelude::*};
use std::path::PathBuf;
use std::process::ExitCode;

static PROFILE_START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn startup_mark(phase: &str) {
    if let Some(start) = PROFILE_START.get() {
        eprintln!(
            "airedit {phase}: {:.2} ms",
            start.elapsed().as_secs_f64() * 1000.
        );
    }
}

/// Use the same uptime clock as the parent process. The parent can then
/// distinguish time before main from delays reading the diagnostic pipe.
#[cfg(target_os = "macos")]
fn uptime_ns() -> Option<u64> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime fills the supplied, writable timespec synchronously.
    (unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut time) } == 0)
        .then(|| time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64)
}

fn main() -> ExitCode {
    let started = std::time::Instant::now();
    #[cfg(target_os = "macos")]
    let entry = uptime_ns();
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(all(not(target_os = "macos"), fltk_pdf))]
    if matches!(args.as_slice(), [arg] if arg == print::worker::COMMAND) {
        if print::worker::serve().is_err() {
            return ExitCode::from(1);
        }
        return ExitCode::SUCCESS;
    }
    // The fixture runner can edit its disposable workspace and capture the
    // client area. Do not expose this developer command in distributed builds.
    if !cfg!(debug_assertions) && args.first().is_some_and(|x| x == "--visual-qa") {
        eprintln!("AirEdit visual checks require a debug executable.");
        return ExitCode::from(2);
    }
    let mut visual = if args.first().is_some_and(|arg| arg == "--visual-qa") {
        let Some(run) = editor::visual_qa::Run::from_args(&mut args) else {
            eprintln!("Invalid QA arguments or missing desktop-qa feature.");
            return ExitCode::from(2);
        };
        Some(run)
    } else {
        None
    };
    if visual.is_some()
        && std::env::var("AIREDIT_QA_BACKGROUND").as_deref() == Ok("1")
        && !cfg!(all(target_os = "macos", feature = "desktop-qa"))
    {
        eprintln!("Background previews require the macOS desktop-qa build.");
        return ExitCode::from(2);
    }
    let mut demo = visual.is_some() && args.is_empty();
    let mut profile_core = false;
    let mut profile_startup = false;
    let mut paths = Vec::new();
    let mut inherit = false;
    let (mut independent, mut wait, mut stdin, mut literal) = (false, false, false, false);
    for argument in args {
        if literal {
            paths.push(PathBuf::from(argument));
        } else if argument == "--" {
            literal = true;
        } else if argument == "--portable" {
            if let Err(error) = session::portable() {
                eprintln!("Portable profile unavailable: {error}");
                return ExitCode::from(2);
            }
        } else if argument == "--wait" {
            wait = true;
        } else if argument == "--inherit-view" && independent {
            inherit = true;
        } else if argument == "--new-window" {
            independent = true;
        } else if argument == "--stdin" || argument == "-" {
            stdin = true;
        } else if argument == "--demo" {
            demo = true;
        } else if argument == "--benchmark-editor" {
            profile_core = true;
        } else if argument == "--profile-startup" {
            profile_startup = true;
        } else if argument == "--version" {
            println!("AirEdit {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        } else if argument == "--icon-licenses" || argument == "--third-party-licenses" {
            print!("{}", icons::LICENSES);
            return ExitCode::SUCCESS;
        } else if argument == "--help" {
            println!(
                "AirEdit [--portable] [--new-window] [--wait] [--stdin | -] [--demo | --version | --third-party-licenses | --benchmark-editor] [FILE or FOLDER ...]"
            );
            return ExitCode::SUCCESS;
        } else {
            paths.push(PathBuf::from(argument));
        }
    }
    if profile_core {
        if let Err(error) = benchmark::run(&paths) {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
        return ExitCode::SUCCESS;
    }
    let input = match stdin
        .then(|| read_stdin(std::io::stdin().lock()))
        .transpose()
    {
        Ok(value) => value,
        Err(error) => {
            eprintln!("AirEdit input error: {error}");
            return ExitCode::from(2);
        }
    };
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    let started = match visual.as_ref().map(|run| run.prepare_startup(started)) {
        Some(Ok(origin)) => origin,
        Some(Err(err)) => {
            eprintln!("Could not prepare the isolated startup fixture: {err}");
            return ExitCode::from(1);
        }
        None => started,
    };
    if profile_startup {
        let _ = PROFILE_START.set(started);
        #[cfg(target_os = "macos")]
        if let Some(entry) = entry {
            eprintln!("AirEdit main entry uptime: {entry} ns");
        }
    }
    // Start the same asynchronous open path for one file and for a selection
    // from a shell or file manager. Never inspect their metadata on the UI thread.
    let mut initial = if !demo && input.is_none() {
        std::mem::take(&mut paths)
    } else {
        Vec::new()
    };
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    let finder_probe =
        if visual.is_some() && std::env::var("AIREDIT_QA_BACKGROUND").as_deref() == Ok("1") {
            match std::env::var("AIREDIT_QA_FINDER").as_deref() {
                Ok("1") => std::mem::take(&mut initial),
                Ok("combined") if initial.len() == 2 => initial.split_off(1),
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };
    let overflow = initial.len() > session::MAX_TABS;
    initial.truncate(session::MAX_TABS);
    let opening = initial.len();
    let (reader, notify) = launch::Reader::start(initial);
    let startup = session::Startup::begin(demo, independent || wait, inherit && !stdin, notify);
    startup_mark("session scheduled");
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    let preview = visual
        .as_ref()
        .and_then(|_| editor::visual_qa::native::preview_application());
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    if preview.is_some() {
        startup_mark("preview application");
    }
    // Create NSApp first so FLTK installs its delegate without calling
    // finishLaunching before we can register the file-open callback.
    #[cfg(target_os = "macos")]
    let cocoa = objc2_app_kit::NSApplication::sharedApplication(
        objc2::MainThreadMarker::new().expect("UI on the main thread"),
    );
    #[cfg(target_os = "linux")]
    fonts::register_linux_faces();
    let application = app::App::default();
    startup_mark("toolkit init");
    let application = application.with_scheme(app::Scheme::Base);
    let (sender, receiver) = app::channel::<Message>();
    #[cfg(target_os = "macos")]
    let (opening, overflow) = {
        // raw_open_callback opens the display and installs the delegate.
        app::raw_open_callback(Some(mac_open::opened));
        startup_mark("display opened");
        #[cfg(feature = "desktop-qa")]
        if let Some(app) = &preview {
            editor::visual_qa::native::prevent_activation(app);
            if !finder_probe.is_empty() {
                editor::visual_qa::native::deliver_files(app, &finder_probe);
                startup_mark("AppKit before finishLaunching");
            }
        }
        cocoa.finishLaunching();
        #[cfg(feature = "desktop-qa")]
        if let Some(app) = &preview {
            editor::visual_qa::native::prevent_activation(app);
        }
        let received = mac_open::connect(sender);
        #[cfg(feature = "desktop-qa")]
        if preview.is_some() {
            assert_eq!(
                received, finder_probe,
                "Unexpected AppKit paths in the isolated window"
            );
        }
        reader.append_native(received, opening, overflow)
    };
    startup_mark("toolkit");
    fonts::initialize();
    startup_mark("system fonts");
    let mut editor = Editor::new(sender, startup, reader);
    let mut before_paint = opening > 0;
    editor.begin_launch(opening, overflow);
    startup_mark("state");
    editor.exit_on_last_close = wait;
    if let Some(text) = input
        && !editor.open_stdin(&text)
    {
        // Return through the normal Rust teardown path. Exiting here without
        // dropping the editor leaves native buffers attached during Windows CRT teardown.
        eprintln!("AirEdit input error: session full. Retry with --new-window --stdin.");
        return ExitCode::from(2);
    }
    #[cfg(target_os = "macos")]
    let mut menu = macos_menu(&mut editor, sender);
    startup_mark("menu");
    if let Some(qa) = visual.as_mut()
        && let Err(error) = qa.setup(&mut editor)
    {
        eprintln!("Visual QA setup failed: {error}");
        return ExitCode::from(1);
    }
    editor.show();
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    if preview.is_some() {
        editor::visual_qa::native::isolate(&editor.ui.window);
    }
    startup_mark("editor ready");
    #[cfg(target_os = "macos")]
    let mut accessibility = editor::accessibility::Bridge::default();
    let mut page_timing = profile_startup && (opening > 0 || !paths.is_empty());
    for path in paths {
        sender.send(Message::OpenPath(path));
    }
    editor.update();
    startup_mark("initial update");
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    if let Some(qa) = &visual {
        match qa.startup_probe(&mut editor) {
            Ok(true) => {
                editor.ui.window.hide();
                return ExitCode::SUCCESS;
            }
            Ok(false) => {}
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(1);
            }
        }
    }
    // AppKit and other native window managers can request display while
    // application.wait() is still dispatching a resize. Let the callback lay
    // out the live widgets before that paint. Hold no borrow across wait().
    let state = std::rc::Rc::new(std::cell::RefCell::new(editor));
    let owner = std::rc::Rc::downgrade(&state);
    state
        .borrow_mut()
        .ui
        .window
        .resize_callback(move |_, _, _, w, h| {
            // A programmatic resize during message dispatch falls back to update().
            // Zero-sized minimize notifications must not collapse the panes.
            if w > 0
                && h > 0
                && let Some(state) = owner.upgrade()
                && let Ok(mut editor) = state.try_borrow_mut()
                && editor.ui.resized()
            {
                editor.layout_window();
            }
        });
    // If a file was read during window setup, bind it before the first
    // toolkit flush. Never wait for storage in order to draw a window.
    #[cfg(target_os = "macos")]
    let mut first_yield = true;
    loop {
        let early = std::mem::take(&mut before_paint);
        #[cfg(target_os = "macos")]
        if !early && std::mem::take(&mut first_yield) {
            // Submit the first window before waiting for another AppKit turn.
            // Never force a placeholder onto the screen during a slow open.
            // Drop the editor borrow before AppKit can call back into layout.
            let ready = state.borrow().launch_paths_ready();
            if ready && let Some(transaction) = objc2::runtime::AnyClass::get(c"CATransaction") {
                startup_mark("submitting window");
                // SAFETY: +[CATransaction flush] is a void, no-argument method.
                // This is the main thread, outside any explicit transaction.
                unsafe {
                    let _: () = objc2::msg_send![transaction, flush];
                }
                startup_mark("initial transaction");
            }
            #[cfg(feature = "desktop-qa")]
            if let Some(qa) = &visual
                && let Err(e) = qa.first_yield(&state.borrow())
            {
                eprintln!("First yield failed: {e}");
                return ExitCode::from(1);
            }
        }
        if !early && !application.wait() {
            break;
        }
        let mut editor = state.borrow_mut();
        while let Some(message) = receiver.recv() {
            if matches!(message, Message::VisualTick) {
                let Some(qa) = visual.as_mut() else { continue };
                match qa.tick(&mut editor) {
                    Ok(true) => {
                        editor.ui.window.hide();
                        return ExitCode::SUCCESS;
                    }
                    Ok(false) => qa.schedule_tick(&editor),
                    Err(error) => {
                        eprintln!("{error}");
                        return ExitCode::from(1);
                    }
                }
                continue;
            }
            #[cfg(target_os = "macos")]
            let profile = (editor.ui.profile.get(), actions::shortcuts::revision());
            editor.handle(message);
            #[cfg(target_os = "macos")]
            if profile != (editor.ui.profile.get(), actions::shortcuts::revision()) {
                update_edit_menu(&mut menu, editor.ui.profile.get(), sender);
            }
            if !editor.ui.window.shown() {
                break;
            }
        }
        if !editor.ui.window.shown() {
            break;
        }
        editor.update();
        #[cfg(target_os = "macos")]
        accessibility.update(&editor);
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if let Some(qa) = visual.as_mut() {
            match qa.measure_key(&editor) {
                Ok(true) => {
                    editor.ui.window.hide();
                    return ExitCode::SUCCESS;
                }
                Ok(false) => {}
                Err(error) => {
                    eprintln!("{error}");
                    return ExitCode::from(1);
                }
            }
        }
        if !early && page_timing && editor.page_loaded() {
            app::flush();
            eprintln!(
                "airedit paged flush: {:.2} ms",
                started.elapsed().as_secs_f64() * 1000.
            );
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if let Some(qa) = visual.as_ref().filter(|run| run.is_log_probe()) {
                if let Err(err) = qa.check_log_page(&editor) {
                    eprintln!("{err}");
                    return ExitCode::from(1);
                }
                editor.ui.window.hide();
                return ExitCode::SUCCESS;
            }
            page_timing = false;
        }
    }
    ExitCode::SUCCESS
}

fn read_stdin(source: impl std::io::Read) -> std::io::Result<String> {
    use std::io::Read;
    const LIMIT: usize = 8 << 20;
    let mut text = String::new();
    source.take(LIMIT as u64 + 1).read_to_string(&mut text)?;
    if text.len() > LIMIT || text.contains('\0') {
        return Err(files::invalid("Expected UTF-8 text up to 8 MiB."));
    }
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

#[test]
fn standard_input_accepts_utf8_and_rejects_binary_or_oversized_content() {
    assert_eq!(
        read_stdin("नमस्ते\r\none\rtwo".as_bytes()).unwrap(),
        "नमस्ते\none\ntwo"
    );
    assert!(read_stdin(&b"a\0b"[..]).is_err());
    assert!(read_stdin(&[0xff][..]).is_err());
    let limit = 8 << 20;
    let data = vec![b'x'; limit + 1];
    assert_eq!(read_stdin(&data[..limit]).unwrap().len(), limit);
    assert!(read_stdin(data.as_slice()).is_err());
}

#[cfg(target_os = "macos")]
mod mac_open {
    use super::*;
    use std::{
        cell::RefCell,
        collections::HashSet,
        ffi::{CStr, OsStr, c_char},
        os::unix::ffi::OsStrExt,
        sync::OnceLock,
    };

    // AppKit delivers openFile: on the main thread, including synchronously
    // during finishLaunching. Retain one extra entry to report overflow.
    #[derive(Default)]
    struct Initial {
        arguments: Option<HashSet<PathBuf>>,
        files: Vec<PathBuf>,
    }

    impl Initial {
        fn collect(&mut self, path: PathBuf) {
            // finishLaunching also echoes non-option argv strings to the
            // delegate. Those are already handled by our own argument parser.
            let args = self
                .arguments
                .get_or_insert_with(|| std::env::args_os().skip(1).map(PathBuf::from).collect());
            if self.files.len() <= session::MAX_TABS && !args.contains(&path) {
                self.files.push(path);
            }
        }
    }

    thread_local! {
        static INITIAL: RefCell<Initial> = RefCell::default();
    }
    static SENDER: OnceLock<app::Sender<Message>> = OnceLock::new();

    pub(super) fn opened(path: *const c_char) {
        if path.is_null() {
            return;
        }
        // SAFETY: FLTK lends this NUL-terminated name only for the callback.
        let bytes = unsafe { CStr::from_ptr(path) }.to_bytes();
        let path = PathBuf::from(OsStr::from_bytes(bytes));
        if let Some(sender) = SENDER.get() {
            sender.send(Message::OpenPath(path));
        } else {
            INITIAL.with_borrow_mut(|initial| initial.collect(path));
        }
    }

    pub(super) fn connect(sender: app::Sender<Message>) -> Vec<PathBuf> {
        let _ = SENDER.set(sender);
        INITIAL.take().files
    }

    #[test]
    fn cli_echoes_do_not_consume_finder_capacity() {
        let mut incoming = Initial {
            arguments: Some([PathBuf::from("東京 notes.txt")].into_iter().collect()),
            ..Initial::default()
        };
        for i in 0..session::MAX_TABS + 5 {
            incoming.collect("東京 notes.txt".into());
            incoming.collect(format!("週報 {i}.txt").into());
        }
        assert_eq!(incoming.files.len(), session::MAX_TABS + 1);
        assert_eq!(
            incoming.files.first().unwrap(),
            &PathBuf::from("週報 0.txt")
        );
    }
}

#[cfg(target_os = "macos")]
fn macos_menu(editor: &mut Editor, sender: app::Sender<Message>) -> fltk::menu::SysMenuBar {
    use fltk::menu::SysMenuBar;
    editor.ui.window.begin();
    let mut menu = SysMenuBar::new(0, 0, 0, 0, None);
    update_edit_menu(&mut menu, editor.ui.profile.get(), sender);
    editor.ui.window.end();
    menu
}

// Build the command table once. Profile switches and edits reuse the callbacks.
#[cfg(target_os = "macos")]
fn update_edit_menu(
    menu: &mut fltk::menu::SysMenuBar,
    profile: session::Profile,
    sender: app::Sender<Message>,
) {
    use actions::{Action, CompareCommand};
    // SAFETY: Fl_Sys_Menu_Bar publicly inherits Fl_Menu_Bar. Only use the
    // base class while the owner is alive, on this thread, without dispatching
    // events. The base add() leaves the costly AppKit conversion until the end.
    let mut table = unsafe { fltk::menu::MenuBar::from_widget(menu.clone()) };
    let created = table.size() > 0;
    for (label, action) in [
        ("File/New Tab", Action::New),
        ("File/New File in Folder…", Action::NewProjectFile),
        ("File/New Folder…", Action::NewProjectFolder),
        ("File/New Window", Action::NewWindow),
        ("File/New Private Tab", Action::Private),
        ("File/New Scratchpad…", Action::NewNote),
        ("File/Switch Scratchpad…", Action::Notes),
        ("File/Review Disk Changes…", Action::ReviewDisk),
        ("File/Open…", Action::Open),
        ("File/Save Named Workspace…", Action::SaveWorkspace),
        ("File/Open Named Workspace…", Action::OpenWorkspace),
        ("File/Open Folder…", Action::OpenFolder),
        ("File/Close Folder", Action::CloseFolder),
        ("File/Open with Encoding…", Action::OpenEncoded),
        ("File/Open Hex Viewer…", Action::Hex),
        ("File/Save", Action::Save),
        ("File/Save As…", Action::SaveAs),
        ("File/Local History…", Action::LocalHistory),
        ("File/Compare Folders…", Action::CompareFolders),
        ("File/Compare with File…", Action::CompareFile),
        ("File/Close Tab", Action::Close),
        ("Edit/Start Recording Text Edits", Action::StartMacro),
        ("Edit/Stop Recording Text Edits", Action::StopMacro),
        ("Edit/Macros/Save Recorded Macro…", Action::SaveMacro),
        ("Edit/Macros/Append Named Macro…", Action::AppendMacro),
        ("Edit/Macros/Rename Named Macro…", Action::RenameMacro),
        ("Edit/Macros/Load Named Macro…", Action::LoadMacro),
        ("Edit/Macros/Run Named Macro…", Action::PlayMacro),
        ("Edit/Macros/Assign Macro Shortcut…", Action::AssignMacro),
        ("Edit/Macros/Delete Named Macro…", Action::DeleteMacro),
        ("Edit/Replay Recorded Edits", Action::RunMacro),
        ("Edit/Review Recorded Edits in Folder…", Action::BatchMacro),
        ("File/Export as PDF…", Action::ExportPdf),
        ("File/Print…", Action::Print),
        ("Edit/Check Spelling…", Action::Spelling),
        ("Edit/Change Indentation…", Action::SelectIndentation),
        ("Edit/Change Tab Width…", Action::SelectTabWidth),
        ("Edit/Use Project Indentation", Action::ProjectIndent),
        ("Edit/Apply EditorConfig in New Draft", Action::ProjectStyle),
        ("View/Choose Layout…", Action::Layout),
        ("View/Edit in Table", Action::Table),
        ("View/Browse JSON Tree…", Action::JsonTree),
        ("View/Compare Two New Inputs", Action::NewComparison),
        (
            "Compare/Previous Change",
            Action::Compare(CompareCommand::Previous),
        ),
        ("Compare/Next Change", Action::Compare(CompareCommand::Next)),
        (
            "Compare/Copy to Left",
            Action::Compare(CompareCommand::CopyLeft),
        ),
        (
            "Compare/Copy to Right",
            Action::Compare(CompareCommand::CopyRight),
        ),
        ("Compare/Swap Sides", Action::Compare(CompareCommand::Swap)),
        (
            "Compare/Ignore Whitespace",
            Action::Compare(CompareCommand::IgnoreWhitespace),
        ),
        ("Edit/Undo", Action::Undo),
        ("Edit/Redo", Action::Redo),
        ("Edit/Add Cursor Above", Action::AddCursorAbove),
        ("Edit/Add Cursor Below", Action::AddCursorBelow),
        ("Edit/Select All Occurrences", Action::AddAllCursors),
        ("Find/Search Everywhere…", Action::SearchAll),
        ("Find/Find…", Action::Find),
        ("Find/Replace…", Action::Replace),
        ("Find/Next Match", Action::NextMatch),
        ("Find/Previous Match", Action::PreviousMatch),
        ("Find/Find in Files…", Action::FolderFind),
        ("Find/Edit Results", Action::EditResults),
        ("Find/Review Result Edits…", Action::ReviewResults),
        ("Find/Undo Selected Folder Lines…", Action::UndoLines),
        ("Find/Undo Last Folder Edit…", Action::UndoBatch),
        ("Find/Replace in Files…", Action::FolderReplace),
        ("Find/Go to Line…", Action::GoToLine),
        ("Find/Navigate Back", Action::Back),
        ("Find/Navigate Forward", Action::Forward),
        ("Language/Choose Language Server…", Action::ConfigureServer),
        ("Language/Go to Definition", Action::Definition),
        ("Language/Complete Symbol", Action::CompleteSymbol),
        ("Language/Diagnostics", Action::Diagnostics),
        ("Language/Preview Rename…", Action::RenameSymbol),
        ("View/Focus Next Pane", Action::NextPane),
        ("View/Focus Previous Pane", Action::PreviousPane),
        ("View/Next Tab", Action::NextTab),
        ("View/Previous Tab", Action::PreviousTab),
        ("View/Switch Tab…", Action::Tabs),
        ("View/Quick Open", Action::QuickOpen),
        ("View/Browse Current Path…", Action::BrowsePath),
        ("View/Settings", Action::Settings),
        ("View/Project Sidebar", Action::ToggleProject),
        ("View/File Inspector", Action::ToggleInspector),
        ("View/Filter Files in Sidebar", Action::FilterFiles),
        ("View/JSON Tools", Action::JsonTools),
        ("View/Markdown Preview", Action::PreviewMarkdown),
        ("View/Follow Log File…", Action::FollowLog),
        ("View/Scratchpad", Action::Scratchpad),
        ("Version Control/History", Action::GitHistory),
        ("Version Control/Working Tree Changes", Action::GitChanges),
        ("View/Command Palette", Action::Commands),
        ("View/Word Wrap", Action::ToggleWrap),
        ("View/Theme…", Action::SelectTheme),
        ("View/Import Custom Theme…", Action::ImportTheme),
        ("View/Editor Font…", Action::SelectFont),
        ("View/Increase Font Size", Action::FontIncrease),
        ("View/Decrease Font Size", Action::FontDecrease),
        ("View/Reset Font Size", Action::FontReset),
        ("View/Split Editor", Action::ToggleSplit),
        ("View/Enlarge Active Pane", Action::WidenPane),
        ("View/Shrink Active Pane", Action::NarrowPane),
        ("View/Balance Panes", Action::BalancePanes),
        ("View/Folding/Toggle at Cursor", Action::CodeFolds),
        ("View/Folding/Fold All", Action::FoldAll),
        ("View/Folding/Unfold All", Action::UnfoldAll),
        ("View/Visible Whitespace", Action::ToggleWhitespace),
        ("View/Indentation Guides", Action::ToggleGuides),
        ("File/Reload File from Disk…", Action::ReloadFile),
        ("File/Restore Recently Closed Tab", Action::ReopenTab),
        ("Edit/Paste Special…", Action::PasteSpecial),
        ("Edit/Paste from Local Clipboard History…", Action::Clips),
        ("Edit/Clear Local Clipboard History", Action::ClearClips),
        ("Edit/Format Document", Action::FormatDocument),
        ("Edit/Format Selection", Action::FormatSelection),
        (
            "Edit/Format JSON",
            Action::Tool(crate::tools::Tool::JsonFormat),
        ),
        (
            "Edit/Format SQL",
            Action::Tool(crate::tools::Tool::SqlFormat),
        ),
        (
            "Edit/Format XML",
            Action::Tool(crate::tools::Tool::XmlFormat),
        ),
        ("Edit/Toggle Line Comment", Action::ToggleComment),
        ("View/Shortcut Profile…", Action::SelectProfile),
        ("Help/Check for Updates…", Action::CheckUpdates),
        ("Help/Third-party Icon Licenses…", Action::IconLicenses),
        ("Edit/Duplicate Line or Selection", Action::Duplicate),
        ("Edit/Add Next Occurrence", Action::AddNextCursor),
    ] {
        let shortcut = action.menu_shortcut(profile);
        if created && let Some(mut item) = table.find_item(label) {
            item.set_shortcut(shortcut);
            continue;
        }
        table.add(label, shortcut, fltk::menu::MenuFlag::Normal, move |_| {
            if !actions::menu::dispatch(action, sender) {
                sender.send(Message::Do(action));
            }
        });
    }
    // FLTK 1.5.23 has no Rust binding for SysMenuBar::update. Its macOS
    // driver converts the table even for an empty choice list (zero inserts).
    let count = table.size();
    menu.add_choice("");
    debug_assert_eq!(table.size(), count);
}
