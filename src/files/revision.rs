//! Metadata is still the cheap revision identifier used by snapshots, undo
//! and paging. Only document watches and saves can reconcile a changed stamp.
use super::*;

impl PartialEq for DiskStamp {
    fn eq(&self, other: &Self) -> bool {
        #[cfg(unix)]
        if self.identity != other.identity {
            return false;
        }
        self.len == other.len && self.modified == other.modified
    }
}
impl Eq for DiskStamp {}

pub(super) struct Reader {
    file: File,
    digest: Option<Sha256>,
}

impl Reader {
    pub(super) fn new(file: File, track: bool) -> Self {
        Self {
            file,
            digest: track.then(Sha256::new),
        }
    }

    pub(super) fn finish(self) -> Option<[u8; 32]> {
        self.digest.map(|h| h.finalize().into())
    }
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        if let Some(hash) = &mut self.digest {
            hash.update(&buf[..n]);
        }
        Ok(n)
    }
}

impl DiskStamp {
    // Watcher results refer to a specific document baseline, including its
    // known bytes. Metadata alone is sufficient only for cheap stat checks.
    pub(crate) fn same_baseline(&self, other: &Self) -> bool {
        self == other && self.content == other.content
    }

    // Called on workers, never from the event loop. Check both the handle
    // and the directory entry so a replacement during the read fails closed.
    pub(crate) fn reconcile(
        &self,
        path: &Path,
        observed: Option<&Self>,
    ) -> io::Result<Option<Self>> {
        let (Some(expected), Some(now)) = (self.content, observed) else {
            return Ok(None);
        };
        if self.len != now.len || !fs::symlink_metadata(path)?.is_file() {
            return Ok(None);
        }
        let file = File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || Self::from_metadata(&meta) != *now {
            return Ok(None);
        }
        let mut hash = Sha256::new();
        let size = io::copy(&mut (&file).take(now.len.saturating_add(1)), &mut hash)?;
        if size != now.len
            || <[u8; 32]>::from(hash.finalize()) != expected
            || Self::from_metadata(&file.metadata()?) != *now
            || Self::from_metadata(&fs::symlink_metadata(path)?) != *now
        {
            return Ok(None);
        }
        Ok(Some(Self {
            content: self.content,
            ..now.clone()
        }))
    }
}

#[test]
fn sync_client_touch_and_replacement_allow_repeated_saves_but_not_real_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("example.txt");
    let bytes = b"\xef\xbb\xbfhi\r\n";
    fs::write(&path, bytes).unwrap();
    let doc = load_for_editing(&path, None, MAX_EDIT_BYTES).unwrap();
    let touch = || {
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1234567890))
            .unwrap()
    };
    touch();
    let now = DiskStamp::read(&path).unwrap().unwrap();
    assert_ne!(now, doc.stamp);
    assert_eq!(
        doc.stamp.reconcile(&path, Some(&now)).unwrap().as_ref(),
        Some(&now)
    );
    let stamp = save(&path, Some(&doc.stamp), "ho\n", doc.format).unwrap();
    let copy = dir.path().join("copy");
    fs::copy(&path, &copy).unwrap();
    fs::rename(&copy, &path).unwrap();
    touch();
    let stamp = save(&path, Some(&stamp), "hi\n", doc.format).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    fs::write(&path, b"\xef\xbb\xbfNO\r\n").unwrap();
    touch();
    assert_eq!(
        save(&path, Some(&stamp), "lost", doc.format)
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&path).unwrap(), b"\xef\xbb\xbfNO\r\n");
}

#[cfg(unix)]
#[test]
fn matching_bytes_do_not_authorize_a_link_substitution() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a");
    let target = dir.path().join("b");
    let stamp = save(&path, None, "original", Format::default()).unwrap();
    fs::write(&target, "original").unwrap();
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert!(save(&path, Some(&stamp), "overwrite", Format::default()).is_err());
    assert!(path.is_symlink());
}
