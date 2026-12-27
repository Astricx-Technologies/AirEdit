//! Lexical editing rules run on bounded fragments next to the caret, even
//! before the background parser has caught up with the latest edits.
use super::Language;

pub(crate) struct Insertion {
    pub text: String,
    /// Offset from the start of the replacement. A skip advances past the
    /// existing delimiter without replacing any bytes.
    pub caret: usize,
}

impl Insertion {
    pub fn plain(text: &str) -> Self {
        Self {
            text: text.into(),
            caret: text.len(),
        }
    }
}

fn bracket(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

impl Language {
    fn backticks(&self) -> bool {
        matches!(
            self.name,
            "JavaScript" | "TypeScript" | "Go" | "Markdown" | "Bash" | "Kotlin" | "Swift"
        )
    }

    pub fn delimiter(&self, c: char, left: &str, selected: &str, right: &str) -> Insertion {
        let quote = matches!(c, '"' | '\'') || (c == '`' && self.backticks());
        let escaped = left.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1;
        if selected.is_empty() && !escaped && (quote || ")]}".contains(c)) && right.starts_with(c) {
            return Insertion {
                text: String::new(),
                caret: c.len_utf8(),
            };
        }
        let close = bracket(c).or(quote.then_some(c));
        if let Some(close) = close
            && (!selected.is_empty()
                || (!escaped
                    && right
                        .chars()
                        .next()
                        .is_none_or(|n| n.is_whitespace() || ")]},;".contains(n))
                    && !(c == '\'' && self.apostrophe(left))))
        {
            return Insertion {
                text: format!("{c}{selected}{close}"),
                caret: c.len_utf8() + selected.len(),
            };
        }
        Insertion::plain(&c.to_string())
    }

    fn apostrophe(&self, left: &str) -> bool {
        // Rust borrows and lifetime parameters, and contractions in prose.
        if self.name == "Rust" && left.trim_end().ends_with(['&', '<', ',', '+', ':']) {
            return true;
        }
        let word = left
            .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
            .next()
            .unwrap_or("");
        !word.is_empty()
            && !matches!(
                (self.name, word),
                ("Rust", "b")
                    | ("Python", "f" | "r" | "b" | "fr" | "rf" | "u")
                    | ("SQL" | "PL/SQL", "N" | "E")
            )
    }

    pub fn newline(
        &self,
        left: &str,
        right: &str,
        previous: &str,
        rules: crate::indent::Indent,
    ) -> Insertion {
        let indent = leading(left);
        let code = self.code_before_comment(left).trim();
        let tag = match self.name {
            "HTML" | "XML" | "JSP" => opening_tag(code, self.name != "XML"),
            _ => None,
        };
        let close = code.chars().next_back().and_then(bracket);
        let recipe = self.name == "Makefile"
            && !left.starts_with('\t')
            && code.split_once(':').is_some_and(|(name, rest)| {
                !name.is_empty()
                    && !name.contains('=')
                    && !rest.trim_start_matches(':').starts_with('=')
            });
        let block = match self.name {
            "Python" | "YAML" => code.ends_with(':'),
            "Bash" => {
                matches!(
                    code.split_whitespace().next_back(),
                    Some("then" | "do" | "else")
                ) || code.ends_with(";then")
                    || code.ends_with(";do")
            }
            "Lua" => {
                matches!(
                    code.split_whitespace().next_back(),
                    Some("then" | "do" | "else" | "repeat")
                ) || ((code.starts_with("function ") || code.starts_with("local function "))
                    && code.ends_with(')'))
            }
            "Ruby" => {
                matches!(
                    code.split_whitespace().next(),
                    Some(
                        "class"
                            | "def"
                            | "module"
                            | "if"
                            | "unless"
                            | "while"
                            | "until"
                            | "case"
                            | "else"
                            | "elsif"
                            | "begin"
                            | "rescue"
                            | "ensure"
                    )
                ) && !code.ends_with(" end")
                    || code.ends_with(" do")
            }
            "Dockerfile" => code.ends_with('\\') && !previous.trim_end().ends_with('\\'),
            _ => false,
        };
        let prefix = if recipe {
            format!("{indent}\t")
        } else if tag.is_some() || close.is_some() || block {
            if rules.style == crate::indent::Style::Automatic {
                format!("{indent}{}", self.indent_unit(indent, previous))
            } else {
                rules.block(indent)
            }
        } else {
            indent.to_owned()
        };
        let mut line = Insertion::plain(&format!("\n{prefix}"));
        if close.is_some_and(|c| right.starts_with(c))
            || tag.is_some_and(|name| {
                right
                    .strip_prefix("</")
                    .and_then(|s| s.split_once('>'))
                    .is_some_and(|(end, _)| {
                        if self.name == "XML" {
                            name == end.trim_end()
                        } else {
                            name.eq_ignore_ascii_case(end.trim_end())
                        }
                    })
            })
        {
            line.text.push('\n');
            line.text.push_str(indent);
        }
        line
    }

    fn indent_unit(&self, indent: &str, previous: &str) -> &'static str {
        if indent.contains('\t')
            || (indent.is_empty() && (self.name == "Go" || previous.starts_with('\t')))
        {
            return "\t";
        }
        let prior = leading(previous);
        let step = indent.len().abs_diff(prior.len());
        if !previous.trim().is_empty() && !prior.contains('\t') && matches!(step, 2 | 4 | 8) {
            return &"        "[..step];
        }
        if matches!(
            self.name,
            "YAML" | "HTML" | "XML" | "CSS" | "JSON" | "JavaScript" | "TypeScript" | "Ruby" | "Lua"
        ) || indent.len() % 4 == 2
        {
            "  "
        } else {
            "    "
        }
    }

    // Only consider markers outside quoted strings. Never treat the contents
    // of an unfinished string as the start of a block.
    fn code_before_comment<'a>(&self, line: &'a str) -> &'a str {
        let mut quote = None;
        let mut escape = false;
        for (i, c) in line.char_indices() {
            if escape {
                escape = false;
                continue;
            }
            if c == '\\' {
                escape = true;
                continue;
            }
            if let Some(q) = quote {
                if q == c {
                    quote = None;
                }
            } else if self
                .comment
                .is_some_and(|marker| line[i..].starts_with(marker))
            {
                return &line[..i];
            } else if c == '"'
                || (c == '\'' && !(self.name == "Rust" && self.apostrophe(&line[..i])))
                || (c == '`' && self.backticks())
            {
                quote = Some(c);
            }
        }
        if quote.is_some() { "" } else { line }
    }
}

