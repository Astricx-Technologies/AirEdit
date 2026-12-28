//! Exercise the shared key resolver, document dispatch, worker, palette,
//! and AppKit menu in a disposable profile without posting keyboard events.
use super::*;
use crate::{
    actions::shortcuts,
    tools::{self, Output, Tool},
};
use fltk::enums::{Key, Shortcut};

const JSON: &str = r#"{"name":"Zürich","id":7}"#;
const XML: &str = "<a><b>7</b><c>8</c></a>";
const SQL: &str = "select id, name from shipments where id = 7";
const CASES: [(char, &str, &str, Tool); 5] = [
    ('f', "example.json", JSON, Tool::JsonFormat),
    ('s', "selection.json", JSON, Tool::JsonFormat),
    ('j', "payload.txt", JSON, Tool::JsonFormat),
    ('q', "query.txt", SQL, Tool::SqlFormat),
    ('x', "tree.txt", XML, Tool::XmlFormat),
];
const MODS: Shortcut = Shortcut::Ctrl.union(Shortcut::Shift);

fn filter(editor: &mut Editor, query: &str) {
    editor.ui.palette_input.set_value(query);
    editor.refresh_palette(true);
}

fn remap(editor: &mut Editor) {
    editor.action(Action::Remap);
    filter(editor, "Format Document");
    editor.pick_palette(0);
}

fn check_chord(editor: &Editor, key: char, modifiers: Shortcut, hint: &str) -> Result<(), String> {
    let profile = editor.ui.profile.get();
    if shortcuts::resolve(profile, Key::from_char(key), modifiers, "")
        != Some(Action::FormatDocument)
        || Action::FormatDocument.hint(profile) != hint
        || !editor.ui.qa_key_hint(hint)
    {
        return Err(format!("Shortcut and first palette hint should be {hint}"));
    }
    native::check_menu_key("Edit/Format", "Format Document", hint)
}

