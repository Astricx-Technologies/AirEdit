use crate::files;
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

pub struct Listing {
    pub items: Vec<(String, PathBuf, Option<PathBuf>)>,
    pub skipped: usize,
}

fn index(root: &Path) -> io::Result<BTreeMap<PathBuf, PathBuf>> {
    let mut entries = BTreeMap::new();
    for (index, result) in ignore::WalkBuilder::new(root)
        .require_git(false)
        .follow_links(false)
        .build()
        .enumerate()
    {
        if index >= 60_000 || entries.len() >= 15_000 {
            return Err(files::invalid(
                "Choose smaller folders (15,000 files per side).",
            ));
        }
        let item = result.map_err(io::Error::other)?;
        if item.file_type().is_some_and(|t| t.is_file()) {
            let relative = item
                .path()
                .strip_prefix(root)
                .map_err(io::Error::other)?
                .to_path_buf();
            entries.insert(relative, item.into_path());
        }
    }
    Ok(entries)
}

fn digest(path: &Path, budget: &mut u64) -> io::Result<Option<[u8; 32]>> {
    use sha2::{Digest, Sha256};
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    if len > *budget || len > 32 << 20 {
        return Ok(None);
    }
    *budget -= len;
    let mut hasher = Sha256::new();
    if io::copy(&mut file.take(len + 1), &mut hasher)? != len {
        return Err(files::invalid(
            "Files changed during the scan. Run Compare Folders again.",
        ));
    }
    Ok(Some(hasher.finalize().into()))
}

pub fn scan(left: &Path, right: &Path) -> io::Result<Listing> {
    let mut rows = Listing {
        items: Vec::new(),
        skipped: 0,
    };
    let mut budget = 512 << 20;
    let a = index(left)?;
    let mut b = index(right)?;
    let mut only_left = Vec::new();
    let mut candidates = HashMap::<[u8; 32], Vec<PathBuf>>::new();
    for (name, path) in a {
        if let Some(other) = b.remove(&name) {
            if fs::metadata(&path)?.len() == fs::metadata(&other)?.len() {
                match (digest(&path, &mut budget)?, digest(&other, &mut budget)?) {
                    (Some(x), Some(y)) if x == y => continue,
                    (Some(_), Some(_)) => {}
                    _ => {
                        rows.skipped += 1;
                        continue;
                    }
                }
            }
            rows.items
                .push((format!("Changed    {}", name.display()), path, Some(other)));
        } else {
            only_left.push((name, path));
        }
    }
    for (name, path) in &b {
        if let Some(hash) = digest(path, &mut budget)? {
            candidates.entry(hash).or_default().push(name.clone());
        }
    }
    for (name, path) in only_left {
        let renamed = digest(&path, &mut budget)?.and_then(|hash| candidates.get_mut(&hash)?.pop());
        if let Some(other) = renamed {
            rows.items.push((
                format!("Moved    {}  →  {}", name.display(), other.display()),
                path,
                b.remove(&other),
            ));
        } else {
            rows.items
                .push((format!("Left only    {}", name.display()), path, None));
        }
    }
    rows.items.extend(
        b.into_iter()
            .map(|(name, path)| (format!("Right only    {}", name.display()), path, None)),
    );
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trees_are_matched_by_relative_path_then_content() {
        let dir = tempfile::tempdir().unwrap();
        let [left, right] = ["a", "b"].map(|s| dir.path().join(s));
        for path in [&left, &right] {
            fs::create_dir_all(path.join("src")).unwrap();
            fs::write(path.join("src/same"), "unchanged").unwrap();
        }
        for (path, value) in [
            (left.join("old"), "moved"),
            (right.join("new"), "moved"),
            (left.join("src/value"), "a"),
            (right.join("src/value"), "b"),
            (left.join("more"), "more"),
            (right.join("extra"), "extra"),
        ] {
            fs::write(path, value).unwrap();
        }
        let listing = scan(&left, &right).unwrap();
        assert_eq!(listing.items.len(), 4);
        for status in ["Changed", "Moved", "Left only", "Right only"] {
            assert!(listing.items.iter().any(|(s, _, _)| s.starts_with(status)))
        }
    }
}
