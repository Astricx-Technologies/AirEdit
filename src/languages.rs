mod comments;
mod editing;

use crate::icons::FileIcon;
pub(crate) use editing::Insertion;

pub struct Language {
    pub name: &'static str,
    pub grammar: &'static str,
    pub extensions: &'static [&'static str],
    pub filenames: &'static [&'static str],
    pub icon: FileIcon,
    pub comment: Option<&'static str>,
}

impl Language {
    /// Keep dialects distinct in session-only server bindings and didOpen.
    pub fn server_id(&self, name: &str) -> String {
        let ext = name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .unwrap_or_default();
        match (self.name, ext.as_str()) {
            ("Plain Text", _) => "plaintext",
            ("Bash", _) => "shellscript",
            ("Batch", _) => "bat",
            ("C++", _) => "cpp",
            ("C#", _) => "csharp",
            ("CSS", "scss") => "scss",
            ("CSS", "less") => "less",
            ("JavaScript", "jsx") => "javascriptreact",
            ("TypeScript", "tsx") => "typescriptreact",
            ("JSON", "jsonc") => "jsonc",
            ("JSON", "jsonl" | "ndjson") => "jsonl",
            ("XML", "xsl" | "xslt") => "xsl",
            ("PL/SQL", _) => "plsql",
            _ => return self.name.to_ascii_lowercase(),
        }
        .into()
    }

    /// Use only built-in, single-document formatters. Pretty-printing a
    /// newline-delimited record would change its file format.
    pub fn formatter(&self, filename: &str) -> Option<crate::tools::Tool> {
        use crate::tools::Tool;
        match self.name {
            "JSON"
                if !filename.rsplit_once('.').is_some_and(|(_, ext)| {
                    ["jsonl", "ndjson", "jsonc"]
                        .iter()
                        .any(|e| ext.eq_ignore_ascii_case(e))
                }) =>
            {
                Some(Tool::JsonFormat)
            }
            "SQL" => Some(Tool::SqlFormat),
            "XML" => Some(Tool::XmlFormat),
            _ => None,
        }
    }
}

macro_rules! language {
    ($name:literal, $grammar:literal, $icon:ident, $comment:expr, [$($ext:literal),*], [$($file:literal),*]) => {
        Language { name: $name, grammar: $grammar, extensions: &[$($ext),*],
            filenames: &[$($file),*], icon: FileIcon::$icon, comment: $comment }
    };
}

