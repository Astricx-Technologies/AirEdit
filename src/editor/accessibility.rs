//! FLTK draws the document inside a single Cocoa view. Mirror the focused
//! text only for active assistive technology. No model snapshots are kept
//! here. All offsets in the AppKit interface count UTF-16 code units.
mod dialog;
use super::Editor;
pub(crate) use dialog::Dialog;
use fltk::{app, prelude::*};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityButtonRole, NSAccessibilityFocusedUIElementChangedNotification,
    NSAccessibilityGroupRole, NSAccessibilityPostNotification, NSAccessibilityRowRole,
    NSAccessibilitySelectedTextChangedNotification, NSAccessibilityTextAreaRole,
    NSAccessibilityTextFieldRole, NSAccessibilityTitleChangedNotification,
    NSAccessibilityValueChangedNotification, NSView, NSWindow, NSWorkspace,
};
use objc2_foundation::{NSRange, NSString};
use std::ops::Range;

#[derive(PartialEq)]
struct Position {
    document: u64,
    pane: Option<&'static str>,
    guidance: Option<&'static str>,
    name: String,
    change: Option<String>,
    page: Option<(u64, u64)>,
    read_only: bool,
    revision: u64,
    buffer: usize,
    start: i32,
    end: i32,
    cursor: i32,
    selected: Range<i32>,
}

#[derive(Default)]
pub(crate) struct Bridge {
    last: Option<Position>,
    control: Option<(usize, String)>,
}

impl Bridge {
    pub(crate) fn update(&mut self, editor: &Editor) {
        let workspace = NSWorkspace::sharedWorkspace();
        self.sync(
            editor,
            workspace.isVoiceOverEnabled() || workspace.isSwitchControlEnabled(),
        );
    }

    #[cfg(feature = "desktop-qa")]
    pub(super) fn qa_scroll_context(
        &mut self,
        editor: &Editor,
        before: bool,
    ) -> Result<(), String> {
        let view = unsafe { editor.ui.window.raw_handle().cast::<NSWindow>().as_ref() }
            .and_then(|window| window.contentView())
            .ok_or("Missing comparison view")?;
        let range = view.accessibilitySelectedTextRange();
        let count = view.accessibilityNumberOfCharacters();
        self.sync(editor, true);
        let label = view
            .accessibilityLabel()
            .ok_or("Missing pane label")?
            .to_string();
        if before {
            if !label.contains("selected change 1 of 3, line 7") {
                return Err(format!("Missing selected change: {label}"));
            }
        } else {
            if label.contains("selected change")
                || !label.contains("3 changes")
                || count == 0
                || count != view.accessibilityNumberOfCharacters()
                || range != view.accessibilitySelectedTextRange()
            {
                return Err(format!(
                    "Stale change or moved selection after scrolling: {label}"
                ));
            }
            self.sync(editor, false);
            eprintln!(
                "PASS AppKit clears the selected change in a scroll gap without moving the text selection"
            );
        }
        Ok(())
    }

    #[cfg(feature = "desktop-qa")]
    pub(super) fn qa_transfer_hint(&mut self, editor: &Editor, hint: bool) -> Result<(), String> {
        let view = unsafe { editor.ui.window.raw_handle().cast::<NSWindow>().as_ref() }
            .and_then(|window| window.contentView())
            .ok_or("Missing comparison view")?;
        let range = view.accessibilitySelectedTextRange();
        let count = view.accessibilityNumberOfCharacters();
        self.sync(editor, true);
        let label = view
            .accessibilityLabel()
            .ok_or("Missing comparison label")?
            .to_string();
        if !label.starts_with("Compare ") {
            return Err(format!("Lost comparison focus, got {label}"));
        }
        if hint {
            let expected = editor.ui.qa_notice();
            if expected.is_empty() || !label.ends_with(&expected) {
                return Err(format!("AppKit missed transfer hint, got {label}"));
            }
            if count == 0
                || count != view.accessibilityNumberOfCharacters()
                || range != view.accessibilitySelectedTextRange()
            {
                return Err("Transfer hint changed accessible text or selection".into());
            }
            eprintln!(
                "PASS AppKit exposed the transfer hint while preserving selection and character count"
            );
        } else if label.contains("review") || label.contains("out of view") {
            return Err(format!("Stale transfer hint {label}"));
        }
        Ok(())
    }

