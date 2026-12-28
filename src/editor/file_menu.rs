//! File actions shared by the navigator, breadcrumbs and named tabs.
use super::*;
use crate::{
    actions::FileIntent,
    icons::Control,
    ui::popup::{self, Item},
};
use std::path::Path;

type Rows = Vec<(Item, Message)>;

fn source_label(left: &Path, right: &Path) -> String {
    let name = left.file_name().unwrap_or_default().to_string_lossy();
    let label = if left.file_name() == right.file_name() {
        // Include the first distinguishing folder. Never print an absolute path.
        left.ancestors()
            .skip(1)
            .zip(right.ancestors().skip(1))
            .enumerate()
            .find(|(_, (a, b))| a.file_name() != b.file_name())
            .and_then(|(depth, (folder, _))| folder.file_name().map(|p| (depth, p)))
            .map_or_else(
                || name.to_string(),
                |(depth, parent)| {
                    let gap = if depth == 0 { " / " } else { " / … / " };
                    format!("{}{gap}{name}", parent.to_string_lossy())
                },
            )
    } else {
        name.into_owned()
    };
    label.replace(char::is_control, " ")
}

impl Editor {
    pub(super) fn show_file_menu(&self, anchor: popup::Anchor, rows: Rows) {
        let (items, mut messages): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        let sender = self.sender;
        popup::show(anchor, items, None, &self.ui.colors, move |pick| {
            if pick < messages.len() {
                sender.send(messages.swap_remove(pick));
            }
        });
    }

    pub(super) fn project_menu(&self, path: PathBuf, x: i32, y: i32) {
        let mut rows = vec![(
            Item::command("Open File", Control::Document),
            Message::OpenPath(path.clone()),
        )];
        self.table_action(&mut rows, &path);
        self.side_action(&mut rows, &path);
        rows.push((
            Item::command("Open in Hex Viewer", Control::Binary),
            Message::OpenHex(path.clone()),
        ));
        self.compare_actions(&mut rows, &path, true);
        rows.push((
            Item::command("Git History", Control::Branch).section(),
            Message::FileHistory(path.clone()),
        ));
        self.path_actions(&mut rows, &path);
        self.show_file_menu(popup::Anchor::Pointer(x, y), rows);
    }

    pub(super) fn path_actions(&self, rows: &mut Rows, path: &Path) {
        rows.push((
            Item::command("Copy Path", Control::Copy).section(),
            Message::CopyPath(path.to_owned()),
        ));
        rows.push((
            Item::command(
                if cfg!(windows) {
                    "Show in File Explorer"
                } else if cfg!(target_os = "macos") {
                    "Reveal in Finder"
                } else {
                    "Open Containing Folder"
                },
                Control::OpenFolder,
            ),
            Message::RevealPath(path.to_owned()),
        ));
        if let Some(relative) = self
            .root
            .as_ref()
            .and_then(|root| path.strip_prefix(root).ok())
            && !relative.as_os_str().is_empty()
        {
            rows.push((
                Item::command("Copy Relative Path", Control::Tree),
                Message::CopyPath(relative.to_owned()),
            ));
        }
    }

    pub(super) fn table_action(&self, rows: &mut Rows, path: &Path) {
        if crate::workbench::grid::is_delimited(path) {
            let hint = if self.document().path.as_deref() == Some(path) {
                Action::Table.hint(self.ui.profile.get())
            } else {
                ""
            };
            rows.push((
                Item::command("Edit in Table", Control::Table).with_shortcut(hint),
                Message::FileTarget(path.to_owned(), FileIntent::Table),
            ));
        }
    }

    pub(super) fn side_action(&self, rows: &mut Rows, path: &Path) {
        let active = self.document();
        if !self.pages.contains_key(&active.id) && active.path.as_deref() != Some(path) {
            rows.push((
                Item::command("Open to the Side", Control::Split),
                Message::FileTarget(path.to_owned(), FileIntent::Beside(active.id)),
            ));
        }
    }

    pub(super) fn compare_actions(&self, rows: &mut Rows, path: &Path, navigator: bool) {
        let active = self.document();
        let current = active.path.as_deref() == Some(path);
        let selected = self.ui.selected_for_compare();
        let direct = navigator
            && !current
            && !active.private
            && !active.is_placeholder()
            && !self.pages.contains_key(&active.id);
        let pair = selected.as_deref().filter(|left| *left != path);
        if let Some(left) = pair {
            fltk::draw::set_font(fltk::enums::Font::Helvetica, 13);
            let label = crate::ui::compact_name(&source_label(left, path), 208., fltk::draw::width);
            rows.push((
                Item::command(&format!("Compare with “{label}”"), Control::Compare).section(),
                Message::FileTarget(path.to_owned(), FileIntent::CompareWith(left.to_owned())),
            ));
        }
        let alternate = |title| {
            if pair.is_some() {
                Item::command(title, Control::Document)
            } else {
                Item::command(title, Control::Compare).section()
            }
        };
        if direct {
            if selected.is_none() || selected != active.path {
                rows.push((
                    alternate("Compare with Active File"),
                    Message::FileCompare(path.to_owned(), active.id),
                ));
            }
        } else {
            let hint = if current {
                Action::CompareFile.hint(self.ui.profile.get())
            } else {
                ""
            };
            rows.push((
                alternate("Compare with…").with_shortcut(hint),
                Message::FileTarget(path.to_owned(), FileIntent::ChooseComparison),
            ));
        }
        if selected.as_deref() == Some(path) {
            rows.push((
                Item::command("Clear Compare Selection", Control::Close),
                Message::SelectComparison(None),
            ));
        } else {
            rows.push((
                Item::command("Select for Compare", Control::Cursor),
                Message::SelectComparison(Some(path.to_owned())),
            ));
        }
    }

