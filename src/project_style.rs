//! EditorConfig indentation, decoding and explicit formatting preview. Read small regular files only and never
//! execute a project formatter or silently reformat on save.
mod glob;
use crate::files::{Encoding, Format, LineEnding};
use crate::indent::{Indent, Style};
use std::{collections::HashMap, io::Read, path::Path};
type Settings = HashMap<String, String>;

fn settings(file: &Path) -> Result<Settings, String> {
    // Also search above the working directory for a relative CLI filename.
    let file = std::path::absolute(file).map_err(|e| e.to_string())?;
    let mut layers = vec![];
    let mut sections = 0;
    for dir in file.ancestors().skip(1).take(32) {
        let path = dir.join(".editorconfig");
        let meta = match path.symlink_metadata() {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.to_string()),
        };
        if !meta.is_file() || meta.len() > 65536 {
            return Err("Use regular .editorconfig files up to 64 KiB.".into());
        }
        let mut source = String::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(65537).read_to_string(&mut source))
            .map_err(|e| e.to_string())?;
        if source.len() > 65536 {
            return Err("EditorConfig file grew past 64 KiB.".into());
        }
        let relative = file
            .strip_prefix(dir)
            .map_err(|e| e.to_string())?
            .to_str()
            .ok_or("The path must be Unicode for EditorConfig.")?;
        #[cfg(windows)]
        let normalized = relative.replace('\\', "/");
        #[cfg(windows)]
        let relative = normalized.as_str();
        let mut root = false;
        let mut matched = None;
        let mut layer = Settings::new();
        for line in source.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.is_empty() || line.starts_with(['#', ';']) {
                continue;
            }
            if let Some(glob) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                sections += 1;
                if sections > 512 {
                    return Err("EditorConfig preview supports up to 512 sections.".into());
                }
                matched = Some(glob::matches(glob, relative)?);
            } else if let Some((k, v)) = line.split_once('=') {
                let key = k.trim().to_ascii_lowercase();
                let value = v.trim();
                match matched {
                    None if key == "root" => root = value.eq_ignore_ascii_case("true"),
                    Some(true) if key != "root" => {
                        let value = match key.as_str() {
                            "indent_style"
                            | "indent_size"
                            | "tab_width"
                            | "charset"
                            | "end_of_line"
                            | "spelling_language"
                            | "trim_trailing_whitespace"
                            | "insert_final_newline" => value.to_ascii_lowercase(),
                            _ => value.to_owned(),
                        };
                        layer.insert(key, value);
                    }
                    _ => {}
                }
            }
        }
        layers.push(layer);
        if root {
            break;
        }
    }
    let mut out = Settings::new();
    for l in layers.into_iter().rev() {
        out.extend(l)
    }
    out.retain(|_, v| !v.eq_ignore_ascii_case("unset"));
    // Derive defaults only after the child overrides have been merged.
    if out.get("indent_style").is_some_and(|v| v == "tab") {
        out.entry("indent_size".into())
            .or_insert_with(|| "tab".into());
    }
    if let Some(step) = out.get("indent_size") {
        if step == "tab" {
            if let Some(width) = out.get("tab_width").filter(|w| valid_width(w).is_some()) {
                out.insert("indent_size".into(), width.clone());
            }
        } else if valid_width(step).is_some() {
            let width = step.clone();
            out.entry("tab_width".into()).or_insert(width);
        }
    }
    if out.is_empty() {
        return Err("No matching EditorConfig rules found.".into());
    }
    Ok(out)
}
fn valid_width(width: &str) -> Option<usize> {
    width.parse::<usize>().ok().filter(|n| (1..=16).contains(n))
}

// The grammar is a two-letter language optionally followed by a two-letter region.
// Do not forward arbitrary project values to the OS spelling service.
pub fn spelling_language(file: &Path) -> Option<String> {
    let mut settings = settings(file).ok()?;
    let code = settings.remove("spelling_language")?;
    let pair = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic());
    match code.split_once('-') {
        Some((lang, region)) if pair(lang) && pair(region) => {
            Some(format!("{lang}-{}", region.to_ascii_uppercase()))
        }
        None if pair(&code) => Some(code),
        _ => None,
    }
}

