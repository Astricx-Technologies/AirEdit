//! Test hooks for an isolated, inactive Mac test window only.
use super::*;

impl Ui {
    pub(crate) fn filter_input_for_qa(&self) -> String {
        self.project.filter.field.value()
    }

    pub(crate) fn qa_tree_cursor(&self, name: &str) -> Result<(), String> {
        let tree = &self.project;
        let data = tree.entries.borrow();
        let selected = data.current().map(|item| item.label.as_str());
        if tree.table.has_focus() && selected == Some(name) {
            return Ok(());
        }
        Err(format!(
            "Files expected {name}. Cursor {selected:?}, Files focus {}, editor focus {}",
            tree.table.has_focus(),
            self.editor.has_focus()
        ))
    }

    pub(crate) fn qa_set_tree_scroll(&mut self, x: f64, y: Option<f64>) -> Result<(), String> {
        let table = &mut self.project.table;
        for (mut bar, value) in [(table.hscrollbar(), Some(x)), (table.scrollbar(), y)] {
            if let Some(value) = value {
                if value > bar.maximum() {
                    return Err(format!("Offset {value} exceeds range {}", bar.maximum()));
                }
                bar.set_value(value);
                bar.do_callback();
            }
        }
        place_rails(table, &mut self.project.rails);
        self.qa_expect_tree_scroll(x, y, "setup")
    }

    pub(crate) fn qa_expect_tree_scroll(
        &self,
        x: f64,
        y: Option<f64>,
        context: &str,
    ) -> Result<(), String> {
        let [(_, across, _), (_, down, _)] = self.qa_project_rails()?;
        if across == x && y.is_none_or(|n| n == down) {
            return Ok(());
        }
        Err(format!(
            "{context} expected x={x}, y={y:?}. Got {across}, {down}"
        ))
    }

    pub(crate) fn qa_filter_text(&mut self, text: &str) -> Result<(), String> {
        let input = &mut self.project.filter.field;
        if !input.has_focus() || !input.visible() {
            return Err(format!(
                "Filter missing focus before {text}, visible {}",
                input.visible()
            ));
        }
        input.set_value(text);
        input.do_callback();
        Ok(())
    }

    pub(crate) fn qa_waiting_for_index(&self, queued: bool) -> Result<(), String> {
        let p = &self.project;
        let data = p.entries.borrow();
        if !data.items.is_empty()
            || !data.visible.is_empty()
            || data.pending != queued
            || p.filter.after.is_some() != queued
            || p.filter.count.get().is_some()
            || (!queued && !p.filter.field.value().is_empty())
        {
            return Err("Old folder or queued filter action survived a workspace change".into());
        }
        Ok(())
    }

    pub(crate) fn qa_filter_pending(&self) -> bool {
        let project = &self.project;
        project.entries.borrow().pending || project.filter.running
    }

    pub(crate) fn qa_filter_check(
        &self,
        count: usize,
        first: Option<&str>,
    ) -> Result<(i32, i32), String> {
        let p = &self.project;
        let data = p.entries.borrow();
        let f = &p.filter;
        let actual = data.current().map(|item| item.label.as_str());
        if f.count.get() != Some(count)
            || !f.clear.visible()
            || f.empty.visible() != (count == 0)
            || f.field.x() + f.field.w() >= f.clear.x()
            || p.table.y() + p.table.h() != f.bar.y()
            || actual != first
            || !f.field.has_focus()
            || !f.field.tooltip().unwrap_or_default().contains("⇧⌘E")
        {
            return Err(format!(
                "Filter rows {:?}, first {actual:?}, field focus {}, clear {}, empty {}, hint {:?}",
                f.count.get(),
                f.field.has_focus(),
                f.clear.visible(),
                f.empty.visible(),
                f.field.tooltip()
            ));
        }
        Ok((f.clear.x() + 10, f.clear.y() + 10))
    }

    pub(crate) fn qa_filter_scroll(&mut self, save: bool) -> Result<(), String> {
        let p = &mut self.project;
        if p.filter.count.get().is_some()
            || !p.filter.field.value().is_empty()
            || p.filter.clear.visible()
            || !p.filter.field.has_focus()
            || !p.entries.borrow().expandable()
        {
            return Err("Lost original folder state, filter focus or clear visibility".into());
        }
        for (mut bar, target) in [(p.table.scrollbar(), 322.), (p.table.hscrollbar(), 35.)] {
            if save {
                bar.set_value(target);
                bar.do_callback();
            }
            if !bar.visible() || bar.value() != target {
                return Err(format!(
                    "Expected offset {target}, got {} / {}",
                    bar.value(),
                    bar.maximum()
                ));
            }
        }
        Ok(())
    }
}
