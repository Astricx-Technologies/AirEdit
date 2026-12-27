//! JSON browsing shares the palette with files and commands. Escape or
//! switching tools must invalidate a late parse without stealing focus.
use super::*;
use crate::{
    json_index::{Index, Node},
    paste::Input,
};

pub(in crate::editor) struct Field {
    pub(super) detail: String,
    pub(super) icon: Control,
    pub(super) target: Choice,
}

fn preview(raw: &str) -> String {
    match raw.char_indices().nth(80) {
        Some((end, _)) => format!("{}…", &raw[..end]),
        None => raw.to_owned(),
    }
}

enum Source {
    Document {
        id: u64,
        revision: u64,
        text: String,
    },
    Clipboard(Arc<Input>),
}

impl Source {
    fn text(&self) -> &str {
        match self {
            Self::Document { text, .. } => text,
            Self::Clipboard(input) => &input.text,
        }
    }

    fn current(&self, editor: &Editor) -> bool {
        match self {
            Self::Document { id, revision, .. } => editor
                .json_source(*id)
                .is_some_and(|(_, rev)| rev == *revision),
            Self::Clipboard(input) => editor.paste_target(input),
        }
    }

    fn rows(&self, path: Vec<usize>) -> Result<Vec<(String, Choice)>, &'static str> {
        let tree;
        let parsed = match self {
            Self::Document { text, .. } => {
                tree = parse(text)?;
                &tree
            }
            Self::Clipboard(input) => input
                .tree
                .get_or_init(|| {
                    crate::tools::validate_json(&input.text)
                        .map_err(|_| "Invalid clipboard JSON. Use Validate JSON for details.")?;
                    parse(&input.text)
                })
                .as_ref()
                .map_err(|&message| message)?,
        };
        branches(self, parsed, path)
    }
}

const TITLE: &str = "JSON tree · select a value to reveal it";

pub(crate) struct TreeResult {
    generation: u64,
    tab: u64,
    source: Source,
    rows: Result<Vec<(String, Choice)>, &'static str>,
}

impl Editor {
    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(in crate::editor) fn qa_tree_state(&self) -> (bool, bool) {
        (
            self.palette.tree_running,
            self.palette.mode == Mode::Commands,
        )
    }

    pub(in crate::editor) fn browse_json(
        &mut self,
        source: u64,
        revision: u64,
        path: Vec<usize>,
        text: String,
    ) {
        self.start_tree(
            Source::Document {
                id: source,
                revision,
                text,
            },
            path,
        );
    }

    pub(super) fn browse_clipboard(&mut self, input: Arc<Input>, path: Vec<usize>) {
        if !self.paste_target(&input) {
            self.close_palette();
            self.ui
                .notice("Paste destination changed. Use Paste Special again.");
            return;
        }
        self.start_tree(Source::Clipboard(input), path);
    }

    fn start_tree(&mut self, source: Source, path: Vec<usize>) {
        let title = match &source {
            Source::Document { .. } => TITLE,
            Source::Clipboard(_) => "Paste JSON · Choose a value",
        };
        if source.text().len() <= 4096 {
            match source.rows(path) {
                Ok(entries) => self.choices(title, entries),
                Err(e) => self.ui.notice(e),
            }
            return;
        }
        if self.palette.tree_running {
            self.ui
                .notice("The previous JSON tree is still being read. Try again shortly.");
            return;
        }
        let generation = self.palette.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let tab = self.document().id;
        let sender = self.sender;
        if std::thread::Builder::new()
            .name("json-tree".into())
            .spawn(move || {
                let rows = source.rows(path);
                sender.send(Message::TreeReady(Box::new(TreeResult {
                    generation,
                    tab,
                    source,
                    rows,
                })));
            })
            .is_err()
        {
            self.ui.notice("Couldn’t start the JSON tree. Try again.");
            return;
        }
        self.palette.tree_running = true;
        self.palette.mode = Mode::PendingTree;
        self.palette.items.clear();
        self.ui.show_palette(title);
        self.refresh_palette(true);
    }

