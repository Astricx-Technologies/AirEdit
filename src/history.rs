//! Private, bounded pre-save versions. The index is the directory itself.
use crate::files::{self, DiskStamp, Encoding};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use time::OffsetDateTime;

const MAX_VERSION: u64 = 4 << 20;
const MAX_TOTAL: u64 = 64 << 20;
const PER_FILE: usize = 20;
const MAX_COUNT: usize = 1000;

fn key(path: &Path) -> String {
    format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes()))
}

#[derive(Clone)]
pub struct Version {
    pub label: String,
    pub path: PathBuf,
}

fn entries(folder: &Path) -> io::Result<Vec<(String, u64)>> {
    if folder.is_symlink() {
        return Err(files::invalid("History cannot follow links."));
    }
    let mut items = Vec::new();
    let dir = match fs::read_dir(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(items),
        other => other?,
    };
    for file in dir.take(2 * MAX_COUNT) {
        let file = file?;
        let name = file.file_name().to_string_lossy().into_owned();
        if name.len() == 89
            && name.ends_with(".txt")
            && name.as_bytes()[20] == b'-'
            && name.as_bytes()[..20].iter().all(u8::is_ascii_digit)
            && name.as_bytes()[21..85].iter().all(u8::is_ascii_hexdigit)
            && file.file_type()?.is_file()
        {
            items.push((name, file.metadata()?.len()));
        }
    }
    items.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    Ok(items)
}

pub fn versions(folder: &Path, path: &Path) -> io::Result<Vec<Version>> {
    let suffix = format!("-{}.txt", key(path));
    let mut result = Vec::new();
    for (name, size) in entries(folder)? {
        if !name.ends_with(&suffix) {
            continue;
        }
        let Ok(micros) = name[..20].parse::<i128>() else {
            continue;
        };
        let Ok(when) = OffsetDateTime::from_unix_timestamp_nanos(micros * 1000) else {
            continue;
        };
        let label = format!(
            "{:04}-{:02}-{:02}   {:02}:{:02}:{:02}.{:03} UTC   ·   {} bytes",
            when.year(),
            when.month() as u8,
            when.day(),
            when.hour(),
            when.minute(),
            when.second(),
            when.millisecond(),
            size
        );
        result.push(Version {
            label,
            path: folder.join(name),
        });
    }
    Ok(result)
}

pub fn capture(
    folder: &Path,
    path: &Path,
    expected: &DiskStamp,
    encoding: Encoding,
) -> io::Result<()> {
    if expected.len() > MAX_VERSION || path.starts_with(folder) {
        return Ok(());
    }
    // Two Compare panes may finish concurrently. Serialize history retention
    // so each writer sees the other version and pruning never runs twice.
    static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = WRITER.lock().unwrap_or_else(|poison| poison.into_inner());
    let before = files::load_limited(path, Some(encoding), MAX_VERSION)?;
    if before.stamp != *expected || before.path != path {
        return Err(files::invalid("File changed before saving."));
    }
    fs::create_dir_all(folder)?;
    if fs::symlink_metadata(folder)?.file_type().is_symlink() {
        return Err(files::invalid("History directory is a link."));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    }
    let hash = key(path);
    let time = OffsetDateTime::now_utc().unix_timestamp_nanos() / 1000;
    let name = format!("{time:020}-{hash}.txt");
    files::write_checked(&folder.join(&name), None, before.text.as_bytes(), true)?;
    let mut total = 0;
    let mut count = 0;
    let mut own = 0;
    for (entry, size) in entries(folder)? {
        let same = entry[21..85] == hash;
        if (same && own >= PER_FILE) || count >= MAX_COUNT || total + size > MAX_TOTAL {
            fs::remove_file(folder.join(entry))?;
        } else {
            total += size;
            count += 1;
            own += usize::from(same);
        }
    }
    Ok(())
}

pub fn read(version: &Version) -> io::Result<String> {
    if version.path.parent().is_none_or(Path::is_symlink) || version.path.is_symlink() {
        return Err(files::invalid("This version is unavailable."));
    }
    let mut file = fs::File::open(&version.path)?;
    if file.metadata()?.len() > MAX_VERSION {
        return Err(files::invalid("Stored version is too large."));
    }
    let mut text = String::new();
    use std::io::Read;
    Read::by_ref(&mut file)
        .take(MAX_VERSION + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_VERSION || text.contains('\0') {
        return Err(files::invalid("Invalid local version."));
    }
    Ok(text)
}

pub fn clear(folder: &Path, file: &Path) -> io::Result<()> {
    crate::folder::timeline::clear(folder, file)?;
    for version in versions(folder, file)? {
        fs::remove_file(version.path)?
    }
    Ok(())
}

pub fn searchable(folder: &Path) -> io::Result<Vec<Version>> {
    Ok(entries(folder)?
        .into_iter()
        .take(MAX_COUNT)
        .filter_map(|(name, _)| {
            let micros = name[..20].parse::<i128>().ok()?;
            let when = OffsetDateTime::from_unix_timestamp_nanos(micros * 1000).ok()?;
            Some(Version {
                label: format!(
                    "{} {:02}:{:02}:{:02}.{:03} UTC",
                    when.date(),
                    when.hour(),
                    when.minute(),
                    when.second(),
                    when.millisecond()
                ),
                path: folder.join(name),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions_are_bounded_and_scoped_to_the_exact_file() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let folder = root.join("history");
        let file = root.join("memo");
        let other = root.join("copy");
        for n in 0..22 {
            fs::write(&file, format!("café {n}\r\n")).unwrap();
            let stamp = DiskStamp::read(&file).unwrap().unwrap();
            capture(&folder, &file, &stamp, Encoding::Utf8).unwrap();
        }
        let list = versions(&folder, &file).unwrap();
        assert_eq!(list.len(), PER_FILE);
        assert_eq!(read(&list[0]).unwrap(), "café 21\n");
        assert!(versions(&folder, &other).unwrap().is_empty());
        clear(&folder, &file).unwrap();
        assert!(versions(&folder, &file).unwrap().is_empty());
        assert_eq!(fs::read(file).unwrap(), b"caf\xc3\xa9 21\r\n");
    }
}
