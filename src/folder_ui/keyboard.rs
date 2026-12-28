use super::*;

impl Rows {
    fn row_count(&self) -> usize {
        if self.replace {
            self.selected
                .and_then(|i| self.lines.get(i))
                .map_or(0, Vec::len)
        } else {
            self.find_rows.len()
        }
    }

    pub(super) fn focus_row(&mut self, scroll: &mut Scroll, row: usize) -> bool {
        let count = self.row_count();
        if count == 0 {
            return false;
        }
        self.cursor = row.min(count - 1);
        let (padding, height) = if self.replace {
            (ROW_PAD, ROW_H)
        } else {
            (3, 24)
        };
        let top = padding + self.cursor as i32 * height;
        let y = scroll.yposition();
        let bottom = top + height;
        let viewport = (scroll.h() - if scroll.hscrollbar().visible() { 9 } else { 0 }).max(1);
        let next = if top < y || viewport < height {
            top
        } else if bottom > y + viewport {
            bottom - viewport
        } else {
            y
        };
        if next != y {
            scroll.scroll_to(scroll.xposition(), next)
        }
        scroll.redraw();
        true
    }

    pub(super) fn key(&mut self, key: Key, scroll: &mut Scroll, sender: Sender<Message>) -> bool {
        let count = self.row_count();
        if count == 0 {
            return false;
        }
        let i = self.cursor.min(count - 1);
        let step = ((scroll.h() - 9) / if self.replace { ROW_H } else { 24 }).max(1) as usize;
        let target = match key {
            Key::Up => i.saturating_sub(1),
            Key::Down => i + 1,
            Key::Home => 0,
            Key::End => count - 1,
            Key::PageUp => i.saturating_sub(step),
            Key::PageDown => i + step,
            Key::Left if self.replace => {
                sender.send(Message::Folder(Event::FocusFiles));
                return true;
            }
            k if matches!(k, Key::Enter | Key::KPEnter) || k == Key::from_char(' ') => {
                let action = if self.replace {
                    Event::Row(self.selected.unwrap(), i)
                } else {
                    let (file, sample) = self.find_rows[i];
                    if let Some(sample) = sample {
                        Event::Jump(file, sample)
                    } else {
                        Event::ToggleGroup(file)
                    }
                };
                sender.send(Message::Folder(action));
                return true;
            }
            Key::Left | Key::Right if !self.replace => {
                let (file, sample) = self.find_rows[i];
                if let (Some(index), Key::Left) = (sample, key) {
                    i.saturating_sub(index + 1)
                } else if sample.is_none() && (key == Key::Right) == self.closed.contains(&file) {
                    sender.send(Message::Folder(Event::ToggleGroup(file)));
                    return true;
                } else {
                    return false;
                }
            }
            _ => return false,
        };
        self.focus_row(scroll, target)
    }
}

impl View {
    #[cfg(any(target_os = "macos", windows))]
    pub(crate) fn focused_field(&self) -> Option<(&Input, String)> {
        [
            (&self.query, "Find in Files"),
            (&self.replacement, "Replace in Files"),
            (&self.folder_path, "Search folder"),
            (&self.include, "Files to include"),
            (&self.exclude, "Files to exclude"),
        ]
        .into_iter()
        .find(|(input, _)| input.visible_r() && input.has_focus())
        .map(|(input, label)| (input, label.to_owned()))
    }

    #[cfg(any(target_os = "macos", windows))]
    pub(crate) fn focused_result(&self) -> Option<(usize, String)> {
        if !self.group.visible_r() {
            return None;
        }
        let data = self.data.borrow();
        let undo = data.preview.as_ref().is_some_and(|p| p.reversing);
        if self.table.visible_r() && self.table.has_focus() {
            let i = data.selected?;
            let file = data.paths.get(i)?;
            let included = if !*data.included.get(i)? {
                "excluded"
            } else if data.lines.get(i)?.contains(&false) {
                "partly included"
            } else {
                "included"
            };
            let action = self.title.label();
            let count = file.count;
            let item = if count == 1 { "change" } else { "changes" };
            return Some((
                self.table.as_widget_ptr() as usize,
                format!(
                    "{action}, {}, {}, {count} {item}, {included}, {} of {}",
                    file.name,
                    file.directory,
                    i + 1,
                    data.paths.len()
                ),
            ));
        }
        if !self.detail_canvas.visible_r() || !self.detail_canvas.has_focus() {
            return None;
        }
        let row = data.cursor;
        let (index, sample) = if data.replace {
            (data.selected?, Some(row))
        } else {
            *data.find_rows.get(row)?
        };
        let file = data.paths.get(index)?;
        let detail = if let Some(i) = sample {
            let hit = data.preview.as_ref()?.files.get(index)?.samples.get(i)?;
            let excerpt = |s: &str| s.trim().chars().take(180).collect::<String>();
            let mut line = if undo {
                review_heading(hit)
            } else {
                format!("line {}", hit.line)
            };
            if !hit.before.is_empty() {
                line.push_str(&format!(", {}", excerpt(&hit.before)));
            }
            if data.replace {
                let included = if *data.lines.get(index)?.get(i)? {
                    "included"
                } else {
                    "excluded"
                };
                let action = if hit.after.is_empty() {
                    "remove".to_string()
                } else if undo {
                    format!("restore {}", excerpt(&hit.after))
                } else {
                    format!("replace with {}", excerpt(&hit.after))
                };
                line.push_str(&format!(", {action}, {included}"));
            }
            line
        } else {
            let state = if data.closed.contains(&index) {
                "collapsed"
            } else {
                "expanded"
            };
            format!("{}, {state}", super::match_count(file.count))
        };
        let section = if undo {
            "Review Undo"
        } else {
            "Search results"
        };
        Some((
            self.detail_canvas.as_widget_ptr() as usize,
            format!(
                "{section}, {}, {detail}, {} of {}",
                file.name,
                row + 1,
                data.row_count()
            ),
        ))
    }

    pub(crate) fn focus_target(&self) -> fltk::widget::Widget {
        if self.query.visible_r() {
            self.query.as_base_widget()
        } else {
            self.table.as_base_widget()
        }
    }

    pub fn focus_files(&mut self) {
        if self.replace_mode && self.table.rows() > 0 {
            let _ = self.table.take_focus();
        } else if !self.replace_mode {
            self.focus_details();
        }
    }

    pub fn focus_details(&mut self) {
        if self.data.borrow().row_count() > 0 {
            let _ = self.detail_canvas.take_focus();
        }
    }

    pub fn toggle_group(&mut self, file: usize) {
        let mut data = self.data.borrow_mut();
        if data.replace || file >= data.paths.len() {
            return;
        }
        if data.closed.remove(&file) {
            data.revealed_file = Some(file);
            data.reveal
                .play(&self.detail_scroll, |viewport| viewport.redraw());
        } else {
            data.closed.insert(file);
        }
        data.group_matches();
        self.detail_height.set(6 + data.find_rows.len() as i32 * 24);
        data.cursor = data
            .find_rows
            .iter()
            .position(|&row| row == (file, None))
            .unwrap_or(0);
        drop(data);
        self.layout();
        self.detail_scroll.redraw();
    }
}
