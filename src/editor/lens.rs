//! A non-modal local preview bound to the exact pasted range and revision.
use super::*;
use crate::{
    multicursor::Origin,
    paste::{self, Kind},
    tools::{self, Output, Tool},
    workbench::{
        delimited,
        lens::{Card, Event},
    },
};
use std::ops::Range;

pub(super) struct Lens {
    id: u64,
    revision: u64,
    origin: Origin,
    span: Range<i32>,
    token: u64,
    modes: Vec<(&'static str, Kind)>,
    index: usize,
    card: Option<Card>,
    result: Option<String>,
}

impl Lens {
    pub(super) fn for_document(&self, id: u64) -> bool {
        self.id == id
    }
}

fn detect(text: &str, manual: bool) -> Vec<(&'static str, Kind)> {
    let t = text.trim();
    if t.is_empty() {
        return vec![];
    }
    let mut sample = text.len().min(4096);
    while !text.is_char_boundary(sample) {
        sample -= 1;
    }
    let part = &text[..sample];
    if t.starts_with(['{', '[']) && t.ends_with(['}', ']']) {
        return vec![
            ("JSON · 2 spaces", Kind::Builtin(Tool::JsonFormat)),
            ("JSON · 4 spaces", Kind::Builtin(Tool::JsonFormat)),
        ];
    }
    if t.starts_with('<') && t.ends_with('>') {
        return vec![("XML", Kind::Builtin(Tool::XmlFormat))];
    }
    if let Some(first) = part.split_ascii_whitespace().next()
        && [
            "select", "with", "insert", "delete", "update", "alter", "create", "drop", "explain",
        ]
        .iter()
        .any(|word| first.eq_ignore_ascii_case(word))
        && t.contains(char::is_whitespace)
    {
        return vec![("SQL", Kind::Builtin(Tool::SqlFormat))];
    }
    // Keep leading tabs (indentation) and ignore a partial last row at
    // the sample boundary. Explicit Data Lens remains permissive.
    let rows = if sample < text.len() {
        part.rsplit_once('\n').map_or("", |(rows, _)| rows)
    } else {
        part
    };
    if part.contains('\t')
        && part.contains('\n')
        && (manual || delimited::looks_like_table(rows, b'\t'))
    {
        return vec![
            ("TSV → JSON rows", Kind::JsonRows),
            ("TSV → CSV", Kind::Csv),
            ("TSV → Markdown", Kind::Markdown),
            ("TSV → JSON records", Kind::Json),
        ];
    }
    if !part.contains('\t')
        && part
            .lines()
            .take(2)
            .filter(|line| line.contains(','))
            .count()
            == 2
        && (manual || delimited::looks_like_table(rows, b','))
    {
        return vec![("CSV → JSON", Kind::CsvRecords)];
    }
    if t.len() <= 64 && (manual || t.len() >= 10) && tools::timestamp_zone(t, false).is_ok() {
        return vec![("Local time", Kind::Local), ("UTC", Kind::Utc)];
    }
    if part.lines().take(40).any(|l| {
        l.contains("ERROR") || l.contains("Exception:") || l.trim_start().starts_with("at ")
    }) {
        return vec![
            ("Error groups", Kind::Groups),
            ("Stack traces", Kind::Errors),
        ];
    }
    if !manual {
        return vec![];
    }
    if t.starts_with("https://") || t.starts_with("http://") || t.contains('%') {
        return vec![
            ("Decode URL", Kind::Builtin(Tool::UrlDecode)),
            ("Encode URL", Kind::Builtin(Tool::UrlEncode)),
        ];
    }
    let mut options = vec![
        ("Uppercase", Kind::Builtin(Tool::Uppercase)),
        ("Lowercase", Kind::Builtin(Tool::Lowercase)),
        ("Decode Base64", Kind::Builtin(Tool::Base64Decode)),
        ("Encode Base64", Kind::Builtin(Tool::Base64Encode)),
    ];
    if t.contains('\n') {
        options.insert(0, ("Unique lines", Kind::Builtin(Tool::UniqueLines)));
        options.push(("Sort lines", Kind::Builtin(Tool::SortLines)));
        options.push(("Trim line ends", Kind::Builtin(Tool::TrimLines)));
    }
    options
}

fn suggestion_title(kind: Kind) -> &'static str {
    match kind {
        Kind::Builtin(Tool::JsonFormat) => "JSON detected",
        Kind::Builtin(Tool::XmlFormat) => "XML detected",
        Kind::Builtin(Tool::SqlFormat) => "SQL detected",
        Kind::JsonRows | Kind::Csv | Kind::Markdown | Kind::Json => "TSV detected",
        Kind::CsvRecords => "CSV detected",
        Kind::Local | Kind::Utc => "Timestamp detected",
        Kind::Groups | Kind::Errors => "Log detected",
        _ => "Data detected",
    }
}

