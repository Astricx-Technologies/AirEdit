use crate::{
    buffer::Buffer,
    files::{DiskStamp, Format, Loaded},
    large,
    session::Draft,
    syntax,
};
use std::{borrow::Cow, path::PathBuf, rc::Rc};
pub(crate) mod saved;
use saved::Saved;

// Retain a bounded three-way base independently of syntax highlighting.
pub(crate) const MERGE_BASE_BYTES: usize = crate::merge::LIMIT;

pub struct Document {
    pub id: u64,
    pub path: Option<PathBuf>,
    pub name: String,
    pub buffer: Rc<Buffer>,
    pub large: Option<large::Page>,
    pub format: Format,
    pub stamp: Option<DiskStamp>,
    pub cursor: i32,
    pub viewport: Option<(i32, i32)>,
    pub folds: crate::editor::FoldState,
    pub language: Option<String>,
    pub project_language: Option<&'static str>,
    pub wrap: Option<bool>,
    pub sql_dialect: crate::tools::SqlDialect,
    pub private: bool,
    pub recovered: bool,
    pub review: Option<Box<crate::merge::Link>>,
    pub pinned: bool,
    pub read_only: bool,
    pub observed_revision: u64,
    saved_revision: u64,
    changed: bool,
    pub(crate) saved_text: Option<Saved>,
}

impl Document {
    pub fn untitled(id: u64, name: String, text: &str, changed: bool) -> Self {
        Self::with_indent(id, name, text, changed, Default::default())
    }

