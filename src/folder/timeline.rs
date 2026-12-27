//! A journal of inverse line edits. Reading a batch can only create a preview.
//! Applying the preview still goes through the normal dirty buffer and stamp checks.
mod anchors;
pub(super) mod blocks;
mod labels;
mod summaries;
use super::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, io::Read};
pub use summaries::{Summary, summaries};
use time::OffsetDateTime;

const LIMIT: u64 = 4 << 20;
const BATCHES: usize = 10;

#[derive(Serialize, Deserialize)]
struct Change {
    path: PathBuf,
    format: Format,
    saved: [u8; 32],
    // Optional for journals created before contextual checks were supported.
    #[serde(default)]
    context: Option<[u8; 32]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    anchors: Vec<String>,
    // Present only for groups of complete, newline-inclusive inverse edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    block_lines: Option<usize>,
    // Older block journals only checked fixed positions at creation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    movable_blocks: bool,
    rows: Vec<Sample>,
}

// Hash positions and complete neighboring lines. Never persist unrelated
// text. A change outside this context is allowed only when the row count and
// every target and its immediate neighbors still match the saved snapshot.
fn context(text: &str, rows: &[Sample]) -> [u8; 32] {
    let mut digest = Sha256::new();
    let mut next = 0;
    let mut count = 0u64;
    for (index, line) in text.split('\n').enumerate() {
        count += 1;
        while next < rows.len() && rows[next].line < index {
            next += 1
        }
        if rows.get(next).is_some_and(|r| r.line <= index + 2) {
            digest.update(count.to_le_bytes());
            digest.update((line.len() as u64).to_le_bytes());
            digest.update(line.as_bytes());
        }
    }
    digest.update(count.to_le_bytes());
    digest.finalize().into()
}

fn batches(root: &Path) -> io::Result<Vec<PathBuf>> {
    let dir = root.join("batches");
    if root.is_symlink() || dir.is_symlink() {
        return Err(files::invalid("History cannot follow links."));
    }
    if !dir.try_exists()? {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)?.take(64) {
        let e = entry?;
        let p = e.path();
        if p.extension().is_some_and(|s| s == "batch")
            && e.file_type()?.is_file()
            && p.file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.len() == 20 && s.bytes().all(|c| c.is_ascii_digit()))
        {
            paths.push(p);
        }
    }
    paths.sort_unstable_by(|a, b| b.cmp(a));
    Ok(paths)
}

pub fn list(root: &Path) -> io::Result<Vec<(String, PathBuf)>> {
    Ok(batches(root)?
        .into_iter()
        .take(BATCHES)
        .filter_map(|p| {
            let micros = p.file_stem()?.to_str()?.parse::<i128>().ok()?;
            let t = OffsetDateTime::from_unix_timestamp_nanos(micros * 1000).ok()?;
            Some((
                format!(
                    "{}   {:02}:{:02}:{:02}.{:03} UTC",
                    t.date(),
                    t.hour(),
                    t.minute(),
                    t.second(),
                    t.millisecond()
                ),
                p,
            ))
        })
        .collect())
}

pub fn record(root: &Path, undo: &[Backup]) -> io::Result<()> {
    if undo.is_empty() {
        return Ok(());
    }
    if root.is_symlink()
        || root.join("batches").is_symlink()
        || undo.iter().any(|b| b.path.starts_with(root))
    {
        return Err(files::invalid("Unexpected local history path."));
    }
    // The session still has byte-for-byte backups even when this batch cannot be journaled.
    let preview = reverse_preview(undo)?;
    let mut changes = Vec::new();
    for f in preview.files {
        if !f.by_line() {
            return Err(files::invalid(
                "Only individual lines can be kept in the timeline.",
            ));
        }
        let Some(b) = undo.iter().find(|b| b.path == f.path) else {
            continue;
        };
        let current = files::load_limited(&f.path, Some(f.format.encoding), MAX_FILE)?;
        if current.stamp != f.stamp
            || current.format != f.format
            || fingerprint(&current.text) != f.fingerprint
        {
            return Err(files::invalid("File changed while recording timeline."));
        }
        let (block_lines, movable_blocks, context, anchors) = if f.has_blocks() {
            let (lines, anchors, movable) = blocks::record(&current.text, &f.samples)?;
            (Some(lines), movable, None, anchors)
        } else {
            (
                None,
                false,
                Some(context(&current.text, &f.samples)),
                anchors::record(&current.text, &f.samples),
            )
        };
        changes.push(Change {
            block_lines,
            movable_blocks,
            context,
            anchors,
            path: f.path,
            format: f.format,
            rows: f.samples,
            saved: b.saved,
        });
    }
    if changes.is_empty() {
        return Ok(());
    }
    let mut bytes = serde_json::to_vec(&changes)?;
    if bytes.len() as u64 > LIMIT {
        // Extra context must never displace an otherwise recoverable batch.
        for change in &mut changes {
            change.movable_blocks = false;
            if change.block_lines.is_none() {
                change.anchors.clear();
            }
        }
        bytes = serde_json::to_vec(&changes)?;
    }
    if bytes.len() as u64 > LIMIT {
        return Err(files::invalid("Timeline entry exceeds 4 MiB."));
    }
    let dir = root.join("batches");
    fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    let when = OffsetDateTime::now_utc().unix_timestamp_nanos() / 1000;
    files::write_checked(&dir.join(format!("{when:020}.batch")), None, &bytes, true)?;
    for old in batches(root)?.into_iter().skip(BATCHES) {
        fs::remove_file(old)?;
    }
    Ok(())
}

