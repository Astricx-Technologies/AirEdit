use super::*;

#[derive(Clone)]
pub(super) struct Pager {
    history: bool,
    newer: Button,
    older: Button,
    range: Frame,
}

impl Pager {
    pub(super) fn new(
        id: u64,
        colors: &Colors,
        sender: app::Sender<Message>,
        history: bool,
    ) -> Self {
        let mut newer = button("Newer", Some(Control::Left), ButtonLook::Quiet, colors);
        let mut older = button("Older", Some(Control::Right), ButtonLook::Quiet, colors);
        let mut range = ui::label("");
        range.super_draw(false);
        let palette = colors.clone();
        range.draw(move |label| {
            let p = palette.get();
            d::set_draw_color(appearance::legible(p.muted, p.paper));
            d::set_font(Font::Helvetica, 12);
            d::draw_text2(
                &label.label(),
                label.x(),
                label.y(),
                label.w(),
                label.h(),
                Align::Center | Align::Inside | Align::Clip,
            );
        });
        range.hide();
        if history {
            newer.set_tooltip("Newer commits   ←  in the commit list");
            older.set_tooltip("Older commits   →  in the commit list");
        } else {
            ui::name_icon_button(
                &mut newer,
                "Previous changes page",
                "Previous changes page   Shift+←",
            );
            ui::name_icon_button(
                &mut older,
                "Next changes page",
                "Next changes page   Shift+→",
            );
        }
        for (control, back) in [(&mut newer, false), (&mut older, true)] {
            control.hide();
            control.set_callback(move |_| sender.send(Message::GitEvent(id, Event::Page(back))));
        }
        Self {
            history,
            newer,
            older,
            range,
        }
    }

    pub(super) fn layout(&mut self, x: i32, y: i32, width: i32) {
        let w = if self.history { 77 } else { 26 };
        self.newer.resize(x + 6, y, w, 23);
        self.range.resize(x + 6 + w, y, width - 12 - 2 * w, 23);
        self.older.resize(x + width - 6 - w, y, w, 23);
    }

