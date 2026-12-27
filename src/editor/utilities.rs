use super::*;
use crate::tools::{self, Output, Target, Tool};
use std::ops::Range;

impl Editor {
    pub(super) fn macro_action(&mut self, action: Action) {
        if self.tool_running {
            self.ui.notice("Wait for the running command to finish.");
            return;
        }
        if action == Action::StartMacro {
            self.recorder.steps.clear();
            self.recorder.active = true;
            self.ui.notice(
                "Recording · Use Replace All and text tools, then Stop Recording Text Edits.",
            );
        } else if action == Action::StopMacro {
            self.recorder.active = false;
            self.ui.notice(&format!(
                "Recorded {} steps · Replay on a selection or review a folder.",
                self.recorder.steps.len()
            ));
        } else if self.recorder.steps.is_empty() || self.recorder.active {
            self.ui
                .notice("Record text tools or Replace All, then stop recording.");
        } else if action == Action::BatchMacro {
            self.preview_macro();
        } else {
            let steps = self.recorder.steps.clone();
            let buffer = &self.document().buffer;
            let range = self.selection().unwrap_or(0..buffer.len());
            if range.len() > tools::MAX_BYTES {
                self.ui.notice("Select up to 2 MiB.");
                return;
            }
            let text = buffer.range(range.clone());
            self.start_tool(Target::Document(range), move || {
                crate::recipe::run(&steps, &text).map(Output::Replace)
            });
        }
    }

    pub(super) fn format_code(&mut self, action: Action) {
        let doc = self.document();
        if self.pages.contains_key(&doc.id) || doc.large.is_some() || doc.read_only {
            self.ui
                .notice("Open an editable text document to format it.");
            return;
        }
        let Some(tool) =
            crate::languages::named(doc.language()).and_then(|l| l.formatter(&doc.name))
        else {
            self.ui
                .notice("Choose a JSON, XML or SQL document to use the built-in formatter.");
            return;
        };
        let range = if action == Action::FormatSelection {
            let Some(range) = self.selection().filter(|range| !range.is_empty()) else {
                self.ui.notice("Select the text you want to format.");
                return;
            };
            range
        } else {
            0..doc.buffer.len()
        };
        self.transform_range(tool, range);
    }

    pub(super) fn run_tool(&mut self, tool: Tool) {
        let range = self.selection().unwrap_or(0..self.document().buffer.len());
        self.transform_range(tool, range)
    }

    fn transform_range(&mut self, tool: Tool, range: Range<i32>) {
        let buffer = &self.document().buffer;
        if range.len() > tools::MAX_BYTES {
            self.ui
                .notice("Select up to 2 MiB of text for this command.");
            return;
        }
        let text = buffer.range(range.clone());
        if !self.tool_running && self.recorder.active && !self.document().private {
            self.recorder.waiting = Some(tool)
        }
        self.start_tool(Target::Document(range), move || {
            tools::transform(tool, &text)
        });
    }

    pub(super) fn local_summary(&mut self) {
        let doc = self.document();
        let range = self.selection().unwrap_or(0..doc.buffer.len());
        if doc.private
            || doc.large.is_some()
            || self.pages.contains_key(&doc.id)
            || range.len() > 128 << 10
        {
            self.ui
                .notice("Select up to 128 KiB in a regular document.");
            return;
        }
        let input = doc.buffer.range(range.clone());
        self.start_tool(Target::Document(range), move || {
            crate::assistance::summarize(&input).map(Output::Summary)
        });
    }
    fn start_tool(
        &mut self,
        target: Target,
        task: impl FnOnce() -> Result<Output, String> + Send + 'static,
    ) {
        if self.tool_running {
            self.ui.notice("A text command is already running.");
            return;
        }
        self.tool_running = true;
        self.ui.notice("Running text command…");
        let (id, revision, sender) = (
            self.document().id,
            self.document().buffer.revision(),
            self.sender,
        );
        std::thread::spawn(move || sender.send(Message::ToolReady(id, revision, target, task())));
    }

