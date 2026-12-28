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

    pub(super) fn preview_svg(&mut self) {
        let doc = self.document();
        if doc.large.is_some()
            || self.pages.contains_key(&doc.id)
            || doc.buffer.len() as usize > crate::media::SVG_BYTES
        {
            self.ui.notice("Open SVG source up to 512 KiB to preview.");
            return;
        }
        let range = 0..doc.buffer.len();
        let source = doc.buffer.range(range.clone());
        let name = format!("Preview · {}", doc.name);
        self.start_tool(Target::Document(range), move || {
            crate::media::svg(&source).map(|p| Output::Image(name, p))
        });
    }

    pub(super) fn preview_image(&mut self, path: PathBuf) {
        let name = format!(
            "Preview · {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        self.start_tool(Target::Document(0..0), move || {
            crate::media::load(&path).map(|p| Output::Image(name, p))
        });
    }

    pub(super) fn inspect_configuration(&mut self, action: Action) {
        let doc = self.document();
        if doc.large.is_some()
            || self.pages.contains_key(&doc.id)
            || doc.buffer.len() as usize > tools::MAX_BYTES
        {
            self.ui.notice("Open a configuration document up to 2 MiB.");
            return;
        }
        let lang = doc.language().to_owned();
        let masked = action == Action::MaskConfig;
        if !matches!(lang.as_str(), "TOML" | "YAML")
            && !(masked
                && matches!(
                    lang.as_str(),
                    "Environment" | "INI" | "Properties" | "Configuration"
                ))
        {
            self.ui.notice(if masked {
                "Select a configuration language to inspect keys."
            } else {
                "Choose YAML or TOML from the language menu first."
            });
            return;
        }
        let input = doc.buffer.text();
        let range = 0..doc.buffer.len();
        self.start_tool(Target::Document(range), move || {
            Ok(tools::config::inspect(&input, &lang, masked))
        });
    }

    pub(super) fn browse_xml(&mut self) {
        let doc = self.document();
        if self.pages.contains_key(&doc.id)
            || doc.large.is_some()
            || doc.buffer.len() as usize > tools::MAX_BYTES
        {
            self.ui
                .notice("Open an XML document up to 2 MiB for the outline.");
            return;
        }
        let source = doc.buffer.text();
        self.start_tool(Target::Document(0..doc.buffer.len()), move || {
            tools::xml_outline(&source)
        });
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
            self.ui.notice(match doc.language() {
                "TOML" | "YAML" => "Formatting is unavailable here. Choose Tools → Validate YAML or TOML.",
                "PL/SQL" => "PL/SQL routines need a dedicated formatter. Use Format SQL only on a selected SQL statement.",
                _ => "Choose a JSON, XML or SQL document to use the built-in formatter.",
            });
            return;
        };
        let tool = doc.sql_dialect.apply(tool);
        if action == Action::PreviewFormat {
            if doc.buffer.len() as usize > tools::MAX_BYTES {
                self.ui.notice("Preview supports documents up to 2 MiB.");
                return;
            }
            let mut source = doc.buffer.text();
            let range = self
                .selection()
                .filter(|r| !r.is_empty())
                .unwrap_or(0..doc.buffer.len());
            self.start_tool(Target::Document(range.clone()), move || {
                let range = range.start as usize..range.end as usize;
                let Output::Replace(formatted) = tools::transform(tool, &source[range.clone()])?
                else {
                    return Err("This tool cannot preview formatting.".into());
                };
                if source[range.clone()] == formatted {
                    return Ok(Output::Notice("No changes needed."));
                }
                source.replace_range(range, &formatted);
                Ok(Output::Formatted(source))
            });
            return;
        }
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
        let tool = self.document().sql_dialect.apply(tool);
        if tool == Tool::JsonValidate {
            let doc = self.document();
            let dialect = crate::languages::dialect(doc.language(), &doc.name).to_owned();
            let line = buffer.line_and_column(range.start).0;
            self.start_tool(Target::Document(range), move || {
                Ok(tools::check_json(&text, &dialect, line))
            });
            return;
        }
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
            Ok(Output::Formatted(text)) => {
                self.compare_fragment(id, &format!("Formatted · {}", self.document().name), text);
            }
            Ok(Output::Image(name, pixels)) => {
                let count = self
                    .pages
                    .values()
                    .filter(|page| {
                        page.comparison.is_none()
                            && page.icon
                                == crate::icons::PaletteIcon::File(crate::icons::FileIcon::Image)
                    })
                    .count();
                if count >= 4 {
                    self.ui.notice(
                        "Close a media preview to open another. Up to four are kept in memory.",
                    );
                    return;
                }
                match crate::workbench::Page::preview(&self.ui.window, &self.ui.colors, pixels) {
                    Ok(page) => self.mount_page(name, page),
                    Err(error) => self.ui.notice(&error),
                }
            }
            Ok(Output::ConfigIssue(line, column, reason)) => {
                self.jump_to_line(line);
                self.ui
                    .notice(&format!("Line {line}, column {column} · {reason}"));
            }
            Ok(Output::MaskedKeys(keys)) => {
                if keys.is_empty() {
                    self.ui.notice("No simple configuration keys found.");
                    return;
                }
                let rows = keys
                    .into_iter()
                    .map(|(line, key)| (key, palette::Choice::MaskedKey(id, revision, line)))
                    .collect();
                self.choices(crate::ui::MASKED, rows);
                self.ui.cover_source();
            }
            Ok(Output::Outline(lines)) => {
                let rows = lines
                    .into_iter()
                    .map(|(line, name)| {
                        (
                            format!("Line {line} · {name}"),
                            palette::Choice::Action(Action::LocateIssue(id, revision, line)),
                        )
                    })
                    .collect();
                self.choices("XML Outline · Go to element", rows);
            }
            Ok(Output::Validation(total, issues)) => {
                if total == 0 {
                    self.ui.notice("Valid JSON");
                } else if issues.len() == 1 || self.document().private {
                    let (line, reason) = &issues[0];
                    self.jump_to_line(*line);
                    self.ui.notice(&format!("Line {line} · {reason}"));
                } else {
                    let title = if total > issues.len() {
                        format!("{total} invalid records · First {}", issues.len())
                    } else {
                        format!("{total} invalid records · Go to line")
                    };
                    let rows = issues
                        .into_iter()
                        .map(|(line, error)| {
                            (
                                format!("Line {line} · {error}"),
                                palette::Choice::Action(Action::LocateIssue(id, revision, line)),
                            )
                        })
                        .collect();
                    self.choices(&title, rows);
                }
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
