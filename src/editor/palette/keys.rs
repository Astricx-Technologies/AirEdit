//! Suggest keys on immutable snapshots. Escape invalidates the pending
//! worker and the result may only target the examined comparison.
use super::*;
use crate::workbench::keyed;

pub(crate) struct KeyResult {
    request: u64,
    page: u64,
    comparison: u64,
    suggestions: Result<Vec<keyed::Suggestion>, String>,
}

pub(super) fn coverage(suggestion: &keyed::Suggestion) -> String {
    fn count(n: usize) -> String {
        let mut digits = n.to_string();
        let mut end = digits.len();
        while end > 3 {
            end -= 3;
            digits.insert(end, ',');
        }
        digits
    }
    format!(
        "{} of {} paired",
        count(suggestion.matched),
        count(suggestion.largest)
    )
}

impl Editor {
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(in crate::editor) fn qa_keys_pending(&self) -> bool {
        self.palette.keys_running
    }

    pub(in crate::editor) fn suggest_keys(&mut self) {
        let page = self.document().id;
        let Some(view) = self.pages.get(&page).and_then(|p| p.comparison.as_ref()) else {
            self.ui.notice("Open a comparison first.");
            return;
        };
        if self.palette.keys_running || !view.is_current() {
            self.ui.notice("Wait for the current comparison to finish.");
            return;
        }
        let comparison = view.generation();
        let source = view.source();
        if source.before.len().max(source.after.len()) > 16 << 20 {
            self.ui
                .notice("Use up to 16 MiB per file for key suggestions.");
            return;
        }
        let pair = [source.before.clone(), source.after.clone()];
        drop(source);
        let token = self.palette.generation.clone();
        let request = token.fetch_add(1, Ordering::Relaxed) + 1;
        let sender = self.sender;
        if std::thread::Builder::new()
            .name("matching-keys".into())
            .spawn(move || {
                let cancelled = || token.load(Ordering::Relaxed) != request;
                let suggestions = if cancelled() {
                    Ok(vec![])
                } else {
                    // Large snapshots can be segmented. Materialize them on the
                    // worker only. Single-block sources stay borrowed.
                    let parts = pair.each_ref().map(|s| s.slice(0..s.len()));
                    keyed::suggest([&parts[0], &parts[1]], cancelled)
                };
                sender.send(Message::KeyOptions(Box::new(KeyResult {
                    request,
                    page,
                    comparison,
                    suggestions,
                })));
            })
            .is_err()
        {
            self.ui.notice("Couldn’t start key suggestions. Try again.");
            return;
        }
        self.palette.keys_running = true;
        self.palette.mode = Mode::PendingKeys;
        self.palette.items.clear();
        self.ui
            .show_palette("Compare by key · Choose a matching field");
        self.refresh_palette(true);
    }

    pub(in crate::editor) fn key_choices(&mut self, result: KeyResult) {
        self.palette.keys_running = false;
        if self.palette.mode != Mode::PendingKeys
            || self.palette.generation.load(Ordering::Relaxed) != result.request
        {
            return;
        }
        let active = self
            .pages
            .get(&result.page)
            .and_then(|p| p.comparison.as_ref());
        if self.document().id != result.page
            || !active.is_some_and(|v| v.generation() == result.comparison && v.is_current())
        {
            self.close_palette();
            self.ui
                .notice("Comparison changed. Request suggestions again.");
            return;
        }
        let suggestions = match result.suggestions {
            Err(error) => {
                self.close_palette();
                self.ui.notice(&error);
                return;
            }
            Ok(items) if items.is_empty() => {
                self.close_palette();
                self.ui
                    .notice("No matching unique values. Choose a key manually in the layout menu.");
                return;
            }
            Ok(items) => items,
        };
        self.palette.mode = Mode::Choices;
        self.palette.items = suggestions
            .into_iter()
            .map(|suggestion| {
                let rule = &suggestion.rule;
                let kind = match rule.delimiter {
                    Some(b',') => "CSV",
                    Some(_) => "TSV",
                    None => "JSON",
                };
                let context = if rule.path.is_empty() {
                    kind
                } else {
                    &rule.path
                };
                let mut title = rule.key.clone();
                if !rule.ignore.is_empty() {
                    title.push_str(" · Ignore ");
                    title.push_str(&rule.ignore);
                }
                title.push_str("  ·  ");
                title.push_str(context);
                (
                    title,
                    Choice::Key(result.page, result.comparison, suggestion),
                )
            })
            .collect();
        self.refresh_palette(true);
    }
}
