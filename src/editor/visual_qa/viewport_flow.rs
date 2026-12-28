//! Large text rendering probes. Fixtures live only in the test process.
use super::*;
use std::fmt::Write as _;

const ROWS: usize = 64_000;

fn source() -> String {
    let mut text = String::with_capacity(24 << 20);
    for i in 0..ROWS {
        writeln!(
            text,
            r#"    // Shipping zone {i} · 東京
    @Override
    public Receipt receive{i}(Parcel item) {{
        String city = "Delhi";
        int weight = item.weight() + 15;
        if (weight > 1000) {{
            return new Receipt("Express", city);
        }}
        return new Receipt("Standard", city);
    }}
"#
        )
        .unwrap();
    }
    text
}

impl Run {
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(super) fn word_pick(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.started.elapsed() < Duration::from_millis(300) {
            return Ok(false);
        }
        let buffer = &editor.document().buffer;
        let text = buffer.range(0..buffer.len().min(342));
        let at = text.find("shipmentId").unwrap() as i32;
        let (x, y) = editor.ui.editor.position_to_xy(at + 3);
        let point = (x + 1, y + 7);
        let large = self.state == "word-pick-large";
        match self.review_step {
            0 => {
                native::click(&editor.ui.window, point)?;
                native::click_count(&editor.ui.window, point, 2)?;
            }
            1 => {
                if editor.selection() != Some(at..at + 10) {
                    return Err(format!("Double click produced {:?}", editor.selection()));
                }
                let mut styles = vec![crate::syntax::NORMAL; text.len()];
                buffer.mark_word(&mut styles);
                if styles
                    .iter()
                    .filter(|&&s| s == crate::syntax::MATCH)
                    .count()
                    != 20
                    || (large && !editor.rendered_styles.is_empty())
                    || (!large
                        && editor
                            .rendered_styles
                            .iter()
                            .filter(|&&s| s == crate::syntax::MATCH)
                            .count()
                            != 20)
                {
                    return Err("Expected two other whole-word matches".into());
                }
                app::flush();
                capture_client(&mut editor.ui.window, &self.capture)?;
                native::click(&editor.ui.window, (x + 130, y + 7))?;
            }
            _ => {
                let mut styles = vec![crate::syntax::NORMAL; text.len()];
                buffer.mark_word(&mut styles);
                if styles.contains(&crate::syntax::MATCH)
                    || editor.rendered_styles.contains(&crate::syntax::MATCH)
                {
                    return Err("Word highlights survived a new click".into());
                }
                eprintln!("PASS native double click, two matches and dismissal");
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }

    // Check rendered advances. The toolkit also returns the requested name
    // when the desktop substitutes an unrelated proportional fallback.
    pub(super) fn check_code_font(&self, editor: &mut Editor) -> Result<(), String> {
        let sans = if cfg!(target_os = "linux") {
            "DejaVu Sans"
        } else {
            "Arial"
        };
        for (name, ligatures) in [
            (None, false),
            (Some(sans), false),
            (None, true),
            (None, false),
        ] {
            editor.preferences.ligatures.set(ligatures);
            editor.apply_font(name.map(String::from));
            app::flush();
            fltk::draw::set_font(EDITOR_FONT, 15);
            let thin = fltk::draw::width("iiiiiiii");
            let wide = fltk::draw::width("WWWWWWWW");
            let face = name.unwrap_or(crate::fonts::bundled_name(ligatures));
            eprintln!("Glyph widths for {face}: {thin} {wide}");
            if name.is_some() {
                for ligatures in [false, true] {
                    let (sample, _) = crate::fonts::choices(ligatures);
                    fltk::draw::set_font(sample, 15);
                    let narrow = fltk::draw::width("iiiiiiii");
                    let broad = fltk::draw::width("WWWWWWWW");
                    eprintln!("Picker sample {ligatures} widths: {narrow} {broad}");
                    if narrow <= 0. || (narrow - broad).abs() >= 0.1 {
                        return Err("Default preview is not monospaced".into());
                    }
                }
            }
            if thin <= 0. || wide <= 0. || ((thin - wide).abs() < 0.1) != name.is_none() {
                return Err(format!("Unexpected glyph widths for {face}: {thin} {wide}"));
            }
        }
        Ok(())
    }

    pub(super) fn open_code(&self, editor: &mut Editor) -> Result<(), String> {
        let mut code = source();
        eprintln!("Fixture {} bytes", code.len());
        if code.len() < 15 << 20 || !editor.open_draft("Shipping.java".into(), &code) {
            return Err("Expected a large editable source".into());
        }
        if self.state != "code-window" {
            let id = editor.document().id;
            let first = code.find("+ 15;").unwrap();
            code.replace_range(first..first + 5, "+ 25;");
            let next = code.find("Standard").unwrap();
            code.replace_range(next..next + 8, "Priority");
            if !editor.open_draft("Express.java".into(), &code) {
                return Err("Could not open second code sample".into());
            }
            editor.compare_document(id);
        }
        Ok(())
    }

    pub(super) fn viewport_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.issued_at.elapsed() < Duration::from_millis(360) {
            return Ok(false);
        }
        if self.state != "code-window" {
            let id = editor.document().id;
            let Some(view) = editor
                .pages
                .get_mut(&id)
                .and_then(|p| p.comparison.as_mut())
            else {
                return Ok(false);
            };
            if view.pending || !view.is_current() {
                return Ok(false);
            }
            if !view.editor(0).has_buffer()
                || !view.editor(1).has_buffer()
                || !view.qa_styles_current()
            {
                return Err("Missing or outdated code panes".into());
            }
            if self.state == "code-unified" {
                view.qa_show_unified();
                if !view.unified() {
                    return Err("Failed to enter Unified".into());
                }
            }
            let y = view.editor(0).y();
            Self::check_repaint_from(editor, "large code comparison", y)?;
        } else {
            if editor.styles.len() != 0 || !editor.rendered_styles.is_empty() {
                return Err("Full-document styles allocated".into());
            }
            let mut times = vec![];
            for n in 0..45 {
                let start = Instant::now();
                editor.ui.editor.scroll(330_001 + n, 0);
                app::flush();
                if n >= 5 {
                    times.push(start.elapsed().as_secs_f64() * 1000.);
                }
            }
            times.sort_by(f64::total_cmp);
            eprintln!(
                "40 large code scrolls to flush median {:.3} ms p95 {:.3} ms max {:.3} ms",
                times[20], times[37], times[39]
            );
            editor.ui.editor.scroll(330_001, 0);
            app::flush();
            Self::check_repaint(editor, "scrolled large Java")?;
            let buffer = editor.document().buffer.clone();
            let start = buffer.start_of_line(330_002) + 4;
            let at = start..start + 6;
            if buffer.range(at.clone()) != "public" {
                return Err("Wrong large test line".into());
            }
            buffer.select(at.clone());
            Self::check_repaint(editor, "selected keyword")?;
            if buffer.selection() != Some(at.clone()) {
                return Err("Lost code selection".into());
            }
            buffer.unselect();
            buffer.replace(at.clone(), "/* 東京");
            Self::check_repaint(editor, "open block comment")?;
            if buffer.undo(false).is_none()
                || buffer.range(at) != "public"
                || !buffer.attached_to(&editor.ui.editor)
            {
                return Err("Undo or binding lost during large code draw".into());
            }
            Self::check_repaint(editor, "restored code")?;
            eprintln!("PASS selection, Unicode edit and Undo at line 330003");
        }
        app::flush();
        capture_client(&mut editor.ui.window, &self.capture)?;
        Ok(true)
    }
}
