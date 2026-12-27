//! Traverse visible work areas separately from Tab, which belongs to editing.
use super::*;
use fltk::widget::Widget;

/// Only ignore the deliberately hidden outer window in the isolated
/// AppKit harness. Every child and enclosing group must still be visible.
pub(crate) fn in_focus_order(widget: &impl WidgetExt) -> bool {
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    if super::visual_qa::native::background() {
        if !widget.visible() {
            return false;
        }
        let Some(window) = widget.window() else {
            return false;
        };
        let mut parent = widget.parent();
        while let Some(group) = parent {
            if group.as_widget_ptr() == window.as_widget_ptr() {
                return window.shown();
            }
            if !group.visible() {
                return false;
            }
            parent = group.parent();
        }
        return false;
    }
    widget.visible_r()
}

impl Editor {
    pub(super) fn focus_content(&mut self) {
        if let Some(grid) = self.grids.get_mut(&self.documents[self.active].id) {
            grid.focus();
        } else if let Some(page) = self.pages.get_mut(&self.documents[self.active].id) {
            if let Some(view) = &mut page.hex {
                view.focus();
            } else if let Some(git) = &mut page.git {
                git.focus_list();
            } else if let Some(json) = &page.json_pad {
                let _ = json.pane(json.selected()).take_focus();
            } else if let Some(view) = &page.comparison {
                if view.unified() {
                    let _ = view.unified_target().take_focus();
                } else {
                    let _ = view.editor(view.selected.get()).take_focus();
                }
            } else {
                let _ = page.group.take_focus();
            }
        } else {
            let _ = self.ui.editor.take_focus();
        }
    }

    pub(super) fn cycle_panes(&mut self, reverse: bool) {
        // Read the current layout each time. Widgets can be swapped by a split
        // activation or destroyed by a closing page between two key presses.
        let focus = app::focus();
        let mut panes = Vec::with_capacity(5);
        let mut add = |target: Widget, within: bool| {
            if in_focus_order(&target) && target.active_r() {
                panes.push((within || target.has_focus(), target));
            }
        };
        if let Some(tree) = self.ui.project_target() {
            add(tree, false);
        }
        if let Some(page) = self.pages.get(&self.document().id) {
            if let Some(view) = &page.comparison {
                // Tab stays available for editing. Follow the visible rule
                // fields in toolbar order and skip any hidden by the mode.
                for field in view.rule_targets() {
                    add(field, false);
                }
                if view.unified() {
                    add(view.unified_target(), false);
                } else {
                    for side in 0..2 {
                        add(view.editor(side).as_base_widget(), false);
                    }
                }
            } else if let Some(json) = &page.json_pad {
                for side in 0..2 {
                    add(json.pane(side).as_base_widget(), false);
                }
            } else if let Some(hex) = &page.hex {
                for target in hex.targets() {
                    add(target, false);
                }
            } else if let Some(grid) = self.grids.get(&self.document().id) {
                add(grid.target(), false);
            } else if let Some(git) = &page.git {
                for pane in git.targets() {
                    add(pane, false);
                }
            } else {
                add(
                    page.group.as_base_widget(),
                    focus.as_ref().is_some_and(|w| w.inside(&page.group)),
                );
            }
        } else {
            add(self.ui.editor_at(false).as_base_widget(), false);
            if self.ui.split() {
                add(self.ui.editor_at(true).as_base_widget(), false);
            }
            if let Some((target, within)) = self.ui.inspector_target() {
                add(target, within);
            }
        }
        if self.ui.find_open() {
            add(self.ui.find.as_base_widget(), self.ui.replace.has_focus());
        }
        if let Some(view) = &self.folder_state.view {
            add(
                view.focus_target(),
                focus.as_ref().is_some_and(|w| w.inside(&view.group)),
            );
        }
        crate::appearance::reveal_focus();
        let n = panes.len();
        let Some(active) = panes.iter().position(|(active, _)| *active) else {
            return self.focus_content();
        };
        for step in 1..n {
            let offset = if reverse { n - step } else { step };
            if panes[(active + offset) % n].1.take_focus().is_ok() {
                break;
            }
        }
    }
}