    fn button(&mut self, view: &NSView, key: (usize, String)) {
        if self.control.as_ref() == Some(&key) {
            return;
        }
        self.reset(view);
        view.setAccessibilityElement(true);
        view.setAccessibilityRole(Some(unsafe { NSAccessibilityButtonRole }));
        view.setAccessibilityLabel(Some(&NSString::from_str(&key.1)));
        self.control = Some(key);
        unsafe {
            NSAccessibilityPostNotification(
                view,
                NSAccessibilityFocusedUIElementChangedNotification,
            )
        };
    }

    fn reset(&mut self, view: &NSView) {
        if self.last.is_some() || self.control.is_some() {
            clear(view);
            self.last = None;
            self.control = None;
        }
    }

    fn private(&mut self, view: &NSView) {
        if self.control.as_ref().is_some_and(|(id, _)| *id == 0) {
            return;
        }
        self.reset(view);
        view.setAccessibilityLabel(Some(&NSString::from_str("Private editor")));
        view.setAccessibilityElement(true);
        self.control = Some((0, String::new()));
    }

    fn field(&mut self, view: &NSView, input: &dyn InputExt, label: String) {
        let key = (input.as_widget_ptr() as usize, label);
        let text = input.value();
        let offset = |byte: i32| {
            let mut pos = (byte.max(0) as usize).min(text.len());
            while !text.is_char_boundary(pos) {
                pos -= 1;
            }
            pos
        };
        let cursor = offset(input.position());
        let anchor = offset(input.mark());
        let start = cursor.min(anchor);
        let selected = &text[start..cursor.max(anchor)];
        let range = NSRange::new(
            text[..start].encode_utf16().count(),
            selected.encode_utf16().count(),
        );
        let value = NSString::from_str(&text);
        let new_focus = self.control.as_ref().is_none_or(|old| old.0 != key.0);
        let changed = self.control.as_ref() != Some(&key)
            || view
                .accessibilityValue()
                .and_then(|v| v.downcast::<NSString>().ok())
                .as_deref()
                != Some(&value);
        if !changed && view.accessibilitySelectedTextRange() == range {
            return;
        }
        if changed {
            self.reset(view);
            view.setAccessibilityElement(true);
            view.setAccessibilityRole(Some(unsafe { NSAccessibilityTextFieldRole }));
            view.setAccessibilityLabel(Some(&NSString::from_str(&key.1)));
            unsafe { view.setAccessibilityValue(Some(&value)) };
            view.setAccessibilityNumberOfCharacters(text.encode_utf16().count() as isize);
            self.control = Some(key);
        }
        view.setAccessibilitySelectedText(Some(&NSString::from_str(selected)));
        view.setAccessibilitySelectedTextRange(range);
        unsafe {
            NSAccessibilityPostNotification(
                view,
                if new_focus {
                    NSAccessibilityFocusedUIElementChangedNotification
                } else if changed {
                    NSAccessibilityValueChangedNotification
                } else {
                    NSAccessibilitySelectedTextChangedNotification
                },
            );
        }
    }

