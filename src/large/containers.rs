//! Identify common non-text containers in the file reader. Never start the
//! associated application or trust an extension as proof of the format.
use super::*;

#[derive(Debug)]
pub(crate) struct Container {
    kind: &'static str,
    size: u64,
    pub(crate) source: bool,
    pub(crate) image: bool,
    pub(crate) audio: bool,
    pub(crate) external: bool,
}

impl std::fmt::Display for Container {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} · {} bytes", self.kind, self.size)
    }
}
impl std::error::Error for Container {}

fn identify(prefix: &[u8], ext: &str) -> Option<&'static str> {
    Some(match prefix {
        [b'%', b'P', b'D', b'F', b'-', ..] => "PDF document",
        [b'{', b'\\', b'r', b't', b'f', b'0'..=b'9', ..] => "Rich text document",
        [0x89, b'P', b'N', b'G', 13, 10, 26, 10, ..] => "PNG image",
        [0xff, 0xd8, 0xff, ..] => "JPEG image",
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => "GIF image",
        [b'P', b'K', 3, 4, ..] | [b'P', b'K', 5, 6, ..] => match ext {
            "xlsx" | "ods" => "ZIP package · probable spreadsheet",
            "pptx" | "odp" => "ZIP package · probable presentation",
            "docx" | "odt" => "ZIP package · probable document",
            _ => "ZIP archive",
        },
        [0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c, ..] => "7-Zip archive",
        [0x7f, b'E', b'L', b'F', ..] => "ELF binary",
        [b'M', b'Z', ..] if matches!(ext, "exe" | "dll" | "sys") => "Windows binary",
        _ if prefix.starts_with(b"SQLite format 3\0") => "SQLite database",
        _ if prefix.starts_with(b"RIFF") => match prefix.get(8..12)? {
            b"WEBP" => "WebP image",
            b"WAVE" => "WAV audio",
            b"AVI " => "AVI video",
            _ => return None,
        },
        _ if prefix.get(4..8) == Some(b"ftyp") => "Media container",
        _ if prefix.starts_with(b"ID3") && ext == "mp3" => "MP3 audio",
        _ => return None,
    })
}

fn viewer_allowed(kind: &str, ext: &str) -> bool {
    matches!(
        (kind, ext),
        ("PDF document", "pdf")
            | ("Rich text document", "rtf")
            | ("PNG image", "png")
            | ("JPEG image", "jpg" | "jpeg")
            | ("GIF image", "gif")
            | ("WebP image", "webp")
            | ("ZIP package · probable spreadsheet", "xlsx" | "ods")
            | ("ZIP package · probable presentation", "pptx" | "odp")
            | ("ZIP package · probable document", "docx" | "odt")
            | ("WAV audio", "wav")
            | ("MP3 audio", "mp3")
            | ("AVI video", "avi")
            | ("Media container", "mp4" | "mov" | "m4a")
    )
}

pub(crate) fn verify_viewer(path: &Path) -> io::Result<()> {
    if !path.is_absolute() || !std::fs::symlink_metadata(path)?.is_file() {
        return Err(files::invalid("Choose a regular file."));
    }
    let stamp = DiskStamp::read(path)?.ok_or_else(|| files::invalid("File no longer exists."))?;
    let confirmed = check(path, &stamp, true).err().is_some_and(|e| {
        e.get_ref()
            .and_then(|e| e.downcast_ref::<Container>())
            .is_some_and(|info| info.external)
    });
    if !confirmed {
        return Err(files::invalid(
            "The file type no longer matches the selected viewer.",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if path.metadata()?.permissions().mode() & 0o111 != 0 {
            return Err(files::invalid(
                "Executable files cannot be opened in an external viewer.",
            ));
        }
    }
    Ok(())
}

#[test]
fn viewer_requires_a_matching_signature_and_safe_extension() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("note.pdf");
    std::fs::write(&p, b"%PDF-1.7").unwrap();
    assert!(verify_viewer(&p).is_ok());
    std::fs::write(&p, b"MZ123").unwrap();
    assert!(verify_viewer(&p).is_err());
    let p = dir.path().join("photo.exe");
    std::fs::write(&p, b"GIF89a").unwrap();
    assert!(verify_viewer(&p).is_err());
    assert!(!viewer_allowed("SQLite database", "db"));
}

pub(super) fn check(path: &Path, stamp: &DiskStamp, failed: bool) -> io::Result<()> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    // No extra open for successful text loads.
    if !failed
        && !matches!(
            ext.as_str(),
            "pdf"
                | "rtf"
                | "docx"
                | "odt"
                | "xlsx"
                | "ods"
                | "odp"
                | "pptx"
                | "zip"
                | "7z"
                | "db"
                | "sqlite"
                | "sqlite3"
                | "exe"
                | "dll"
                | "sys"
                | "gif"
                | "jpg"
                | "jpeg"
                | "png"
                | "webp"
                | "wav"
                | "mp3"
                | "mp4"
                | "mov"
                | "avi"
                | "m4a"
        )
    {
        return Ok(());
    }
    let mut bytes = [0; 64];
    let n = stamp.len().min(bytes.len() as u64) as usize;
    checked_file(path, stamp)?.read_exact(&mut bytes[..n])?;
    if let Some(kind) = identify(&bytes[..n], &ext) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            Container {
                kind,
                size: stamp.len(),
                audio: kind == "WAV audio",
                image: matches!(
                    kind,
                    "PNG image" | "JPEG image" | "GIF image" | "WebP image"
                ),
                external: viewer_allowed(kind, &ext),
                source: bytes.starts_with(b"{\\rtf"),
            },
        ));
    }
    Ok(())
}

#[test]
fn file_signatures_guard_nontext_and_keep_explicit_rtf_source_access() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("note.RTF");
    std::fs::write(&path, "regular text").unwrap();
    assert!(open(&path, None).is_ok());
    std::fs::write(&path, br"{\rtf1 Hello}").unwrap();
    assert!(
        open(&path, None)
            .err()
            .unwrap()
            .get_ref()
            .unwrap()
            .downcast_ref::<Container>()
            .unwrap()
            .source
    );
    assert!(open(&path, Some(Encoding::Utf8)).is_ok());
    assert_eq!(
        identify(b"PK\x03\x04", "xlsx"),
        Some("ZIP package · probable spreadsheet")
    );
    assert_eq!(
        identify(b"SQLite format 3\0", "bin"),
        Some("SQLite database")
    );
    assert_eq!(identify(b"notes", "pdf"), None);
}
