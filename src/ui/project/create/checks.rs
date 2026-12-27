use super::*;

impl Ui {
    pub(crate) fn qa_name_closed(&self) -> bool {
        let n = &self.project.name;
        n.target.is_none()
            && !n.field.visible()
            && !n.accept.visible()
            && !n.cancel.visible()
            && !n.bar.visible()
    }
    pub(crate) fn qa_name_retained(&self, text: &str) -> Result<(), String> {
        let panel = &self.project.name;
        if !(panel.field.has_focus()
            && panel.field.visible_r()
            && panel.field.value() == text
            && panel.field.w() >= 86
            && panel.field.x() + panel.field.w() <= panel.accept.x()
            && panel.cancel.x() + panel.cancel.w() <= self.editor.x())
        {
            return Err("Resize moved focus or clipped the name field".into());
        }
        Ok(())
    }
    pub(crate) fn qa_name_busy(&self) -> bool {
        self.project.name.field.readonly()
    }
    pub(crate) fn qa_name_input(
        &mut self,
        parent: &Path,
        kind: Kind,
        text: &str,
    ) -> Result<(i32, i32), String> {
        self.qa_check_sidebar()?;
        let panel = &mut self.project.name;
        let field = &mut panel.field;
        if panel.target.as_ref() != Some(&(parent.to_owned(), kind))
            || !field.visible_r()
            || !field.has_focus()
            || !panel.accept.visible()
            || !panel.cancel.visible()
            || field.x() + field.w() > panel.accept.x()
            || field.w() < 86
            || panel.cancel.x() + panel.cancel.w() > self.editor.x()
            || panel.bar.y() + panel.bar.h() != self.project.table.y()
        {
            return Err(format!(
                "Inline field expected {parent:?} {kind:?}, got {:?}, focus {}, visible {}, width {}",
                panel.target,
                field.has_focus(),
                field.visible_r(),
                field.w()
            ));
        }
        field.set_value(text);
        field.do_callback();
        Ok((panel.accept.x() + 10, panel.accept.y() + 10))
    }

    pub(crate) fn qa_name_error(&self, name: &str, error: &str) -> Result<(), String> {
        let panel = &self.project.name;
        if !panel.field.has_focus()
            || panel.field.value() != name
            || panel.error.get() != Some(error)
        {
            return Err(format!(
                "Expected retained name {name} with {error}, got {:?} {:?}",
                panel.field.value(),
                panel.error.get()
            ));
        }
        Ok(())
    }

    pub(crate) fn qa_created_folder(&self, folder: &Path) -> Result<(), String> {
        let p = &self.project;
        let data = p.entries.borrow();
        if !p.table.has_focus()
            || p.name.field.visible()
            || !data.current().is_some_and(|i| i.path == folder && i.folder)
        {
            return Err(format!(
                "Missing folder focus {:?} at {:?}, expected {folder:?}",
                p.table.has_focus(),
                data.current().map(|i| &i.path)
            ));
        }
        Ok(())
    }
}