    fn sync(&mut self, editor: &Editor, enabled: bool) {
        if !enabled && self.last.is_none() && self.control.is_none() {
            return;
        }
        // FLTK owns this Cocoa view. Keep no Cocoa objects across events.
        let Some(view) = (unsafe { editor.ui.window.raw_handle().cast::<NSWindow>().as_ref() })
            .and_then(|window| window.contentView())
        else {
            return;
        };
        if !enabled {
            self.reset(&view);
            return;
        }

        let folder = editor.folder_state.view.as_ref();
        let hex = editor
            .pages
            .get(&editor.document().id)
            .and_then(|page| page.hex.as_ref());
        if let Some((input, label)) = hex.and_then(|view| view.focused_field()) {
            self.field(&view, input, label);
            return;
        }
        let git = editor
            .pages
            .get(&editor.document().id)
            .and_then(|page| page.git.as_ref());
        if let Some((input, label)) = git.and_then(|v| v.focused_field()) {
            self.field(&view, input, label.to_owned());
            return;
        }
        let comparison = editor
            .pages
            .get(&editor.document().id)
            .and_then(|p| p.comparison.as_ref());
        if let Some((input, label)) = editor
            .ui
            .focused_field()
            .or_else(|| folder?.focused_field())
            .or_else(|| comparison?.focused_field())
        {
            if editor.document().private {
                self.private(&view);
            } else {
                self.field(&view, input, label);
            }
            return;
        }
        if editor.settings_overlay.is_some() {
            if let Some(item) =
                app::focus().filter(|w| super::focus::in_focus_order(w) && !w.label().is_empty())
            {
                let name = editor.preferences.accessible_label(item.label());
                let key = (item.as_widget_ptr() as usize, name);
                self.button(&view, key);
            } else {
                self.reset(&view);
            }
            return;
        }

        if let Some(key) = editor.ui.focused_inspector() {
            self.button(&view, key);
            return;
        }
        if let Some(key) = editor
            .ui
            .focused_file()
            .or_else(|| folder?.focused_result())
            .or_else(|| git?.focused_row())
            .or_else(|| hex?.focused_cell())
            .or_else(|| {
                let grid = editor.grids.get(&editor.document().id)?;
                let source = editor.documents.iter().find(|doc| doc.id == grid.source)?;
                if source.private {
                    return None;
                }
                grid.focused_cell(source.buffer.revision())
            })
            .or_else(|| {
                let comparison = editor
                    .pages
                    .get(&editor.document().id)?
                    .comparison
                    .as_ref()?;
                if !comparison.unified() {
                    return None;
                }
                let ids = comparison.source().ids;
                for (side, id) in ids.into_iter().enumerate() {
                    let doc = editor.documents.iter().find(|doc| doc.id == id)?;
                    if doc.private || !comparison.matches(side, &doc.buffer) {
                        return None;
                    }
                }
                comparison.focused_unified()
            })
        {
            if self.control.as_ref() != Some(&key) {
                self.reset(&view);
                view.setAccessibilityElement(true);
                view.setAccessibilityRole(Some(unsafe { NSAccessibilityRowRole }));
                view.setAccessibilityLabel(Some(&NSString::from_str(&key.1)));
                self.control = Some(key);
                unsafe {
                    NSAccessibilityPostNotification(
                        &view,
                        NSAccessibilityFocusedUIElementChangedNotification,
                    )
                };
            }
            return;
        }

        // Compare edits the original buffers directly. Follow actual keyboard
        // focus, including a change of side without a change of position.
        let mut guidance = None;
        let mut change = None;
        let mut folded = false;
        let (index, text, cursor, pane) = if let Some(page) =
            editor.pages.get(&editor.document().id)
        {
            let json_focus = page.json_pad.as_ref().and_then(|json| {
                let side = json.selected();
                let pane = json.pane(side);
                let (buffer, cursor) = json.active();
                (pane.has_focus() && super::focus::in_focus_order(&pane)).then_some((
                    editor.active,
                    buffer,
                    cursor,
                    Some(["Input", "Output, read only"][side]),
                ))
            });
            let focused = json_focus.or_else(|| {
                page.comparison.as_ref().and_then(|comparison| {
                    guidance = editor.ui.transfer_guidance();
                    let ids = comparison.source().ids;
                    ids.into_iter().enumerate().find_map(|(side, id)| {
                        let pane = comparison.editor(side);
                        if !pane.has_focus() || !super::focus::in_focus_order(&pane) {
                            return None;
                        }
                        let index = editor.tab_index(id)?;
                        let doc = &editor.documents[index];
                        if !comparison.matches(side, &doc.buffer) {
                            return None;
                        }
                        if !doc.private {
                            change = Some(comparison.accessible_change(side));
                        }
                        Some((
                            index,
                            doc.buffer.as_ref(),
                            pane.insert_position(),
                            Some(if doc.read_only {
                                ["Compare left, read only", "Compare right, read only"][side]
                            } else {
                                ["Compare left", "Compare right"][side]
                            }),
                        ))
                    })
                })
            });
            let Some(focused) = focused else {
                self.reset(&view);
                return;
            };
            focused
        } else if editor.ui.editor.has_focus() && super::focus::in_focus_order(&editor.ui.editor) {
            guidance = editor.ui.fold_guidance();
            folded = editor.folding.display().collapsed();
            (
                editor.active,
                editor.editor_buffer(),
                editor.ui.editor.insert_position(),
                editor.ui.split().then_some(if editor.ui.active_on_right() {
                    "Split right"
                } else {
                    "Split left"
                }),
            )
        } else {
            self.reset(&view);
            return;
        };
        let doc = &editor.documents[index];
        if doc.private {
            self.private(&view);
            return;
        }
        if self.control.is_some() {
            self.reset(&view);
        }
        let selected = text.selection().unwrap_or(cursor..cursor);
        // Keep the excerpt stable during normal cursor movement. Updating
        // AXValue on each arrow press can cause repeated announcements.
        const WINDOW: i32 = 32 * 1024 - 4;
        const STEP: i32 = WINDOW / 2;
        let start = text.align(
            ((cursor.saturating_sub(STEP / 2).max(0) / STEP) * STEP)
                .min((text.len() - WINDOW).max(0)),
        );
        let end = text.align(start.saturating_add(32 * 1024));
        // Tab labels have the shortest distinguishing directory suffix.
        // A tooltip can contain an entire absolute path.
        let name = editor
            .ui
            .tab_info(index, doc.id)
            .map_or(doc.name.as_str(), |tab| tab.label.as_str());
        let key = Position {
            start,
            end,
            document: doc.id,
            name: name.to_owned(),
            page: doc.large.as_ref().map(|p| (p.index + 1, p.last_index + 1)),
            read_only: (doc.read_only || doc.large.is_some()) && change.is_none(),
            change,
            pane,
            guidance,
            revision: text.revision(),
            buffer: std::ptr::from_ref(text) as usize,
            cursor,
            selected: selected.clone(),
        };
        if self.last.as_ref() == Some(&key) {
            return;
        }
        let new_focus = self
            .last
            .as_ref()
            .is_none_or(|old| old.document != key.document || old.pane != pane);
        let changed = self.last.as_ref().is_none_or(|old| {
            old.document != key.document
                || old.pane != pane
                || old.revision != key.revision
                || old.buffer != key.buffer
                || old.start != key.start
                || old.end != key.end
        });
        let title_only = !changed
            && self
                .last
                .as_ref()
                .is_some_and(|old| old.cursor == key.cursor && old.selected == key.selected);
        let mut label = match pane {
            Some(side) => format!("{side}, {name}"),
            None => name.to_owned(),
        };
        if key.read_only {
            label.push_str(", read only");
        }
        if let Some((page, total)) = key.page {
            label.push_str(&format!(", page {page} of {total}"));
        }
        if let Some(change) = &key.change {
            label.push_str(", ");
            label.push_str(change);
        }
        if start > 0 || end < text.len() {
            // The title follows the source gutter. The AX insertion line
            // below stays relative to the visible excerpt, as AppKit expects.
            let line = if folded {
                doc.buffer.line_and_column(editor.source_position(cursor)).0
            } else {
                text.line_and_column(cursor).0
            };
            label.push_str(&format!(", excerpt at line {line}"));
        }
        self.last = Some(key);
        if let Some(hint) = guidance {
            label.push_str(". ");
            label.push_str(hint);
        }
        // Renaming a neighboring tab, scrolling or revealing a transfer
        // hint must not reset the text or the assistive reader’s selection.
        if title_only {
            view.setAccessibilityLabel(Some(&NSString::from_str(&label)));
            unsafe {
                NSAccessibilityPostNotification(&view, NSAccessibilityTitleChangedNotification)
            };
            return;
        }
        // Keep large-file access local to the cursor and bound allocations
        // even for a log consisting of a single enormous line.
        let value = text.range(start..end);
        let offset = |byte: i32| (text.align(byte.clamp(start, end)) - start) as usize;
        let range = offset(selected.start)..offset(selected.end);
        let selection = &value[range.clone()];
        let location = value[..range.start].encode_utf16().count();
        let length = selection.encode_utf16().count();
        let line = memchr::memchr_iter(b'\n', &value.as_bytes()[..offset(cursor)]).count();
        view.setAccessibilityElement(true);
        view.setAccessibilityRole(Some(unsafe { NSAccessibilityTextAreaRole }));
        view.setAccessibilityLabel(Some(&NSString::from_str(&label)));
        if changed {
            // A text area's AXValue is an NSString. Cocoa copies the value.
            unsafe { view.setAccessibilityValue(Some(&NSString::from_str(&value))) };
            view.setAccessibilityNumberOfCharacters(value.encode_utf16().count() as isize);
        }
        view.setAccessibilitySelectedText(Some(&NSString::from_str(selection)));
        view.setAccessibilitySelectedTextRange(NSRange::new(location, length));
        view.setAccessibilityInsertionPointLineNumber(line as isize);
        unsafe {
            NSAccessibilityPostNotification(
                &view,
                if new_focus {
                    NSAccessibilityFocusedUIElementChangedNotification
                } else if changed {
                    NSAccessibilityValueChangedNotification
                } else {
                    NSAccessibilitySelectedTextChangedNotification
                },
            );
        }
    }
}

