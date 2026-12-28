//! Same file and trailing directories, with only the environment changing.
//! Work at the minimum window width, with the navigator open.
use super::*;
use crate::actions::{CompareCommand, shortcuts};
use fltk::enums::{Key, Shortcut};

const COPY: &str = "Compare · Copy to Right";
const SHRINK: &str = "Shrink Active Pane";

fn filter(editor: &mut Editor, query: &str) {
    editor.ui.palette_input.set_value(query);
    editor.refresh_palette(true);
}

impl Run {
    pub(super) fn setup_compact_panes(&mut self, editor: &mut Editor) -> io::Result<()> {
        editor.ui.window.set_size(790, 540);
        editor.ui.bind_buffer(None);
        editor.documents.clear();
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("dispatch");
        for (environment, price) in [("production", 215), ("staging", 245)] {
            let folder = root
                .join(format!("shipment-{environment}-api"))
                .join("config");
            std::fs::create_dir_all(&folder)?;
            let path = folder.join("DeliverySettings.json");
            let body = format!(
                r#"{{
  "orders": [
    {{
      "orderId": 1004,
      "price": {price},
      "unit": "kg",
      "route": "Hamburg",
      "status": "Ready"
    }},
    {{
      "orderId": 1005,
      "price": 318,
      "unit": "kg",
      "route": "Valencia",
      "status": "Pending"
    }}
  ]
}}
"#
            );
            std::fs::write(&path, body)?;
            let doc = Document::loaded(editor.next_id(), crate::files::load(&path, None)?);
            editor.documents.push(doc);
        }
        self.scratch = Some(tmp);
        editor.root = Some(root);
        editor.active = 0;
        editor.bind_active();
        editor.set_theme(self.theme);
        editor.start_index();
        editor.ui.set_project_open(true);
        self.schedule_tick(editor);
        Ok(())
    }

    pub(super) fn check_compact_panes(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.index_loading || editor.ui.workbench_bounds().2 > 600 {
            return Ok(false);
        }
        let compare = self.state == "compare-compact";
        if self.review_step == 0 {
            if compare {
                editor.activate(1);
                editor.compare_document(editor.documents[0].id);
            } else {
                editor.toggle_split();
            }
            self.review_step = 1;
            return Ok(false);
        }
        if compare && self.review_step >= 10 {
            return self.check_compare_keys(editor);
        }
        let id = editor.document().id;
        if compare {
            let Some(view) = editor
                .pages
                .get_mut(&id)
                .and_then(|p| p.comparison.as_mut())
            else {
                return Ok(false);
            };
            if view.pending || !view.is_current() {
                return Ok(false);
            }
            if !self.switched_commit {
                self.switched_commit = true;
                view.qa_by_key(false);
                return Ok(false);
            }
            if view.source().keyed.is_none() {
                return Ok(false);
            }
            if view.selected_change() != Some(0) || view.edit(1).ok_or("No price edit")?.1 != "215"
            {
                return Err("Compact Compare has the wrong price or transfer target".into());
            }
            view.qa_compact_fields()?;
        } else if !editor.qa_both_panes_styled() {
            return Ok(false);
        }
        native::render(&editor.ui.window)?;
        let pane = |right: bool| {
            if compare {
                editor.pages[&id]
                    .comparison
                    .as_ref()
                    .unwrap()
                    .editor(usize::from(right))
            } else {
                editor.ui.editor_at(right).clone()
            }
        };
        match self.review_step {
            1 => {
                pane(false).take_focus().map_err(|e| e.to_string())?;
            }
            2..=4 => {
                let right = self.review_step == 3;
                let active = if compare {
                    editor.pages[&id]
                        .comparison
                        .as_ref()
                        .unwrap()
                        .selected
                        .get()
                        == 1
                } else {
                    editor.ui.active_on_right()
                };
                if active != right || !pane(right).has_focus() {
                    return Err(format!(
                        "{} focus failed at step {}",
                        self.state, self.review_step
                    ));
                }
                if !compare {
                    editor.qa_split_brackets()?;
                    Self::check_repaint_from(editor, "split bracket focus", pane(false).y() - 32)?;
                }
                if self.review_step == 4 {
                    native::resize_gesture(&editor.ui.window, &pane(false), compare, 225)?;
                    self.review_step += 1;
                    return Ok(false);
                }
                editor.action(if right {
                    Action::PreviousPane
                } else {
                    Action::NextPane
                });
            }
            5..=9 => {
                let left = pane(false);
                let right = pane(true);
                let delta = left.w() - right.w();
                let gap = right.x() - left.x() - left.w();
                if !left.has_focus()
                    || gap != if compare { 56 } else { 7 }
                    || left.w().min(right.w()) < 200
                {
                    return Err(format!(
                        "Resize step {} left {}, right {}, gap {}, focus {}",
                        self.review_step,
                        left.w(),
                        right.w(),
                        gap,
                        left.has_focus()
                    ));
                }
                let settled = self.issued_at.elapsed() >= Duration::from_millis(260);
                match self.review_step {
                    5 => {
                        if right.w() > 201 {
                            return Err(format!("Drag missed limit {}", right.w()));
                        }
                        native::resize_gesture(&editor.ui.window, &left, compare, 0)?;
                        editor.action(Action::Remap);
                        filter(editor, SHRINK);
                        editor.pick_palette(0);
                        filter(editor, "Cmd+B");
                        editor.sender.send(Message::PalettePick(0));
                    }
                    6 | 7 if !settled => return Ok(false),
                    6 => {
                        if delta.abs() > 2 {
                            return Err(format!("Double-click did not balance panes: {delta}"));
                        }
                        native::check_menu_key("View/Panes", SHRINK, "⌘B")?;
                        editor.action(Action::Commands);
                        filter(editor, SHRINK);
                        let profile = editor.ui.profile.get();
                        if !editor.ui.qa_key_hint("⌘B")
                            || shortcuts::resolve(profile, Key::from_char('b'), Shortcut::Meta, "")
                                != Some(Action::NarrowPane)
                        {
                            return Err("Resize shortcut and command hint disagree".into());
                        }
                        editor.pick_palette(0);
                    }
                    7 => {
                        if !(-99..=-92).contains(&delta) {
                            return Err(format!("Narrow command failed {delta}"));
                        }
                        shortcuts::bind(Action::NarrowPane, None).map_err(str::to_owned)?;
                        editor.ui.notice("");
                        eprintln!("PASS remapped pane command, menu and palette");
                        crate::motion::reduce_motion(true);
                        editor.action(Action::WidenPane);
                        editor.action(Action::WidenPane);
                    }
                    8 => {
                        if !(92..=99).contains(&delta) {
                            return Err(format!("Widen with reduced motion failed {delta}"));
                        }
                        editor.action(Action::BalancePanes);
                    }
                    _ => {
                        if delta.abs() > 2 {
                            return Err(format!("Balance command failed {delta}"));
                        }
                        native::capture(&editor.ui.window, &self.capture)?;
                        eprintln!(
                            "PASS compact panes, next and previous keyboard actions and focus return"
                        );
                        eprintln!(
                            "PASS grip drag, minimum width, double-click, keyboard sizing and reduced motion"
                        );
                        if !compare {
                            return Ok(true);
                        }
                        editor.action(Action::Remap);
                        filter(editor, COPY);
                        editor.pick_palette(0);
                        filter(editor, "Cmd+B");
                        editor.sender.send(Message::PalettePick(0));
                    }
                }
                self.issued_at = Instant::now();
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }

    fn check_compare_keys(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let id = editor.document().id;
        let view = editor
            .pages
            .get_mut(&id)
            .and_then(|page| page.comparison.as_mut())
            .ok_or("Missing comparison")?;
        if view.pending || !view.is_current() {
            return Ok(false);
        }
        let [left, right] = view.source().ids;
        let [a, b] = [left, right].map(|source| {
            editor
                .documents
                .iter()
                .find(|d| d.id == source)
                .unwrap()
                .buffer
                .text()
        });
        // Every document must match its own original on disk after undo.
        let original = |id| {
            let doc = editor.documents.iter().find(|d| d.id == id).unwrap();
            std::fs::read_to_string(doc.path.as_ref().unwrap()).unwrap()
        };
        let expected = match self.review_step {
            12 => (original(left), original(left)),
            15 => (original(right), original(right)),
            _ => (original(left), original(right)),
        };
        if (a, b) != expected {
            if matches!(self.review_step, 12 | 15)
                && self.issued_at.elapsed() < Duration::from_secs(2)
            {
                return Ok(false);
            }
            return Err(format!(
                "Unexpected price edit at step {}",
                self.review_step
            ));
        }
        let key = |k, s| CompareCommand::resolve(k, s);
        let target = Some(CompareCommand::CopyRight);
        match self.review_step {
            10 => {
                view.qa_toolbar_keys()?;
                if view.offers(CompareCommand::IgnoreWhitespace) {
                    return Err("Whitespace commands leaked into keyed comparisons".into());
                }
                native::check_menu_key("Compare", "Copy to Right", "⌘B")?;
                editor.action(Action::Commands);
                filter(editor, COPY);
                if !editor.ui.qa_key_hint("⌘B")
                    || key(Key::F8, Shortcut::Shift).is_some()
                    || key(Key::from_char('b'), Shortcut::Meta) != target
                {
                    return Err("Remapped copy shortcut and command hint disagree".into());
                }
                editor.close_palette();
                editor.action(Action::Find);
                editor.ui.find.take_focus().map_err(|e| e.to_string())?;
                if editor
                    .pages
                    .get_mut(&id)
                    .unwrap()
                    .comparison
                    .as_mut()
                    .unwrap()
                    .command(CompareCommand::CopyRight)
                    || !editor.ui.find.has_focus()
                {
                    return Err("Copy shortcut escaped Find".into());
                }
                if native::background() {
                    super::compare_focus::menu("Compare", "Copy to Right")?;
                }
                editor.action(Action::HideFind);
            }
            11 => {
                view.qa_copy_binding("⌘B")?;
                if native::background() {
                    super::compare_focus::menu("Compare", "Copy to Right")?;
                    eprintln!("PASS remapped menu action invoked inside inactive window");
                } else {
                    native::key(&editor.ui.window, "b", 11, true)?;
                }
                self.issued_at = Instant::now();
            }
            12 | 15 => {
                let dest = if self.review_step == 12 { right } else { left };
                if !editor.comparison_action_for(Action::Undo, Some(dest)) {
                    return Err("Undo missed the destination pane".into());
                }
            }
            13 => {
                editor.action(Action::Remap);
                filter(editor, COPY);
                editor.pick_palette(0);
                editor.sender.send(Message::PalettePick(0));
            }
            14 => {
                native::check_menu_key("Compare", "Copy to Right", "⇧F8")?;
                if key(Key::F8, Shortcut::Shift) != target
                    || key(Key::from_char('b'), Shortcut::Meta).is_some()
                {
                    return Err("Default copy key not restored".into());
                }
                view.qa_copy_binding("⇧F8")?;
                editor.action(Action::Commands);
                filter(editor, "Compare · Copy to Left");
                if !editor.ui.qa_key_hint("⇧F7") {
                    return Err("Copy to Left lost its shortcut".into());
                }
                editor.pick_palette(0);
                self.issued_at = Instant::now();
            }
            16 => {
                // Verify that an already open page receives changes to the
                // actual button tooltip, including a previously unbound action.
                let binding = shortcuts::options()
                    .into_iter()
                    .find(|(_, hint, owner)| *hint == "⌘B" && owner.is_none())
                    .ok_or("Reset did not release the shortcut")?
                    .0;
                for key in [Some(binding), None] {
                    shortcuts::bind(Action::Compare(CompareCommand::Swap), key)
                        .map_err(str::to_owned)?;
                    editor.update_shortcuts();
                    editor.pages[&id]
                        .comparison
                        .as_ref()
                        .unwrap()
                        .qa_toolbar_keys()?;
                }
                eprintln!("PASS Compare remap, field focus, copy, undo and reset");
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }
}
