//! EditorConfig section patterns, distinct from gitignore overrides.
//! https://spec.editorconfig.org/#glob-expressions
mod decimal;
use regex::{RegexBuilder, escape};

pub(super) fn matches(pattern: &str, relative: &str) -> Result<bool, String> {
    if pattern.len() > 4096 {
        return Err("EditorConfig pattern exceeds 4 KiB.".into());
    }
    if let Some(found) = simple(pattern, relative) {
        return Ok(found);
    }
    compiled(pattern, relative)
}

// Do not build a regex for every literal, extension, or unrelated folder in
// a large configuration. Defer escapes, classes and cross-directory matches
// to the parser whenever the directory boundary isn't unambiguous.
fn simple(pattern: &str, relative: &str) -> Option<bool> {
    if pattern.contains(['\\', '[']) {
        return None;
    }
    let target = if pattern.contains('/') {
        relative
    } else if pattern.contains("**") {
        return None;
    } else {
        relative.rsplit('/').next()?
    };
    let pattern = pattern.strip_prefix('/').unwrap_or(pattern);
    let Some(start) = pattern.find(['*', '?', '{']) else {
        return Some(pattern == target);
    };
    let Some(rest) = target.strip_prefix(&pattern[..start]) else {
        return Some(false);
    };
    let tail = pattern[start..].strip_prefix('*')?;
    if tail.contains(['*', '?', '/']) {
        return None;
    }
    if rest.contains('/') {
        return Some(false);
    }
    if !tail.contains('{') {
        return Some(rest.ends_with(tail));
    }
    let choices = tail.strip_prefix(".{")?.strip_suffix('}')?;
    if choices.contains(['{', '}']) || !choices.contains(',') {
        return None;
    }
    Some(choices.split(',').any(|ext| {
        rest.strip_suffix(ext)
            .is_some_and(|base| base.ends_with('.'))
    }))
}

fn compiled(pattern: &str, relative: &str) -> Result<bool, String> {
    let mut parser = Parser {
        chars: pattern.chars().collect(),
        at: 0,
        has_separator: false,
    };
    if parser.peek() == Some('/') {
        parser.at += 1;
        parser.has_separator = true;
    }
    let source = parser.sequence(0)?;
    // A pattern without a slash can start at any directory. Testing just
    // the basename would hide ancestors that ** can span (e.g. src**.rs).
    let prefix = if parser.has_separator { "" } else { "(?:.*/)?" };
    RegexBuilder::new(&format!(r"\A{prefix}{source}\z"))
        .dot_matches_new_line(true)
        .size_limit(1 << 20)
        .build()
        .map(|re| re.is_match(relative))
        .map_err(|_| "EditorConfig pattern is too complex.".into())
}

struct Parser {
    chars: Vec<char>,
    at: usize,
    has_separator: bool,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }
    fn take(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.at += 1;
        Some(ch)
    }

    fn sequence(&mut self, depth: usize) -> Result<String, String> {
        if depth > 16 {
            return Err("EditorConfig alternatives are nested too deeply.".into());
        }
        let mut out = String::new();
        while let Some(ch) = self.peek() {
            if depth > 0 && matches!(ch, ',' | '}') {
                break;
            }
            self.at += 1;
            match ch {
                '\\' => out.push_str(&escape(&self.take().unwrap_or('\\').to_string())),
                '/' => {
                    self.has_separator = true;
                    out.push('/');
                }
                '*' => {
                    if self.peek() == Some('*') {
                        self.at += 1;
                        if self.peek() == Some('/')
                            && (self.at == 2 || self.chars[self.at - 3] == '/')
                        {
                            self.at += 1;
                            self.has_separator = true;
                            out.push_str("(?:.*/)?");
                        } else {
                            out.push_str(".*");
                        }
                    } else {
                        out.push_str("[^/]*");
                    }
                }
                '?' => out.push_str("[^/]"),
                '[' => out.push_str(&self.class()),
                '{' => out.push_str(&self.alternatives(depth + 1)?),
                c => out.push_str(&escape(&c.to_string())),
            }
        }
        Ok(out)
    }

    fn class(&mut self) -> String {
        let start = self.at;
        let negative = self.peek() == Some('!');
        self.at += usize::from(negative);
        let mut members = String::new();
        while let Some(c) = self.take() {
            match c {
                ']' if !members.is_empty() => {
                    return format!("[{}{}]", if negative { "^" } else { "" }, escape(&members));
                }
                '\\' => members.push(self.take().unwrap_or('\\')),
                _ => members.push(c),
            }
        }
        self.at = start;
        r"\[".into()
    }

    fn alternatives(&mut self, depth: usize) -> Result<String, String> {
        let start = self.at;
        let mut branches = vec![self.sequence(depth)?];
        while self.peek() == Some(',') {
            self.at += 1;
            branches.push(self.sequence(depth)?);
        }
        if self.take() != Some('}') {
            return Ok(format!(r"\{{{}", branches.join(",")));
        }
        if branches.len() > 1 {
            return Ok(format!("(?:{})", branches.join("|")));
        }
        let raw = self.chars[start..self.at - 1].iter().collect::<String>();
        if let Some((lo, hi)) = raw.split_once("..")
            && let (Ok(lo), Ok(hi)) = (lo.parse::<i64>(), hi.parse::<i64>())
            && lo < hi
        {
            return Ok(decimal::range(lo, hi));
        }
        Ok(format!(r"\{{{}\}}", branches[0]))
    }
}

