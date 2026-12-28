use super::*;
use crate::buffer::Buffer;
#[cfg(any(windows, target_os = "macos"))]
use crate::editor::accessibility::Dialog;
use fltk::{enums::Shortcut, text::TextDisplay, widget::Widget};

#[derive(Clone, Copy, PartialEq)]
pub enum SaveDecision {
    Save,
    Discard,
    Cancel,
}

pub(crate) enum OpenFallback {
    Reveal,
    Encoding,
    Cancel,
    Hex,
}

const DIALOG_MARGIN: i32 = 20;
const DIALOG_ACTIONS: i32 = 54;

impl Ui {
    pub fn prompt(
        &self,
        title: &str,
        field_label: &str,
        initial: &str,
        confirm_label: &str,
    ) -> Option<String> {
        self.text_prompt(title, field_label, initial, confirm_label, false)
    }

    pub(crate) fn insert_cell_line(field: &mut Input) {
        let (a, b) = (field.position(), field.mark());
        let _ = field.replace(a.min(b), a.max(b), "\n");
    }

    pub fn cell_prompt(&self, row: i32, column: i32, initial: &str) -> Option<String> {
        self.text_prompt(
            "Edit Cell",
            &format!("Row {} · Column {}", row + 1, column + 1),
            initial,
            "Apply",
            true,
        )
    }

    fn text_prompt(
        &self,
        title: &str,
        field_label: &str,
        initial: &str,
        confirm_label: &str,
        multiline: bool,
    ) -> Option<String> {
        let p = self.colors.get();
        let action_width = button_width(confirm_label);
        let (width, height) = if multiline { (472, 200) } else { (408, 117) };
        let mut window = self.modal_window(width, height, title);
        let mut name = label(field_label);
        name.resize(17, 10, width - 34, 23);
        name.set_label_color(p.ink);
        let mut border = Frame::new(17, 36, width - 34, height - 88, None);
        let mut input = input();
        if multiline {
            input.set_type(fltk::input::InputType::Multiline);
            input.set_wrap(true);
            input.resize(25, 43, width - 50, height - 102);
            let mut hint = label(&format!(
                "{}  New line     {}  Apply",
                crate::actions::shortcuts::SHIFT_ENTER,
                crate::actions::shortcuts::ENTER
            ));
            hint.set_label_size(12);
            hint.set_label_color(p.muted);
            hint.resize(17, height - 41, width - 200, 28);
        } else {
            input.resize(25, 38, width - 50, 25);
        }
        input.set_tooltip(field_label);
        input.set_value(initial);
        apply_input_theme(&mut input, p);

        input_border(&mut border, &input, &self.colors);
        let mut cancel = appearance::button("Cancel", None, ButtonLook::Quiet, &self.colors);
        cancel.resize(width - 102 - action_width, height - 41, 77, 28);
        let mut confirm =
            appearance::button(confirm_label, None, ButtonLook::Primary, &self.colors);
        confirm.resize(width - 17 - action_width, height - 41, action_width, 28);
        window.end();

        let result = Rc::new(RefCell::new(None));
        let save_result = result.clone();
        let mut dismiss = window.clone();
        let value = input.clone();
        confirm.set_callback(move |_| {
            save_result.replace(Some(value.value()));
            dismiss_modal(&mut dismiss);
        });
        let mut dismiss = window.clone();
        cancel.set_callback(move |_| dismiss_modal(&mut dismiss));
        window.set_callback(dismiss_modal);
        let mut order = [
            input.as_base_widget(),
            cancel.as_base_widget(),
            confirm.as_base_widget(),
        ];
        #[cfg(windows)]
        let prompt_buttons = [cancel.clone(), confirm.clone()];
        let mut field = input.clone();
        window.super_handle_first(false);
        window.handle(move |window, event| {
            appearance::record_input(event);
            if event == Event::KeyDown {
                if cycle_focus(&mut order) {
                    return true;
                }
                match app::event_key() {
                    Key::Escape if app::compose_state() == 0 => {
                        dismiss_modal(window);
                        return true;
                    }
                    Key::Enter | Key::KPEnter if app::compose_state() == 0 => {
                        if multiline && field.has_focus() && app::is_event_shift() {
                            Self::insert_cell_line(&mut field);
                        } else if cancel.has_focus() {
                            cancel.do_callback();
                        } else {
                            confirm.do_callback();
                        }
                        return true;
                    }
                    _ => {}
                }
            }
            false
        });
        input.super_handle_first(false);
        let colors = self.colors.clone();
        input.handle(move |input, event| {
            redraw_on_focus(input, event);
            popup::field(input, event, &colors)
        });
        let mut restore_focus = self.modal_return();
        window.show();
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        crate::editor::visual_qa::native::isolate(&window);
        crate::theme::apply_window(&window, p.theme);
        let _ = input.take_focus();
        let end = initial.len() as i32;
        let _ = input.set_position(end);
        let _ = input.set_mark(if multiline { end } else { 0 });
        wait_for_modal(
            &mut window,
            #[cfg(target_os = "macos")]
            Dialog::new(title, field_label, Some(&input), self.private_tab),
            #[cfg(windows)]
            Dialog::new(title, field_label, Some(&input), self.private_tab)
                .with_buttons(&prompt_buttons),
        );
        app::delete_widget(window);
        restore_focus();
        result.take()
    }
}

