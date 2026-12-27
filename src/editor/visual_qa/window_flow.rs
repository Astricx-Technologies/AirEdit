//! A native resize can draw before control returns to the event loop.
//! Request that first paint in the callback and keep it for comparison
//! with a subsequent full repaint at exactly the same window dimensions.
use super::*;
use fltk::window::Window;

pub(super) const SIZES: [(i32, i32); 3] = [(1340, 820), (790, 425), (1180, 740)];

pub(super) fn resize(window: &Window, capture: Option<&Path>, index: usize) {
    let first = capture.map(|path| path.with_extension(format!("resize-{index}-first.png")));
    resize_to(window, SIZES[index], first);
}

pub(super) fn resize_to(window: &Window, size: (i32, i32), first: Option<std::path::PathBuf>) {
    let mut window = window.clone();
    // Enter from the native event pump, just as the window manager does.
    app::add_timeout3(0.005, move |_| {
        let (width, height) = size;
        let win = native::native(&window).expect("Test window");
        native::check_inactive(win).expect("Test window became active");
        let mut frame = win.frame();
        let dy = f64::from(height - window.h());
        frame.size.width += f64::from(width - window.w());
        frame.size.height += dy;
        frame.origin.y -= dy;
        win.setFrame_display(frame, true);
        if let Some(first) = first.as_ref() {
            native::capture(&window, first).expect("First resize image");
            window.redraw();
        }
    });
}

fn compare_position(editor: &Editor, setup: bool) -> Result<bool, String> {
    let id = editor.document().id;
    let Some(view) = editor
        .pages
        .get(&id)
        .and_then(|page| page.comparison.as_ref())
    else {
        return Ok(false);
    };
    if view.pending || !view.is_current() {
        return Ok(false);
    }
    let left = view.editor(0);
    let mut right = view.editor(1);
    let mut buffer = right.buffer().ok_or("Missing buffer")?;
    let pos = buffer
        .text()
        .match_indices("preview")
        .nth(1)
        .ok_or("Missing change")?
        .0 as i32;
    if setup {
        native::render(&editor.ui.window)?;
        view.selected.set(1);
        right.take_focus().map_err(|e| e.to_string())?;
        right.set_insert_position(pos + 4);
        buffer.select(pos, pos + 4);
        crate::motion::scroll_to(&mut right, 70, 48);
        native::render(&editor.ui.window)?;
    } else {
        let actual = (
            view.selected.get(),
            view.selected_change(),
            right.has_focus(),
            right.insert_position(),
            buffer.selection_position(),
            left.get_absolute_top_line_number(),
            right.get_absolute_top_line_number(),
            left.scroll_col(),
            right.scroll_col(),
        );
        if actual
            != (
                1,
                Some(1),
                true,
                pos + 4,
                Some((pos, pos + 4)),
                70,
                70,
                0,
                48,
            )
        {
            return Err(format!("Lost comparison: {actual:?}"));
        }
    }
    Ok(true)
}

impl Run {
    fn setup_window_view(&self, editor: &mut Editor) -> Result<bool, String> {
        if editor.index_loading {
            return Ok(false);
        }
        match self.state.as_str() {
            "window-panes" => return compare_position(editor, true),
            "window-wide" => return self.wide_window(editor, true),
            "window-editor" => {
                editor.show_find(false);
                editor.ui.find.set_value("shipment");
                editor.refresh_find(true);
                editor.step_match(false);
                editor.ui.editor.take_focus().map_err(|e| e.to_string())?;
            }
            "window-split" => {
                editor.ui.set_split(true);
                editor.open_other(2);
                editor.pane_names();
                editor.ui.editor.set_insert_position(4);
                editor.ui.editor.take_focus().map_err(|e| e.to_string())?;
            }
            "window-json" => {
                editor.ui.set_project_open(true);
                let text = std::fs::read_to_string(self.root.join("tracking.json"))
                    .map_err(|e| e.to_string())?;
                editor.open_draft("tracking.json".into(), &text);
                editor.open_json_tools();
                let pad = editor.pages[&editor.document().id]
                    .json_pad
                    .as_ref()
                    .ok_or("Expected JSON Tools")?;
                pad.pane(1).take_focus().map_err(|e| e.to_string())?;
            }
            "window-settings" => editor.action(Action::Settings),
            _ => return Err("Unknown native window check".into()),
        }
        Ok(true)
    }

    fn check_window_view(&self, editor: &Editor) -> Result<(), String> {
        let valid = match self.state.as_str() {
            "window-panes" => compare_position(editor, false)?,
            "window-wide" => self.wide_window(editor, false)?,
            "window-editor" => {
                editor.ui.find_open()
                    && editor.ui.editor.has_focus()
                    && editor.ui.find.value() == "shipment"
            }
            "window-split" => {
                editor.ui.split() && editor.qa_both_panes_styled() && editor.ui.editor.has_focus()
            }
            "window-json" => {
                let pad = editor.pages[&editor.document().id]
                    .json_pad
                    .as_ref()
                    .ok_or("Missing JSON Tools")?;
                pad.pane(1).has_focus()
                    && pad.qa_layout(editor.ui.workbench_bounds().2)
                    && pad.output.text().contains("Electronics")
            }
            "window-settings" => editor
                .settings_overlay
                .as_ref()
                .is_some_and(|page| app::focus().is_some_and(|w| w.inside(&page.group))),
            _ => false,
        };
        if !valid {
            return Err(format!(
                "Lost {} focus or content at step {}",
                self.state, self.review_step
            ));
        }
        Ok(())
    }