pub static ALL: &[Language] = &[
    language!("Plain Text", "Plain Text", Document, None, ["txt"], []),
    language!(
        "Bash",
        "Shell-Unix-Generic",
        Shell,
        Some("#"),
        ["sh", "bash", "zsh", "fish"],
        [".bashrc", ".bash_profile", ".zshrc", ".zprofile"]
    ),
    language!(
        "Batch",
        "Batch File",
        Shell,
        Some("REM"),
        ["bat", "cmd"],
        []
    ),
    language!("C", "C", C, Some("//"), ["c", "h"], []),
    language!(
        "C++",
        "C++",
        Cpp,
        Some("//"),
        ["cc", "cpp", "cxx", "hpp", "hh", "hxx"],
        []
    ),
    language!("C#", "C#", CSharp, Some("//"), ["cs"], []),
    language!("CSS", "CSS", Css, None, ["css", "scss", "sass", "less"], []),
    language!(
        "Dockerfile",
        "Dockerfile",
        Docker,
        Some("#"),
        ["dockerfile"],
        ["dockerfile", "containerfile"]
    ),
    language!("Dart", "Java", Document, Some("//"), ["dart"], []),
    language!(
        "INI",
        "INI",
        Settings,
        Some(";"),
        ["ini", "cfg"],
        [".editorconfig"]
    ),
    language!(
        "Environment",
        "Shell-Unix-Generic",
        Settings,
        Some("#"),
        ["env"],
        [".env"]
    ),
    language!("Properties", "INI", Settings, Some("#"), ["properties"], []),
    language!(
        "Configuration",
        "INI",
        Settings,
        Some("#"),
        ["conf", "config"],
        []
    ),
    language!("Svelte", "HTML", Html, None, ["svelte"], []),
    language!("Vue", "HTML", Html, None, ["vue"], []),
    language!("Go", "Go", Go, Some("//"), ["go"], []),
    language!(
        "Gradle",
        "Groovy",
        Gradle,
        Some("//"),
        ["gradle"],
        ["build.gradle.kts", "settings.gradle.kts"]
    ),
    language!(
        "Groovy",
        "Groovy",
        Groovy,
        Some("//"),
        ["groovy", "gvy"],
        ["jenkinsfile"]
    ),
    language!("HTML", "HTML", Html, None, ["html", "htm", "xhtml"], []),
    language!("Java", "Java", Java, Some("//"), ["java"], []),
    language!(
        "JavaScript",
        "JavaScript",
        JavaScript,
        Some("//"),
        ["js", "mjs", "cjs", "jsx"],
        []
    ),
    language!(
        "JSON",
        "JSON",
        Json,
        None,
        ["json", "jsonc", "jsonl", "ndjson"],
        []
    ),
    language!(
        "JSP",
        "Java Server Page (JSP)",
        Jsp,
        None,
        ["jsp", "jspx"],
        []
    ),
    language!("Kotlin", "Kotlin", Kotlin, Some("//"), ["kt", "kts"], []),
    language!("Log", "Plain Text", Log, None, ["log", "stacktrace"], []),
    language!("Lua", "Lua", Lua, Some("--"), ["lua"], []),
    language!(
        "Makefile",
        "Makefile",
        Make,
        Some("#"),
        ["mk"],
        ["makefile", "gnumakefile"]
    ),
    language!(
        "Markdown",
        "Markdown",
        Markdown,
        None,
        ["md", "markdown", "mdx"],
        []
    ),
    language!("Perl", "Perl", Perl, Some("#"), ["pl", "pm"], []),
    language!("PHP", "PHP", Php, Some("//"), ["php", "phtml"], []),
    language!(
        "PL/SQL",
        "SQL",
        Database,
        Some("--"),
        ["pls", "pks", "pkb", "plsql"],
        []
    ),
    language!(
        "PowerShell",
        "PowerShell",
        PowerShell,
        Some("#"),
        ["ps1", "psm1", "psd1"],
        []
    ),
    language!(
        "Python",
        "Python",
        Python,
        Some("#"),
        ["py", "pyw", "pyi"],
        []
    ),
    language!(
        "Ruby",
        "Ruby",
        Ruby,
        Some("#"),
        ["rb"],
        ["gemfile", "rakefile"]
    ),
    language!("Rust", "Rust", Rust, Some("//"), ["rs"], []),
    language!("Scala", "Scala", Scala, Some("//"), ["scala", "sbt"], []),
    language!("SQL", "SQL", Database, Some("--"), ["sql", "psql"], []),
    language!("Swift", "Swift", Swift, Some("//"), ["swift"], []),
    language!("TOML", "", Toml, Some("#"), ["toml"], []),
    language!(
        "TypeScript",
        "TypeScript",
        TypeScript,
        Some("//"),
        ["ts", "tsx", "mts", "cts"],
        []
    ),
    language!(
        "XML",
        "XML",
        Xml,
        None,
        ["xml", "xsd", "xsl", "xslt", "svg"],
        []
    ),
    language!("YAML", "YAML", Yaml, Some("#"), ["yml", "yaml"], []),
];

pub fn dialect<'a>(mode: &'a str, filename: &str) -> &'a str {
    let Some((_, ext)) = filename.rsplit_once('.') else {
        return mode;
    };
    match (mode, ext.to_ascii_lowercase().as_str()) {
        ("JSON", "jsonl") => "JSONL",
        ("JSON", "ndjson") => "NDJSON",
        ("JSON", "jsonc") => "JSONC",
        ("JavaScript", "jsx") => "JSX",
        ("TypeScript", "tsx") => "TSX",
        ("CSS", "less") => "Less",
        ("CSS", "scss") => "SCSS",
        ("CSS", "sass") => "Sass",
        ("Markdown", "mdx") => "MDX",
        ("XML", "svg") => "SVG",
        ("XML", "xsd") => "XSD",
        ("XML", "xsl" | "xslt") => "XSLT",
        ("Plain Text", "csv") => "CSV",
        ("Plain Text", "tsv") => "TSV",
        _ => mode,
    }
}
pub fn detect(filename: &str) -> &'static Language {
    let lower = filename.to_ascii_lowercase();
    if lower.starts_with(".env.") {
        return named("Environment").unwrap();
    }
    let (stem, extension) = lower.rsplit_once('.').unwrap_or((&lower, ""));
    ALL.iter()
        .find(|language| {
            language.filenames.contains(&lower.as_str())
                || matches!(language.name, "Dockerfile" | "Makefile")
                    && language.filenames.contains(&stem)
        })
        .or_else(|| {
            ALL.iter()
                .find(|language| language.extensions.contains(&extension))
        })
        .unwrap_or(&ALL[0])
}