impl Ui {
    pub fn update_prompt(&self, version: &str) -> Option<usize> {
        self.notice_dialog(
            "Update available",
            &format!("AirEdit {version} is available. You have version {}.\n\nDownload opens the AirEdit website. Install the update when you’re ready.",env!("CARGO_PKG_VERSION")),
            Control::Reload,
            &[("Later", ButtonLook::Quiet), ("Release Details", ButtonLook::Outline), ("Download", ButtonLook::Primary)],
            0,
        )
    }

    pub fn confirm_unsaved(&self, filename: &str, save_as: bool) -> SaveDecision {
        let save = (
            if save_as { "Save As…" } else { "Save" },
            ButtonLook::Primary,
        );
        let discard = ("Don’t Save", ButtonLook::Destructive);
        let cancel = ("Cancel", ButtonLook::Outline);
        let (buttons, default, destructive) = if cfg!(windows) {
            ([save, discard, cancel], 0, 1)
        } else {
            ([discard, cancel, save], 2, 0)
        };
        match self.notice_dialog(
            "Save changes?",
            &format!("{filename}\n\nYour edits will be lost if you close without saving."),
            Control::Save,
            &buttons,
            default,
        ) {
            Some(i) if i == destructive => SaveDecision::Discard,
            Some(i) if i == default => SaveDecision::Save,
            _ => SaveDecision::Cancel,
        }
    }

    pub fn confirm_change(
        &self,
        title: &str,
        detail: &str,
        action: &str,
        destructive: bool,
    ) -> bool {
        let look = if destructive {
            ButtonLook::Destructive
        } else {
            ButtonLook::Primary
        };
        self.notice_dialog(
            title,
            detail,
            Control::Warning,
            &[("Cancel", ButtonLook::Outline), (action, look)],
            0,
        ) == Some(1)
    }