    pub(super) fn check_window_cycle(&mut self, editor: &mut Editor) -> Result<bool, String> {
        native::check_inactive(native::native(&editor.ui.window)?)?;
        let step = self.review_step;
        // The background app can receive its launch Hide after the first tick.
        // Wait for the real Show. Never force a widget visible or take focus here.
        if step <= 1 && !editor.ui.window.visible_r() {
            if self.started.elapsed() >= Duration::from_secs(3) {
                return Err(format!("Client hidden during setup at step {step}"));
            }
            return Ok(false);
        }
        if step == 0 {
            if !self.setup_window_view(editor)? {
                return Ok(false);
            }
        } else {
            let window = &editor.ui.window;
            let win = native::native(window)?;
            let elapsed = self.issued_at.elapsed().as_millis();
            if step == 1 {
                // Compare with a complete baseline, even under load. The split
                // highlighter and the sidebar timer run on separate schedules.
                let waiting = match self.state.as_str() {
                    "window-split" if !editor.qa_both_panes_styled() => Some("split syntax colors"),
                    "window-json" if !editor.ui.qa_project_fully_open() => Some("sidebar width"),
                    _ => None,
                };
                if let Some(reason) = waiting {
                    if elapsed >= 3000 {
                        return Err(format!("Missing {reason} before resize"));
                    }
                    return Ok(false);
                }
                if elapsed < 520 {
                    native::render(window)?;
                    return Ok(false);
                }
                eprintln!("Baseline ready in {elapsed} ms");
            }
            if (2..=4).contains(&step) && elapsed < 155
                || step == 5 && elapsed < 700
                || step == 6 && (win.isMiniaturized() || !window.visible_r())
                || step == 7 && elapsed < 350
            {
                return Ok(false);
            }
            match step {
                1 => native::capture(window, &self.capture.with_extension("before.png"))?,
                2..=4 => {
                    let i = usize::from(step - 2);
                    if (window.w(), window.h()) != SIZES[i] || editor.ui.resized() {
                        return Err(format!("Resize {step} did not fill the window"));
                    }
                    native::capture(
                        window,
                        &self
                            .capture
                            .with_extension(format!("resize-{i}-settled.png")),
                    )?;
                }
                5 => {
                    if !win.isMiniaturized() || window.visible_r() {
                        return Err("AppKit did not minimize the inactive window".into());
                    }
                    eprintln!("PASS observed NSWindow miniaturized");
                }
                6 => native::capture(window, &self.capture)?,
                _ => native::capture(window, &self.capture.with_extension("settled.png"))?,
            }
            if step != 5 && !window.visible_r() {
                return Err(format!("Hidden client at step {step}"));
            }
            // A minimized window is expected to give up keyboard focus.
            if step != 5 {
                self.check_window_view(editor)?;
            }
            match step {
                1..=3 => resize(window, Some(&self.capture), usize::from(step - 1)),
                4 => win.miniaturize(None),
                5 => win.deminiaturize(None),
                6 => editor.ui.window.redraw(),
                _ => {
                    Self::check_repaint(editor, "after restore")?;
                    eprintln!(
                        "PASS native window restored {} focus and content",
                        self.state
                    );
                    return Ok(true);
                }
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}

impl Run {
    // Force real paints, with a new custom palette each time. A single call
    // loop would coalesce the draws and miss the retained SVGs.
    pub(super) fn check_icon_lifetime(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use crate::theme::{Base, Colors, Custom, HexColor};
        let step = self.review_step;
        native::check_inactive(native::native(&editor.ui.window)?)?;
        if step == 0
            && (editor.index_loading || self.started.elapsed() < Duration::from_millis(450))
        {
            return Ok(false);
        }
        if step == 0 {
            native::capture(
                &editor.ui.window,
                &self.capture.with_extension("before.ppm"),
            )?;
            self.issued_at = Instant::now();
        }
        if (step == 1 || step == 66) && self.issued_at.elapsed() < Duration::from_millis(2100) {
            return Ok(false);
        }
        let (size, capacity, painted) = crate::icons::qa_cache_state(editor.ui.colors.get().ink);
        if step > 0 && !painted {
            return Err(format!(
                "Missing icons for the current palette at step {step}"
            ));
        }
        if size > capacity {
            return Err(format!("Icon cache retained {size} of {capacity} slots"));
        }
        if matches!(step, 1 | 17 | 33 | 49 | 65 | 66) {
            eprintln!("Icon cache at step {step} contains {size} images in {capacity} slots");
            native::log_peak_rss(&format!("palette {step}"));
        }
        match step {
            0 => (),
            1..=64 => {
                let i = u32::from(step - 1);
                let dark = self.theme == Theme::Slate;
                let color = |a: u32, b: u32| Some(HexColor(if dark { a + i } else { b - i }));
                editor.custom_theme = Some(Custom {
                    name: format!("Palette {step}"),
                    base: if dark { Base::Dark } else { Base::Light },
                    colors: Colors {
                        background: color(0x101319, 0xfcfcfd),
                        chrome: color(0x161a20, 0xf1f3f6),
                        text: color(0xe8eabb, 0x202a51),
                        muted: color(0xa2adb0, 0x5e6980),
                        accent: color(0x0a84bf, 0x007aff),
                        ..Default::default()
                    },
                });
                editor.set_theme(Theme::Custom);
            }
            65 => {
                editor.custom_theme = None;
                editor.set_theme(self.theme);
                self.issued_at = Instant::now();
            }
            _ => {
                if size == 0
                    || editor.ui.colors.get().theme != self.theme
                    || editor.document().name != "Application.java"
                    || editor.document().dirty()
                {
                    return Err("The document or theme changed during icon redraws".into());
                }
                native::capture(&editor.ui.window, &self.capture)?;
                eprintln!("PASS 64 custom palettes and return to original theme");
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}