fn indentation(settings: &Settings, current: Indent) -> Option<Indent> {
    let size = |key: &str| valid_width(settings.get(key)?);
    let step = size("indent_size");
    let explicit_tab = size("tab_width");
    let follow_tab = settings.get("indent_size").is_some_and(|s| s == "tab");
    if step.is_none()
        && explicit_tab.is_none()
        && !matches!(
            settings.get("indent_style").map(String::as_str),
            Some("tab" | "space")
        )
        && !follow_tab
    {
        return None;
    }
    let tab = explicit_tab.or(step).unwrap_or(current.tab_width);
    let style = match settings.get("indent_style").map(String::as_str) {
        Some("tab") => Style::Tabs,
        Some("space") => Style::Spaces,
        _ if step.is_some() && current.style == Style::Automatic => Style::Spaces,
        _ => current.style,
    };
    let step = step.unwrap_or(
        if follow_tab || style == Style::Tabs || explicit_tab.is_some() {
            tab
        } else {
            current.step
        },
    );
    Some(Indent::new(style, step, tab))
}

fn charset(settings: &Settings) -> Option<Encoding> {
    match settings.get("charset")?.as_str() {
        "latin1" => Some(Encoding::Latin1),
        "utf-8" => Some(Encoding::Utf8),
        "utf-8-bom" => Some(Encoding::Utf8Bom),
        "utf-16le" => Some(Encoding::Utf16Le),
        "utf-16be" => Some(Encoding::Utf16Be),
        _ => None,
    }
}

// Read the same rule set once for both decoding and indentation on open.
pub fn for_file(file: &Path) -> (Indent, Option<Encoding>) {
    let Ok(rules) = settings(file) else {
        return Default::default();
    };
    (
        indentation(&rules, Indent::default()).unwrap_or_default(),
        charset(&rules),
    )
}

pub fn project_indent(file: &Path) -> Result<Indent, String> {
    indentation(&settings(file)?, Indent::default())
        .ok_or_else(|| "No project indentation rules match this file.".into())
}

pub struct IndentResult {
    pub id: u64,
    pub path: std::path::PathBuf,
    pub initial: Indent,
    pub result: Result<Indent, String>,
}

pub fn preview(
    file: &Path,
    src: &str,
    mut format: Format,
    current: Indent,
) -> Result<(String, Format, Indent), String> {
    let settings = settings(file)?;
    let get = |key: &str| settings.get(key).map_or("", String::as_str);
    let mut out = String::new();
    let rules = indentation(&settings, current).unwrap_or(current);
    let width = rules.tab_width;
    for raw in src.split_inclusive('\n') {
        let line = raw.trim_end_matches('\n');
        let line = if get("trim_trailing_whitespace") == "true" {
            line.trim_end()
        } else {
            line
        };
        let rest = line.trim_start_matches([' ', '\t']);
        let indent = &line[..line.len() - rest.len()];
        let count = indent
            .bytes()
            .fold(0, |n, b| n + if b == b'\t' { width - n % width } else { 1 });
        if count > 2 << 20 {
            return Err("Indentation exceeds preview limit.".into());
        }
        match get("indent_style") {
            "space" => out.push_str(&" ".repeat(count)),
            "tab" => {
                out.push_str(&"\t".repeat(count / width));
                out.push_str(&" ".repeat(count % width));
            }
            _ => out.push_str(indent),
        }
        out.push_str(rest);
        if raw.ends_with('\n') {
            out.push('\n')
        }
        if out.len() > 2 << 20 {
            return Err("Preview exceeds 2 MiB.".into());
        }
    }
    match get("insert_final_newline") {
        "true" if !out.is_empty() && !out.ends_with('\n') => out.push('\n'),
        "false" => out.truncate(out.trim_end_matches('\n').len()),
        _ => {}
    }
    format.line_ending = match get("end_of_line") {
        "lf" => LineEnding::Lf,
        "crlf" => LineEnding::CrLf,
        "cr" => LineEnding::Cr,
        _ => format.line_ending,
    };
    if matches!(get("end_of_line"), "lf" | "crlf" | "cr") {
        format.mixed = false;
    }
    if let Some(encoding) = charset(&settings) {
        format.set_encoding(encoding);
    }
    if out.len() > 2 << 20 {
        return Err("Preview exceeds 2 MiB.".into());
    }
    if format.encoding == Encoding::Latin1 {
        crate::files::validate_encoding(&out, format).map_err(|e| e.to_string())?;
    }
    Ok((out, format, rules))
}
#[test]
fn nested_rules_override_without_touching_disk() {
    let t = tempfile::tempdir().unwrap();
    let sub = t.path().join("src");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(t.path().join(".editorconfig"),"root=true\n[*]\nindent_style=space\nindent_size=4\ntrim_trailing_whitespace=true\ninsert_final_newline=true").unwrap();
    std::fs::write(
        sub.join(".editorconfig"),
        "[*.rs]\nindent_size=2\nend_of_line=crlf\n",
    )
    .unwrap();
    let file = sub.join("lib.rs");
    let (text, f, indent) = preview(&file, "\ta  ", Format::default(), Indent::default()).unwrap();
    assert_eq!(text, "  a\n");
    assert_eq!(indent, Indent::new(Style::Spaces, 2, 2));
    assert_eq!(f.line_ending, LineEnding::CrLf);
    assert!(!file.exists());
}