    pub(crate) fn open_fallback(
        &self,
        path: &std::path::Path,
        error: &std::io::Error,
    ) -> OpenFallback {
        if let Some(info) = error
            .get_ref()
            .and_then(|e| e.downcast_ref::<crate::large::Container>())
        {
            let reveal = if cfg!(windows) {
                "Show in Explorer"
            } else if cfg!(target_os = "macos") {
                "Show in Finder"
            } else {
                "Show in Folder"
            };
            let inspect = if info.source {
                "Open RTF Source…"
            } else {
                "Hex Viewer"
            };
            let explanation = if info.source {
                "Open the markup as text, or locate the document to choose a rich text editor."
            } else {
                "Inspect bytes read-only, or locate this file to choose a suitable viewer."
            };
            return match self.notice_dialog(
                "Choose how to view this file",
                &format!(
                    "{}\n{info}\n\n{explanation}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ),
                Control::Binary,
                &[
                    (inspect, ButtonLook::Quiet),
                    ("Cancel", ButtonLook::Outline),
                    (reveal, ButtonLook::Primary),
                ],
                1,
            ) {
                Some(0) if info.source => OpenFallback::Encoding,
                Some(0) => OpenFallback::Hex,
                Some(2) => OpenFallback::Reveal,
                _ => OpenFallback::Cancel,
            };
        }
        match self.notice_dialog(
            "Couldn’t open as text",
            &format!(
                "{}\n\n{error}\n\nHex Viewer opens the file read-only.",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            Control::Binary,
            &[
                ("Open with Encoding…", ButtonLook::Quiet),
                ("Cancel", ButtonLook::Outline),
                ("Open Hex Viewer", ButtonLook::Primary),
            ],
            1,
        ) {
            Some(0) => OpenFallback::Encoding,
            Some(2) => OpenFallback::Hex,
            _ => OpenFallback::Cancel,
        }
    }

    pub fn show_error(&self, title: &str, detail: &str) {
        self.notice_dialog(
            title,
            detail,
            Control::Warning,
            &[("OK", ButtonLook::Primary)],
            0,
        );
    }

    pub(crate) fn masked_line(&self, number: i32, line: &str) -> bool {
        let title = format!("Configuration · Line {number}");
        match self.notice_dialog(
            &title,
            "Reveal just this source line here, or open the full document?",
            Control::Lock,
            &[
                ("Cancel", ButtonLook::Quiet),
                ("Go to source", ButtonLook::Outline),
                ("Reveal line", ButtonLook::Primary),
            ],
            0,
        ) {
            Some(1) => true,
            Some(2) => {
                self.notice_dialog(
                    &title,
                    line,
                    Control::Lock,
                    &[
                        ("Hide", ButtonLook::Primary),
                        ("Go to source", ButtonLook::Outline),
                    ],
                    0,
                ) == Some(1)
            }
            _ => false,
        }
    }

    fn notice_dialog(
        &self,
        title: &str,
        detail: &str,
        glyph: Control,
        actions: &[(&str, ButtonLook)],
        default: usize,
    ) -> Option<usize> {
        let theme = self.colors.get();
        let (_, _, screen_width, screen_height) = app::screen_work_area(self.window.screen_num());
        let width = (screen_width - 32).clamp(320, 488);
        let text_x = 70;
        let text_width = width - text_x - DIALOG_MARGIN;
        d::set_font(Font::HelveticaBold, 17);
        let title_height = d::wrap_measure(title, text_width, false).1.max(22) + 2;
        let detail_y = DIALOG_MARGIN + title_height + 4;
        let max_height = (screen_height - 215).clamp(65, 300);
        let widths: Vec<_> = actions.iter().map(|(name, _)| button_width(name)).collect();
        let stack =
            widths.iter().sum::<i32>() + (actions.len() as i32 - 1) * 8 > width - 2 * DIALOG_MARGIN;
        let actions_height = DIALOG_ACTIONS
            + if stack {
                (actions.len() as i32 - 1) * 36
            } else {
                0
            };
        let chrome_height = detail_y + 13 + actions_height;
        let mut window = self.modal_window(width, chrome_height + max_height, "AirEdit");

        let mut symbol = Frame::new(DIALOG_MARGIN, DIALOG_MARGIN, 34, 34, None);
        symbol.draw(move |frame| {
            let tint = if glyph == Control::Warning {
                theme.removed
            } else {
                theme.accent
            };
            d::set_draw_color(Color::color_average(theme.paper, tint, 0.88));
            d::draw_rounded_rectf(frame.x(), frame.y(), frame.w(), frame.h(), 8);
            glyph.draw(
                (frame.x() + frame.w() / 2, frame.y() + frame.h() / 2),
                Size::Standard,
                theme.theme,
                tint,
                false,
            );
        });

        #[cfg(any(windows, target_os = "macos"))]
        let accessibility = Dialog::new(
            title,
            detail,
            None,
            self.private_tab && (cfg!(windows) || glyph != Control::Save),
        );
        let mut title = label(title);
        title.resize(text_x, DIALOG_MARGIN, text_width, title_height);
        title.set_label_font(Font::HelveticaBold);
        title.set_label_size(17);
        title.set_label_color(theme.ink);
        title.set_align(Align::Left | Align::Top | Align::Inside | Align::Wrap | Align::Clip);

        // TextDisplay wraps long runs without inserting newlines into a
        // copied filename, repository path or diagnostic.
        let mut body = TextDisplay::new(text_x - 3, detail_y, text_width + 3, max_height, None);
        let buffer = Rc::new(Buffer::new(detail, false));
        body.set_frame(FrameType::FlatBox);
        body.set_color(theme.paper);
        body.set_text_color(Color::color_average(theme.ink, theme.muted, 0.65));
        body.set_selection_color(theme.selection);
        body.set_text_font(Font::Helvetica);
        body.set_text_size(14);
        body.set_scrollbar_size(9);
        Buffer::attach_display(&body, Some(&buffer));
        // FLTK computes AtBounds only on first draw. Measure at the
        // available text width now, before sizing and showing the window.
        body.wrap_mode(WrapMode::AtPixel, body.w() - 6);
        if let Some(pair) = appearance::text_scrollbars(&body) {
            appearance::scrollbars(pair, theme.paper, theme);
        }
        d::set_font(Font::Helvetica, 14);
        let row_height = d::height().max(1);
        let max_height = ((max_height - 2) / row_height).max(1) * row_height + 2;
        let detail_height = if buffer.len() > 4096 {
            max_height
        } else {
            let lines = body.count_lines(0, buffer.len(), true) + 1;
            (lines * row_height + 3).clamp(47, max_height)
        };
        body.set_size(body.w(), detail_height);
        body.wrap_mode(WrapMode::AtBounds, 0);
        let mut ring = Frame::new(body.x() - 3, body.y() - 2, body.w() + 6, body.h() + 4, None);
        let focus_target = body.clone();
        ring.draw(move |outline| {
            if appearance::focused(&focus_target) {
                d::set_draw_color(theme.accent);
                d::draw_rounded_rect(
                    outline.x(),
                    outline.y(),
                    outline.w() - 1,
                    outline.h() - 1,
                    5,
                );
            }
        });
        body.super_handle_first(false);
        let colors = self.colors.clone();
        let content = Rc::downgrade(&buffer);
        body.handle(move |field, event| {
            content
                .upgrade()
                .is_some_and(|text| detail_event(field, event, &colors, text))
        });
        let footer_y = detail_y + detail_height + 13;
        let mut footer = panel(&self.colors, true, true);
        footer.resize(0, footer_y, width, actions_height);
        let choice = Rc::new(Cell::new(None));
        let mut buttons = Vec::with_capacity(actions.len());
        let leading = usize::from(!cfg!(windows) && actions.len() == 3);
        let right_width =
            widths[leading..].iter().sum::<i32>() + (actions.len() - leading - 1) as i32 * 8;
        let mut right_x = width - DIALOG_MARGIN - right_width;
        for (index, (&(label, look), button_width)) in actions.iter().zip(widths).enumerate() {
            let x = if index < leading {
                DIALOG_MARGIN
            } else {
                let x = right_x;
                right_x += button_width + 8;
                x
            };
            let mut button = appearance::button(label, None, look, &self.colors);
            if stack {
                button.resize(
                    DIALOG_MARGIN,
                    footer_y + 12 + index as i32 * 36,
                    width - 2 * DIALOG_MARGIN,
                    30,
                );
            } else {
                button.resize(x, footer_y + 12, button_width, 30);
            }
            let mut dialog = window.clone();
            let answer = choice.clone();
            button.set_callback(move |_| {
                answer.set(Some(index));
                dismiss_modal(&mut dialog);
            });
            buttons.push(button);
        }
        window.end();

        let height = chrome_height + detail_height;
        let (x, y) = self.modal_position(width, height);
        window.resize(x, y, width, height);
        let mut order = vec![body.as_base_widget()];
        order.extend(buttons.iter().map(WidgetExt::as_base_widget));
        #[cfg(windows)]
        let accessibility = accessibility.with_buttons(&buttons);
        let mut initial_focus = buttons[default].clone();
        let mut default_button = initial_focus.clone();
        window.set_callback(dismiss_modal);
        window.super_handle_first(false);
        window.handle(move |window, event| {
            appearance::record_input(event);
            if event == Event::KeyDown {
                if cycle_focus(&mut order) {
                    return true;
                }
                match app::event_key() {
                    Key::Escape if app::compose_state() == 0 => {
                        dismiss_modal(window);
                        return true;
                    }
                    Key::Enter | Key::KPEnter if app::compose_state() == 0 => {
                        buttons
                            .iter_mut()
                            .find(|button| button.has_focus())
                            .unwrap_or(&mut default_button)
                            .do_callback();
                        return true;
                    }
                    _ => {}
                }
            }
            false
        });
        let mut restore_focus = self.modal_return();
        window.show();
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        crate::editor::visual_qa::native::isolate(&window);
        crate::theme::apply_window(&window, theme.theme);
        let _ = initial_focus.take_focus();
        wait_for_modal(
            &mut window,
            #[cfg(any(windows, target_os = "macos"))]
            accessibility,
        );
        Buffer::attach_display(&body, None);
        app::delete_widget(window);
        restore_focus();
        choice.get()
    }

    // FLTK clears focus when a modal closes. Remember the actual input or
    // pane, including a search field. A nested event may retire that widget.
    pub(super) fn modal_return(&self) -> impl FnMut() + 'static {
        let parent = self.window.clone();
        let mut previous = app::focus()
            .filter(|item| visible_in_window(item, &parent))
            .map(|item| item.as_base_widget());
        move || {
            if let Some(mut item) = previous.take()
                && !parent.was_deleted()
                && parent.shown()
                && app::modal().is_none()
                && app::focus().is_none_or(|current| current.inside(&parent))
                && !item.was_deleted()
                && item.active_r()
                && visible_in_window(&item, &parent)
            {
                let _ = item.take_focus();
            }
        }
    }

    fn modal_position(&self, width: i32, height: i32) -> (i32, i32) {
        let (left, top, screen_width, screen_height) =
            app::screen_work_area(self.window.screen_num());
        let x = (self.window.x() + (self.window.w() - width) / 2)
            .clamp(left, left + (screen_width - width).max(0));
        let y = (self.window.y() + (self.window.h() - height) / 2)
            .clamp(top, top + (screen_height - height - 26).max(0));
        (x, y)
    }

    fn modal_window(&self, width: i32, height: i32, title: &str) -> Window {
        let (x, y) = self.modal_position(width, height);
        let mut window = Window::new(x, y, width, height, title);
        WindowExt::make_modal(&mut window, true);
        window.set_color(self.colors.get().paper);
        window
    }
}

fn dismiss_modal(window: &mut Window) {
    window.hide();
    // A callback can run before the native wait begins. Queue one wakeup
    // so the nested loop sees the hidden window even without another click.
    app::awake();
}

fn wait_for_modal(
    window: &mut Window,
    #[cfg(any(windows, target_os = "macos"))] mut accessibility: Dialog<'_>,
) {
    while window.shown() {
        #[cfg(any(windows, target_os = "macos"))]
        accessibility.update(window);
        if !app::wait() {
            break;
        }
    }
    window.hide();
}

fn button_width(label: &str) -> i32 {
    d::set_font(Font::Helvetica, 14);
    (d::width(label).ceil() as i32 + 26).max(76)
}

fn cycle_focus(order: &mut [Widget]) -> bool {
    if app::event_key() != Key::Tab
        || app::compose_state() != 0
        || app::event_state().intersects(Shortcut::Ctrl | Shortcut::Alt | Shortcut::Meta)
    {
        return false;
    }
    let current = order.iter().position(WidgetExt::has_focus).unwrap_or(0);
    let step = if app::is_event_shift() {
        order.len() - 1
    } else {
        1
    };
    appearance::reveal_focus();
    let _ = order[(current + step) % order.len()].take_focus();
    true
}

fn detail_event(body: &mut TextDisplay, event: Event, colors: &Colors, buffer: Rc<Buffer>) -> bool {
    redraw_on_focus(body, event);
    if event == Event::KeyDown && app::is_event_command() && app::event_key() == Key::from_char('a')
    {
        buffer.select(0..buffer.len());
        return true;
    }
    if !popup::is_code_menu(event) {
        return false;
    }
    let _ = body.take_focus();
    let mut field = body.clone();
    let anchor = if popup::is_context(event) {
        popup::at_pointer()
    } else {
        let Some(window) = body.window() else {
            return false;
        };
        popup::Anchor::Pointer(
            window.x_root() + body.x() + 4,
            window.y_root() + body.y() + 4,
        )
    };
    popup::show(
        anchor,
        popup::editing_items(true),
        None,
        colors,
        move |index| {
            if field.was_deleted() {
                return;
            }
            let _ = field.take_focus();
            match index {
                0 => {
                    if let Some(range) = buffer.selection() {
                        app::copy(&buffer.range(range));
                    }
                }
                1 => buffer.select(0..buffer.len()),
                _ => (),
            }
        },
    );
    true
}
