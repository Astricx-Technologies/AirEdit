// Read the project's language on request, so reopening the picker sees edits to
// .editorconfig without polling, storing preferences, or performing I/O on input.
use super::*;

#[cfg(target_os = "macos")]
fn installed() -> Vec<(String, String)> {
    use objc2_foundation::{NSLocale, NSString};
    let locale = NSLocale::currentLocale();
    let mut names: Vec<_> = crate::spelling::languages()
        .into_iter()
        .map(|code| {
            let label = locale
                .localizedStringForLocaleIdentifier(&NSString::from_str(&code))
                .to_string();
            (label, code)
        })
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    names
}

#[cfg(not(target_os = "macos"))]
fn installed() -> Vec<(String, String)> {
    Vec::new()
}

fn dictionaries(
    available: Vec<(String, String)>,
    preferred: Option<&str>,
) -> Vec<(String, Choice)> {
    let selected = preferred.and_then(|lang| {
        available
            .iter()
            .position(|(_, code)| code.replace('_', "-").eq_ignore_ascii_case(lang))
            .or_else(|| {
                if lang.contains('-') {
                    return None;
                }
                available.iter().position(|(_, code)| {
                    code.split(['-', '_'])
                        .next()
                        .is_some_and(|s| s.eq_ignore_ascii_case(lang))
                })
            })
    });
    let mut items: Vec<_> = available
        .into_iter()
        .enumerate()
        .map(|(i, (label, code))| (label, Choice::Spell(code, Some(i) == selected)))
        .collect();
    if let Some(i) = selected {
        items[..=i].rotate_right(1);
    }
    let local = (
        "Choose a local word list…".to_owned(),
        Choice::Spell(String::new(), false),
    );
    if let Some(lang) = preferred.filter(|_| selected.is_none()) {
        items.insert(
            0,
            (format!("Choose a local word list for {lang}…"), local.1),
        );
    } else {
        items.push(local);
    }
    items
}

impl Editor {
    pub(in crate::editor) fn spelling_languages(&mut self) {
        let doc = self.document();
        if doc.private || doc.read_only || doc.large.is_some() || self.pages.contains_key(&doc.id) {
            self.ui.notice("Choose a regular editable document.");
            return;
        }
        let title = "Spelling · Choose a language";
        let Some(path) = doc.path.clone().filter(|path| !self.is_state_path(path)) else {
            self.choices(title, dictionaries(installed(), None));
            return;
        };
        if self.palette.spelling_running {
            self.ui
                .notice("Still reading the previous project language.");
            return;
        }
        let tab = doc.id;
        let sender = self.sender;
        let generation = self.palette.generation.fetch_add(1, Ordering::Relaxed) + 1;
        if std::thread::Builder::new()
            .name("spelling-language".into())
            .spawn(move || {
                let preferred = crate::project_style::spelling_language(&path);
                sender.send(Message::SpellingReady(generation, tab, path, preferred));
            })
            .is_err()
        {
            self.choices(title, dictionaries(installed(), None));
            return;
        }
        self.palette.spelling_running = true;
        self.palette.mode = Mode::PendingSpelling;
        self.ui.show_palette(title);
        self.refresh_palette(true);
    }

    pub(in crate::editor) fn spelling_ready(
        &mut self,
        generation: u64,
        tab: u64,
        path: &Path,
        preferred: Option<String>,
    ) {
        self.palette.spelling_running = false;
        if self.palette.mode != Mode::PendingSpelling
            || self.palette.generation.load(Ordering::Relaxed) != generation
        {
            return;
        }
        let doc = self.document();
        if doc.id != tab || doc.path.as_deref() != Some(path) || doc.private || doc.read_only {
            self.close_palette();
            return;
        }
        self.palette.items = dictionaries(installed(), preferred.as_deref());
        self.palette.mode = Mode::Choices;
        self.refresh_palette(false);
        let movement = std::mem::take(&mut self.palette.movement);
        if movement != 0 {
            self.move_palette(movement);
        }
        if std::mem::take(&mut self.palette.enter_when_ready) {
            self.pick_palette(usize::MAX);
        }
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(in crate::editor) fn qa_language(&self) -> Result<bool, String> {
        if self.palette.spelling_running {
            return Ok(false);
        }
        if self.ui.palette_input.value() == "en-"
            && matches!(self.palette.results.first(), Some(Choice::Spell(code,true)) if code.replace('_', "-").eq_ignore_ascii_case("en-GB"))
        {
            Ok(true)
        } else {
            Err("Expected the British English project dictionary first".into())
        }
    }
}

#[test]
fn recommends_exact_dialect_without_relabeling_unavailable_dictionaries() {
    let names = || {
        vec![
            ("US".into(), "en_US".into()),
            ("British".into(), "en_GB".into()),
            ("French".into(), "fr".into()),
        ]
    };
    let gb = dictionaries(names(), Some("en-GB"));
    assert_eq!(gb[0].0, "British");
    assert!(matches!(&gb[0].1, Choice::Spell(code,true) if code=="en_GB"));
    let ca = dictionaries(names(), Some("en-CA"));
    assert!(matches!(&ca[0].1, Choice::Spell(code,false) if code.is_empty()));
    assert_eq!(dictionaries(names(), Some("fr"))[0].0, "French");
    assert_eq!(dictionaries(names(), None)[0].0, "US");
}