#[test]
fn latin1_is_explicit_and_requires_representable_text() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join(".editorconfig"),
        "root=true\n[*.txt]\ncharset=latin1\nend_of_line=crlf\n",
    )
    .unwrap();
    let file = root.path().join("example.txt");
    let (input, format, _) = preview(&file, "olé\n", Format::default(), Indent::default()).unwrap();
    assert_eq!(format.encoding, Encoding::Latin1);
    assert_eq!(
        crate::files::encode(&input, format).unwrap().as_ref(),
        b"ol\xe9\r\n"
    );
    assert!(preview(&file, "₹", Format::default(), Indent::default()).is_err());
    assert!(!file.exists());
}

pub struct Preview {
    pub id: u64,
    pub revision: u64,
    pub path: std::path::PathBuf,
    pub format: Format,
    pub indent: Indent,
    pub result: Result<(String, Format, Indent), String>,
}

#[test]
fn child_unset_cancels_inherited_rules_and_respects_numeric_patterns() {
    let project = tempfile::tempdir().unwrap();
    let sub = project.path().join("src");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(project.path().join(".editorconfig"), "root=true\n[src/test{3..5}.{js,ts}]\ntrim_trailing_whitespace=true\nindent_style=space\ntab_width=2\n").unwrap();
    std::fs::write(
        sub.join(".editorconfig"),
        "[test4.ts]\ntrim_trailing_whitespace=unset\n",
    )
    .unwrap();
    let file = sub.join("test4.ts");
    let (result, _, _) =
        preview(&file, "\ttext  \n", Format::default(), Indent::default()).unwrap();
    assert_eq!(result, "  text  \n");
    assert!(
        preview(
            &sub.join("test6.js"),
            "x",
            Format::default(),
            Indent::default()
        )
        .is_err()
    );
    assert!(!file.exists());
}

#[test]
fn spelling_preference_is_scoped_normalized_and_unsettable() {
    let root = tempfile::tempdir().unwrap();
    let sub = root.path().join("src");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(
        root.path().join(".editorconfig"),
        "root=true\n[*.md]\nspelling_language=EN-gb\n",
    )
    .unwrap();
    let file = sub.join("note.md");
    assert_eq!(spelling_language(&file).as_deref(), Some("en-GB"));
    assert!(spelling_language(&sub.join("note.rs")).is_none());
    for value in [
        "unset", "en_US", "en-123", "en-GB-US", "fr-ß", "../", "en--",
    ] {
        std::fs::write(
            sub.join(".editorconfig"),
            format!("[*.md]\nspelling_language={value}"),
        )
        .unwrap();
        assert_eq!(spelling_language(&file), None);
    }
    std::fs::write(sub.join(".editorconfig"), "[*.md]\nspelling_language=DE").unwrap();
    assert_eq!(spelling_language(&file).as_deref(), Some("de"));
}

#[test]
fn sparse_rules_keep_document_width_and_derive_tab_indent() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("test.txt");
    let config = root.path().join(".editorconfig");
    let current = Indent::new(Style::Spaces, 2, 8);
    let format = Format {
        mixed: true,
        ..Default::default()
    };
    std::fs::write(&config, "root=true\n[*]\ntrim_trailing_whitespace=true").unwrap();
    assert_eq!(
        preview(&file, "a  ", format, current).unwrap(),
        ("a".into(), format, current)
    );
    std::fs::write(
        &config,
        "root=true\n[*]\nindent_style=space\nindent_size=tab",
    )
    .unwrap();
    assert_eq!(
        preview(&file, "\ta", format, current).unwrap(),
        ("        a".into(), format, Indent::new(Style::Spaces, 8, 8))
    );
}

