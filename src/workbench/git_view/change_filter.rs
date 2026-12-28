//! Search the status list locally. Keep staged and unstaged versions
//! distinct, and prevent bulk writes which would include hidden paths.
use super::*;
use fltk::enums::{CallbackTrigger, Event as Input, Key};
use fltk::input::Input as FieldInput;

pub(super) struct Field {
    icon: Frame,
    clear: Button,
}

impl Field {
    pub(super) fn new(
        query: &mut FieldInput,
        colors: &Colors,
        sender: app::Sender<Message>,
        id: u64,
    ) -> Self {
        ui::input_hint(query, "Filter changed files", false, colors);
        query.set_text_size(13);
        query.set_maximum_size(512);
        query.set_tooltip(&format!(
            "Filter by file or folder name. {ENTER} to browse, {ESC} to clear."
        ));
        let mut icon = Frame::new(0, 0, 0, 0, None);
        let palette = colors.clone();
        icon.draw(move |frame| {
            let p = palette.get();
            Control::Search.draw(
                (frame.x() + 9, frame.y() + 9),
                crate::icons::Size::Small,
                p.theme,
                p.muted,
                false,
            );
        });
        let mut clear = button("", Some(Control::Close), ButtonLook::Quiet, colors);
        ui::name_icon_button(
            &mut clear,
            "Clear changed file filter",
            "Clear filter   Esc",
        );
        clear.hide();
        let mut input = query.clone();
        clear.set_callback(move |button| {
            input.set_value("");
            let _ = input.take_focus();
            button.hide();
            sender.send(Message::GitEvent(id, Event::Filter));
        });
        let mut reset = clear.clone();
        let epoch = Rc::new(std::cell::Cell::new(0u64));
        query.set_trigger(CallbackTrigger::Changed);
        query.set_callback(move |field| {
            ui::set_visible(&mut reset, !field.value().is_empty());
            sender.send(Message::GitEvent(id, Event::EditingFilter));
            let generation = epoch.get().wrapping_add(1);
            epoch.set(generation);
            let epoch = epoch.clone();
            app::add_timeout3(0.14, move |_| {
                if epoch.get() == generation {
                    sender.send(Message::GitEvent(id, Event::Filter));
                }
            });
        });
        let palette = colors.clone();
        let mut reset = clear.clone();
        query.handle(move |input, event| {
            ui::redraw_on_focus(input, event);
            if event == Input::KeyDown {
                match app::event_key() {
                    Key::Escape if !input.value().is_empty() => {
                        input.set_value("");
                        reset.hide();
                        sender.send(Message::GitEvent(id, Event::Filter));
                        return true;
                    }
                    Key::Escape | Key::Down | Key::Enter | Key::KPEnter => {
                        sender.send(Message::GitEvent(id, Event::BrowseMatches));
                        return true;
                    }
                    _ => {}
                }
            }
            ui::popup::field(input, event, &palette)
        });
        Self { icon, clear }
    }

    pub(super) fn layout(
        &mut self,
        border: &mut Frame,
        query: &mut FieldInput,
        (x, y, w): (i32, i32, i32),
    ) {
        border.resize(x, y, w, 24);
        self.icon.resize(x + 4, y + 3, 18, 18);
        self.clear.resize(x + w - 23, y + 2, 20, 20);
        query.resize(x + 24, y + 2, w - 50, 20);
    }
}

pub(super) fn scope_hint(page: &git::ChangePage, visible: usize) -> &'static str {
    if page.count() == 0 && !page.filter.is_empty() {
        "Clear the filter to see all changes."
    } else if page.count() < page.total() {
        "Clear the filter before acting on hidden files."
    } else if page.total() > visible {
        "Stage All and Commit include other pages."
    } else {
        ""
    }
}

impl GitView {
    pub(super) fn sync_filter(&mut self) {
        let mut model = self.data.borrow_mut();
        let pending = model
            .overview
            .changes
            .as_ref()
            .is_some_and(|page| page.filter != self.query.value());
        if pending != model.filtering {
            model.filtering = pending;
            model.pressed = None;
            model.hover = None;
            self.refresh_buttons(&model);
            self.patch.redraw();
        }
    }

    pub(super) fn apply_filter(&mut self, event: Event) -> Option<git::Request> {
        if matches!(event, Event::EditingFilter) {
            self.browse_matches = false;
            return None;
        }
        self.browse_matches |= matches!(event, Event::BrowseMatches);
        if self.busy {
            self.pending_filter = true;
        } else if self.data.borrow().filtering {
            let model = self.data.borrow();
            let page = model.overview.changes.as_ref()?;
            // A no-match result has no patch to take the previous path
            // from. Remember the last displayed file across empty lists.
            return Some(page.search(self.query.value(), self.last_change.clone()));
        } else if std::mem::take(&mut self.browse_matches) && self.query.has_focus() {
            self.focus_list();
        }
        None
    }
}