fn read_bytes(p: &Path) -> io::Result<Vec<u8>> {
    if p.is_symlink()
        || p.parent().is_none_or(Path::is_symlink)
        || p.parent()
            .and_then(Path::parent)
            .is_none_or(Path::is_symlink)
        || !p.is_file()
    {
        return Err(files::invalid("Unavailable timeline entry."));
    }
    let mut data = Vec::new();
    fs::File::open(p)?.take(LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err(files::invalid("Timeline entry too large."));
    }
    Ok(data)
}

fn load(p: &Path) -> io::Result<Vec<Change>> {
    let changes: Vec<Change> = serde_json::from_slice(&read_bytes(p)?)?;
    if changes.len() > MAX_FILES {
        return Err(files::invalid("Too many files."));
    }
    Ok(changes)
}

pub fn clear(root: &Path, file: &Path) -> io::Result<()> {
    for path in batches(root)? {
        let stamp = DiskStamp::read(&path)?;
        let mut changes = load(&path)?;
        let n = changes.len();
        changes.retain(|c| c.path != file);
        if n != changes.len() {
            if changes.is_empty() {
                fs::remove_file(path)?;
            } else {
                files::write_checked(&path, stamp.as_ref(), &serde_json::to_vec(&changes)?, true)?;
            }
        }
    }
    Ok(())
}

pub fn review(path: &Path) -> io::Result<Preview> {
    review_while(path, || true)
}

pub fn review_while(path: &Path, current: impl Fn() -> bool) -> io::Result<Preview> {
    if !current() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let mut preview = Preview {
        reversing: true,
        journal: Some(path.to_owned()),
        ..Default::default()
    };
    let mut seen = HashSet::new();
    let mut total = 0;
    for change in load(path)? {
        if !current() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if !change.path.is_absolute()
            || !seen.insert(change.path.clone())
            || change.path.is_symlink()
            || !change.path.is_file()
            || change.path.canonicalize().ok().as_ref() != Some(&change.path)
        {
            preview.skipped += 1;
            continue;
        }
        total += change.path.metadata()?.len().min(MAX_FILE);
        if total > MAX_BYTES {
            return Err(files::invalid("Timeline input exceeds the scan limit."));
        }
        match check(change) {
            Ok(Some((file, moved))) => {
                if moved {
                    preview.relocated.insert(preview.files.len());
                }
                preview.files.push(file);
            }
            Ok(None) => (),
            Err(_) => preview.skipped += 1,
        }
    }
    if preview.files.is_empty() && preview.skipped > 0 {
        return Err(files::invalid(
            "Files have changed or are unavailable. Nothing was restored.",
        ));
    }
    Ok(preview)
}

