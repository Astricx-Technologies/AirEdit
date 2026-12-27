//! List a bounded number of local journals without opening any working
//! files. No edited text is decoded into the searchable picker data.
use super::*;
use serde::de::IgnoredAny;

#[derive(Deserialize)]
struct Header {
    path: PathBuf,
    rows: Vec<IgnoredAny>,
}

pub struct Summary {
    pub path: PathBuf,
    pub when: String,
    files: Vec<(String, String)>,
    changes: usize,
}

impl Summary {
    // Return the file responsible for a match even in a multi-file batch.
    pub fn matching_file(&self, query: &str) -> Option<&str> {
        let date_matches = query.is_empty() || self.when.to_lowercase().contains(query);
        let matched = if date_matches {
            self.files.first()
        } else {
            self.files.iter().find(|(_, key)| key.contains(query))
        };
        matched
            .map(|(name, _)| name.as_str())
            .or_else(|| (self.files.is_empty() && date_matches).then_some("Unavailable batch"))
    }

    pub fn title(&self, name: &str) -> String {
        if self.files.is_empty() {
            return name.to_owned();
        }
        let count = self.changes;
        let unit = if count == 1 { "change" } else { "changes" };
        if self.files.len() == 1 {
            format!("{name}  ·  {count} {unit}")
        } else {
            format!("{name}  ·  {} files  ·  {count} {unit}", self.files.len())
        }
    }

    pub fn single_file(&self) -> bool {
        self.files.len() == 1
    }
}

fn headers(path: &Path) -> io::Result<Vec<Header>> {
    let items: Vec<Header> = serde_json::from_slice(&read_bytes(path)?)?;
    if items.len() > MAX_FILES {
        return Err(files::invalid("Too many files."));
    }
    Ok(items)
}

pub fn summaries(root: &Path, current: impl Fn() -> bool) -> io::Result<Vec<Summary>> {
    let mut entries = Vec::new();
    for (when, path) in list(root)? {
        if !current() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        // A damaged entry should not hide other batches. Choosing that
        // entry still reads it through the normal checked review path.
        let mut files = Vec::new();
        let mut changes = 0;
        for header in headers(&path).unwrap_or_default() {
            let name: String = header
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .chars()
                .take(255)
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            let key = name.to_lowercase();
            files.push((name, key));
            changes += header.rows.len();
        }
        entries.push(Summary {
            path,
            when,
            files,
            changes,
        });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_times_are_searchable_but_content_and_directories_are_not() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("batches");
        fs::create_dir(&folder).unwrap();
        fs::write(
            folder.join("00000000000001000000.batch"),
            r#"[
          {"path":"/project/invoices.csv","rows":[{"before":"sensitive","after":"value"},{}]},
          {"path":"/project/Öffnen.rs","rows":[{}]}
        ]"#,
        )
        .unwrap();
        fs::write(folder.join("00000000000002000000.batch"), b"{").unwrap();
        let items = summaries(root.path(), || true).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].matching_file(""), Some("Unavailable batch"));
        let item = &items[1];
        assert_eq!(item.matching_file("sensitive"), None);
        assert_eq!(item.matching_file("project"), None);
        assert_eq!(
            item.matching_file("öFF".to_lowercase().as_str()),
            Some("Öffnen.rs")
        );
        assert_eq!(item.matching_file("1970-01-01"), Some("invoices.csv"));
        assert_eq!(
            item.title("Öffnen.rs"),
            "Öffnen.rs  ·  2 files  ·  3 changes"
        );
        assert_eq!(
            summaries(root.path(), || false).err().unwrap().kind(),
            io::ErrorKind::Interrupted
        );
    }
}