fn clear(view: &NSView) {
    view.setAccessibilityElement(false);
    view.setAccessibilityRole(Some(unsafe { NSAccessibilityGroupRole }));
    view.setAccessibilityLabel(None);
    unsafe { view.setAccessibilityValue(None) };
    view.setAccessibilityNumberOfCharacters(0);
    view.setAccessibilitySelectedText(None);
    view.setAccessibilitySelectedTextRange(NSRange::new(0, 0));
    view.setAccessibilityInsertionPointLineNumber(0);
}

#[cfg(feature = "desktop-qa")]
pub(super) fn qa(editor: &mut Editor) -> Result<(), String> {
    let view = unsafe { editor.ui.window.raw_handle().cast::<NSWindow>().as_ref() }
        .and_then(|window| window.contentView())
        .ok_or("Missing editor view")?;
    let mut bridge = Bridge::default();
    // Close a same-named sibling with an unchanged selection in the active file.
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let first = editor.documents.len();
    for folder in ["Baseline", "नया"] {
        let path = root.path().join(folder).join("src/Plan.txt");
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&path, "sample").map_err(|e| e.to_string())?;
        let id = editor.next_id();
        editor.documents.push(super::Document::loaded(
            id,
            crate::files::load(&path, None).map_err(|e| e.to_string())?,
        ));
    }
    for (index, label) in [
        (first, "Plan.txt · Baseline"),
        (first + 1, "Plan.txt · नया"),
    ] {
        editor.activate(index);
        let _ = editor.ui.editor.take_focus();
        bridge.sync(editor, true);
        if view
            .accessibilityLabel()
            .is_none_or(|s| s.to_string() != label)
        {
            return Err(format!(
                "Expected {label}, got {:?}",
                view.accessibilityLabel()
            ));
        }
    }
    editor.select(0..3);
    bridge.sync(editor, true);
    editor.close(first);
    bridge.sync(editor, true);
    if view
        .accessibilityLabel()
        .is_none_or(|s| s.to_string() != "Plan.txt")
        || view.accessibilitySelectedTextRange() != NSRange::new(0, 3)
        || view
            .accessibilitySelectedText()
            .is_none_or(|s| s.to_string() != "sam")
    {
        return Err(format!(
            "Stale duplicate label or lost selection after close: {:?} {:?}",
            view.accessibilityLabel(),
            view.accessibilitySelectedText()
        ));
    }
    editor.close(first);
    eprintln!(
        "PASS duplicate tab labels follow active files and sibling closure without moving the selection"
    );
    let prefix = "👩🏽‍💻\n";
    let selected = "क्ष";
    editor.open_draft("Input.txt".into(), &format!("{prefix}{selected} marker"));
    editor.move_cursor((prefix.len() + selected.len()) as i32);
    editor.select(prefix.len() as i32..(prefix.len() + selected.len()) as i32);
    let _ = editor.ui.editor.take_focus();
    bridge.sync(editor, true);
    if view.accessibilityRole().as_deref() != Some(unsafe { NSAccessibilityTextAreaRole })
        || view
            .accessibilityLabel()
            .is_none_or(|s| s.to_string() != "Input.txt")
        || view
            .accessibilitySelectedText()
            .is_none_or(|s| s.to_string() != selected)
        || view.accessibilitySelectedTextRange()
            != NSRange::new(
                prefix.encode_utf16().count(),
                selected.encode_utf16().count(),
            )
        || view.accessibilityInsertionPointLineNumber() != 1
    {
        return Err(format!(
            "AX text metadata mismatch: {:?} {:?} {:?} {:?} {}",
            view.accessibilityRole(),
            view.accessibilityLabel(),
            view.accessibilitySelectedText(),
            view.accessibilitySelectedTextRange(),
            view.accessibilityInsertionPointLineNumber()
        ));
    }
    bridge.sync(editor, false);
    if view.accessibilityValue().is_some() || view.accessibilitySelectedText().is_some() {
        return Err("Text retained after deactivating accessibility".into());
    }
    editor.show_find(true);
    editor.ui.find.set_value("क्ष🙂");
    editor.ui.find.set_position(0).map_err(|e| e.to_string())?;
    editor
        .ui
        .find
        .set_mark("क्ष🙂".len() as i32)
        .map_err(|e| e.to_string())?;
    let _ = editor.ui.find.take_focus();
    bridge.sync(editor, true);
    if view.accessibilityRole().as_deref() != Some(unsafe { NSAccessibilityTextFieldRole })
        || view.accessibilitySelectedTextRange() != NSRange::new(0, 5)
        || view
            .accessibilitySelectedText()
            .is_none_or(|s| s.to_string() != "क्ष🙂")
    {
        return Err("Find selection was not exposed as UTF-16".into());
    }
    let _ = editor.ui.replace.take_focus();
    bridge.sync(editor, true);
    if view
        .accessibilityLabel()
        .is_none_or(|s| s.to_string() != "Replace")
        || view.accessibilitySelectedTextRange() != NSRange::new(0, 0)
    {
        return Err("Replace retained the previous Find selection".into());
    }
    editor.ui.hide_find();
    editor.command_palette();
    bridge.sync(editor, true);
    let first = view
        .accessibilityLabel()
        .ok_or("No command palette label")?
        .to_string();
    editor.move_palette(1);
    bridge.sync(editor, true);
    let second = view
        .accessibilityLabel()
        .ok_or("No selected command label")?
        .to_string();
    if !first.contains("1 of ") || !second.contains("2 of ") || first == second {
        return Err(format!(
            "Command selection did not follow keyboard navigation: {first:?} {second:?}"
        ));
    }
    editor.close_palette();
    eprintln!("PASS Find, Replace and command palette selection accessibility");
    editor.open_draft("Long.txt".into(), &"नमस्ते 🌎\n".repeat(5000));
    let eof = editor.editor_buffer().len();
    editor.move_cursor(eof);
    bridge.sync(editor, true);
    let length = view.accessibilityNumberOfCharacters();
    if !(1..=32768).contains(&length)
        || view.accessibilitySelectedTextRange() != NSRange::new(length as usize, 0)
    {
        return Err("Invalid accessible text window at EOF".into());
    }
    editor.new_private();
    editor.document().buffer.replace(0..0, "private");
    bridge.sync(editor, true);
    if view.accessibilityValue().is_some()
        || view.accessibilitySelectedText().is_some()
        || view.accessibilityNumberOfCharacters() != 0
    {
        return Err("Accessibility state retained text entering a private tab".into());
    }
    editor.show_find(false);
    editor.ui.find.set_value("private");
    bridge.sync(editor, true);
    if view.accessibilityValue().is_some()
        || view
            .accessibilityLabel()
            .is_none_or(|name| name.to_string() != "Private editor")
    {
        return Err("Private Find exposed its query".into());
    }
    editor.ui.hide_find();
    editor.ui.find.set_value("");
    bridge.sync(editor, false);
    eprintln!(
        "PASS AppKit accessibility role, label, text selection, UTF-16 range, line, bounded excerpt and private clear"
    );
    Ok(())
}