fn leading(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

fn opening_tag(code: &str, html: bool) -> Option<&str> {
    let (_, inner) = code.strip_suffix('>')?.rsplit_once('<')?;
    if inner.ends_with('/') || !inner.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        return None;
    }
    let name = inner.split_whitespace().next()?;
    if html
        && [
            "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
            "source", "track", "wbr",
        ]
        .iter()
        .any(|v| name.eq_ignore_ascii_case(v))
    {
        return None;
    }
    Some(name)
}

#[cfg(test)]
mod tests {
    use crate::languages::detect;

    #[test]
    fn newline_uses_local_syntax_and_preserves_tabs() {
        for (filename, before, expected) in [
            ("a.py", "if char == '#': # explanation", "\n    "),
            ("a.py", "    # todo:", "\n    "),
            ("a.py", "value = 'open:", "\n"),
            ("a.txt", "Subject:", "\n"),
            ("settings.yaml", "  api: # server", "\n    "),
            ("Makefile", "assets: index.js", "\n\t"),
            ("Makefile", "SOURCES := one two", "\n"),
            ("Dockerfile", "RUN command \\", "\n    "),
            ("sample.go", "func run() {", "\n\t"),
            ("a.rs", "\tfn print<'a>(s: &'a str) { // test", "\n\t\t"),
            ("a.rs", "let msg=\"//\"; if ok {", "\n    "),
            ("a.rs", "// not a block {", "\n"),
            ("a.sh", "if test -f file; then", "\n    "),
            ("a.lua", "local function send()", "\n  "),
            ("a.rb", "class Example", "\n  "),
        ] {
            let edit = detect(filename).newline(before, "", "", Default::default());
            assert_eq!(edit.text, expected, "input: {before}");
            assert_eq!(edit.caret, expected.len());
        }
        assert_eq!(
            detect("a.js")
                .newline("    if (x) {", "", "function run() {", Default::default())
                .text,
            "\n        "
        );
    }

    #[test]
    fn splits_only_matching_pairs_and_nonempty_tags() {
        for (file, left, right, text, caret) in [
            ("a.rs", "{", "}", "\n    \n", 5),
            ("a.rs", "[", "}", "\n    ", 5),
            ("a.html", "<div id=\"container\">", "</DIV>", "\n  \n", 3),
            ("a.xml", "  <n:entry>", "</n:entry>", "\n    \n  ", 5),
            ("a.xml", "<Name>", "</name>", "\n  ", 3),
            ("a.xml", "<body/>", "", "\n", 1),
            ("a.html", "<BR>", "", "\n", 1),
            ("a.html", "</a>", "", "\n", 1),
            ("a.html", "<!doctype html>", "", "\n", 1),
            ("a.rs", "fn foo<T>", "", "\n", 1),
        ] {
            let edit = detect(file).newline(left, right, "", Default::default());
            assert_eq!((edit.text.as_str(), edit.caret), (text, caret), "{left}");
        }
    }

    #[test]
    fn pairing_handles_apostrophes_escapes_and_selected_graphemes() {
        for (file, left, input, selected, right, expected) in [
            ("text.md", "can", '\'', "", "", "'"),
            ("lib.rs", "&", '\'', "", "", "'"),
            ("lib.rs", "b", '\'', "", "", "''"),
            ("mail.py", "f", '\'', "", "", "''"),
            ("a.ts", "", '`', "", "", "``"),
            ("a.json", "", '`', "", "", "`"),
            ("a.py", "\\", '"', "", "\"", "\""),
            ("a.py", "\\\\", '"', "", "", "\"\""),
            ("a.py", "", '(', "", "name", "("),
            ("a.py", "\\", '(', "💻क्ष", "name", "(💻क्ष)"),
        ] {
            let edit = detect(file).delimiter(input, left, selected, right);
            assert_eq!(edit.text, expected);
            assert_eq!(edit.caret, selected.len() + 1);
        }
        let edit = detect("a.py").delimiter(')', "call(", "", ")");
        assert!(edit.text.is_empty());
        assert_eq!(edit.caret, 1);
    }

    #[test]
    fn formatter_rejects_multi_record_json_and_nonstandard_dialects() {
        for file in [
            "a.jsonl",
            "b.NDJSON",
            "c.jsonc",
            "a.java",
            "index.html",
            "settings.toml",
        ] {
            assert!(detect(file).formatter(file).is_none());
        }
        for file in ["a.json", "a.xml", "a.sql"] {
            assert!(detect(file).formatter(file).is_some());
        }
    }
}