    pub(in crate::editor) fn finish_tree(&mut self, result: TreeResult) {
        self.palette.tree_running = false;
        if self.palette.mode != Mode::PendingTree
            || self.palette.generation.load(Ordering::Relaxed) != result.generation
        {
            return;
        }
        if self.document().id != result.tab || !result.source.current(self) {
            self.close_palette();
            self.ui.notice(match result.source {
                Source::Document { .. } => "JSON changed. Reopen the tree to refresh it.",
                Source::Clipboard(_) => "Paste destination changed. Use Paste Special again.",
            });
            return;
        }
        match result.rows {
            Ok(entries) => {
                self.palette.mode = Mode::Choices;
                self.palette.items = entries;
                self.refresh_palette(true);
            }
            Err(e) => {
                if let Source::Clipboard(input) = result.source {
                    self.paste_menu(input);
                } else {
                    self.close_palette();
                }
                self.ui.notice(e);
            }
        }
    }
}

fn parse(src: &str) -> Result<Index, &'static str> {
    // The editor and Paste Special both cap this input at 2 MiB.
    Index::new(
        src,
        crate::tools::MAX_BYTES,
        crate::tools::MAX_BYTES,
        &|| false,
    )
    .map_err(|_| "Fix invalid JSON before browsing the tree.")
}