#[cfg(feature = "desktop-qa")]
pub(super) fn qa_label(editor: &Editor, prefix: &str) -> Result<(), String> {
    let view = unsafe { editor.ui.window.raw_handle().cast::<NSWindow>().as_ref() }
        .and_then(|window| window.contentView())
        .ok_or("Missing native view")?;
    let mut bridge = Bridge::default();
    bridge.sync(editor, true);
    let label = view
        .accessibilityLabel()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let stale = view.accessibilityRole().as_deref() == Some(unsafe { NSAccessibilityRowRole })
        && (view.accessibilityValue().is_some() || view.accessibilitySelectedText().is_some());
    bridge.sync(editor, false);
    if stale || !label.starts_with(prefix) {
        return Err(format!(
            "Expected accessible {prefix:?}, got {label:?}, stale text {stale}"
        ));
    }
    Ok(())
}

#[cfg(feature = "desktop-qa")]
pub(super) fn qa_compare(editor: &mut Editor) -> Result<(), String> {
    let view = unsafe { editor.ui.window.raw_handle().cast::<NSWindow>().as_ref() }
        .and_then(|window| window.contentView())
        .ok_or("Missing comparison view")?;
    let comparison = editor.pages[&editor.document().id]
        .comparison
        .as_ref()
        .ok_or("Compare missing")?;
    let mut bridge = Bridge::default();
    let original = comparison.selected.get();
    let _ = comparison.editor(1).take_focus();
    for label in ["Compare left, ", "Compare right, "] {
        editor.cycle_panes(false);
        bridge.sync(editor, true);
        let name = view
            .accessibilityLabel()
            .ok_or("Missing pane label")?
            .to_string();
        let comparison = editor.pages[&editor.document().id]
            .comparison
            .as_ref()
            .unwrap();
        let counter = comparison.qa_ordinal();
        if !name.starts_with(label)
            || counter.is_empty()
            || !name.contains(&counter)
            || view.accessibilityNumberOfCharacters() == 0
        {
            return Err(format!(
                "Compare accessibility focus mismatch {label} / {name}"
            ));
        }
    }
    let _ = editor.pages[&editor.document().id]
        .comparison
        .as_ref()
        .unwrap()
        .editor(original)
        .take_focus();
    bridge.sync(editor, false);
    eprintln!("PASS AppKit followed the focused Compare side and source text");
    Ok(())
}

#[cfg(feature = "desktop-qa")]
pub(super) fn qa_toggle(editor: &Editor) -> Result<(), String> {
    let view = unsafe { editor.ui.window.raw_handle().cast::<NSWindow>().as_ref() }
        .and_then(|window| window.contentView())
        .ok_or("Missing Settings view")?;
    let mut bridge = Bridge::default();
    bridge.sync(editor, true);
    let expected = format!(
        "Auto indentation, {}",
        if editor.auto_indent { "on" } else { "off" }
    );
    if view
        .accessibilityLabel()
        .is_none_or(|name| name.to_string() != expected)
        || view.accessibilityValue().is_some()
    {
        return Err(format!(
            "Expected {expected:?}, got {:?}",
            view.accessibilityLabel()
        ));
    }
    bridge.sync(editor, false);
    eprintln!("PASS Settings accessibility toggle label includes the new state");
    Ok(())
}