    pub(super) fn finish_tool(
        &mut self,
        id: u64,
        revision: u64,
        target: Target,
        result: Result<Output, String>,
    ) {
        self.tool_running = false;
        let recorded = self.recorder.waiting.take();
        self.ui.notice("");
        if self.document().id != id || self.document().buffer.revision() != revision {
            self.ui
                .notice("The document changed while the command was running.");
            return;
        }
        let range = match target {
            Target::Document(range) => range,
            Target::Paste(range) if self.paste_position(&range) => range,
            Target::Paste(_) => {
                self.ui
                    .notice("Paste destination changed. Use Paste Special again.");
                return;
            }
        };
        let stack = matches!(&result, Ok(Output::StackTrace(_)));
        match result {
            Ok(Output::Replace(text) | Output::StackTrace(text)) => {
                if self.document().read_only || self.document().large.is_some() {
                    self.ui.notice("The document is read-only.");
                    return;
                }
                if text.contains('\0')
                    || self.document().buffer.len() as usize - range.len() + text.len()
                        > crate::files::MAX_EDIT_BYTES as usize
                {
                    self.ui
                        .notice("The result is too large or contains binary data.");
                    return;
                }
                if let Some(tool) = recorded {
                    self.recorder.push(crate::recipe::Step::Tool(tool));
                }
                if self.document().buffer.matches_range(range.clone(), &text) {
                    self.ui.notice("No changes needed.");
                    return;
                }
                self.clear_multicursor();
                self.unselect();
                if stack
                    && self.document().buffer.len() == 0
                    && self.document().language.is_none()
                    && self.document().language() == "Plain Text"
                {
                    self.documents[self.active].language = Some("Log".into());
                    self.ui.bind_input(self.document());
                    self.syntax_base = None;
                }
                self.document().buffer.replace(range.clone(), &text);
                self.move_cursor(range.start + text.len() as i32);
            }
            Ok(Output::Summary(text)) => {
                if !self.document().private {
                    self.open_draft("Key sentences.txt".into(), &text);
                }
            }
            Ok(Output::Preview(text)) => {
                if !self.document().private {
                    self.open_draft("Recipe preview".into(), &text);
                }
            }
            Ok(Output::Copy(text)) => {
                app::copy(&text);
                self.ui.notice("SHA-256 digest copied.");
            }
            Ok(Output::Notice(text)) => self.ui.notice(text),
            Err(error) => self.error("Text command failed", error),
        }
    }
}

impl Editor {
    fn paste_position(&self, range: &Range<i32>) -> bool {
        let doc = self.document();
        !doc.read_only
            && doc.large.is_none()
            && !self.pages.contains_key(&doc.id)
            && match self.selection() {
                Some(current) => &current == range,
                None => range.is_empty() && self.cursor_position() == range.start,
            }
    }

    pub(super) fn paste_target(&self, input: &crate::paste::Input) -> bool {
        self.document().id == input.id
            && self.document().buffer.revision() == input.revision
            && self.paste_position(&input.range)
    }

    pub(super) fn paste_as(&mut self, kind: crate::paste::Kind, input: Arc<crate::paste::Input>) {
        if !self.paste_target(&input) {
            self.ui
                .notice("Paste destination changed. Use Paste Special again.");
            return;
        }
        if self.review_replacement(input.range.clone()) {
            return;
        }
        // Only the two list operations need a copy of the selected text.
        let selected = if matches!(
            kind,
            crate::paste::Kind::Common | crate::paste::Kind::Difference
        ) {
            self.document().buffer.range(input.range.clone())
        } else {
            String::new()
        };
        self.start_tool(
            Target::Paste(input.range.clone()),
            move || match crate::paste::transform(kind, &input.text, &selected) {
                Ok(Output::Replace(text)) if matches!(kind, crate::paste::Kind::Errors) => {
                    Ok(Output::StackTrace(text))
                }
                other => other,
            },
        );
    }
    pub(super) fn recipe_action(&mut self, action: Action) {
        use crate::recipe;
        if self.tool_running || self.recorder.active {
            self.ui
                .notice("Finish the active command or recording first.");
            return;
        }
        if action == Action::ImportRecipe {
            let buffer = &self.document().buffer;
            if buffer.len() > 65536 {
                self.ui.notice("Choose a JSON recipe up to 64 KiB.");
                return;
            }
            match recipe::import(&buffer.text()) {
                Ok(steps) => {
                    if self.ui.confirm_change("Load recipe?",&format!("Replace the current recording with {} steps? Preview before replaying.",steps.len()),"Load",false){
                        self.recorder.steps=steps;
                        self.ui.notice("Loaded. Choose Preview Recipe in a text tab.");
                    }
                }
                Err(e) => self.error("Invalid recipe", e),
            }
        } else if self.recorder.steps.is_empty() {
            self.ui.notice("Load or record steps first.");
        } else if action == Action::ExportRecipe {
            match recipe::export(&self.recorder.steps) {
                Ok(text) => {
                    self.open_draft("Recipe.json".into(), &text);
                }
                Err(e) => self.error("Cannot export recipe", e),
            }
        } else {
            let buffer = &self.document().buffer;
            let range = self.selection().unwrap_or(0..buffer.len());
            if range.len() > tools::MAX_BYTES || self.pages.contains_key(&self.document().id) {
                self.ui.notice("Select up to 2 MiB of source text.");
                return;
            }
            let text = buffer.range(range.clone());
            let steps = self.recorder.steps.clone();
            self.start_tool(Target::Document(range), move || {
                recipe::run(&steps, &text).map(Output::Preview)
            });
        }
    }
}
