use super::*;

impl Ui {
    pub(crate) fn qa_inspector_settled(&self, visible: bool) -> bool {
        let panel = &self.inspector;
        panel.background.visible() == visible
            && panel.slide.fraction == if visible { 1. } else { 0. }
    }
    pub(crate) fn qa_inspector_point(&self, action: Action) -> Result<(i32, i32), String> {
        let i = FIELDS
            .iter()
            .position(|&(a, _)| a == action)
            .ok_or("Missing row")?;
        let b = &self.inspector.rows[i];
        Ok((b.x() + b.w() - 22, b.y() + b.h() / 2))
    }
    pub(crate) fn qa_inspector(&self, doc: &Document) -> Result<(), String> {
        let panel = &self.inspector;
        let model = panel.summary.borrow();
        let identity = model.identity.as_ref().ok_or("Missing identity")?;
        let right = self.document_right();
        let pane = self.editor_at(self.split);
        if !self.qa_inspector_settled(true)
            || !identity.matches(doc)
            || (doc.private && (identity.path.is_some() || identity.name != "Private tab"))
            || doc.buffer.len() != model.bytes
            || doc.dirty() != model.dirty
            || panel.settings.as_ref().is_none_or(|s| {
                s.wrap != self.word_wrap[0]
                    || s.format != doc.format
                    || s.read_only != doc.read_only
            })
            || panel.rows[1].active() == doc.read_only
            || pane.x() + pane.w() > right
            || (self.find_open() && self.find_group.x() + self.find_group.w() > right)
            || right + panel.background.w() != self.window.w()
            || panel.buttons().any(|b| {
                !b.visible_r()
                    || b.x() < right
                    || b.x() + b.w() > self.window.w()
                    || b.y() + b.h() > self.window.h() - FOOTER
            })
        {
            return Err(format!(
                "Inspector mismatch at {} for {} ({} bytes, expected {}), panel {}+{}, editor ends {}",
                self.window.w(),
                doc.name,
                model.bytes,
                doc.buffer.len(),
                right,
                panel.background.w(),
                pane.x() + pane.w()
            ));
        }
        Ok(())
    }
}