impl Run {
    pub(super) fn check_daily(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.tool_running {
            return Ok(false);
        }
        match self.review_step {
            0 => {
                editor.open_draft("Orders.json".into(), JSON);
                editor.open_draft("Notes.txt".into(), "hello");
                editor.open_draft("Orders.xml".into(), XML);
                let first = editor.active - 2;
                editor.activate(first);
                if !editor.recent_tabs {
                    editor.action(Action::RecentTabs);
                }
                editor.action(Action::StepTab(false));
                if editor.document().name != "Orders.xml" {
                    return Err("Recent order lost previous tab".into());
                }
                editor.handle(Message::EndTabCycle);
                editor.action(Action::StepTab(false));
                if editor.document().name != "Orders.json" {
                    return Err("Ctrl release did not restart cycling".into());
                }
                editor.handle(Message::EndTabCycle);
                let default = editor.word_wrap;
                editor.action(Action::FileWrap);
                if editor.document().wrap != Some(!default) || editor.word_wrap != default {
                    return Err("Wrap leak".into());
                }
                editor.activate(first + 2);
                if editor.document().wrap.is_some() {
                    return Err("Wrap escaped the document".into());
                }
                editor.action(Action::XmlOutline);
            }
            1 => {
                if !editor.ui.palette_input.visible_r() || editor.document().buffer.text() != XML {
                    return Err("Outline failed".into());
                }
                editor.close_palette();
                editor.activate(editor.active - 2);
                editor.action(Action::PreviewFormat);
            }
            _ => {
                if editor
                    .pages
                    .get(&editor.document().id)
                    .and_then(|p| p.comparison.as_ref())
                    .is_none_or(|v| v.pending || !v.is_current())
                {
                    return Ok(false);
                }
                let Output::Replace(expected) = tools::transform(Tool::JsonFormat, JSON)? else {
                    return Err("Missing expected text".into());
                };
                if !editor
                    .documents
                    .iter()
                    .any(|d| d.read_only && d.buffer.text() == expected)
                    || !editor
                        .documents
                        .iter()
                        .any(|d| d.name == "Orders.json" && d.buffer.text() == JSON)
                {
                    return Err("Preview changed source or lost snapshot".into());
                }
                app::flush();
                capture_client(&mut editor.ui.window, &self.capture)?;
                eprintln!(
                    "PASS recent tabs, per-file wrapping, XML outline and safe JSON comparison"
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }

    pub(super) fn check_format_keys(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.tool_running {
            return Ok(false);
        }
        let step = self.review_step as usize;
        let profile = editor.ui.profile.get();
        if let Some(&(key, name, input, tool)) = CASES.get(step / 2) {
            let wrap = |text: &str| {
                if key == 's' {
                    format!("before {text} after")
                } else {
                    text.to_owned()
                }
            };
            if step.is_multiple_of(2) {
                editor.open_draft(name.into(), &wrap(input));
                let action = shortcuts::resolve(profile, Key::from_char(key), MODS, "")
                    .ok_or("Missing formatter")?;
                if key == 's' {
                    editor.action(action);
                    if editor.tool_running || editor.document().buffer.text() != wrap(input) {
                        return Err(
                            "Format Selection without a selection changed the document".into()
                        );
                    }
                    editor.select(7..7 + input.len() as i32);
                } else if key == 'f' {
                    editor.select(0..1);
                }
                if key == 'j' && native::background() {
                    super::compare_focus::menu("Edit/Format", "Format JSON")?;
                } else {
                    editor.sender.send(Message::Do(action));
                }
            } else {
                let Output::Replace(formatted) = tools::transform(tool, input)? else {
                    return Err("No formatted output".into());
                };
                if input == formatted || editor.document().buffer.text() != wrap(&formatted) {
                    return Err(format!(
                        "Wrong formatting scope for {key}. {}",
                        editor.ui.qa_notice()
                    ));
                }
                editor.action(Action::Undo);
                if editor.document().buffer.text() != wrap(input) {
                    return Err(format!("Undo failed for {key}"));
                }
            }
        } else {
            match step - CASES.len() * 2 {
                0 => {
                    eprintln!("PASS formatting scope and one-step undo");
                    let action = shortcuts::resolve(profile, Key::from_char('i'), MODS, "")
                        .ok_or("Missing indentation action")?;
                    editor.action(action);
                    if action != Action::SelectIndentation
                        || !crate::ui::visible_in_window(
                            &editor.ui.palette_input,
                            &editor.ui.window,
                        )
                    {
                        return Err("No indentation picker".into());
                    }
                    editor.close_palette();
                    remap(editor);
                    filter(editor, "Ctrl+Shift+J");
                    if !editor.ui.qa_key_hint("⌃⇧J") {
                        return Err("Cannot find assigned key".into());
                    }
                    editor.pick_palette(0);
                    if !editor.ui.qa_key_hint("⌃⇧J")
                        || Action::FormatDocument.hint(profile) != "⌃⇧F"
                    {
                        return Err("Conflict closed picker or stole shortcut".into());
                    }
                    filter(editor, "Cmd+B");
                    if !editor.ui.qa_key_hint("⌘B") {
                        return Err("Cannot search by keyboard name".into());
                    }
                    editor.sender.send(Message::PalettePick(0));
                }
                1 => {
                    editor.action(Action::Commands);
                    filter(editor, "format document");
                    check_chord(editor, 'b', Shortcut::Meta, "⌘B")?;
                    if shortcuts::resolve(profile, Key::from_char('f'), MODS, "").is_some() {
                        return Err("Default still active after remap".into());
                    }
                    editor.close_palette();
                    remap(editor);
                    editor.sender.send(Message::PalettePick(0));
                }
                2 => {
                    editor.action(Action::Commands);
                    filter(editor, "format document");
                    check_chord(editor, 'f', MODS, "⌃⇧F")?;
                    editor.close_palette();
                    remap(editor);
                    filter(editor, "Ctrl + Shift + J");
                    editor.pick_palette(0);
                }
                _ => {
                    if !editor.ui.qa_key_hint("⌃⇧J") {
                        return Err("Conflict did not keep picker open".into());
                    }
                    native::capture(&editor.ui.window, &self.capture)?;
                    eprintln!("PASS key conflict, remap and reset");
                    return Ok(true);
                }
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}
