//! The FLTK printer owns process-wide drawing state. Run one file surface on
//! a fresh main thread without sharing that state with the interactive editor.
//! No document paths or contents are passed in command-line arguments.
use std::{
    fs::File,
    io::{self, IsTerminal, Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(crate) const COMMAND: &str = "--airedit-pdf-pipe";
const MAX_TEXT: usize = 2 << 20;
const MAX_FONT: usize = 1024;
const MAX_PDF: u64 = 128 << 20;
const FAILED: &str = "Could not export PDF. Try saving as PDF from Print.";

fn request(mut input: impl Read) -> io::Result<(String, usize, String)> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    let mut header = [0; 9];
    input.read_exact(&mut header)?;
    let [a, b, c, d, tabs, f, g, h, i] = header;
    let length = u32::from_be_bytes([f, g, h, i]) as usize;
    if [a, b, c, d] != *b"AEP1" || !(1..=16).contains(&tabs) || !(1..=MAX_FONT).contains(&length) {
        return Err(invalid());
    }
    let mut font = vec![0; length];
    input.read_exact(&mut font)?;
    let font = String::from_utf8(font).map_err(|_| invalid())?;
    let mut text = String::new();
    input.take(MAX_TEXT as u64 + 1).read_to_string(&mut text)?;
    if font.contains('\0') || text.contains('\0') || text.is_empty() || text.len() > MAX_TEXT {
        return Err(invalid());
    }
    Ok((text, tabs.into(), font))
}

// Only a private temporary file is passed to the native print driver.
// The editor remains responsible for checking and replacing the destination.
pub(crate) fn serve() -> io::Result<()> {
    if io::stdin().is_terminal() || io::stdout().is_terminal() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let (text, tabs, font) = request(io::stdin().lock())?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("page.pdf");
    #[cfg(target_os = "linux")]
    crate::fonts::register_linux_faces();
    let _app = fltk::app::App::default().with_scheme(fltk::app::Scheme::Base);
    crate::fonts::initialize();
    let ligatures = font == crate::fonts::bundled_name(true);
    let bundled = ligatures || font == crate::fonts::bundled_name(false);
    crate::fonts::apply_code_font((!bundled).then_some(font.as_str()), ligatures);
    let mut out = io::stdout().lock();
    match super::surface::render(&path, &text, tabs) {
        Ok(count) => {
            let mut file = File::open(path)?;
            if file.metadata()?.len() > MAX_PDF {
                return Err(io::ErrorKind::InvalidData.into());
            }
            out.write_all(&(count as u16).to_be_bytes())?;
            io::copy(&mut file, &mut out)?;
        }
        Err(message) => {
            out.write_all(&0_u16.to_be_bytes())?;
            out.write_all(message.as_bytes())?;
        }
    }
    out.flush()
}

pub(crate) fn render(path: &Path, text: &str, tabs: usize, font: &str) -> Result<usize, String> {
    if !(1..=MAX_TEXT).contains(&text.len())
        || !(1..=16).contains(&tabs)
        || !(1..=MAX_FONT).contains(&font.len())
    {
        return Err(FAILED.into());
    }
    let dir = path.parent().ok_or(FAILED)?;
    let mut cmd = Command::new(std::env::current_exe().map_err(|_| FAILED)?);
    cmd.arg(COMMAND)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Keep incomplete output inside the parent's temporary directory even
    // when a native driver crashes or has to be stopped.
    cmd.env("TMPDIR", dir).env("TEMP", dir).env("TMP", dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|_| FAILED)?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let mut stdout = child.stdout.take().expect("piped stdout");
    let transfer = move || -> io::Result<Result<usize, String>> {
        stdin.write_all(b"AEP1")?;
        stdin.write_all(&[tabs as u8])?;
        stdin.write_all(&(font.len() as u32).to_be_bytes())?;
        stdin.write_all(font.as_bytes())?;
        stdin.write_all(text.as_bytes())?;
        drop(stdin);
        let mut count = [0; 2];
        stdout.read_exact(&mut count)?;
        let pages = u16::from_be_bytes(count) as usize;
        if pages == 0 {
            let mut error = String::new();
            stdout.take(1024).read_to_string(&mut error)?;
            return Ok(Err(error));
        }
        let mut pdf = File::create_new(path)?;
        if pages > 500 || io::copy(&mut stdout.take(MAX_PDF + 1), &mut pdf)? > MAX_PDF {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Ok(pages))
    };
    // Drain both pipes concurrently with the timeout. Neither a hung driver
    // nor a blocked write should indefinitely prevent the editor from quitting.
    std::thread::scope(|scope| {
        let stream = std::thread::Builder::new()
            .name("pdf-io".into())
            .spawn_scoped(scope, transfer);
        let deadline = Instant::now() + Duration::from_secs(90);
        if let Ok(stream) = stream {
            while Instant::now() < deadline {
                match child.try_wait() {
                    Ok(Some(status)) if status.success() => {
                        return stream.join().map_err(|_| FAILED)?.map_err(|_| FAILED)?;
                    }
                    Ok(Some(_)) => return Err(FAILED.into()),
                    Err(_) => break,
                    Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        Err(FAILED.into())
    })
}

#[test]
fn pdf_request_checks_limits_before_drawing() {
    let message = b"AEP1\x04\0\0\0\x04MonoHello";
    assert_eq!(
        request(&message[..]).unwrap(),
        ("Hello".into(), 4, "Mono".into())
    );
    for invalid in [
        b"" as &[u8],
        b"AEP1\0\0\0\0\x04MonoHello",
        b"AEP1\x04\xff\xff\xff\xff",
        b"AEP1\x04\0\0\0\x04Mono",
        b"AEP1\x04\0\0\0\x04Mon\0Hello",
    ] {
        assert!(request(invalid).is_err());
    }
    assert!(request((&message[..]).chain(io::repeat(b'x'))).is_err());
}
