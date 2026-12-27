use super::{Document, Editor, Instant, Message, Run, Storage, io};

const NAME: &str = "checkpoint-draft.txt";
const ROW: &str = "Cargo 東京, \"shipping\" \\ dispatch 🔎\t";
const COUNT: usize = (64 * 1024 * 1024) / ROW.len();

impl Run {
    pub(super) fn setup_checkpoint(&mut self, editor: &mut Editor) -> io::Result<()> {
        editor.set_theme(self.theme);
        editor.new_private();
        editor.document().buffer.replace(0..0, "excluded-draft");
        let burst_id = editor.next_id();
        editor.documents.push(Document::untitled(
            burst_id,
            "burst.txt".into(),
            "end",
            true,
        ));
        let id = editor.next_id();
        let big = Document::untitled(id, NAME.into(), &ROW.repeat(COUNT), true);
        editor.documents.push(big);
        if !editor.open_draft("active.txt".into(), "Latest revision") {
            return Err(io::Error::other("Cannot open active document"));
        }
        self.scratch = Some(tempfile::tempdir()?);
        self.schedule_tick(editor);
        Ok(())
    }

    pub(super) fn check_checkpoint(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.review_step == 0 {
            let dir = self.scratch.as_ref().unwrap().path();
            editor.storage = Some(Storage::open_in(dir.to_owned()).map_err(|e| e.to_string())?);
            self.issued_at = Instant::now();
            editor.handle(Message::Checkpoint);
            eprintln!(
                "Recovery first UI turn {:.3} ms",
                self.issued_at.elapsed().as_secs_f64() * 1000.
            );
            if editor.checkpoint_copy.is_none() || editor.checkpoint_writer.is_some() {
                return Err("Recovery did not yield to the editor".into());
            }
            // Outrun the last 32 changes of an already completed tab.
            let burst = editor
                .documents
                .iter_mut()
                .find(|d| d.name == "burst.txt")
                .unwrap();
            for _ in 0..40 {
                burst.buffer.replace(0..0, "λ");
            }
            burst.pinned = true;
            // Change a copied range, the untouched tail and the active tab.
            let doc = editor.documents.iter().find(|d| d.name == NAME).unwrap();
            doc.buffer.replace(0..ROW.len() as i32, "edited 👩‍💻\n");
            doc.buffer
                .replace(doc.buffer.len()..doc.buffer.len(), "\nآخر");
            doc.buffer.set_bookmarks(vec![1]);
            editor.document().buffer.replace(0..6, "Current");
            self.review_step = 1;
            return Ok(false);
        }
        if editor.checkpoint_copy.is_some() || editor.checkpoint_writer.is_some() {
            return Ok(false);
        }
        eprintln!(
            "Time through observed writer completion {:.3} ms",
            self.issued_at.elapsed().as_secs_f64() * 1000.
        );
        let session = editor
            .storage
            .take()
            .unwrap()
            .load()
            .map_err(|e| e.to_string())?;
        let burst = session
            .tabs
            .iter()
            .find(|d| d.name == "burst.txt")
            .ok_or("Lost burst draft")?;
        let expected_burst = format!("{}end", "λ".repeat(40));
        if !burst.pinned || burst.text.as_deref() != Some(expected_burst.as_str()) {
            return Err("A completed tab did not refresh after an edit burst".into());
        }
        eprintln!("PASS journal overflow refresh and current pin state");
        let restored = session
            .tabs
            .iter()
            .find(|d| d.name == NAME)
            .filter(|d| d.bookmarks == [1])
            .and_then(|d| d.text.as_deref())
            .ok_or("Draft missing")?;
        let mut expected = ROW.repeat(COUNT);
        expected.replace_range(..ROW.len(), "edited 👩‍💻\n");
        expected.push_str("\nآخر");
        if restored != expected
            || session.tabs[session.active].text.as_deref() != Some("Current revision")
            || session
                .tabs
                .iter()
                .any(|d| d.text.as_deref() == Some("excluded-draft"))
        {
            return Err("Checkpoint differs from expected documents".into());
        }
        eprintln!("PASS 64 MiB recovery, mid-copy edits, bookmarks and private tab exclusion");
        Ok(true)
    }
}

impl Run {
    pub(super) fn check_quit(&mut self, editor: &mut Editor) -> Result<bool, String> {
        match self.review_step {
            0 => {
                let id = editor.next_id();
                editor.documents.push(Document::untitled(
                    id,
                    "large.txt".into(),
                    &"x".repeat(8 << 20),
                    true,
                ));
                let start = Instant::now();
                editor.quit();
                if editor.pending_quit.is_none() || editor.checkpoint_copy.is_none() {
                    return Err("Quit did not yield to the editor".into());
                }
                eprintln!(
                    "Quit first UI turn {:.3} ms",
                    start.elapsed().as_secs_f64() * 1000.
                );
                editor.document().buffer.replace(0..5, "continued");
                self.review_step = 1;
            }
            1 if editor.pending_quit.is_none()
                && editor.checkpoint_copy.is_none()
                && editor.checkpoint_writer.is_none() =>
            {
                if editor.document().buffer.text() != "continued" {
                    return Err("Lost changes during Quit".into());
                }
                editor.background_checkpoint();
                self.review_step = 2;
            }
            2 if editor.checkpoint_writer.is_some() => {
                // Force a new snapshot to follow a writer with an older revision.
                editor.document().buffer.replace(0..9, "last revision 東京");
                editor.update();
                let source = editor.active;
                editor.toggle_json_recovery();
                editor.open_json_tools();
                let pad = editor.pages[&editor.document().id]
                    .json_pad
                    .as_ref()
                    .ok_or("No JSON input")?;
                pad.input.set_text(r#"{"editing":"東京""#);
                editor.update();
                editor.activate(source);
                editor.quit();
                if editor.pending_quit.is_none() {
                    return Err("Quit did not wait for the previous writer".into());
                }
                self.review_step = 3;
                eprintln!("Quit queued behind an earlier session");
            }
            _ => {}
        }
        // Only an actual window close should end this process. The invoking
        // script reopens the output and verifies the final snapshot.
        Ok(false)
    }
}