pub fn named(name: &str) -> Option<&'static Language> {
    if name == "Shell-Unix-Generic" {
        return ALL.iter().find(|language| language.name == "Bash");
    }
    ALL.iter().find(|language| language.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_modes_and_display_names_preserve_dialect_rules() {
        for (file, mode) in [
            (".ENV.local", "Environment"),
            (".env", "Environment"),
            ("a.INI", "INI"),
            ("build.properties", "Properties"),
            ("app.conf", "Configuration"),
            ("app.Dart", "Dart"),
            ("App.Vue", "Vue"),
            ("App.svelte", "Svelte"),
            ("x.JSONL", "JSONL"),
            ("y.NDJSON", "NDJSON"),
            ("a.jsonc", "JSONC"),
            ("a.TSX", "TSX"),
        ] {
            assert_eq!(dialect(detect(file).name, file), mode);
        }
        assert_eq!(dialect("Plain Text", "a.jsonc"), "Plain Text");
    }
    #[test]
    fn server_ids_follow_language_and_dialect_including_manual_override() {
        for (file, id) in [
            ("App.JSX", "javascriptreact"),
            ("App.tsx", "typescriptreact"),
            ("Cargo.toml", "toml"),
            ("launch.jsonc", "jsonc"),
            ("logs.ndjson", "jsonl"),
            ("setup.sh", "shellscript"),
            ("setup.BAT", "bat"),
            ("check.Cmd", "bat"),
            ("readme.txt", "plaintext"),
            ("a.h", "c"),
            ("base.scss", "scss"),
            ("hello.cs", "csharp"),
            ("hello.cpp", "cpp"),
        ] {
            assert_eq!(detect(file).server_id(file), id);
        }
        assert_eq!(named("Python").unwrap().server_id("App.tsx"), "python");
    }

    #[test]
    fn batch_uses_the_bundled_grammar_and_round_trips_comments() {
        let batch = detect("build.BaT");
        assert_eq!(batch.name, "Batch");
        let line = "  echo Hello %USERNAME%";
        let commented = batch.toggle_comment("build.bat", line).unwrap();
        assert_eq!(commented, "  REM echo Hello %USERNAME%");
        assert_eq!(batch.toggle_comment("build.bat", &commented).unwrap(), line);
        assert_eq!(
            batch.toggle_comment("x.cmd", "remote").unwrap(),
            "REM remote"
        );
        assert_eq!(batch.toggle_comment("x.cmd", "rem text").unwrap(), "text");
        let styles = crate::syntax::highlight("REM comment\necho hello\n", batch.name);
        assert_eq!(styles[0], b'B'); // REM is a command in the Batch grammar.
        assert_eq!(styles[4], b'D');
    }

    #[test]
    fn recognizes_language_and_comment_rules() {
        assert_eq!(detect("index.JSP").name, "JSP");
        assert_eq!(detect("schema.PKB").name, "PL/SQL");
        assert_eq!(detect("build.gradle.kts").name, "Gradle");
        assert_eq!(detect("Dockerfile.dev").name, "Dockerfile");
        assert_eq!(detect("lib.rs").comment, Some("//"));
        assert_eq!(named("Shell-Unix-Generic").unwrap().name, "Bash");
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct ProjectRule {
    pub root: std::path::PathBuf,
    pub extension: String,
    pub language: String,
}

pub fn mapped(rules: &[ProjectRule], path: &std::path::Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?;
    let rule = rules
        .iter()
        .filter(|rule| {
            rule.root.is_absolute()
                && path.starts_with(&rule.root)
                && ext.eq_ignore_ascii_case(&rule.extension)
        })
        .max_by_key(|rule| rule.root.components().count())?;
    named(&rule.language).map(|language| language.name)
}
#[test]
fn extension_mapping_is_scoped_and_most_specific_wins() {
    let base = std::env::temp_dir();
    let rules = [
        ProjectRule {
            root: base.join("demo"),
            extension: "h".into(),
            language: "C++".into(),
        },
        ProjectRule {
            root: base.join("demo/lib"),
            extension: "h".into(),
            language: "C".into(),
        },
    ];
    assert_eq!(mapped(&rules, &base.join("demo/example.H")), Some("C++"));
    assert_eq!(mapped(&rules, &base.join("demo/lib/example.h")), Some("C"));
    assert_eq!(mapped(&rules, &base.join("demo2/example.h")), None);
}
