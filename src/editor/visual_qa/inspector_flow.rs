//! Exercise live commands using disposable documents and the normal input loop.
use super::*;
use fltk::prelude::*;
use objc2_app_kit::NSEventModifierFlags as Flags;

const REPORT: &str = r#"from dataclasses import dataclass
from datetime import date
from decimal import Decimal


@dataclass(frozen=True)
class Order:
    reference: str
    received: date
    amount: Decimal
    paid: bool = False


def outstanding(orders: list[Order], until: date) -> Decimal:
    """Total for open orders received through the cutoff."""
    due = (
        order.amount
        for order in orders
        if not order.paid and order.received <= until
    )
    return sum(due, start=Decimal("0.00"))


def summary(orders: list[Order], until: date) -> str:
    amount = outstanding(orders, until)
    return f"Outstanding on {until:%d %b}  {amount:,.2f}"
"#;

impl Run {
    pub(super) fn open_inspector(&mut self, editor: &mut Editor) -> io::Result<()> {
        if !native::background() {
            return Err(io::Error::other("Use an isolated background process"));
        }
        editor.set_theme(self.theme);
        let folder = tempfile::tempdir()?;
        let workspace = folder.path().canonicalize()?.join("Orders");
        let path = workspace.join("reports/summary.py");
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, REPORT)?;
        if self.state == "inspector-workspace" {
            for (file, text) in [
                ("reports/daily.py", "from summary import outstanding\n"),
                ("reports/monthly.py", "from summary import summary\n"),
                ("reports/__init__.py", ""),
                ("queries/overdue.sql", "SELECT amount FROM orders;\n"),
                ("tests/test_summary.py", "from reports import summary\n"),
                ("README.md", "# Order summaries\n"),
                ("pyproject.toml", "[project]\nname = 'orders'\n"),
                ("run.py", "from reports import daily\n"),
            ] {
                let file = workspace.join(file);
                std::fs::create_dir_all(file.parent().unwrap())?;
                std::fs::write(file, text)?;
            }
            editor.ui.window.set_size(1440, 842);
            editor.layout_window();
            editor.root = Some(workspace);
            editor.ui.set_project_open(true);
            editor.start_index();
            if !editor.preferences.minimap.get() {
                editor.action(Action::ToggleMinimap);
            }
        }
        let doc = Document::loaded(editor.next_id(), crate::files::load(&path, None)?);
        editor.documents.push(doc);
        editor.activate(editor.documents.len() - 1);
        editor.move_cursor(REPORT.find("order.amount").unwrap() as i32);
        self.scratch = Some(folder);
        if self.state == "inspector-narrow" {
            editor.ui.window.set_size(790, 425);
            editor.layout_window();
        }
        self.schedule_tick(editor);
        Ok(())
    }

    pub(super) fn check_inspector(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if editor.ui.check_strip()? {
            return Ok(false);
        }
        let key =
            |text: &str, code| native::review_key(&editor.ui.window, text, code, Flags::empty());
        let expect = |name: &str| {
            let label = editor.ui.focused_inspector().map(|p| p.1);
            if label.as_ref().is_some_and(|s| s.contains(name)) {
                Ok(())
            } else {
                Err(format!(
                    "Expected inspector focus on {name}, got {label:?} at step {}",
                    self.review_step
                ))
            }
        };
        match self.review_step {
            0 => {
                editor.focus_content();
                native::review_key(&editor.ui.window, "i", 0, Flags::Shift | Flags::Command)?;
            }
            1 => {
                if !editor.ui.inspector_open() {
                    return Err("File Inspector shortcut did not open".into());
                }
                if !editor.ui.qa_inspector_settled(true)
                    || editor.syntax_timer
                    || editor.syntax_again
                    || editor.syntax_worker
                    || editor.syntax_base.is_none()
                    || editor.index_loading
                {
                    return Ok(false);
                }
                editor.ui.qa_inspector(editor.document())?;
                if self.state == "inspector-workspace" {
                    editor
                        .ui
                        .qa_project_row(editor.document().path.as_deref().unwrap())?;
                }
                eprintln!(
                    "PASS File Inspector opens with Shift Command I and reserves the editor edge"
                );
                native::capture(&editor.ui.window, &self.capture)?;
                if self.state == "inspector-workspace" {
                    native::click(&editor.ui.window, editor.ui.qa_map_point(14)?)?;
                    self.review_step = 20;
                    return Ok(false);
                }
                editor.action(Action::NextPane);
            }
            2 => {
                expect("Language")?;
                key("", 125)?;
            }
            3 => {
                expect("Encoding")?;
                key("\t", 48)?;
            }
            4 => {
                expect("Line endings")?;
                key("\r", 36)?;
            }
            5 => {
                if !editor.ui.palette_input.visible_r() {
                    return Err("Endings selector did not open".into());
                }
                editor.close_palette();
                let p = editor.ui.qa_inspector_point(Action::ToggleReadOnly)?;
                native::click(&editor.ui.window, p)?;
            }
            6 => {
                if !editor.ui.editor.has_focus() {
                    return Err("Pointer toggle kept focus".into());
                }
                if !editor.document().read_only {
                    return Err("Inspector click missed read-only".into());
                }
                editor.ui.qa_inspector(editor.document())?;
                editor.action(Action::ToggleReadOnly);
                editor.action(Action::ToggleWrap);
                editor.ui.qa_inspector(editor.document())?;
                editor.action(Action::ToggleWrap);
                editor.ui.editor.insert("# ");
                editor.update();
            }
            7 => {
                if !editor.document().dirty() {
                    return Err("Missing edit".into());
                }
                editor.ui.qa_inspector(editor.document())?;
                eprintln!(
                    "PASS pane focus, Down, Tab, Return, picker, read-only hit, wrap and live size"
                );
                editor.action(Action::Private);
            }
            8 => {
                if !editor.document().private {
                    return Err("Missing private document".into());
                }
                editor.ui.qa_inspector(editor.document())?;
                let index = editor
                    .documents
                    .iter()
                    .position(|doc| doc.name == "summary.py")
                    .ok_or("Missing report tab")?;
                editor.activate(index);
                editor.ui.qa_inspector(editor.document())?;
                editor.action(Action::ToggleSplit);
            }
            9 => {
                if !editor.ui.split() {
                    return Err("Expected split document".into());
                }
                editor.ui.qa_inspector(editor.document())?;
                editor.ui.qa_split_drag(45)?;
                editor.focus_pane(true);
            }
            10 => {
                editor.ui.qa_inspector(editor.document())?;
                editor.focus_pane(false);
                editor.ui.qa_inspector(editor.document())?;
                editor.action(Action::ToggleSplit);
                editor.action(Action::Find);
            }
            11 => {
                if !editor.ui.find_open() {
                    return Err("Find did not open".into());
                }
                editor.ui.qa_inspector(editor.document())?;
                editor.action(Action::HideFind);
                editor.focus_content();
                editor.action(Action::NextPane);
            }
            12 => {
                expect("Language")?;
                key("\u{1b}", 53)?;
            }
            13 => {
                if editor.ui.inspector_open() {
                    return Err("Escape left inspector open".into());
                }
                if !editor.ui.qa_inspector_settled(false) {
                    return Ok(false);
                }
                if !editor.ui.editor.has_focus() {
                    return Err("Inspector did not return focus".into());
                }
                eprintln!(
                    "PASS private details, split focus and divider, Find bounds, Escape and focus restoration"
                );
                return Ok(true);
            }
            20 => {
                if editor
                    .document()
                    .buffer
                    .line_and_column(editor.cursor_position())
                    .0
                    != 14
                {
                    return Err("Minimap hit did not reach line 14".into());
                }
                let before = editor.cursor_position();
                let id = editor.document().id;
                let version = editor.document().buffer.revision();
                editor.handle(Message::JumpLine(id, version.wrapping_add(1), 1));
                editor.handle(Message::JumpLine(id.wrapping_add(1), version, 2));
                if editor.cursor_position() != before {
                    return Err("A stale minimap event moved the caret".into());
                }
                if !self.time_insertions(editor)? {
                    return Ok(false);
                }
                editor.ui.qa_inspector(editor.document())?;
                eprintln!("PASS syntax minimap, row 14 hit and stale navigation");
            }
            21 => {
                if editor.syntax_worker || editor.syntax_timer || editor.syntax_again {
                    return Ok(false);
                }
                editor.ui.qa_map_refresh(editor.document())?;
                editor.ui.window.set_size(790, 425);
                editor.layout_window();
                if editor.ui.inspector_target().is_some() || !editor.ui.project_open() {
                    return Err("Inspector displaced Files on a small window".into());
                }
                editor.ui.window.set_size(1440, 838);
                editor.layout_window();
                editor.ui.qa_inspector(editor.document())?;
                eprintln!("PASS updated map and inspector after typing and a narrow round trip");
                editor.action(Action::NextPane);
                self.review_step = 2;
                return Ok(false);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }
}
