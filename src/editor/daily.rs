use super::*;
use unicode_segmentation::UnicodeSegmentation;

fn statistics(text: &str, kind: &str) -> String {
    let words = text.unicode_words().count();
    let characters = text.graphemes(true).count();
    format!(
        "{kind} · {words} words · {characters} characters · {} bytes",
        text.len()
    )
}

#[test]
fn text_statistics_count_visible_characters() {
    let text = "cafe\u{301} क्ष 👩🏽‍💻";
    assert_eq!(
        statistics(text, "Selection"),
        format!("Selection · 2 words · 8 characters · {} bytes", text.len())
    );
}

impl Editor {
    pub(super) fn is_state_path(&self, path: &std::path::Path) -> bool {
        self.scratch_path
            .as_deref()
            .and_then(|p| p.parent())
            .is_some_and(|root| path.starts_with(root))
    }

    pub(super) fn new_private(&mut self) {
        if self.documents.len() + self.pending.len() >= documents::MAX_TABS {
            self.ui.notice("Close a tab before opening another.");
            return;
        }
        let id = self.next_id();
        let name = self.available_draft_name("Note", true);
        let mut document = Document::untitled(id, name, "", false);
        document.private = true;
        document.saved_text = None;
        self.documents.push(document);
        self.activate(self.documents.len() - 1);
    }
    pub(super) fn text_counts(&mut self) {
        let buffer = &self.document().buffer;
        let range = self.selection();
        let kind = if range.is_some() {
            "Selection"
        } else if self.document().large.is_some() {
            "Visible page"
        } else {
            "Document"
        };
        if self.counts_pending {
            self.ui.notice("Counting text…");
            return;
        }
        let selection = range.clone();
        let range = range.unwrap_or(0..buffer.len());
        if range.len() > 8 << 20 {
            self.ui.notice("Select up to 8 MiB for text statistics.");
            return;
        }
        let text = buffer.range(range);
        if text.len() < 8192 {
            self.ui.notice(&statistics(&text, kind));
            return;
        }
        let (id, revision, sender) = (self.document().id, buffer.revision(), self.sender);
        self.counts_pending = true;
        self.ui.notice("Counting text…");
        std::thread::spawn(move || {
            let counts = statistics(&text, kind);
            sender.send(Message::TextCounts(id, revision, selection, counts));
        });
    }
}

impl Editor {
    pub(super) fn room_for_draft(&mut self, bytes: usize) -> bool {
        if self.documents.len() + self.pending.len() >= documents::MAX_TABS
            || self
                .documents
                .iter()
                .map(|d| d.buffer.len() as usize)
                .sum::<usize>()
                + bytes
                > documents::MAX_OPEN_BYTES
        {
            self.ui.notice("Close a tab before opening another draft.");
            return false;
        }
        true
    }

    pub(super) fn open_draft(&mut self, name: String, text: &str) -> bool {
        if !self.room_for_draft(text.len()) {
            return false;
        }
        let id = self.next_id();
        self.documents
            .push(Document::untitled(id, name, text, true));
        self.activate(self.documents.len() - 1);
        true
    }
}

impl Editor {
    pub(super) fn check_spelling(&mut self, _language: String) {
        use palette::Choice;
        let d = self.document();
        if d.private || d.read_only || d.large.is_some() {
            self.ui.notice("Choose a regular editable document.");
            return;
        }
        let region = self.selection().unwrap_or(0..d.buffer.len());
        if region.len() > 32768 {
            self.ui.notice("Select up to 32 KiB to check spelling.");
            return;
        }
        let input = d.buffer.range(region.clone());
        let issues = if _language.is_empty() {
            use fltk::dialog::{FileDialog, FileDialogType};
            use std::io::Read;
            let mut dialog = FileDialog::new(FileDialogType::BrowseFile);
            dialog.set_title("Choose a UTF-8 word list (one word per line)");
            dialog.show();
            let path = dialog.filename();
            if path.as_os_str().is_empty() {
                return;
            }
            let mut list = String::new();
            if !path.is_file()
                || std::fs::File::open(path)
                    .and_then(|f| f.take(4_194_305).read_to_string(&mut list))
                    .is_err()
                || list.len() > 4 << 20
                || list.trim().is_empty()
            {
                self.ui.notice("Use a UTF-8 word list up to 4 MiB.");
                return;
            }
            crate::spelling::dictionary(&input, &list)
        } else {
            #[cfg(target_os = "macos")]
            {
                crate::spelling::native(&input, &_language)
            }
            #[cfg(not(target_os = "macos"))]
            {
                return;
            }
        };
        let mut rows = vec![];
        let rev = d.buffer.revision();
        for item in issues {
            let word = &input[item.range.clone()];
            let span = region.start + item.range.start as i32..region.start + item.range.end as i32;
            rows.push((
                format!("Reveal   {word}"),
                Choice::SelectRange(d.id, rev, span.clone()),
            ));
            if let Some(replacement) = item.replacement {
                rows.push((
                    format!("Replace   {word}   →   {replacement}"),
                    Choice::Completion(d.id, rev, span, replacement),
                ));
            }
        }
        if rows.is_empty() {
            self.ui.notice("No spelling issues found.")
        } else {
            self.choices("Spelling review", rows)
        }
    }
}