    pub(super) fn select_comparison(&mut self, path: Option<PathBuf>) {
        self.ui.notice(if path.is_some() {
            "Left file selected. Open another file’s menu to compare."
        } else {
            "Compare selection cleared."
        });
        self.ui.mark_for_compare(path);
    }

    pub(super) fn file_target(&mut self, path: PathBuf, intent: FileIntent) {
        if let Some(index) = self
            .documents
            .iter()
            .position(|d| d.path.as_ref() == Some(&path))
        {
            self.run_file_intent(index, intent);
            return;
        }
        // The tree and named tabs provide resolved paths. Use the regular
        // loader and its capacity, location and save ownership checks.
        if self.pending.contains_key(&path) {
            self.ui
                .notice("This file is loading. Try again when it opens.");
            return;
        }
        let focus = self.open_focus();
        self.open_resolved(path.clone(), None, None, false);
        if let Some(documents::Pending::Open {
            expected,
            intent: action,
        }) = self.pending.get_mut(&path)
        {
            *expected = Some(focus);
            *action = Some(intent);
        }
    }

    pub(super) fn run_file_intent(&mut self, index: usize, intent: FileIntent) {
        let target = &self.documents[index];
        if target.private || self.pages.contains_key(&target.id) {
            self.ui.notice("Choose a regular file.");
            return;
        }
        match intent {
            FileIntent::FindInLog => {
                let id = target.id;
                self.activate(index);
                if self.document().id == id {
                    self.show_find(false);
                }
            }
            FileIntent::Table => {
                let id = target.id;
                self.activate(index);
                if self.document().id == id {
                    self.open_grid();
                }
            }
            FileIntent::ChooseComparison => {
                self.activate(index);
                self.open_compare();
            }
            FileIntent::CompareWith(left) => {
                if self.ui.selected_for_compare().as_ref() != Some(&left) {
                    self.ui
                        .notice("Compare selection changed. Choose the pair again.");
                    return;
                }
                if target.path.as_ref() == Some(&left) {
                    self.ui.notice("Choose a different file.");
                    return;
                }
                self.compare_selected(left, index);
            }
            FileIntent::Beside(id) => {
                if self.document().id != id || self.pages.contains_key(&id) || self.active == index
                {
                    return;
                }
                let other = !self.ui.active_on_right();
                if !self.ui.split() {
                    self.ui.set_split(true);
                } else if self.parked_pane.is_some() {
                    // Switch first so replacing an existing peer saves its
                    // viewport. The original pane remains mounted throughout.
                    self.focus_pane(other);
                }
                self.activate(index);
                self.pane_names();
                self.schedule_checkpoint();
            }
        }
    }
}

#[test]
fn comparison_label_disambiguates_nearby_folders_and_keeps_control_characters_out() {
    let target = Path::new("/private/new/src/Plan.java");
    assert_eq!(
        source_label(Path::new("/private/old/src/Plan.java"), target),
        "old / … / Plan.java"
    );
    assert_eq!(
        source_label(Path::new("/private/older\nplan.java"), target),
        "older plan.java"
    );
}

pub(super) fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    if let Some(friendly) = ordinary_windows_path(&text) {
        return friendly;
    }
    text.into_owned()
}

