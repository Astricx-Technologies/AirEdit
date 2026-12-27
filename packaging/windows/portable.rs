//! Windows ZIP entry point. Keep the released editor unchanged and its data
//! next to the launcher, including for windows spawned by the editor.
#![windows_subsystem = "windows"]

use std::os::windows::fs::MetadataExt;
use std::{env, fs, io, process};

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(owner: usize, text: *const u16, title: *const u16, flags: u32) -> i32;
}

fn launch() -> io::Result<process::ExitCode> {
    let root = env::current_exe()?.with_file_name("");
    let data = root.join("AirEditData");
    let app = root.join("App");
    let editor = app.join("AirEdit.exe");
    // Do not follow a junction or symlink out of the extracted folder.
    const REPARSE_POINT: u32 = 0x400;
    let regular = |path: &std::path::Path, directory: bool| -> io::Result<()> {
        let info = fs::symlink_metadata(path)?;
        if info.file_attributes() & REPARSE_POINT != 0 || info.is_dir() != directory {
            return Err(io::Error::other("Unexpected file or folder type"));
        }
        Ok(())
    };
    regular(&app, true)?;
    regular(&editor, false)?;
    if let Err(e) = fs::create_dir(&data)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    regular(&data, true)?;
    let probe = data.join(format!(".write-check-{}", process::id()));
    drop(fs::File::create_new(&probe)?);
    fs::remove_file(probe)?;

    let status = process::Command::new(editor)
        .env("AIREDIT_STATE_DIR", data)
        .args(env::args_os().skip(1))
        .status()?;
    Ok(if status.success() {
        process::ExitCode::SUCCESS
    } else {
        process::ExitCode::from(status.code().unwrap_or(1).try_into().unwrap_or(1))
    })
}

fn main() -> process::ExitCode {
    launch().unwrap_or_else(|error| {
        let message = format!(
            "Extract the entire AirEdit ZIP to a private folder you can write to, then open AirEdit.exe again.\n\n{error}\0"
        );
        let body: Vec<_> = message.encode_utf16().collect();
        let title: Vec<_> = "AirEdit Portable\0".encode_utf16().collect();
        // SAFETY: both buffers are NUL-terminated and valid throughout this synchronous call.
        unsafe { MessageBoxW(0, body.as_ptr(), title.as_ptr(), 0x10) };
        process::ExitCode::FAILURE
    })
}
