//! The navigator creates one item in the selected directory. A name is
//! always one component, and a concurrent creator must never be overwritten.
use std::{
    io,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    File,
    Folder,
}
impl Kind {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::File => "New File",
            Self::Folder => "New Folder",
        }
    }
}

pub(crate) fn destination(parent: &Path, name: &str) -> Result<PathBuf, &'static str> {
    if name.trim().is_empty() {
        return Err("Enter a name");
    }
    if name == "." || name == ".." || name.contains(['/', '\\']) {
        return Err("Enter a name, not a path");
    }
    if name.contains(['<', '>', ':', '"', '|', '?', '*']) || name.chars().any(char::is_control) {
        return Err("Invalid character");
    }
    if name.ends_with([' ', '.']) {
        return Err("Ends in a dot or space");
    }
    if name.eq_ignore_ascii_case(".git") {
        return Err("Reserved for Git");
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| suffix.chars().count() == 1 && "123456789¹²³".contains(suffix))
    {
        return Err("Reserved device name");
    }
    Ok(parent.join(name))
}

pub(crate) fn create(root: &Path, path: &Path, kind: Kind) -> Result<(), &'static str> {
    let invalid = "Folder changed";
    let parent = path.parent().ok_or(invalid)?;
    let name = path.file_name().and_then(|n| n.to_str()).ok_or(invalid)?;
    if destination(parent, name)? != path {
        return Err(invalid);
    }
    let relative = parent.strip_prefix(root).map_err(|_| invalid)?;
    if relative
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(invalid);
    }
    let result = create_in(root, relative, name, kind);
    result.map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => "Name already exists",
        io::ErrorKind::PermissionDenied => "Permission denied",
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => "Folder changed",
        io::ErrorKind::ReadOnlyFilesystem => "Read-only folder",
        io::ErrorKind::StorageFull => "Disk full",
        _ => "Check name or access",
    })
}

// Hold each directory while opening the next component. A parent
// swapped for a symlink after the tree scan must not redirect creation.
#[cfg(unix)]
fn create_in(root: &Path, relative: &Path, name: &str, kind: Kind) -> io::Result<()> {
    use rustix::fs::{Mode, OFlags, mkdirat, open, openat};
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW;
    let mut dir = open(root, flags, Mode::empty())?;
    for component in relative {
        dir = openat(&dir, component, flags, Mode::empty())?;
    }
    match kind {
        Kind::File => {
            let flags =
                OFlags::WRONLY | OFlags::CLOEXEC | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW;
            openat(&dir, name, flags, Mode::from_raw_mode(0o666))?;
        }
        Kind::Folder => mkdirat(&dir, name, Mode::from_raw_mode(0o777))?,
    }
    Ok(())
}

#[cfg(not(unix))]
fn create_in(root: &Path, relative: &Path, name: &str, kind: Kind) -> io::Result<()> {
    let physical = root.canonicalize()?;
    let parent = root.join(relative).canonicalize()?;
    if parent != physical.join(relative) {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    let path = parent.join(name);
    match kind {
        Kind::File => std::fs::File::create_new(path).map(drop),
        Kind::Folder => std::fs::create_dir(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn names_are_portable_and_confined() {
        let dir = Path::new("work");
        for name in [
            "", " ", ".", "..", "a/b", "a\\b", "C:thing", "foo\nbar", ".GIT", "nul.txt", "AUX",
            "COM1.cfg", "lpt²", "ends.", "foo ", "a|b", "*", "NUL .txt",
        ] {
            assert!(destination(dir, name).is_err(), "{name}");
        }
        for name in ["विवरण.rs", ".env", "report (2).txt", "COM12.data", "甲.txt"] {
            assert_eq!(destination(dir, name), Ok(dir.join(name)));
        }
    }

    #[test]
    fn no_overwrite_or_implicit_parent_creation() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let dir = root.join("ग्राहक");
        let file = dir.join("文書.txt");
        assert!(create(root, &file, Kind::File).is_err());
        assert!(!dir.exists());
        create(root, &dir, Kind::Folder).unwrap();
        create(root, &file, Kind::File).unwrap();
        fs::write(&file, b"keep").unwrap();
        for kind in [Kind::File, Kind::Folder] {
            assert!(create(root, &file, kind).is_err());
            assert!(create(root, &dir, kind).is_err());
            assert!(create(&dir, &root.join("elsewhere"), kind).is_err());
        }
        assert_eq!(fs::read(&file).unwrap(), b"keep");
    }

    #[cfg(unix)]
    #[test]
    fn switched_parent_and_existing_link_are_refused() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let link = root.path().join("switched");
        std::os::unix::fs::symlink(other.path(), &link).unwrap();
        assert!(create(root.path(), &link.join("text"), Kind::File).is_err());
        assert!(create(root.path(), &link, Kind::Folder).is_err());
        assert!(other.path().read_dir().unwrap().next().is_none());
    }
}
