// Print and export take one snapshot. Neither changes the active document,
// its path, undo state or recents. Only an explicit user choice can replace a PDF.
use super::{Editor, Message};
use crate::files::{self, DiskStamp};
use fltk::dialog::{FileDialog, FileDialogAction, FileDialogOptions, FileDialogType};
#[cfg(unix)]
use std::fs;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

fn pdf_name(path: &Path) -> PathBuf {
    let mut path = path.to_owned();
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("pdf"))
    {
        path.as_mut_os_string().push(".pdf");
    }
    path
}

fn destination(path: &Path) -> io::Result<(PathBuf, Option<DiskStamp>)> {
    let path = pdf_name(path);
    let Some((parent, name)) = path.parent().zip(path.file_name()) else {
        return Err(files::invalid("Choose a PDF filename."));
    };
    let path = parent.canonicalize()?.join(name);
    if path.is_symlink() {
        return Err(files::invalid(
            "Choose a destination that is not a symbolic link.",
        ));
    }
    let stamp = DiskStamp::read(&path)?;
    let path = if stamp.is_some() {
        path.canonicalize()?
    } else {
        path
    };
    Ok((path, stamp))
}

fn store(input: &Path, path: &Path, expected: Option<&DiskStamp>) -> io::Result<()> {
    let mut pdf = File::open(input)?;
    let len = pdf.metadata()?.len();
    let mut header = [0; 5];
    let mut tail = [0; 64];
    if !(64..=128 * 1024 * 1024).contains(&len) {
        return Err(files::invalid(
            "Incomplete PDF or output larger than 128 MiB.",
        ));
    }
    pdf.read_exact(&mut header)?;
    pdf.seek(SeekFrom::End(-64))?;
    pdf.read_exact(&mut tail)?;
    if &header != b"%PDF-" || !tail.trim_ascii_end().ends_with(b"%%EOF") {
        return Err(files::invalid(
            "The PDF service did not finish the document.",
        ));
    }
    pdf.rewind()?;
    files::write_stream(path, expected, false, |out| {
        if io::copy(&mut pdf.take(len), out)? != len {
            return Err(files::invalid("Incomplete PDF."));
        }
        Ok(())
    })
}

fn export(
    path: &Path,
    stamp: Option<DiskStamp>,
    text: String,
    tabs: usize,
    font: String,
) -> Result<usize, String> {
    let mut scratch = tempfile::Builder::new();
    scratch.prefix("airedit-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        scratch.permissions(fs::Permissions::from_mode(0o700));
    }
    let dir = scratch.tempdir().map_err(|e| e.to_string())?;
    let file = dir.path().join("document.pdf");
    let count = render(&file, &text, tabs, &font)?;
    store(&file, path, stamp.as_ref()).map_err(|e| e.to_string())?;
    Ok(count)
}

#[cfg(target_os = "macos")]
use crate::print::core_text::render;
#[cfg(all(not(target_os = "macos"), fltk_pdf))]
use crate::print::worker::render;
#[cfg(not(any(target_os = "macos", fltk_pdf)))]
fn render(_: &Path, _: &str, _: usize, _: &str) -> Result<usize, &'static str> {
    Err("Use the PDF destination in Print on this system.")
}

