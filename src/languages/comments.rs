use super::Language;

enum Comment {
    Lines(&'static str),
    Block(&'static str, &'static str),
}

impl Language {
    pub fn toggle_comment(&self, file: &str, source: &str) -> Result<String, &'static str> {
        let style = match self.name {
            "CSS" => Comment::Block("/*", "*/"),
            "Vue" | "Svelte" | "HTML" | "XML" | "Markdown" => Comment::Block("<!--", "-->"),
            "JSP" => Comment::Block("<%--", "--%>"),
            "JSON"
                if file
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("jsonc")) =>
            {
                Comment::Lines("//")
            }
            _ => Comment::Lines(
                self.comment
                    .ok_or("Comments are unavailable for this language.")?,
            ),
        };
        match style {
            Comment::Lines(prefix) => Ok(lines(source, prefix)),
            Comment::Block(open, close) => block(source, open, close),
        }
    }
}

fn uncomment_line<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix == "REM" {
        let (command, rest) = line.split_at_checked(3)?;
        return (command.eq_ignore_ascii_case("rem")
            && (rest.is_empty() || rest.starts_with(char::is_whitespace)))
        .then_some(rest);
    }
    line.strip_prefix(prefix)
}

fn lines(source: &str, prefix: &str) -> String {
    let uncomment = source
        .split('\n')
        .filter(|s| !s.trim().is_empty())
        .all(|s| uncomment_line(s.trim_start_matches([' ', '\t']), prefix).is_some());
    let mut text = String::with_capacity(source.len());
    for line in source.split_inclusive('\n') {
        if line.trim().is_empty() {
            text.push_str(line);
            continue;
        }
        let tail = line.trim_start_matches([' ', '\t']);
        text.push_str(&line[..line.len() - tail.len()]);
        if uncomment {
            let content = uncomment_line(tail, prefix).unwrap_or(tail);
            text.push_str(content.strip_prefix(' ').unwrap_or(content));
        } else {
            text.push_str(prefix);
            text.push(' ');
            text.push_str(tail);
        }
    }
    text
}

fn block(source: &str, open: &str, close: &str) -> Result<String, &'static str> {
    let content = source.trim();
    if content.is_empty() {
        return Ok(source.into());
    }
    let start = source.len() - source.trim_start().len();
    let leading = &source[..start];
    let trailing = &source[start + content.len()..];
    let wrapped = content
        .strip_prefix(open)
        .and_then(|s| s.strip_suffix(close));
    let body = wrapped.unwrap_or(content);
    if body.contains(open) || body.contains(close) || (open == "<!--" && body.contains("--")) {
        return Err("Select a single comment or a block without comment markers.");
    }
    if wrapped.is_some() {
        let inner = body
            .strip_prefix(' ')
            .and_then(|s| s.strip_suffix(' '))
            .unwrap_or(body);
        Ok(format!("{leading}{inner}{trailing}"))
    } else {
        Ok(format!("{leading}{open} {body} {close}{trailing}"))
    }
}

#[cfg(test)]
mod tests {
    use crate::languages::detect;

    #[test]
    fn toggle_twice_restores_spacing_and_unicode() {
        let original = "\t  नमस्ते  \n  \n  项目  \n";
        for (file, prefix, suffix) in [
            ("index.html", "<!--", "-->"),
            ("catalog.xml", "<!--", "-->"),
            ("info.md", "<!--", "-->"),
            ("page.jsp", "<%--", "--%>"),
            ("theme.css", "/*", "*/"),
            ("settings.JSONC", "//", ""),
            ("data.py", "#", ""),
            ("query.sql", "--", ""),
            ("server.rs", "//", ""),
        ] {
            let lang = detect(file);
            let marked = lang.toggle_comment(file, original).unwrap();
            assert!(marked.starts_with(&format!("\t  {prefix} नमस्ते")));
            assert!(marked.trim_end().ends_with(suffix));
            assert_eq!(lang.toggle_comment(file, &marked).unwrap(), original);
        }
    }

    #[test]
    fn refuses_invalid_comment_syntax() {
        for (file, text) in [
            ("style.css", "a /* b */ c"),
            ("page.html", "<!-- a --> <!-- b -->"),
            ("info.xml", "foo -- bar"),
            ("data.json", "{}"),
            ("file.jsonl", "{}"),
            ("readme.txt", "word"),
        ] {
            assert!(detect(file).toggle_comment(file, text).is_err());
        }
    }
}