#[cfg(any(windows, test))]
fn ordinary_windows_path(path: &str) -> Option<String> {
    let raw = path.strip_prefix(r"\\?\")?;
    let (ordinary, components) = if let Some(unc) = raw.strip_prefix(r"UNC\") {
        if unc
            .split('\\')
            .take(2)
            .filter(|part| !part.is_empty())
            .count()
            < 2
        {
            return None;
        }
        (format!(r"\\{unc}"), unc)
    } else if raw.as_bytes().first()?.is_ascii_alphabetic() && raw.get(1..3) == Some(r":\") {
        (raw.to_owned(), &raw[3..])
    } else {
        return None;
    };
    if ordinary.encode_utf16().count() >= 260 {
        return None;
    }
    if components.is_empty() {
        return Some(ordinary);
    }
    for part in components.split('\\') {
        let stem = part.split('.').next()?.trim_end().to_ascii_uppercase();
        if part.is_empty()
            || part.ends_with(['.', ' '])
            || part.contains(['/', ':', '*', '?', '"', '<', '>', '|'])
            || part.chars().any(char::is_control)
            || matches!(
                stem.as_str(),
                "CON" | "AUX" | "NUL" | "PRN" | "CONIN$" | "CONOUT$"
            )
            || stem
                .strip_prefix("COM")
                .or_else(|| stem.strip_prefix("LPT"))
                .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
        {
            return None;
        }
    }
    Some(ordinary)
}

#[cfg(target_os = "macos")]
pub(super) fn quick_look(path: &Path) -> std::io::Result<()> {
    crate::large::verify_viewer(path)?;
    let mut child = std::process::Command::new("/usr/bin/qlmanage")
        .arg("-p")
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub(super) fn external_viewer(path: &Path) -> std::io::Result<()> {
    crate::large::verify_viewer(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                operation: *const u16,
                file: *const u16,
                params: *const u16,
                dir: *const u16,
                show: i32,
            ) -> isize;
        }
        let regular = path.to_str().and_then(ordinary_windows_path);
        let path = regular.as_deref().map(Path::new).unwrap_or(path);
        let file: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let operation: Vec<_> = "open".encode_utf16().chain([0]).collect();
        let null = std::ptr::null();
        // Both strings are terminated and live for the synchronous call.
        if unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                file.as_ptr(),
                null,
                null,
                1,
            )
        } <= 32
        {
            return Err(std::io::Error::other(
                "No associated app could open this file.",
            ));
        }
    }
    #[cfg(not(windows))]
    {
        let program = if cfg!(target_os = "macos") {
            "/usr/bin/open"
        } else {
            "xdg-open"
        };
        let mut child = std::process::Command::new(program).arg(path).spawn()?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    Ok(())
}

pub(super) fn reveal(path: &Path) -> std::io::Result<()> {
    if !path.is_absolute() {
        return Err(crate::files::invalid("Choose a saved file."));
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn SHParseDisplayName(
                path: *const u16,
                ctx: *mut std::ffi::c_void,
                pidl: *mut *mut std::ffi::c_void,
                attrs: u32,
                out: *mut u32,
            ) -> i32;
            fn SHOpenFolderAndSelectItems(
                pidl: *const std::ffi::c_void,
                count: u32,
                children: *const *const std::ffi::c_void,
                flags: u32,
            ) -> i32;
        }
        #[link(name = "ole32")]
        unsafe extern "system" {
            fn CoInitializeEx(reserved: *mut std::ffi::c_void, mode: u32) -> i32;
            fn CoUninitialize();
            fn CoTaskMemFree(block: *mut std::ffi::c_void);
        }
        // Balance both S_OK and S_FALSE, without uninitializing an
        // apartment owned by FLTK or an accessibility client.
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe {
                    CoUninitialize();
                }
            }
        }
        let init = unsafe { CoInitializeEx(std::ptr::null_mut(), 2) };
        let _apartment = if init >= 0 { Some(Apartment) } else { None };
        if init < 0 && init as u32 != 0x80010106 {
            // RPC_E_CHANGED_MODE
            return Err(std::io::Error::from_raw_os_error(init));
        }
        let mut item = std::ptr::null_mut();
        let display = display_path(path);
        let name: Vec<_> = std::ffi::OsStr::new(&display)
            .encode_wide()
            .chain(Some(0))
            .collect();
        // Let the shell parse one absolute path, without command-line switches.
        unsafe {
            let status = SHParseDisplayName(
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut item,
                0,
                std::ptr::null_mut(),
            );
            if status < 0 || item.is_null() {
                return Err(std::io::Error::from_raw_os_error(status));
            }
            let result = SHOpenFolderAndSelectItems(item, 0, std::ptr::null(), 0);
            CoTaskMemFree(item);
            if result < 0 {
                return Err(std::io::Error::from_raw_os_error(result));
            }
        }
    }
    #[cfg(not(windows))]
    {
        #[cfg(target_os = "macos")]
        let mut child = std::process::Command::new("/usr/bin/open")
            .arg("-R")
            .arg(path)
            .spawn()?;
        #[cfg(not(target_os = "macos"))]
        let mut child = std::process::Command::new("xdg-open")
            .arg(path.parent().unwrap_or(path))
            .spawn()?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    Ok(())
}

#[test]
fn shell_paths_preserve_verbatim_semantics_when_necessary() {
    assert_eq!(ordinary_windows_path(r"\\?\C:\").as_deref(), Some(r"C:\"));
    assert_eq!(
        ordinary_windows_path(r"\\?\C:\My Files\order.csv").as_deref(),
        Some(r"C:\My Files\order.csv")
    );
    assert_eq!(
        ordinary_windows_path(r"\\?\UNC\host\share\file").as_deref(),
        Some(r"\\host\share\file")
    );
    for path in [
        r"\\?\GLOBALROOT\Device\a",
        r"\\?\D:\CON.txt",
        r"\\?\C:\a.\b",
        r"\\?\C:\a \b",
        r"\\?\C:\..\file",
    ] {
        assert!(ordinary_windows_path(path).is_none());
    }
    assert!(ordinary_windows_path(&format!(r"\\?\C:\{}", "a".repeat(257))).is_none());
}