#[test]
fn editorconfig_path_and_filename_patterns() {
    for (glob, file, expected) in [
        ("*.rs", "lib/main.rs", true),
        ("/main.rs", "lib/main.rs", false),
        ("src/*.rs", "package/src/main.rs", false),
        ("/src/**/main.?s", "src/main.rs", true),
        ("**/{lib,mac/{ui,app}}/*.rs", "project/mac/ui/main.rs", true),
        ("{dir}/a", "dir/a", false),
        ("{dir}/a", "{dir}/a", true),
        ("file{-2..12}.txt", "file-1.txt", true),
        ("file{-2..12}.txt", "file13.txt", false),
        ("src**.rs", "app/src/api/v2/main.rs", true),
        ("src**.rs", "app/notsrc/api/v2/main.rs", false),
        ("/src**.rs", "app/src/api/v2/main.rs", false),
        (
            "{lib,src}/v{1..1000000}/t{-2000..17}.rs",
            "src/v150000/t-1111.rs",
            true,
        ),
        ("v{1..100000}.rs", "v0001.rs", false),
        ("{3..1}", "{3..1}", true),
        ("!notes[!ab].txt", "docs/!notesβ.txt", true),
        ("[a-z]", "b", false),
        ("[a-z]", "-", true),
        (r"a\*b", "a*b", true),
        ("*.?", "file.字", true),
        ("*.?", "file.xy", false),
        ("foo/*", "foo/lib/file", false),
        ("foo/**", "foo/lib/file", true),
    ] {
        assert_eq!(matches(glob, file).unwrap(), expected, "{glob} on {file}");
    }
    assert!(matches("{-9223372036854775808..9223372036854775807}", "0").unwrap());
    assert!(matches(&"{".repeat(18), "").is_err());
}

#[test]
fn literal_prefixes_agree_with_the_full_parser() {
    for pattern in [
        "*",
        ".*",
        "*/x",
        "src/core*",
        "*.rs",
        "*.{rs,ts,js}",
        "*.{}",
        "*.{js,}",
        "*.{test.ts,md}",
        "f*.rs",
        "/f*.rs",
        "src/f?o.rs",
        "*.字",
        "dir/**/f*.rs",
        "foo**.rs",
        "**/*.rs",
        "dir/{a,b}.js",
        "/f",
        "*/**",
        "*.{{rs,tsx},tt}",
        "*.{-3..9}",
        "a*b*c",
        r"ab\*.c",
        "[x/]x.rs",
        "foo",
        "src/foo.rs",
    ] {
        for file in [
            "foo.rs",
            "foo.",
            ".rs",
            "foo.test.ts",
            "x/f/test.rs",
            "x/foo.rs",
            "foo/f.rs",
            "src/foo.rs",
            "src/other/foo.rs",
            "src/core/mod.rs",
            "f.rs",
            "f",
            "dir/a.js",
            "目录/名.字",
            "名.字",
            "foo",
            "a.bc",
            "ab*.c",
            "file.-2",
            "foo.md",
            "dir/x",
        ] {
            assert_eq!(
                matches(pattern, file),
                compiled(pattern, file),
                "{pattern} on {file}"
            );
        }
    }
}