    pub(super) fn update(&mut self, overview: &git::Overview) {
        let count = overview.commits.len();
        let page = overview.page.as_ref();
        let start = page.map_or(0, |p| p.start);
        let more = page.is_some_and(|p| p.more);
        let (start, more) = overview
            .changes
            .as_ref()
            .map_or((start, more), |page| (page.start, page.more()));
        let paged = start > 0 || more;
        for (control, enabled) in [(&mut self.newer, start > 0), (&mut self.older, more)] {
            if enabled {
                control.activate();
            } else {
                control.deactivate();
            }
            ui::set_visible(control, paged);
        }
        let label = if let Some(page) = &overview.changes {
            let count = page.count();
            if paged {
                format!(
                    "{}–{} of {count}",
                    start + 1,
                    (start + git::CHANGE_LIMIT).min(count)
                )
            } else if !page.filter.is_empty() {
                format!("{count} of {} changes", page.total())
            } else if count == 1 {
                "1 change".into()
            } else {
                format!("{count} changes")
            }
        } else if paged {
            format!("{}–{}", start + 1, start + count)
        } else if count == 1 {
            "1 commit".into()
        } else {
            format!("{count} commits")
        };
        self.range.set_label(&label);
        self.range.show();
    }
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
impl GitView {
    pub(crate) fn qa_history_page(&self, older: bool) -> Result<(i32, i32), String> {
        let model = self.data.borrow();
        let history = &model.overview;
        let expected = if older {
            (0, 160, "1–160")
        } else {
            (160, 17, "161–177")
        };
        let page = history.page.as_ref().ok_or("No history cursor")?;
        let patch_text = if older {
            "Tracking ready"
        } else {
            "Shipment number 17"
        };
        if !model
            .patch
            .lines
            .iter()
            .any(|line| line.new.is_some() && line.text.contains(patch_text))
            || (
                page.start,
                history.commits.len(),
                self.pager.range.label().as_str(),
            ) != expected
            || self.pager.newer.active() == older
            || self.pager.older.active() != older
            || model.commit != Some(0)
            || model.cursor[0] != 0
            || self.title.label() != history.commits[0].subject
            || history.branches.len() < 3
            || history.revision != self.repo.branch
            || !self.has_loaded_content()
        {
            return Err(format!(
                "Unexpected history page at {} with {} rows and {}",
                page.start,
                history.commits.len(),
                self.pager.range.label()
            ));
        }
        let button = if older {
            &self.pager.older
        } else {
            &self.pager.newer
        };
        if !button.visible_r() || button.y() < self.list.y() + self.list.h() {
            return Err("History paging controls hidden or obscuring commits".into());
        }
        Ok((button.x() + button.w() / 2, button.y() + button.h() / 2))
    }
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
impl GitView {
    pub(crate) fn qa_change_page(&self, step: u8) -> Result<[(i32, i32); 2], String> {
        let model = self.data.borrow();
        let page = model
            .overview
            .changes
            .as_ref()
            .ok_or("Missing changes snapshot")?;
        let active = model.active_file().map(|file| file.path.to_string_lossy());
        let (range, path, rows) = match step {
            0 | 2 => ("1–1000 of 1006", Some("Notes.md"), 1000),
            1 => ("1001–1006 of 1006", Some("src/asia/Pricing.java"), 6),
            3..=6 => ("1 of 1006 changes", Some("src/west/Pricing.java"), 1),
            7 | 9 => ("1001–1006 of 1006", Some("src/west/Pricing.java"), 6),
            8 => ("0 of 1006 changes", None, 0),
            _ => unreachable!(),
        };
        let bulk = !matches!(step, 3..=6 | 8);
        if page.total() != 1006
            || self.pager.range.label() != range
            || active.as_deref() != path
            || model.files.len() != rows
            || self.stage_all.active() != bulk
            || self.submit.active() != bulk
            || self.stage.active() != path.is_some()
            || model.active_file().is_some_and(|f| f.staged) != matches!(step, 0 | 2 | 5)
            || (step == 8) != model.patch.lines.is_empty()
            || (step == 4 && !self.list.has_focus())
            || (step == 3 && !self.query.has_focus())
            || self.query.value() != page.filter
            || self.pager.older.visible_r() != bulk
        {
            return Err(format!(
                "Wrong page {step} at {} list {} path {active:?} filter {:?} applied {:?} staged {} submit {} focus {} query focus {}",
                self.pager.range.label(),
                model.files.len(),
                self.query.value(),
                page.filter,
                self.stage_all.active(),
                self.submit.active(),
                self.list.has_focus(),
                self.query.has_focus()
            ));
        }
        let query = (self.query.x() + 15, self.query.y() + 9);
        let action = match step {
            0 => (self.pager.older.x() + 13, self.pager.older.y() + 11),
            8 => (self.query.x() + self.query.w() + 13, self.query.y() + 10),
            _ => (self.stage.x() + 34, self.stage.y() + 12),
        };
        Ok([action, query])
    }
}

#[cfg(all(target_os = "macos", feature = "desktop-qa"))]
impl GitView {
    pub(crate) fn qa_open_history(&self, file: &str) -> Result<(i32, i32), String> {
        if self.history
            || self
                .data
                .borrow()
                .active_file()
                .is_none_or(|f| f.path != std::path::Path::new(file))
        {
            return Err(format!("Wrong starting file, expected {file}"));
        }
        Ok((self.branch.x() + 30, self.branch.y() + 11))
    }

    pub(crate) fn qa_current_path(
        &self,
        file: &str,
        scoped: bool,
        branch: &str,
    ) -> Result<(), String> {
        let model = self.data.borrow();
        let expected = std::path::Path::new(file);
        if !self.history
            || !self.scope.active()
            || self.scope_path.as_deref() != Some(expected)
            || !self.matches_scope(scoped, Some(expected))
            || model.overview.revision != branch
            || model.patch.lines.is_empty()
            || model.overview.commits.len() != if scoped { 1 } else { 2 }
            || (scoped
                && model
                    .file
                    .and_then(|index| model.files.get(index))
                    .is_none_or(|f| f.path != expected))
        {
            return Err(format!(
                "Expected {file} scope {scoped} on {branch}. Found {:?} enabled {} choice {} branch {} commits {}",
                self.scope_path,
                self.scope.active(),
                self.scope.value(),
                model.overview.revision,
                model.overview.commits.len()
            ));
        }
        Ok(())
    }

    pub(crate) fn qa_choose_scope(&mut self, scoped: bool) {
        self.scope.set_value(i32::from(scoped));
        self.scope.do_callback();
    }

    pub(crate) fn qa_return_main(&mut self) -> bool {
        let Some(index) = self
            .data
            .borrow()
            .overview
            .branches
            .iter()
            .position(|name| name == "main")
        else {
            return false;
        };
        self.branch.set_value(index as i32);
        self.branch.do_callback();
        true
    }
}