fn branches(
    source: &Source,
    tree: &Index,
    mut path: Vec<usize>,
) -> Result<Vec<(String, Choice)>, &'static str> {
    let src = source.text();
    let mut node = tree.root(src);
    let start = path.pop().unwrap_or(0);
    for &i in &path {
        node = node.items().nth(i).ok_or("JSON node has changed.")?.1;
    }
    let select = |n: Node| match source {
        Source::Document { id, revision, .. } => Choice::SelectRange(*id, *revision, n.range()),
        Source::Clipboard(input) => Choice::Paste(
            crate::paste::Kind::Value(n.byte_range().start, n.byte_range().end),
            input.clone(),
        ),
    };
    let branch = |path| match source {
        Source::Document { id, revision, .. } => Choice::Branch(*id, *revision, path),
        Source::Clipboard(input) => Choice::PasteTree(input.clone(), path),
    };
    let mut entries = vec![];
    if let Some((&last, parent)) = path.split_last() {
        let mut up = parent.to_vec();
        up.push(last / 200 * 200);
        entries.push(("Up one level".into(), branch(up)));
    }
    let select_label = match source {
        Source::Document { .. } => "Select this value",
        Source::Clipboard(input) => {
            if path.is_empty() {
                entries.push((
                    "Back to Paste Special".into(),
                    Choice::PasteMenu(input.clone()),
                ));
            }
            match node.kind() {
                "object" => "Paste this object",
                "array" => "Paste this array",
                _ => "Paste this value",
            }
        }
    };
    entries.push((select_label.into(), select(node)));
    let count = node.child_count();
    if start > 0 {
        let mut prev = path.clone();
        prev.push(start.saturating_sub(200));
        entries.push(("Previous 200".into(), branch(prev)))
    }
    for (i, (name, n)) in node.items().enumerate().skip(start).take(200) {
        let key = name
            .map(|k| preview(k.raw()))
            .unwrap_or_else(|| format!("[{i}]"));
        let (detail, icon, target) = if matches!(n.kind(), "object" | "array") {
            let mut sub = path.clone();
            sub.extend([i, 0]);
            let count = n.child_count();
            let (kind, noun) = if n.kind() == "object" {
                ("Object", "field")
            } else {
                ("Array", "item")
            };
            let suffix = if count == 1 { "" } else { "s" };
            (
                format!("{kind} · {count} {noun}{suffix}"),
                Control::Forward,
                branch(sub),
            )
        } else {
            let icon = match n.kind() {
                "string" => Control::Text,
                "number" => Control::Count,
                "true" | "false" => Control::Checkbox,
                "null" => Control::Minus,
                _ => Control::Code,
            };
            (preview(n.raw()), icon, select(n))
        };
        entries.push((
            key,
            Choice::JsonField(Arc::new(Field {
                detail,
                icon,
                target,
            })),
        ));
    }
    if count > start + 200 {
        path.push(start + 200);
        entries.push(("Next 200".into(), branch(path)))
    }
    Ok(entries)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn document(text: &str) -> Source {
        Source::Document {
            id: 1,
            revision: 2,
            text: text.to_owned(),
        }
    }
    fn clipboard(text: String) -> Source {
        Source::Clipboard(Arc::new(Input {
            id: 12,
            revision: 4,
            range: 10..16,
            text,
            tree: Default::default(),
        }))
    }

    fn value(choice: &Choice) -> String {
        if let Choice::JsonField(field) = choice {
            return value(&field.target);
        }
        let Choice::Paste(kind, input) = choice else {
            panic!("Missing paste choice")
        };
        let Ok(crate::tools::Output::Replace(text)) =
            crate::paste::transform(*kind, &input.text, "")
        else {
            panic!("No value")
        };
        text
    }

    #[test]
    fn clipboard_preserves_duplicate_keys_utf8_quotes_and_raw_numbers() {
        let source = clipboard(
            r#"{"prices":{"id":98765432109876543210,"id":1.2300e-4,"name":"मुंबई\u2600"}}"#.into(),
        );
        let nested = source.rows(vec![0, 0]).unwrap();
        assert!(matches!(nested[0].1, Choice::PasteTree(..)));
        assert_eq!(
            value(&nested[1].1),
            r#"{"id":98765432109876543210,"id":1.2300e-4,"name":"मुंबई\u2600"}"#
        );
        assert_eq!(value(&nested[2].1), "98765432109876543210");
        assert_eq!(value(&nested[3].1), "1.2300e-4");
        assert_eq!(value(&nested[4].1), r#""मुंबई\u2600""#);
        assert!(clipboard("[1,]".into()).rows(vec![]).is_err());
        assert!(
            clipboard("[1, /* comment */ 2]".into())
                .rows(vec![])
                .is_err()
        );
        assert!(crate::paste::transform(crate::paste::Kind::Value(0, 1), "東京", "").is_err());
    }

    #[test]
    fn numbers_with_exponents_are_selectable_in_documents_and_paste() {
        let src = r#"{"lines": [0, -4.90e+002, "😀"]}"#;
        let page = document(src).rows(vec![0, 0]).unwrap();
        let Choice::JsonField(field) = &page[3].1 else {
            panic!()
        };
        let Choice::SelectRange(_, _, span) = &field.target else {
            panic!()
        };
        assert_eq!(&src[span.start as usize..span.end as usize], "-4.90e+002");
        let page = clipboard(src.to_owned()).rows(vec![0, 0]).unwrap();
        assert_eq!(value(&page[3].1), "-4.90e+002");
    }

    #[test]
    fn clipboard_pages_never_become_document_selections() {
        let source = clipboard(serde_json::to_string(&(0..407).collect::<Vec<_>>()).unwrap());
        let first = source.rows(vec![]).unwrap();
        assert!(matches!(first[0].1, Choice::PasteMenu(_)));
        let Choice::PasteTree(input, next) = &first.last().unwrap().1 else {
            panic!()
        };
        assert!(input.tree.get().is_some());
        assert_eq!(next, &[200]);
        let page = source.rows(next.clone()).unwrap();
        assert_eq!(value(&page[3].1), "200");
        assert!(matches!(&page[2].1, Choice::PasteTree(_, path) if path == &[0]));
        assert!(matches!(&page.last().unwrap().1, Choice::PasteTree(_, path) if path == &[400]));
    }

    #[test]
    fn json_tree_returns_utf8_source_ranges_and_pages() {
        let src = r#"{"names":["नाम","🌊"]}"#;
        let menu = document(src).rows(vec![0, 0]).unwrap();
        let Choice::JsonField(field) = &menu[3].1 else {
            panic!()
        };
        assert_eq!(field.detail, "\"🌊\"");
        let Choice::SelectRange(_, _, span) = &field.target else {
            panic!()
        };
        assert_eq!(&src[span.start as usize..span.end as usize], "\"🌊\"");
        let many = serde_json::to_string(&vec![1; 10_000]).unwrap();
        assert_eq!(document(&many).rows(vec![]).unwrap().len(), 202);
        assert!(document("{").rows(vec![]).is_err());
    }
}