fn check(mut change: Change) -> io::Result<Option<(FilePreview, bool)>> {
    let conflict = || files::invalid("File has changed since this edit.");
    let current = files::load_limited(&change.path, Some(change.format.encoding), MAX_FILE)?;
    if current.path != change.path
        || current.format != change.format
        || change.rows.len() > 20_000
        || change.rows.windows(2).any(|p| p[0].line >= p[1].line)
        || change.rows.iter().any(|r| {
            r.line == 0
                || r.line > MAX_FILE as usize + 1
                || r.changes != 1
                || r.before == r.after
                || r.before.contains(['\r', '\0'])
                || r.after.contains(['\r', '\0'])
                || (change.block_lines.is_none()
                    && (r.before.contains('\n') || r.after.contains('\n')))
        })
    {
        return Err(conflict());
    }
    if let Some(n) = change.block_lines {
        let (samples, moved) = blocks::remaining(
            &current.text,
            change.rows,
            &change.anchors,
            n,
            change.movable_blocks,
            <[u8; 32]>::from(Sha256::digest(files::encode(&current.text, change.format)?))
                == change.saved,
        )?;
        if samples.is_empty() {
            return Ok(None);
        }
        let edits = blocks::edits(&current.text, &samples)?;
        return Ok(Some((
            FilePreview {
                path: change.path,
                matches: edits.len(),
                samples,
                edits: Some(edits),
                omitted: vec![],
                stamp: current.stamp,
                format: change.format,
                fingerprint: fingerprint(&current.text),
            },
            moved,
        )));
    }
    let anchored = !change.anchors.is_empty();
    let moved = anchored
        && anchors::align(&current.text, &mut change.rows, &change.anchors).ok_or_else(conflict)?;
    labels::describe(&current.text, &mut change.rows);
    let mut rows = change.rows.iter().peekable();
    let mut edits = Vec::new();
    let mut samples = Vec::new();
    let mut expected = String::new();
    let mut offset = 0;
    // Normalize earlier partial restorations before checking exact or contextual identity.
    for (index, line) in current.text.split('\n').enumerate() {
        if !anchored && index > 0 {
            expected.push('\n');
        }
        if rows.peek().is_some_and(|r| r.line == index + 1) {
            let row = rows.next().unwrap();
            if !anchored {
                expected.push_str(&row.before);
            }
            if line == row.before {
                edits.push((offset..offset + line.len(), row.after.clone()));
                samples.push(row.clone());
            } else if line != row.after {
                return Err(conflict());
            }
        } else if !anchored {
            expected.push_str(line);
        }
        offset += line.len() + 1;
    }
    if rows.next().is_some()
        || (!anchored
            && <[u8; 32]>::from(Sha256::digest(files::encode(&expected, change.format)?))
                != change.saved
            && change.context != Some(context(&expected, &change.rows)))
    {
        return Err(conflict());
    }
    if edits.is_empty() {
        return Ok(None);
    }
    Ok(Some((
        FilePreview {
            path: change.path,
            matches: edits.len(),
            samples,
            edits: Some(edits),
            omitted: vec![],
            stamp: current.stamp,
            format: change.format,
            fingerprint: fingerprint(&current.text),
        },
        moved,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retains_independent_edits_and_refuses_changed_neighbors() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let path = root.join("notes.txt");
        fs::write(&path, "one\nold\nthree\nfour\n").unwrap();
        let req = Request {
            root: root.clone(),
            query: "old".into(),
            replacement: "new".into(),
            include: "*.txt".into(),
            options: Default::default(),
        };
        let edits = preview(&req, &HashSet::new(), &AtomicBool::new(false)).unwrap();
        let result = apply(&req, &edits.files, &[0], None);
        let history = root.join("history");
        record(&history, &result.undo).unwrap();
        drop(result);
        let entry = list(&history).unwrap().remove(0).1;
        fs::write(&path, "one\nnew\nchanged\nfour\n").unwrap();
        assert!(review(&entry).is_err());
        fs::write(&path, "one\nnew\nthree\nunrelated\n").unwrap();
        let restore = review(&entry).unwrap();
        assert!(apply(&req, &restore.files, &[0], None).failure.is_none());
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            "one\nold\nthree\nunrelated\n"
        );
    }
    #[test]
    fn moved_groups_support_partial_undo_and_legacy_journals_remain_strict() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let file = root.join("work.txt");
        let original =
            "neighbor A\r\nold\r\nold\r\nneighbor B\r\nmemo\r\nstart\r\nold café\r\nend\r\n";
        fs::write(&file, original).unwrap();
        let req = Request {
            root: root.clone(),
            query: "old".into(),
            replacement: "new".into(),
            include: "*.txt".into(),
            options: Default::default(),
        };
        let edits = preview(&req, &HashSet::new(), &AtomicBool::new(false)).unwrap();
        let history = root.join("history");
        record(&history, &apply(&req, &edits.files, &[0], None).undo).unwrap();
        let entry = list(&history).unwrap().remove(0).1;
        let journal = fs::read_to_string(&entry).unwrap();
        assert!(!journal.contains("neighbor"));
        let mut old = load(&entry).unwrap();
        assert_eq!(old[0].anchors.len(), 2);
        old[0].anchors.clear();
        fs::write(&entry, serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(review(&entry).unwrap().relocated.is_empty());
        let moved = format!(
            "नई\r\n{}",
            original.replace("old", "new").replace("memo\r\n", "")
        );
        fs::write(&file, &moved).unwrap();
        assert!(review(&entry).is_err());
        fs::write(&entry, journal).unwrap();
        let mut first = review(&entry).unwrap();
        assert_eq!(first.relocated, HashSet::from([0]));
        assert_eq!(
            first.files[0]
                .samples
                .iter()
                .map(|r| r.line)
                .collect::<Vec<_>>(),
            [3, 4, 7]
        );
        first.files[0].retain_rows(&[true, false, false]);
        assert!(apply(&req, &first.files, &[0], None).failure.is_none());
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            moved.replacen("new", "old", 1)
        );
        let second = review(&entry).unwrap();
        assert_eq!(second.files[0].samples.len(), 2);
        assert!(apply(&req, &second.files, &[0], None).failure.is_none());
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            moved.replace("new", "old")
        );
        assert!(review(&entry).unwrap().files.is_empty());
        fs::write(
            &file,
            format!("{moved}neighbor A\r\nold\r\nnew\r\nneighbor B\r\n"),
        )
        .unwrap();
        assert!(review(&entry).is_err());
        fs::write(&file, moved.replace("neighbor A", "other")).unwrap();
        assert!(review(&entry).is_err());
    }

    #[test]
    fn ambiguous_original_and_large_candidate_sets_require_fixed_positions() {
        let rows = [Sample {
            first_match: None,
            review_hint: None,
            line: 2,
            before: "x".into(),
            after: "y".into(),
            changes: 1,
        }];
        for text in [
            "a\nx\nb\na\ny\nb".to_string(),
            "a\nx\nb\n".to_owned() + &"x\n".repeat(100_001),
        ] {
            assert!(anchors::record(&text, &rows).is_empty());
        }
        assert!(!anchors::record("a\nx\nb", &rows).is_empty());
    }

    #[test]
    fn two_of_forty_after_restart_and_stale_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let history = root.join("history");
        for i in 0..40 {
            fs::write(root.join(format!("{i}.txt")), "old\nold\n").unwrap();
        }
        let req = Request {
            root: root.clone(),
            query: "old".into(),
            replacement: "new".into(),
            include: "*.txt".into(),
            options: Default::default(),
        };
        let changes = preview(&req, &HashSet::new(), &AtomicBool::new(false)).unwrap();
        assert_eq!(changes.files.len(), 40);
        let result = apply(&req, &changes.files, &(0..40).collect::<Vec<_>>(), None);
        record(&history, &result.undo).unwrap();
        drop(result);
        let path = list(&history).unwrap().remove(0).1;
        let mut reverse = review(&path).unwrap();
        assert_eq!(reverse.files.len(), 40);
        reverse.files[0].retain_rows(&[true, false]);
        let result = apply(&req, &reverse.files, &[0, 1], None);
        assert!(result.failure.is_none());
        assert_eq!(
            fs::read_to_string(&reverse.files[0].path).unwrap(),
            "old\nnew\n"
        );
        assert_eq!(
            fs::read_to_string(&reverse.files[1].path).unwrap(),
            "old\nold\n"
        );
        assert_eq!(review(&path).unwrap().files.len(), 39);
        fs::write(&reverse.files[2].path, "unrelated\nnew\n").unwrap();
        let stale = review(&path).unwrap();
        assert_eq!(stale.skipped, 1);
        assert_eq!(stale.files.len(), 38);
        fs::write(&stale.files[0].path, "external change").unwrap();
        assert!(apply(&req, &stale.files, &[0], None).failure.is_some());
        clear(&history, &reverse.files[3].path).unwrap();
        assert!(
            load(&path)
                .unwrap()
                .iter()
                .all(|c| c.path != reverse.files[3].path)
        );
    }
}
