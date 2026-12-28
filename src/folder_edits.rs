//! Editable results retain their file identities and byte ranges outside the text buffer.
use super::*;
use std::ops::Range;

const SHEET_LIMIT: usize = 4 << 20;
const ROW_LIMIT: usize = 20_000;
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Row {
    file: usize,
    line: usize,
    range: Range<usize>,
    prefix: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Sheet {
    pub request: Request,
    preview: std::sync::Arc<Preview>,
    rows: Vec<Row>,
}

impl Sheet {
    pub fn open(request: Request, preview: std::sync::Arc<Preview>) -> io::Result<(Self, String)> {
        if !preview.live.is_empty() {
            return Err(files::invalid(
                "Save matching unsaved tabs and search again before editing results.",
            ));
        }
        let pattern = compile(&request)?;
        let mut rows = Vec::new();
        let mut text = String::new();
        for (index, entry) in preview.files.iter().enumerate() {
            let file = checked_load(entry)?;
            let relative = entry
                .path
                .strip_prefix(&request.root)
                .unwrap_or(&entry.path);
            let path = relative.to_string_lossy().replace(['\n', '\r', '\t'], " ");
            let mut at = 0;
            let mut line = 1;
            let mut until = None;
            for hit in pattern.find_iter(&file.text) {
                if hit.as_str().contains('\n') {
                    return Err(files::invalid(
                        "Edit Results supports single-line matches. Narrow the pattern.",
                    ));
                }
                if until.is_some_and(|end| hit.start() <= end) {
                    continue;
                }
                line += memchr::memchr_iter(b'\n', &file.text.as_bytes()[at..hit.start()]).count();
                at = hit.start();
                let start = file.text[..at].rfind('\n').map_or(0, |n| n + 1);
                let end = file.text[at..]
                    .find('\n')
                    .map_or(file.text.len(), |n| at + n);
                until = Some(end);
                let prefix = format!("{path}:{line}  │ ");
                if rows.len() >= ROW_LIMIT
                    || text.len() + prefix.len() + end - start + 1 > SHEET_LIMIT
                {
                    return Err(files::invalid(
                        "Narrow the search to 20,000 lines and 4 MiB of results.",
                    ));
                }
                text.push_str(&prefix);
                text.push_str(&file.text[start..end]);
                text.push('\n');
                rows.push(Row {
                    file: index,
                    line,
                    range: start..end,
                    prefix,
                });
            }
        }
        if rows.is_empty() {
            return Err(files::invalid("Run Find in Files first."));
        }
        Ok((
            Self {
                request,
                preview,
                rows,
            },
            text,
        ))
    }

    pub fn check_sources(&self) -> io::Result<()> {
        if self.rows.is_empty()
            || self.rows.len() > ROW_LIMIT
            || self.preview.files.len() > MAX_FILES
            || !self.request.root.is_absolute()
        {
            return Err(files::invalid(
                "Invalid result sheet. Run Find in Files again.",
            ));
        }
        for file in &self.preview.files {
            if !file.path.starts_with(&self.request.root)
                || file.path.canonicalize().as_ref().ok() != Some(&file.path)
                || DiskStamp::read(&file.path)?.as_ref() != Some(&file.stamp)
            {
                return Err(files::invalid(&format!(
                    "{} changed or was removed. Search again before applying edits.",
                    file.path.display()
                )));
            }
        }
        Ok(())
    }

    // Only the approved rows advance. Keep all other draft replacements intact.
    pub fn advance(&mut self, updates: &[Rebase]) {
        let preview = std::sync::Arc::make_mut(&mut self.preview);
        for update in updates {
            let Some(index) = preview
                .files
                .iter()
                .position(|file| file.path == update.path)
            else {
                continue;
            };
            let file = &mut preview.files[index];
            file.stamp = update.stamp.clone();
            file.fingerprint = update.fingerprint;
            let mut delta = 0isize;
            let mut changes = update.lengths.iter().peekable();
            for row in self.rows.iter_mut().filter(|row| row.file == index) {
                let start = row.range.start.saturating_add_signed(delta);
                let mut length = row.range.len();
                if let Some((_, new)) = changes.next_if(|(span, _)| *span == row.range) {
                    delta += *new as isize - length as isize;
                    length = *new;
                }
                row.range = start..start + length;
            }
        }
    }

    pub fn review(&self, text: &str) -> io::Result<Preview> {
        if text.len() > SHEET_LIMIT || text.contains(['\r', '\0']) {
            return Err(files::invalid(
                "Keep the result sheet under 4 MiB with one row per result.",
            ));
        }
        self.check_sources()?;
        let mut lines = text.split_terminator('\n');
        let mut changes = Preview::default();
        let mut cursor = 0;
        while cursor < self.rows.len() {
            let index = self.rows[cursor].file;
            let original = self
                .preview
                .files
                .get(index)
                .ok_or_else(|| files::invalid("Invalid result file index."))?;
            let current = checked_load(original)?;
            let mut patches = Vec::new();
            let mut samples = Vec::new();
            while let Some(row) = self.rows.get(cursor).filter(|r| r.file == index) {
                let value = lines
                    .next()
                    .and_then(|line| line.strip_prefix(&row.prefix))
                    .ok_or_else(|| {
                        files::invalid(&format!(
                            "Keep the file and line prefix on row {}. Undo added or deleted rows.",
                            cursor + 1
                        ))
                    })?;
                if row.range.start
                    < patches
                        .last()
                        .map_or(0, |(span, _): &(Range<usize>, String)| span.end)
                {
                    return Err(files::invalid("Overlapping rows in recovered results."));
                }
                let old = current
                    .text
                    .get(row.range.clone())
                    .ok_or_else(|| files::invalid("Invalid result range. Search again."))?;
                if old != value {
                    samples.push(Sample {
                        first_match: None,
                        review_hint: None,
                        line: row.line,
                        before: old.into(),
                        after: value.into(),
                        changes: 1,
                    });
                    patches.push((row.range.clone(), value.to_owned()));
                }
                cursor += 1;
            }
            if !patches.is_empty() {
                changes.files.push(FilePreview {
                    path: original.path.clone(),
                    matches: patches.len(),
                    samples,
                    stamp: original.stamp.clone(),
                    fingerprint: original.fingerprint,
                    format: original.format,
                    omitted: Vec::new(),
                    edits: Some(patches),
                });
            }
        }
        if lines.next().is_some() {
            return Err(files::invalid("Remove the extra rows before reviewing."));
        }
        Ok(changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn recovered_rows_survive_partial_approval_and_reject_source_changes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("orders.txt");
        fs::write(&path, "cat\r\ncat\r\n").unwrap();
        let request = Request {
            root,
            query: "cat".into(),
            replacement: String::new(),
            include: String::new(),
            options: Default::default(),
        };
        let found = preview(&request, &HashSet::new(), &AtomicBool::new(false)).unwrap();
        let (sheet, text) = Sheet::open(request, std::sync::Arc::new(found)).unwrap();
        let text = text
            .replacen("cat\n", "elephant\n", 1)
            .replace("cat\n", "dog\n");
        let mut draft = crate::session::Draft {
            wrap: None,
            sql_dialect: Default::default(),
            preloaded: None,
            indent: Default::default(),
            review: None,
            bookmarks: vec![],
            original: None,
            path: None,
            name: "Results".into(),
            text: Some(text.clone()),
            format: Default::default(),
            stamp: None,
            language: None,
            cursor: 0,
            large_page: None,
            pinned: false,
            read_only: false,
            sheet_clean: false,
            sheet: None,
        };
        draft.sheet = Some(std::sync::Arc::new(sheet));
        let mut restored: crate::session::Draft =
            serde_json::from_slice(&serde_json::to_vec(&draft).unwrap()).unwrap();
        let mut sheet = restored.sheet.take().unwrap();
        assert!(!restored.sheet_clean);
        let mut changes = sheet.review(restored.text.as_deref().unwrap()).unwrap();
        changes.files[0].retain_rows(&[true, false]);
        let result = apply(&sheet.request, &changes.files, &[0], None);
        assert!(result.failure.is_none());
        assert_eq!(fs::read_to_string(&path).unwrap(), "elephant\r\ncat\r\n");
        std::sync::Arc::make_mut(&mut sheet).advance(&result.updates);
        let pending = sheet.review(&text).unwrap();
        assert_eq!(pending.files[0].samples.len(), 1);
        assert_eq!(pending.files[0].samples[0].after, "dog");
        fs::write(&path, "externally edited").unwrap();
        assert!(sheet.review(&text).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "externally edited");
    }

    #[test]
    fn edits_complete_lines_once_and_preserves_other_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let request = Request {
            root: root.clone(),
            query: "cat".into(),
            replacement: String::new(),
            include: String::new(),
            options: Options::default(),
        };
        let one = root.join("one.txt");
        let two = root.join("two.txt");
        let line = format!("{} cat cat", "λ".repeat(450));
        fs::write(&one, format!("{line}\r\noriginal\r\ncat")).unwrap();
        fs::write(&two, "cat\n").unwrap();
        let preview = preview(&request, &HashSet::new(), &AtomicBool::new(false)).unwrap();
        let (sheet, text) = Sheet::open(request, std::sync::Arc::new(preview)).unwrap();
        assert_eq!(text.lines().count(), 3);
        assert!(sheet.review(&text.replace("one.txt", "two.txt")).is_err());
        assert!(sheet.review(&format!("{text}extra")).is_err());
        let updated = text.replace("cat cat", "dog").replace("cat\n", "kitten\n");
        let changes = sheet.review(&updated).unwrap();
        assert_eq!(changes.files.len(), 2);
        let result = apply(&sheet.request, &changes.files, &[0], None);
        assert!(result.failure.is_none());
        assert_eq!(
            fs::read_to_string(&one).unwrap(),
            format!("{} dog\r\noriginal\r\nkitten", "λ".repeat(450))
        );
        assert_eq!(fs::read_to_string(&two).unwrap(), "cat\n");
        assert!(sheet.review(&text).is_err());
        let undone = undo(result.undo);
        assert!(undone.failure.is_none());
        assert_eq!(
            fs::read_to_string(&one).unwrap(),
            format!("{line}\r\noriginal\r\ncat")
        );
    }
}
