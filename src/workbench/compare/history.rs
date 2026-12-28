//! Scrub on drag and load on release. Only one snapshot and the working
//! buffer are open. The timeline keeps metadata for the remaining versions.
use super::*;
use fltk::enums::Key;
use std::sync::Arc;
pub(super) struct Timeline {
    strip: Frame,
    restored: Cell<Option<[u64; 2]>>,
    success: Frame,
    restore: Button,
    hint: Frame,
    last: Option<(u64, usize, i32, bool, Option<usize>)>,
    current: Rc<Cell<usize>>,
    drag: Rc<Cell<Option<usize>>>,
}
fn point(width: i32, index: usize, count: usize) -> i32 {
    28 + ((width - 56).max(1) as usize * (count - 1 - index) / count.max(1)) as i32
}
fn time(label: &str) -> &str {
    label
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.get(..8))
        .unwrap_or("Saved")
}
impl Page {
    pub(crate) fn mount_history(
        &mut self,
        colors: &Colors,
        list: Arc<Vec<crate::history::Version>>,
        at: usize,
    ) {
        let Some(view) = self.comparison.as_mut() else {
            return;
        };
        if list.is_empty() || at >= list.len() {
            return;
        }
        view.toolbar.history.set(true);
        view.toolbar.close.set_label("Done");
        view.update_shortcuts();
        let theme = colors.clone();
        let name = view.model.data.borrow().source.modified.clone();
        view.toolbar.total.draw(move |f| {
            let p = theme.get();
            let (x, y, w, h) = (f.x(), f.y(), f.w(), f.h());
            d::push_clip(x, y, w, h);
            Control::History.draw(
                (x + 10, y + h / 2),
                crate::icons::Size::Compact,
                p.theme,
                p.muted,
                false,
            );
            text(
                "Local history",
                (x + 26, y, 108, h),
                Font::HelveticaBold,
                14,
                p.ink,
            );
            if w > 160 {
                text(
                    &name,
                    (x + 140, y, w - 140, h),
                    Font::Helvetica,
                    13,
                    p.muted,
                );
            }
            d::pop_clip();
        });
        self.group.begin();
        let mut success = Frame::default();
        success.set_label("Line restored");
        success.super_draw(false);
        let theme = colors.clone();
        success.draw(move |f| {
            let p = theme.get();
            let (x, y) = (f.x(), f.y());
            let green = appearance::legible(addition_color(p), p.paper);
            d::set_draw_color(p.paper);
            d::draw_rectf(x, y, f.w(), f.h());
            Control::Check.draw(
                (x + 18, y + 21),
                crate::icons::Size::Compact,
                p.theme,
                green,
                false,
            );
            text(
                "Line restored",
                (x + 36, y + 8, 146, 26),
                Font::HelveticaBold,
                14,
                green,
            );
            text(
                "Other edits kept",
                (x + 36, y + 34, 152, 25),
                Font::Helvetica,
                13,
                p.muted,
            );
        });
        success.hide();
        let mut strip = Frame::default();
        strip.set_label("Local history · Choose snapshot with Left and Right");
        strip.set_label_type(fltk::enums::LabelType::None);
        strip.set_tooltip("Select a snapshot · Use Left and Right to step through saved versions");
        let mut restore = button(
            "Restore only this line",
            Some(Control::Forward),
            ButtonLook::Outline,
            colors,
        );
        restore.set_tooltip("Use the snapshot line under the caret. Other edits are preserved.");
        let hint = toolbar::live_label(colors, false);
        self.group.end();
        let current = Rc::new(Cell::new(at));
        let drag = Rc::new(Cell::new(None));
        let model = view.model.clone();
        restore.set_callback(move |_| {
            let side = model.side.get();
            let Some(index) = model.cursor.get() else {
                model
                    .sender
                    .send(Message::InputNotice("Choose a changed line."));
                return;
            };
            let data = model.data.borrow();
            let Some(pair) = data.alignment.hunks.get(index) else {
                return;
            };
            let pos = model.editors[side].insert_position();
            let (line, _) = data.source_line(side, pos);
            if !pair[side].contains(&line) || data.source.keyed.is_some() {
                model.sender.send(Message::InputNotice(
                    "Click the changed line you want to restore.",
                ));
                return;
            }
            let mut request = Transfer::block(model.page, 1, index, data.generation);
            request.mark = Some(TransferPart::HistoryLine(line - pair[side].start));
            drop(data);
            let _ = model.editors[side].clone().take_focus();
            model.sender.send(Message::Transfer(request));
        });
        let count = list.len();
        let theme = colors.clone();
        let (shown, preview) = (current.clone(), drag.clone());
        strip.draw(move |f| {
            let p = theme.get();
            let (x, y, w, h) = (f.x(), f.y(), f.w(), f.h());
            d::set_draw_color(p.paper);
            d::draw_rectf(x, y, w, h);
            d::set_draw_color(p.line);
            d::draw_rectf(x, y, w, 1);
            let chosen = preview.get().unwrap_or(shown.get());
            text(
                "Snapshots",
                (x + 15, y + 5, 100, 25),
                Font::HelveticaBold,
                13,
                p.ink,
            );
            text(
                &list[chosen].label,
                (x + 116, y + 5, w - 128, 25),
                Font::Helvetica,
                12,
                p.muted,
            );
            let cy = y + 43;
            d::set_draw_color(if appearance::focused(f) {
                p.accent
            } else {
                p.line
            });
            appearance::fill_rounded(x + 28, cy - 1, w - 56, 3, 1);
            for (i, entry) in list.iter().enumerate() {
                let cx = x + point(w, i, count);
                let hot = i == chosen;
                if hot {
                    appearance::disc(cx, cy, 12, p.focus);
                }
                appearance::disc(
                    cx,
                    cy,
                    if hot { 8 } else { 5 },
                    if hot { p.accent } else { p.muted },
                );
                appearance::disc(cx, cy, if hot { 4 } else { 3 }, p.paper);
                if hot || (w - 56) / count as i32 >= 88 {
                    text(
                        time(&entry.label),
                        ((cx - 30).max(x + 5), cy + 9, 80, 24),
                        Font::Helvetica,
                        12,
                        if hot {
                            appearance::legible(p.accent, p.paper)
                        } else {
                            p.muted
                        },
                    );
                }
            }
            appearance::disc(x + w - 28, cy, 5, p.muted);
            text(
                "Now",
                (x + w - 43, cy + 9, 39, 24),
                Font::Helvetica,
                12,
                p.muted,
            );
        });
        let (picked, hover) = (current.clone(), drag.clone());
        let (sender, id) = (view.model.sender, view.model.page);
        strip.super_handle_first(false);
        strip.handle(move |f, event| match event {
            Event::Focus | Event::Unfocus => {
                f.redraw();
                true
            }
            Event::Push | Event::Drag => {
                if event == Event::Push {
                    let _ = f.take_focus();
                }
                let x = app::event_x() - f.x();
                hover.set((0..count).min_by_key(|&i| (point(f.w(), i, count) - x).abs()));
                f.redraw();
                true
            }
            Event::Released => {
                if let Some(i) = hover.take() {
                    sender.send(Message::HistoryStep(id, i));
                }
                f.redraw();
                true
            }
            Event::KeyDown if matches!(app::event_key(), Key::Left | Key::Right) => {
                let i = if app::event_key() == Key::Left {
                    (picked.get() + 1).min(count - 1)
                } else {
                    picked.get().saturating_sub(1)
                };
                sender.send(Message::HistoryStep(id, i));
                true
            }
            _ => false,
        });
        view.timeline = Some(Timeline {
            success,
            restored: Cell::new(None),
            hint,
            last: None,
            strip,
            restore,
            current,
            drag,
        });
    }
}
impl CompareView {
    pub(crate) fn confirm_restore(&self) {
        if let Some(t) = &self.timeline {
            t.restored
                .set(Some(self.panes.each_ref().map(|p| p.buffer.revision())));
        }
    }
    pub(super) fn refresh_history_hint(&mut self) {
        let side = self.model.side.get();
        let pos = self.model.editors[side].insert_position();
        let ready = self.is_current() && !self.unified();
        let index = self.model.cursor.get();
        let key = (self.generation(), side, pos, ready, index);
        let revisions = self.panes.each_ref().map(|p| p.buffer.revision());
        let Some(t) = self.timeline.as_mut() else {
            return;
        };
        if t.last == Some(key) {
            return;
        }
        t.last = Some(key);
        let data = self.model.data.borrow();
        let mut paired = false;
        let details = (|| {
            if !ready || data.source.keyed.is_some() {
                return None;
            }
            let pair = data.alignment.hunks.get(index?)?;
            let (line, _) = data.source_line(side, pos);
            if !pair[side].contains(&line) {
                return None;
            }
            let row = line - pair[side].start;
            if !pair.iter().all(|h| row < h.len()) {
                return None;
            }
            paired = true;
            let value = |s: usize| {
                let starts = data.offsets(s);
                let i = pair[s].start + row;
                let range = starts.at(i) as usize..starts.at(i + 1) as usize;
                if range.len() > 150 {
                    return None;
                }
                let source = [&data.source.before, &data.source.after][s];
                let raw = source.slice(range);
                Some(raw.trim().trim_end_matches(',').to_owned())
            };
            let old = value(0)?;
            let current = value(1)?;
            let summary = match (current.split_once(':'), old.split_once(':')) {
                (Some((key, before)), Some((k, after))) if key == k => format!(
                    "{}   {} → {}",
                    key.trim_matches('"'),
                    before.trim(),
                    after.trim()
                ),
                _ => format!("{current} → {old}"),
            };
            (summary.chars().count() <= 26 && !summary.chars().any(char::is_control))
                .then_some(summary)
        })();
        if t.restored.get().is_some_and(|stamp| stamp != revisions) || (ready && paired) {
            t.restored.set(None);
        }
        if paired {
            t.restore.activate();
        } else {
            t.restore.deactivate();
        }
        t.hint.set_label(details.as_deref().unwrap_or(if paired {
            "Restore the selected line"
        } else {
            "Select a changed line"
        }));
        t.show_action();
        t.hint.redraw();
    }
    pub(crate) fn qa_restore_line(&mut self, offset: i32) {
        self.model.editors[1].clone().set_insert_position(offset);
        self.model.side.set(1);
        self.timeline.as_mut().unwrap().restore.do_callback();
    }
    pub(crate) fn snapshot_selected(&mut self, at: usize) {
        if let Some(t) = self.timeline.as_mut() {
            t.current.set(at);
            t.drag.set(None);
            t.strip.redraw();
        }
    }
    pub(crate) fn place_history(&mut self, x: i32, y: i32, w: i32, h: i32) -> i32 {
        let Some(t) = self.timeline.as_mut() else {
            return h;
        };
        if h < 260 || w < 430 {
            t.strip.hide();
            t.restore.hide();
            t.hint.hide();
            t.success.hide();
            return h;
        }
        let bottom = y + h - 86;
        t.strip.resize(x, bottom, w - 226, 86);
        t.restore.resize(x + w - 210, bottom + 12, 193, 32);
        t.hint.resize(x + w - 216, bottom + 47, 205, 25);
        t.success.resize(x + w - 210, bottom + 9, 200, 68);
        t.strip.show();
        t.show_action();
        h - 86
    }
}

impl Timeline {
    fn show_action(&mut self) {
        if !self.strip.visible() {
            return;
        }
        if self.restored.get().is_some() {
            self.restore.hide();
            self.hint.hide();
            self.success.show();
        } else {
            self.success.hide();
            self.restore.show();
            self.hint.show();
        }
    }
}
