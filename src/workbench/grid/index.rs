//! Build large indexes off the UI thread. Only one snapshot per grid can be
//! in flight. Undo/redo while parsing coalesces into the most recent revision.
use super::*;
use crate::buffer::Buffer;

pub(crate) struct Indexed {
    ticket: Weak<()>,
    revision: u64,
    parsed: Result<Sheet, String>,
}

impl Grid {
    pub fn refresh(
        &mut self,
        id: u64,
        buffer: &Buffer,
        sender: app::Sender<Message>,
    ) -> Result<(), String> {
        let revision = buffer.revision();
        if self.indexing.is_some()
            || (self.revision == Some(revision) && buffer.matches_text(&self.sheet.borrow().text))
        {
            return Ok(());
        }
        self.revision = None;
        self.pending = Weak::new();
        if buffer.len() as usize > LIMIT {
            return self.finish_parse(
                Err("This table exceeds the editor’s 128 MiB document limit.".into()),
                revision,
            );
        }
        let separator = self.sheet.borrow().separator;
        let snapshot = buffer.text();
        if snapshot.len() <= 1 << 20 {
            return self.finish_parse(Sheet::parse(snapshot, separator), revision);
        }
        let owner = Arc::new(());
        let ticket = Arc::downgrade(&owner);
        let job = std::thread::Builder::new()
            .name("table-index".into())
            .spawn(move || {
                if ticket.strong_count() == 0 {
                    return;
                }
                let parsed = Sheet::parse(snapshot, separator);
                if ticket.strong_count() > 0 {
                    sender.send(Message::TableIndexed(
                        id,
                        Box::new(Indexed {
                            ticket,
                            revision,
                            parsed,
                        }),
                    ));
                }
            });
        if let Err(e) = job {
            return self.finish_parse(
                Err(format!("Could not start table indexing. {e}")),
                revision,
            );
        }
        self.indexing = Some(owner);
        self.hint.set_label("Indexing table…");
        Ok(())
    }

    pub fn finish_index(
        &mut self,
        id: u64,
        buffer: &Buffer,
        sender: app::Sender<Message>,
        result: Indexed,
    ) -> Result<(), String> {
        if !self
            .indexing
            .as_ref()
            .is_some_and(|owner| result.ticket.ptr_eq(&Arc::downgrade(owner)))
        {
            return Ok(());
        }
        self.indexing = None;
        if result.revision != buffer.revision()
            || result
                .parsed
                .as_ref()
                .is_ok_and(|s| !buffer.matches_text(&s.text))
        {
            drop(result);
            return self.refresh(id, buffer, sender);
        }
        self.finish_parse(result.parsed, result.revision)
    }

    fn finish_parse(&mut self, result: Result<Sheet, String>, revision: u64) -> Result<(), String> {
        match result {
            Ok(sheet) => {
                self.install(sheet, revision);
                self.hint.set_label(&self.help);
                Ok(())
            }
            Err(message) => {
                self.table.set_rows(0);
                self.table.set_cols(0);
                self.table.redraw();
                self.hint.set_label(&message);
                Err(message)
            }
        }
    }
}