fn render(input: &str, mode: (&str, Kind)) -> Result<(String, String), String> {
    let text = if mode.0 == "JSON · 4 spaces" {
        tools::formatted_range(input, &tools::json_output(input, 4, false)?)?
    } else {
        match paste::transform(mode.1, input, "")? {
            Output::Replace(text) => text,
            Output::Notice(message) => return Err(message.into()),
            _ => return Err("No preview available.".into()),
        }
    };
    if text.contains('\0') || text.len() > tools::MAX_BYTES {
        return Err("Preview is binary or exceeds 2 MiB.".into());
    }
    let language = if mode.0.contains("JSON") {
        "JSON"
    } else if matches!(mode.1, Kind::Groups | Kind::Errors) {
        "Log"
    } else {
        mode.0
    };
    let styles = if text.len() <= 256 * 1024 {
        String::from_utf8(syntax::highlight(&text, language)).unwrap_or_default()
    } else {
        String::new()
    };
    Ok((text, styles))
}

impl Editor {
    fn lens_origin(&self) -> Origin {
        Origin::new(&self.ui.editor, self.ui.active_on_right())
    }
    fn current_lens(&self, token: u64) -> bool {
        self.lens.as_ref().is_some_and(|item| {
            item.token == token
                && item.id == self.document().id
                && item.origin == self.lens_origin()
                && item.revision == self.document().buffer.revision()
                && self.settings_overlay.is_none()
                && !self.ui.palette_visible()
                && !self.ui.find_open()
        })
    }
    pub(super) fn layout_lens(&mut self) {
        let Some(l) = &self.lens else {
            return;
        };
        if !self.current_lens(l.token) {
            self.close_lens();
            return;
        }
        if let Some(card) = self.lens.as_mut().and_then(|i| i.card.as_mut()) {
            card.place(&self.ui.editor, self.ui.lens_bounds);
        }
    }
    fn remove_card(&mut self) {
        self.ui.lens_surface.take();
        if let Some(card) = self.lens.as_mut().and_then(|l| l.card.take()) {
            card.close(&mut self.ui.window);
        }
    }
    fn reserve_preview(&mut self, open: bool) {
        if self.ui.lens_space != open {
            self.ui.lens_space = open;
            self.ui.layout();
            if !self.ui.split() && !self.pages.contains_key(&self.document().id) {
                self.sync_word_wrap();
            }
            self.ui.window.redraw();
        }
    }
    fn close_lens(&mut self) {
        self.reserve_preview(false);
        self.remove_card();
        self.lens = None;
    }
    pub(super) fn suggest_paste(&mut self, origin: Origin, start: i32) {
        if self.disable_paste_hints
            || origin != self.lens_origin()
            || self.document().private
            || self.recorder.active
            || self.ui.editor.w() < Card::MIN_HINT_WIDTH
        {
            return;
        }
        let end = self.cursor_position();
        if start < 0 || start >= end || end > self.document().buffer.len() {
            return;
        }
        self.begin_lens(start..end, false);
    }
    pub(super) fn inspect_selection(&mut self) {
        let doc = self.document();
        let span = self.selection().unwrap_or_else(|| {
            let cursor = self.cursor_position();
            let row = doc.buffer.line_range(cursor);
            if row.len() <= 8192 {
                let line = doc.buffer.range(row.clone());
                let idx = (cursor - row.start).clamp(0, line.len() as i32) as usize;
                let start = line[..idx]
                    .rfind(char::is_whitespace)
                    .map_or(0, |i| i + line[i..].chars().next().unwrap().len_utf8());
                let end = line[idx..]
                    .find(char::is_whitespace)
                    .map_or(line.len(), |n| idx + n);
                let token = &line[start..end];
                if token.starts_with("http")
                    || (token.len() >= 10
                        && token.len() <= 64
                        && tools::timestamp_zone(token, false).is_ok())
                {
                    return row.start + start as i32..row.start + end as i32;
                }
            }
            0..doc.buffer.len()
        });
        self.begin_lens(span, true);
    }
    fn begin_lens(&mut self, span: Range<i32>, manual: bool) {
        self.close_lens();
        if self.lens_busy
            || self.pages.contains_key(&self.document().id)
            || self.document().large.is_some()
            || self.document().read_only
            || span.is_empty()
            || span.len() > tools::MAX_BYTES
            || self.multi_state.count() > 1
        {
            if manual {
                self.ui
                    .notice("Select one editable range up to 2 MiB for Data Lens.");
            }
            return;
        }
        let modes = detect(&self.document().buffer.range(span.clone()), manual);
        if modes.is_empty() {
            return;
        }
        self.lens_serial = self.lens_serial.wrapping_add(1);
        let token = self.lens_serial;
        let title = suggestion_title(modes[0].1);
        self.lens = Some(Lens {
            id: self.document().id,
            revision: self.document().buffer.revision(),
            origin: self.lens_origin(),
            span,
            token,
            modes,
            index: 0,
            card: None,
            result: None,
        });
        if manual {
            self.lens_request(token, Event::Preview);
        } else {
            self.show_card(title, Event::Preview, None);
        }
    }
    fn show_card(&mut self, title: &str, event: Event, content: Option<(&str, &str)>) {
        self.remove_card();
        self.reserve_preview(content.is_some());
        let Some(l) = self.lens.as_mut() else {
            return;
        };
        let token = l.token;
        let opt = if content.is_some() && l.modes.len() > 1 {
            l.modes[l.index].0
        } else {
            ""
        };
        let mut card = Card::create(
            &self.ui.window,
            &self.ui.colors,
            self.sender,
            token,
            (title, opt),
            event,
            content,
        );
        card.place(&self.ui.editor, self.ui.lens_bounds);
        self.ui
            .lens_surface
            .replace(Some((token, card.group.clone())));
        l.card = Some(card);
        if content.is_none() {
            let sender = self.sender;
            app::add_timeout3(if event == Event::Undo { 4. } else { 7. }, move |_| {
                sender.send(Message::Lens(token, Event::Expire))
            });
        }
    }
    pub(super) fn lens_request(&mut self, token: u64, event: Event) {
        if event == Event::Dismiss
            && self.lens_busy
            && self
                .ui
                .lens_surface
                .borrow()
                .as_ref()
                .is_some_and(|(id, _)| *id == token)
        {
            self.close_lens();
            self.focus_content();
            return;
        }
        if !self.current_lens(token) {
            return;
        }
        let l = self.lens.as_ref().unwrap();
        match event {
            Event::Dismiss | Event::Expire => {
                self.close_lens();
                if event == Event::Dismiss {
                    self.focus_content();
                }
            }
            Event::Undo => {
                if l.card.as_ref().is_some_and(|c| c.receipt) {
                    self.close_lens();
                    self.focus_content();
                    self.action(Action::Undo);
                }
            }
            Event::Apply => {
                if self.lens_busy {
                    return;
                }
                let span = l.span.clone();
                if self.document().read_only || self.review_replacement(span.clone()) {
                    self.close_lens();
                    return;
                }
                let Some(text) = self.lens.as_mut().unwrap().result.take() else {
                    return;
                };
                if self.document().buffer.len() as usize - span.len() + text.len()
                    > crate::files::MAX_EDIT_BYTES as usize
                {
                    self.ui.notice("Result exceeds the editable file size.");
                    self.close_lens();
                    return;
                }
                if self.document().buffer.matches_range(span.clone(), &text) {
                    self.close_lens();
                    self.focus_content();
                    self.ui.notice("Already formatted.");
                    return;
                }
                self.remove_card();
                self.unselect();
                let end = span.start + text.len() as i32;
                let bytes = std::ffi::CString::new(text).expect("validated preview");
                self.document().buffer.apply_review(
                    &[(span.start as usize..span.end as usize, bytes)],
                    end as usize,
                );
                self.move_cursor(end);
                self.focus_content();
                self.schedule_checkpoint();
                let rev = self.document().buffer.revision();
                self.lens_serial = self.lens_serial.wrapping_add(1);
                let l = self.lens.as_mut().unwrap();
                l.token = self.lens_serial;
                l.revision = rev;
                let json = l.modes[l.index].0.starts_with("JSON");
                self.show_card(
                    if json {
                        "JSON formatted"
                    } else {
                        "Changes applied"
                    },
                    Event::Undo,
                    None,
                );
            }
            Event::Preview | Event::Next => {
                if self.lens_busy {
                    return;
                }
                let input = self.document().buffer.range(l.span.clone());
                self.lens_serial = self.lens_serial.wrapping_add(1);
                let token = self.lens_serial;
                let l = self.lens.as_mut().unwrap();
                l.token = token;
                if event == Event::Next {
                    l.index = (l.index + 1) % l.modes.len();
                }
                let mode = l.modes[l.index];
                let sender = self.sender;
                self.lens_busy = true;
                std::thread::spawn(move || {
                    sender.send(Message::LensReady(token, render(&input, mode)))
                });
            }
        }
    }
    pub(super) fn finish_lens(&mut self, token: u64, result: Result<(String, String), String>) {
        self.lens_busy = false;
        if !self.current_lens(token) {
            return;
        }
        match result {
            Ok((text, styles)) => {
                let l = self.lens.as_ref().unwrap();
                let mode = l.modes[l.index].0;
                let title = if mode.starts_with("JSON") {
                    "Format preview     ·     Valid JSON"
                } else {
                    mode
                };
                self.show_card(title, Event::Apply, Some((&text, &styles)));
                self.lens.as_mut().unwrap().result = Some(text);
            }
            Err(e) => {
                self.close_lens();
                self.ui.notice(&e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_notes_indentation_and_aligned_comments_are_not_tables() {
        for input in [
            "Notes\n\tFinish editing\n\tCheck tomorrow",
            "\tfirst line\n\tsecond line\n",
            "state=ready\t# sample\nmode=fast\t# example\n",
            "let one = 1;\t// first\nlet two = 2;\t// second",
            "Title\tNotes\nThis is one paragraph.\n",
            "Hi, how are you?\nFine, thank you.",
            "first\tsecond\none\ttwo\tthree",
            "\"one\nline\"\tcolumn\n",
        ] {
            assert!(detect(input, false).is_empty(), "{input:?}");
        }
        // Ambiguous inputs can still be inspected explicitly.
        assert!(matches!(
            detect("\tfirst\n\tsecond", true)[0].1,
            Kind::JsonRows
        ));
    }

    #[test]
    fn pasted_table_hints_name_the_source_and_keep_conversions_in_preview() {
        let tsv = "city\tprice\tcurrency\r\n東京\t\tJPY\r\n\"New\tYork\"\t12\tUSD\r\n";
        let modes = detect(tsv, false);
        assert_eq!(suggestion_title(modes[0].1), "TSV detected");
        assert!(matches!(modes[1].1, Kind::Csv));
        let csv = "city,price\n\"Portland, OR\",19\n";
        assert_eq!(suggestion_title(detect(csv, false)[0].1), "CSV detected");
        let large = format!("name\tcount\ncat\t1\n{}", "猫".repeat(2048));
        assert_eq!(suggestion_title(detect(&large, false)[0].1), "TSV detected");
    }

    #[test]
    fn local_preview_preserves_data_and_only_offers_structured_pastes() {
        assert!(detect("ordinary prose", false).is_empty());
        let json = r#"{"key":9007199254740993}"#;
        let modes = detect(json, false);
        assert!(
            render(json, modes[1])
                .unwrap()
                .0
                .contains("\n    \"key\": 9007199254740993")
        );
        let csv = "city,price\n\"New York\",19\n";
        assert!(
            render(csv, detect(csv, false)[0])
                .unwrap()
                .0
                .contains("New York")
        );
        assert!(render("{bad}", modes[0]).is_err());
        assert_eq!(detect("1700000000", false).len(), 2);
    }
}