#[test]
fn matching_rules_survive_large_sibling_ranges_and_reload() {
    let project = tempfile::tempdir().unwrap();
    let config = project.path().join(".editorconfig");
    let target = project.path().join("app/src/data/step95040.rs");
    std::fs::write(
        &config,
        concat!(
            "\u{feff}ROOT = TruE\r\n[*]\r\nspelling_language = en-GB\r\n",
            "custom = UpperCase\r\n[app**.rs]\r\nindent_style = TaB\r\ntab_width = 8\r\n",
            "[step{-2000000..95040}.rs]\r\nindent_size = 4\r\n",
        ),
    )
    .unwrap();
    assert_eq!(project_indent(&target), Ok(Indent::new(Style::Tabs, 4, 8)));
    let next = target.with_file_name("step95041.rs");
    assert_eq!(project_indent(&next), Ok(Indent::new(Style::Tabs, 8, 8)));
    let unrelated = target.with_file_name("note.md");
    assert_eq!(spelling_language(&unrelated).as_deref(), Some("en-GB"));
    assert_eq!(settings(&unrelated).unwrap()["custom"], "UpperCase");
    assert!(project_indent(&unrelated).is_err());
    std::fs::write(
        &config,
        "root=true\n[*.rs]\nindent_style=space\nindent_size=2",
    )
    .unwrap();
    assert_eq!(
        project_indent(&target),
        Ok(Indent::new(Style::Spaces, 2, 2))
    );
    assert!(!target.exists());
}

#[test]
fn declared_formats_round_trip_only_on_explicit_copy() {
    let project = tempfile::tempdir().unwrap();
    let config = project.path().join(".editorconfig");
    let file = project.path().join("source.txt");
    let input = "café\u{2003}\nsecond\t ";
    std::fs::write(&file, input).unwrap();
    for (charset, encoding) in [
        ("latin1", Encoding::Latin1),
        ("utf-8", Encoding::Utf8),
        ("utf-8-bom", Encoding::Utf8Bom),
        ("utf-16be", Encoding::Utf16Be),
        ("utf-16le", Encoding::Utf16Le),
    ] {
        for (key, ending) in [
            ("lf", LineEnding::Lf),
            ("crlf", LineEnding::CrLf),
            ("cr", LineEnding::Cr),
        ] {
            std::fs::write(&config,format!("root=true\n[*.txt]\ncharset={charset}\nend_of_line={key}\ntrim_trailing_whitespace=true\ninsert_final_newline=true")).unwrap();
            let apply = |text| preview(&file, text, Format::default(), Indent::default()).unwrap();
            assert_eq!(apply("").0, "");
            let (text, format, _) = apply(input);
            assert_eq!(text, "café\nsecond\n");
            assert_eq!((format.encoding, format.line_ending), (encoding, ending));
            let dest = project.path().join(format!("copy-{charset}-{key}.txt"));
            crate::files::save(&dest, None, &text, format).unwrap();
            let copy = crate::files::load(&dest, Some(encoding)).unwrap();
            assert_eq!(copy.text.as_str(), text);
            assert_eq!(copy.format, format);
        }
    }
    std::fs::write(
        &config,
        "root=true\n[*.txt]\ntrim_trailing_whitespace=false\ninsert_final_newline=false",
    )
    .unwrap();
    let (out, _, _) = preview(
        &file,
        &format!("{input}\n\n"),
        Format::default(),
        Indent::default(),
    )
    .unwrap();
    assert_eq!(out, input);
    assert_eq!(std::fs::read_to_string(file).unwrap(), input);
}

#[test]
fn late_rule_wins_in_a_large_project() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tree6/src/main.rs");
    for (name, pattern) in [
        ("ext", "*.format{}"),
        ("folders", "tree{}/**/*.{rs,ts}"),
        ("mixed", "*.{rs,ts,go,java,swift,py}"),
        ("numeric", "run{1..5000000}.ext{}"),
    ] {
        let mut source = String::from("root=true\n");
        for i in 0..511 {
            source.push_str(&format!(
                "[{}]\nindent_size=4\n",
                pattern.replace("{}", &i.to_string())
            ));
        }
        source.push_str("[*.rs]\nindent_size=3\n");
        std::fs::write(dir.path().join(".editorconfig"), source).unwrap();
        let mut samples = Vec::new();
        for _ in 0..6 {
            let start = std::time::Instant::now();
            let rules = project_indent(&file);
            samples.push(start.elapsed());
            assert_eq!(rules.unwrap(), Indent::new(Style::Spaces, 3, 3));
        }
        eprintln!("{name} 512 sections, warm reads {:?}", &samples[1..]);
    }
}
