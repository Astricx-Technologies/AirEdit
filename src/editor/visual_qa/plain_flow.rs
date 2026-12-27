//! Verify the real backing pixels of fast scrolling against a full FLTK paint.
use super::{Action, Editor, Run, app, native};
use crate::motion::Wheel;
use fltk::prelude::*;

unsafe extern "C" {
    fn airedit_viewport_draws(editor: *mut std::ffi::c_void, plain: bool) -> u32;
}

fn draws(pane: &fltk::text::TextEditor, plain: bool) -> u32 {
    // SAFETY: query the live widget on the application thread.
    unsafe { airedit_viewport_draws(pane.as_widget_ptr().cast(), plain) }
}

impl Run {
    pub(super) fn setup_plain(&self, editor: &mut Editor) {
        editor.set_theme(self.theme);
        // Include every printable ASCII character, operators and blank lines.
        let mut text = String::new();
        for i in 0..6000 {
            let row: String = (32..=126)
                .cycle()
                .skip(i % 95)
                .take(64)
                .map(char::from)
                .collect();
            text.push_str(&row);
            text.push('\n');
            if i % 5 == 0 {
                text.push('\n');
            }
        }
        editor.open_draft("alphabet.txt".into(), &text);
        self.schedule_tick(editor);
    }

    pub(super) fn plain_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.started.elapsed().as_millis() < 250 {
            return Ok(false);
        }
        let step = self.review_step;
        let input = editor.document().buffer.clone();
        let boosted = match step {
            0..=20 => {
                editor.set_editor_size(10 + i32::from(step));
                true
            }
            21 => {
                editor.set_editor_size(15);
                input.select(0..input.len());
                false
            }
            22 => {
                input.unselect();
                editor.action(Action::LineSpacing(6));
                true
            }
            23 => {
                editor.action(Action::ToggleLigatures);
                false
            }
            24 => {
                editor.action(Action::ToggleLigatures);
                editor.apply_font(Some("Menlo".into()));
                false
            }
            25 => {
                editor.apply_font(None);
                true
            }
            26 => {
                editor.action(Action::ToggleWrap);
                false
            }
            27 => {
                editor.action(Action::ToggleWrap);
                input.set_text("one\ttwo\tthree\n".repeat(30000));
                false
            }
            28 => {
                input.set_text("東京 नमस्ते 👩‍🚀 עברית العربية e\u{301}\n".repeat(8000));
                false
            }
            29 | 30 => {
                let width = if step == 29 { 513 } else { 512 };
                input.set_text(("x".repeat(width) + "\n").repeat(800));
                step == 30
            }
            _ => {
                eprintln!("PASS 31 scroll paints matched independent full redraws");
                return Ok(true);
            }
        };
        editor.update();
        app::flush();
        let pane = editor.ui.editor.clone();
        let before = draws(&pane, true);
        let spacing = editor.preferences.spacing.get();
        if !Wheel::default().scroll_points(&pane, 0., 7., false, spacing) {
            return Err(format!("No movement at step {step}"));
        }
        editor.update();
        app::flush();
        let used = draws(&pane, true) != before;
        if used != boosted {
            return Err(format!(
                "Unexpected fast path {used} at step {step}, font {}, {} pt",
                app::get_font(pane.text_font()),
                pane.text_size()
            ));
        }
        let paints = draws(&pane, false);
        let part = native::render(&editor.ui.window)?;
        if paints != draws(&pane, false) {
            return Err(format!("Capture repainted step {step}"));
        }
        let fast = draws(&pane, true);
        editor.ui.window.redraw();
        app::flush();
        if paints == draws(&pane, false) || fast != draws(&pane, true) {
            return Err(format!("No independent reference paint at step {step}"));
        }
        let full = native::render(&editor.ui.window)?;
        compare_pixels(&part, &full, pane.y(), editor.ui.window.h())
            .map_err(|e| format!("Step {step}: {e}"))?;
        eprintln!(
            "PASS {}x text paint step {step}, {} pt, fast {used}",
            part.pixelsHigh() / editor.ui.window.h() as isize,
            pane.text_size()
        );
        self.review_step += 1;
        Ok(false)
    }
}

pub(super) fn compare_pixels(
    a: &objc2_app_kit::NSBitmapImageRep,
    b: &objc2_app_kit::NSBitmapImageRep,
    y: i32,
    height: i32,
) -> Result<(), String> {
    let width = a.pixelsWide() * 4;
    let rows = a.pixelsHigh();
    let scale = rows / height.max(1) as isize;
    if height < 1
        || !(1..=2).contains(&scale)
        || rows != height as isize * scale
        || width < 4
        || y < 0
        || y >= height
    {
        return Err("Unexpected image size".into());
    }
    for image in [a, b] {
        if image.pixelsHigh() != rows
            || image.pixelsWide() * 4 != width
            || image.isPlanar()
            || image.bitsPerPixel() != 32
            || image.bytesPerRow() < width
            || image.bitmapData().is_null()
        {
            return Err("Invalid client bitmap".into());
        }
    }
    fn scan(image: &objc2_app_kit::NSBitmapImageRep, row: isize, width: isize) -> &[u8] {
        // SAFETY: one packed RGBA scanline, contained within the verified
        // backing bitmap. Both image references outlive the comparison.
        unsafe {
            std::slice::from_raw_parts(
                image.bitmapData().offset(row * image.bytesPerRow()),
                width as usize,
            )
        }
    }
    let mut has_ink = false;
    for row in (y as isize * scale)..rows {
        let painted = scan(a, row, width);
        if painted != scan(b, row, width) {
            return Err(format!("Partial paint differs on backing row {row}"));
        }
        // Compare the green channel across a row to exclude empty surfaces.
        if !has_ink {
            has_ink = painted
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[1].abs_diff(painted[1]) > 70);
        }
    }
    if !has_ink {
        return Err("Blank text surface".into());
    }
    Ok(())
}