    pub(crate) fn with_indent<'a>(
        id: u64,
        name: String,
        text: impl Into<Cow<'a, str>>,
        changed: bool,
        indent: crate::indent::Indent,
    ) -> Self {
        let text = text.into();
        let saved_text = if !changed && text.len() <= saved::SMALL {
            Saved::capture(&text)
        } else {
            None
        };
        Self::from_buffer(
            id,
            name,
            Buffer::with_indent(text, true, indent),
            changed,
            saved_text,
        )
    }

    pub(crate) fn review_draft(id: u64, name: String, text: crate::files::Text) -> Self {
        Self::from_buffer(
            id,
            name,
            Buffer::from_file(text, Default::default()),
            true,
            None,
        )
    }

    pub(crate) fn from_file_text(
        id: u64,
        name: String,
        text: crate::files::Text,
        indent: crate::indent::Indent,
    ) -> Self {
        // A read-only comparison snapshot does not need a second copy.
        Self::from_buffer(id, name, Buffer::from_file(text, indent), false, None)
    }

    fn from_buffer(
        id: u64,
        name: String,
        buffer: Buffer,
        changed: bool,
        saved_text: Option<Saved>,
    ) -> Self {
        Self {
            id,
            path: None,
            name,
            buffer: Rc::new(buffer),
            large: None,
            format: Format::default(),
            stamp: None,
            cursor: 0,
            viewport: None,
            folds: Default::default(),
            language: None,
            project_language: None,
            wrap: None,
            sql_dialect: Default::default(),
            private: false,
            recovered: false,
            review: None,
            pinned: false,
            read_only: false,
            observed_revision: 0,
            saved_revision: 0,
            changed,
            saved_text,
        }
    }

    pub fn loaded(id: u64, loaded: Loaded) -> Self {
        let saved = loaded.original.or_else(|| Saved::capture(&loaded.text));
        let mut document =
            Self::from_file_text(id, path_name(&loaded.path), loaded.text, loaded.indent);
        document.saved_text = saved;
        document.path = Some(loaded.path);
        document.format = loaded.format;
        document.stamp = Some(loaded.stamp);
        document
    }

    /// A normal reload keeps the tab identity used by navigation, saved
    /// locations and Compare. A new revision invalidates in-flight workers.
    pub(crate) fn continue_after_reload(&mut self, previous: &Self) {
        debug_assert_eq!(self.path, previous.path);
        self.id = previous.id;
        Rc::get_mut(&mut self.buffer)
            .expect("new document buffer")
            .resume_after_reload(previous.buffer.revision());
        self.saved_revision = self.buffer.revision();
        self.observed_revision = self.saved_revision;
    }

    pub fn large(id: u64, opened: large::Opened) -> Self {
        let mut document = Self::untitled(id, path_name(&opened.path), "", false);
        document.buffer = Rc::new(Buffer::new(opened.text, false));
        document.path = Some(opened.path);
        document.format = opened.format;
        document.stamp = Some(opened.stamp);
        document.large = Some(opened.page);
        document.saved_text = None;
        document
    }

    pub fn show_page(&mut self, opened: large::Opened) {
        self.buffer.set_text(opened.text);
        self.saved_revision = self.buffer.revision();
        self.observed_revision = self.saved_revision;
        self.stamp = Some(opened.stamp);
        self.format = opened.format;
        self.large = Some(opened.page);
    }

    pub fn recover(id: u64, mut draft: Draft<crate::files::Text>) -> std::io::Result<Self> {
        let mut document = if let Some(text) = draft.text.take() {
            #[cfg(all(indexed_binding, feature = "desktop-qa"))]
            let source = matches!(text, crate::files::Text::Prepared(_)).then(|| text.as_ptr());
            let buffer = Buffer::from_file(text, draft.indent);
            #[cfg(all(indexed_binding, feature = "desktop-qa"))]
            if let Some(source) = source {
                assert!(buffer.qa_import(source));
                eprintln!("PASS recovered draft retained its allocation");
            }
            let mut document = Self::from_buffer(
                id,
                draft.name,
                buffer,
                true,
                draft.original.take().map(Saved::restore),
            );
            if draft.path.is_none() && draft.sheet.is_none() {
                document.review = draft.review.take();
            }
            document.recovered = true;
            document.path = draft.path;
            document.stamp = draft.stamp;
            document.format = draft.format;
            document
        } else if let Some(path) = draft.path.take() {
            if let Some(page) = draft.large_page {
                Self::large(id, draft.reopen_page(&path, page)?)
            } else {
                let mut loaded = draft.reopen(&path)?;
                loaded.indent = draft.indent;
                #[cfg(all(indexed_binding, feature = "desktop-qa"))]
                let source = matches!(loaded.text, crate::files::Text::Prepared(_))
                    .then(|| loaded.text.as_ptr());
                let tab = Self::loaded(id, loaded);
                #[cfg(all(indexed_binding, feature = "desktop-qa"))]
                if let Some(source) = source {
                    assert!(tab.buffer.qa_import(source));
                    eprintln!("PASS recovered file retained its allocation");
                }
                tab
            }
        } else {
            let mut document = Self::with_indent(id, draft.name, "", false, draft.indent);
            document.format = draft.format;
            document
        };
        document.cursor = document.buffer.align(draft.cursor);
        document.language = draft.language;
        document.wrap = draft.wrap;
        document.sql_dialect = draft.sql_dialect;
        document.pinned = draft.pinned;
        if document.large.is_none() {
            document.buffer.set_bookmarks(draft.bookmarks);
        }
        document.read_only = draft.read_only;
        Ok(document)
    }

    /// Only an untouched starter tab may give up its place to a file or pipe.
    pub fn is_placeholder(&self) -> bool {
        self.path.is_none()
            && self.name == "Untitled"
            && !self.private
            && !self.pinned
            && !self.read_only
            && self.language.is_none()
            && self.buffer.indent() == Default::default()
            && self.format == Format::default()
            && self.review.is_none()
            && self.wrap.is_none()
            && self.sql_dialect == crate::tools::SqlDialect::Generic
            && !self.dirty()
            && self.buffer.len() == 0
            && self.buffer.bookmarks().is_empty()
    }

    pub fn dirty(&self) -> bool {
        self.changed || self.buffer.revision() != self.saved_revision
    }

    pub fn mark_changed(&mut self) {
        self.changed = true;
    }

    pub fn clean_after_undo(&mut self) {
        if !self.changed
            && let Some(saved) = self.saved_text.as_ref()
            && self.buffer.matches_text(saved.as_str())
        {
            self.saved_revision = self.buffer.revision();
        }
    }

    pub fn mark_applied(&mut self) {
        self.changed = false;
        self.saved_revision = self.buffer.revision();
        self.saved_text = None;
    }

    pub fn accept_review(
        &mut self,
        link: &crate::merge::Link,
        disk: String,
        changes: crate::merge::Changes,
        format: Format,
    ) {
        self.cursor = changes.apply(&self.buffer, self.cursor);
        self.stamp = Some(link.disk_stamp.clone());
        // The review inherits the user's chosen encoding and line endings.
        // Preserve any explicit changes in the review and warn on mixed EOLs.
        self.format = format;
        self.format.mixed |= link.disk_format.mixed;
        self.saved_revision = if changes.matches_disk {
            self.buffer.revision()
        } else {
            u64::MAX
        };
        self.changed = self.format != link.disk_format;
        self.saved_text = None;
        self.saved_text = Saved::from_string(disk);
        // Let the editor reveal the translated caret when earlier lines moved.
        if !changes.is_empty() {
            self.viewport = None;
        }
    }

    /// Commit the saved revision only. An edit or encoding change that arrived
    /// during the write must still be recoverable and prompt on close.
    pub(crate) fn finish_save(
        &mut self,
        path: PathBuf,
        stamp: DiskStamp,
        original: Option<String>,
        format: Format,
        revision: u64,
    ) {
        self.changed = self.format.encoding != format.encoding
            || self.format.line_ending != format.line_ending;
        self.saved_revision = revision;
        if self.private {
            // Exporting must not attach a path, start disk watches or keep a base.
            self.saved_text = None;
            return;
        }
        self.review = None;
        self.recovered = false;
        self.name = path_name(&path);
        self.path = Some(path);
        self.stamp = Some(stamp);
        self.format.mixed = false;
        self.saved_text = None;
        self.saved_text = original.and_then(Saved::from_string);
    }

    pub fn can_highlight(&self) -> bool {
        self.large.is_none()
            && (1..=syntax::MAX_STYLED_BYTES).contains(&(self.buffer.len() as usize))
    }

    pub fn language(&self) -> &str {
        if self.large.is_some() {
            return "Plain Text";
        }
        self.language
            .as_deref()
            .or(self.project_language)
            .unwrap_or_else(|| {
                self.path
                    .as_deref()
                    .map(|path| syntax::guess(Some(path)))
                    .unwrap_or_else(|| syntax::guess(Some(std::path::Path::new(&self.name))))
            })
    }

    pub fn snapshot(&self) -> Draft {
        self.snapshot_with_text(self.dirty().then(|| self.buffer.text()))
    }

    pub fn snapshot_with_text<T>(&self, text: Option<T>) -> Draft<T> {
        Draft {
            preloaded: None,
            indent: self.buffer.indent(),
            review: self.review.clone(),
            original: if self.path.is_some() && self.dirty() {
                self.saved_text.as_ref().map(Saved::shared)
            } else {
                None
            },
            sheet_clean: false,
            sheet: None,
            path: self.path.clone(),
            name: self.name.clone(),
            text,
            format: self.format,
            stamp: self.stamp.clone(),
            language: self.language.clone(),
            wrap: self.wrap,
            sql_dialect: self.sql_dialect,
            cursor: self.cursor,
            large_page: self.large.as_ref().map(|page| page.index),
            pinned: self.pinned,
            bookmarks: self.buffer.bookmarks(),
            read_only: self.read_only,
        }
    }
}

fn path_name(path: &std::path::Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