impl Editor {
    pub(super) fn printable(&self) -> Result<(String, usize), &'static str> {
        let doc = self.document();
        if doc.private || doc.large.is_some() || self.pages.contains_key(&doc.id) {
            return Err("Choose a regular text document.");
        }
        let range = self.selection().unwrap_or(0..doc.buffer.len());
        if range.len() > 2 << 20 {
            return Err("Select up to 2 MiB to print or export.");
        }
        if range.is_empty() {
            return Err("Nothing to print or export.");
        }
        Ok((doc.buffer.range(range), doc.buffer.indent().tab_width))
    }

    pub(super) fn print_document(&mut self, direct: bool) {
        if direct && self.pdf_path.is_some() {
            self.ui.notice("A PDF export is already in progress.");
            return;
        }
        let (text, tabs) = match self.printable() {
            Err(e) => return self.ui.notice(e),
            Ok(snapshot) => snapshot,
        };
        if !direct {
            if let Err(e) = crate::print::print(&text, tabs) {
                self.ui.notice(e);
            }
            return;
        }
        let doc = self.document();
        let mut dialog = FileDialog::new(FileDialogType::BrowseSaveFile);
        dialog.set_title(if self.selection().is_some() {
            "Export Selection as PDF"
        } else {
            "Export Document as PDF"
        });
        dialog.set_filter("PDF document\t*.pdf");
        dialog.set_option(FileDialogOptions::NewFolder);
        dialog.set_preset_file(&Path::new(&doc.name).with_extension("pdf").to_string_lossy());
        if let Some(parent) = doc
            .path
            .as_deref()
            .and_then(Path::parent)
            .or(self.root.as_deref())
        {
            let _ = dialog.set_directory(&parent);
        }
        match dialog.try_show() {
            Ok(FileDialogAction::Success) if !dialog.filename().as_os_str().is_empty() => {
                if let Err(e) = self.start_pdf(&dialog.filename(), text, tabs) {
                    self.error("Could not export PDF", e);
                }
            }
            Err(e) => self.error("Could not open the Export dialog", e),
            _ => (),
        }
    }

    pub(super) fn start_pdf(
        &mut self,
        requested: &Path,
        text: String,
        tabs: usize,
    ) -> io::Result<()> {
        let (path, stamp) = destination(requested)?;
        if self.is_state_path(&path)
            || self.pdf_path.is_some()
            || self.pending.contains_key(&path)
            || self.saving_to(&path)
            || self
                .documents
                .iter()
                .any(|d| d.path.as_ref() == Some(&path))
        {
            return Err(files::invalid(
                "This file is open or busy. Choose another PDF filename.",
            ));
        }
        if stamp.is_some()
            && !self.ui.confirm_change(
                "Replace existing PDF?",
                &format!("The exported document will replace {}.", path.display()),
                "Replace",
                true,
            )
        {
            return Ok(());
        }
        let font = fltk::app::get_font(fltk::enums::Font::Courier);
        let sender = self.sender;
        self.pdf_path = Some(path.clone());
        self.ui.notice("Exporting PDF…");
        let job = move || sender.send(Message::PdfReady(export(&path, stamp, text, tabs, font)));
        if let Err(e) = std::thread::Builder::new().name("pdf".into()).spawn(job) {
            self.pdf_path = None;
            return Err(e);
        }
        Ok(())
    }

    pub(super) fn pdf_ready(&mut self, result: Result<usize, String>) {
        self.pdf_path = None;
        match result {
            Ok(1) => self.ui.notice("PDF exported · 1 page"),
            Ok(n) => self.ui.notice(&format!("PDF exported · {n} pages")),
            Err(e) => self.error("Could not export PDF", e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn pdf_requires_complete_output_and_an_unchanged_destination() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("rendered.pdf");
        let (path, stamp) = destination(&dir.path().join("é.notes")).unwrap();
        assert_eq!(path.file_name().unwrap(), "é.notes.pdf");
        assert_eq!(pdf_name(Path::new("x.PDF")), Path::new("x.PDF"));
        let complete = format!("%PDF-1.7\n{}\n%%EOF\n", "x".repeat(128));
        fs::write(&input, &complete).unwrap();
        store(&input, &path, stamp.as_ref()).unwrap();
        let previous = DiskStamp::read(&path).unwrap();
        fs::write(&path, b"new work").unwrap();
        for expected in [None, previous.as_ref()] {
            assert!(store(&input, &path, expected).is_err());
            assert_eq!(fs::read(&path).unwrap(), b"new work");
        }
        fs::write(&input, complete.trim_end_matches("\n%%EOF\n")).unwrap();
        assert!(store(&input, &path, DiskStamp::read(&path).unwrap().as_ref()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"new work");
        #[cfg(unix)]
        {
            let alias = dir.path().join("link.pdf");
            std::os::unix::fs::symlink(&path, &alias).unwrap();
            assert!(destination(&alias).is_err());
        }
    }
}
