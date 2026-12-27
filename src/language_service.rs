//! One explicit request at a time, with no server running between requests.
use crate::{actions::Action, files::invalid};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

pub struct Query {
    pub server: PathBuf,
    pub language: String,
    pub path: PathBuf,
    pub root: PathBuf,
    pub source: String,
    pub cursor: usize,
    pub action: Action,
    pub rename: Option<String>,
}

pub enum Answer {
    Location(PathBuf, i32),
    Problems(Vec<(String, i32)>),
    Completions(Vec<(String, std::ops::Range<i32>, String)>),
    Rename(String),
}

pub fn separator(c: char) -> bool {
    !c.is_alphanumeric() && c != '_'
}

pub fn local_words(source: &str, prefix: &str) -> Vec<String> {
    let mut matches = std::collections::BTreeSet::new();
    for word in source.split(separator) {
        if word.len() <= 256 && word.len() > prefix.len() && word.starts_with(prefix) {
            matches.insert(word);
            if matches.len() == 250 {
                break;
            }
        }
    }
    matches.into_iter().map(str::to_owned).collect()
}

fn uri(path: &Path) -> io::Result<String> {
    let text = path
        .to_str()
        .ok_or_else(|| invalid("Choose a UTF-8 file path."))?;
    file_uri(text, cfg!(windows))
}

fn drive_path(text: &str) -> bool {
    matches!(text.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic())
}

fn file_uri(text: &str, windows: bool) -> io::Result<String> {
    let mut url = "file://".to_string();
    let text = if windows {
        // canonicalize() emits verbatim paths on Windows. The prefix is
        // local filesystem syntax and must never appear in an LSP URI.
        let local = text.strip_prefix(r"\\?\").unwrap_or(text);
        if !drive_path(local) {
            return Err(invalid("Choose a file on a local drive."));
        }
        url.push('/');
        local
    } else {
        text
    };
    for ch in text.bytes() {
        match ch {
            b'\\' if windows => url.push('/'),
            b':' | b'/' | b'-' | b'_' | b'.' | b'~' | b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' => {
                url.push(ch as char)
            }
            _ => url.push_str(&format!("%{ch:02X}")),
        }
    }
    Ok(url)
}

fn decoded_uri(uri: &str) -> io::Result<String> {
    let path = uri
        .strip_prefix("file:///")
        .ok_or_else(|| invalid("Only local definitions are supported."))?;
    if path.contains(['?', '#', '\\']) {
        return Err(invalid("Expected a local file URI."));
    }
    let bytes = path.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let value = path
                .get(i + 1..i + 3)
                .filter(|s| s.as_bytes().iter().all(u8::is_ascii_hexdigit))
                .and_then(|s| u8::from_str_radix(s, 16).ok())
                .ok_or_else(|| invalid("Invalid URI escape."))?;
            out.push(value);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1
        }
    }
    let text = String::from_utf8(out).map_err(|_| invalid("Invalid file URI."))?;
    if text.starts_with('/') || text.contains('\0') {
        return Err(invalid("Expected a local file URI."));
    }
    Ok(text)
}

// Servers may lowercase a drive letter and encode its colon as %3A.
// Preserve exact case for the remaining path, including case-sensitive folders.
fn same_document(given: &str, expected: &str, windows: bool) -> bool {
    if given == expected {
        return true;
    }
    if !windows {
        return false;
    }
    let (Ok(a), Ok(b)) = (decoded_uri(given), decoded_uri(expected)) else {
        return false;
    };
    drive_path(&a) && drive_path(&b) && a[..1].eq_ignore_ascii_case(&b[..1]) && a[1..] == b[1..]
}

fn local_path(uri: &str) -> io::Result<PathBuf> {
    let text = decoded_uri(uri)?;
    #[cfg(windows)]
    let path = {
        if !drive_path(&text) {
            return Err(invalid("Choose a file on a local drive."));
        }
        PathBuf::from(text)
    };
    #[cfg(not(windows))]
    let path = PathBuf::from(format!("/{text}"));
    if !path.is_absolute() {
        return Err(invalid("Expected a local absolute path."));
    }
    path.canonicalize()
}

fn write(out: &mut impl Write, message: Value) -> io::Result<()> {
    let text = message.to_string();
    write!(out, "Content-Length: {}\r\n\r\n{text}", text.len())?;
    out.flush()
}
fn read(input: &mut impl BufRead) -> io::Result<Value> {
    let mut length = None;
    let mut budget = 4096;
    loop {
        let mut header = String::new();
        let n = Read::by_ref(input).take(budget).read_line(&mut header)?;
        if n == 0 {
            return Err(invalid(
                "Language server disconnected or sent an invalid header.",
            ));
        }
        budget -= n as u64;
        if header.trim().is_empty() {
            break;
        }
        if let Some((key, value)) = header.split_once(':')
            && key.eq_ignore_ascii_case("Content-Length")
        {
            length = value.trim().parse::<usize>().ok()
        }
    }
    let n = length
        .filter(|&n| n <= 4 << 20)
        .ok_or_else(|| invalid("Invalid language server response length."))?;
    let mut data = vec![0; n];
    input.read_exact(&mut data)?;
    serde_json::from_slice(&data).map_err(io::Error::other)
}

fn receive(
    input: &mut impl BufRead,
    out: &mut impl Write,
    wanted: i32,
    url: &str,
) -> io::Result<Value> {
    for _ in 0..256 {
        let msg = read(input)?;
        if let Some(method) = msg["method"].as_str() {
            if wanted == 0
                && method == "textDocument/publishDiagnostics"
                && msg["params"]["uri"]
                    .as_str()
                    .is_some_and(|u| same_document(u, url, cfg!(windows)))
            {
                return Ok(msg["params"]["diagnostics"].clone());
            }
            if !msg["id"].is_null() {
                write(
                    out,
                    json!({"jsonrpc":"2.0","id":msg["id"],"error":{"code":-32601,"message":"Unsupported client request"}}),
                )?;
            }
        } else if msg["id"] == wanted {
            if let Some(error) = msg["error"]["message"].as_str() {
                return Err(invalid(error));
            }
            return Ok(msg["result"].clone());
        }
    }
    Err(invalid("Too many server notifications."))
}

fn offsets(source: &str, span: &Value) -> io::Result<std::ops::Range<i32>> {
    let position = |point: &Value| -> Option<i32> {
        let number = point["line"].as_u64()? as usize;
        let mut col = point["character"].as_u64()? as usize;
        let mut offset = if number == 0 {
            0
        } else {
            memchr::memchr_iter(b'\n', source.as_bytes()).nth(number - 1)? + 1
        };
        for c in source[offset..].chars() {
            if col == 0 {
                break;
            }
            if c == '\n' {
                return None;
            }
            col = col.checked_sub(c.len_utf16())?;
            offset += c.len_utf8();
        }
        (col == 0).then_some(offset as i32)
    };
    let r = position(&span["start"])
        .zip(position(&span["end"]))
        .filter(|(a, b)| a <= b)
        .ok_or_else(|| invalid("Invalid server edit range."))?;
    Ok(r.0..r.1)
}

fn answer(q: &Query, url: &str, result: Value) -> io::Result<Answer> {
    let line = |loc: &Value| {
        loc["line"]
            .as_i64()
            .and_then(|line| i32::try_from(line).ok())
            .and_then(|line| line.checked_add(1))
            .filter(|&n| n > 0)
            .ok_or_else(|| invalid("No source location."))
    };
    let list = || {
        result
            .as_array()
            .ok_or_else(|| invalid("The server returned no results."))
    };
    match q.action {
        Action::Definition => {
            let loc = if result.is_array() {
                &result[0]
            } else {
                &result
            };
            let path = local_path(
                loc["uri"]
                    .as_str()
                    .ok_or_else(|| invalid("No definition found."))?,
            )?;
            if !path.starts_with(&q.root) || !path.is_file() {
                return Err(invalid("The definition lies outside the open project."));
            }
            Ok(Answer::Location(path, line(&loc["range"]["start"])?))
        }
        Action::Diagnostics => {
            let mut rows = Vec::new();
            for problem in list()?.iter().take(250) {
                let n = line(&problem["range"]["start"])?;
                let message = problem["message"]
                    .as_str()
                    .unwrap_or("Diagnostic")
                    .lines()
                    .next()
                    .unwrap_or_default();
                rows.push((format!("Line {n}   ·   {message}"), n));
            }
            Ok(Answer::Problems(rows))
        }
        Action::CompleteSymbol => {
            let entries = result["items"]
                .as_array()
                .or_else(|| result.as_array())
                .ok_or_else(|| invalid("No completions."))?;
            let prefix = &q.source[..q.cursor];
            let start = prefix
                .rfind(|ch: char| !ch.is_alphanumeric() && ch != '_')
                .map_or(0, |pos| {
                    pos + prefix[pos..].chars().next().unwrap().len_utf8()
                });
            let mut rows = Vec::new();
            for item in entries.iter().take(250) {
                if item["insertTextFormat"] == 2 || !item["additionalTextEdits"].is_null() {
                    continue;
                }
                let Some(label) = item["label"].as_str() else {
                    continue;
                };
                let (range, value) = if item["textEdit"].is_object() {
                    let edit = &item["textEdit"];
                    let range = if edit["range"].is_null() {
                        &edit["replace"]
                    } else {
                        &edit["range"]
                    };
                    (
                        offsets(&q.source, range)?,
                        edit["newText"]
                            .as_str()
                            .ok_or_else(|| invalid("Invalid completion."))?,
                    )
                } else {
                    (
                        start as i32..q.cursor as i32,
                        item["insertText"].as_str().unwrap_or(label),
                    )
                };
                if !value.contains('\0')
                    && range.start <= q.cursor as i32
                    && range.end >= q.cursor as i32
                {
                    rows.push((label.to_owned(), range, value.to_owned()));
                }
            }
            Ok(Answer::Completions(rows))
        }
        _ => {
            let map = result["changes"]
                .as_object()
                .ok_or_else(|| invalid("The server did not provide a single-document rename."))?;
            let (_, edits) = map
                .iter()
                .next()
                .filter(|(path, _)| map.len() == 1 && same_document(path, url, cfg!(windows)))
                .ok_or_else(|| invalid("Rename spans other files. No changes applied."))?;
            let changes = edits
                .as_array()
                .ok_or_else(|| invalid("Invalid rename edits."))?;
            if changes.len() > 5000 {
                return Err(invalid("Use a rename under 5,000 edits."));
            }
            let mut ranges = Vec::new();
            for edit in changes {
                let value = edit["newText"]
                    .as_str()
                    .ok_or_else(|| invalid("Invalid edit."))?;
                if Some(value) != q.rename.as_deref() {
                    return Err(invalid("Unexpected rename replacement."));
                }
                ranges.push(offsets(&q.source, &edit["range"])?);
            }
            ranges.sort_by_key(|r| r.start);
            let mut result = String::new();
            let mut previous = 0;
            for range in ranges {
                if range.start < previous || range.is_empty() {
                    return Err(invalid("Overlapping edits."));
                }
                result.push_str(&q.source[previous as usize..range.start as usize]);
                result.push_str(q.rename.as_ref().unwrap());
                previous = range.end;
            }
            result.push_str(&q.source[previous as usize..]);
            Ok(Answer::Rename(result))
        }
    }
}

fn serve(q: Query, input: impl Read, mut out: impl Write) -> io::Result<Answer> {
    let mut input = BufReader::new(input);
    let url = uri(&q.path)?;
    write(
        &mut out,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":std::process::id(),"rootUri":uri(&q.root)?,"capabilities":{"general":{"positionEncodings":["utf-16"]},"textDocument":{"publishDiagnostics":{},"completion":{"completionItem":{"snippetSupport":false}}}}}}),
    )?;
    receive(&mut input, &mut out, 1, &url)?;
    write(
        &mut out,
        json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
    )?;
    write(
        &mut out,
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":url,"languageId":q.language,"version":1,"text":q.source}}}),
    )?;
    if q.action == Action::Diagnostics {
        return answer(&q, &url, receive(&mut input, &mut out, 0, &url)?);
    }
    let prefix = &q.source[..q.cursor];
    let mut params = json!({"textDocument":{"uri":url},"position":{"line":memchr::memchr_iter(b'\n',prefix.as_bytes()).count(),"character":prefix.rsplit('\n').next().unwrap().encode_utf16().count()}});
    let method = match q.action {
        Action::Definition => "textDocument/definition",
        Action::CompleteSymbol => "textDocument/completion",
        _ => {
            params["newName"] = json!(q.rename);
            "textDocument/rename"
        }
    };
    write(
        &mut out,
        json!({"jsonrpc":"2.0","id":2,"method":method,"params":params}),
    )?;
    answer(&q, &url, receive(&mut input, &mut out, 2, &url)?)
}

pub fn run(query: Query) -> io::Result<Answer> {
    let mut cmd = Command::new(&query.server);
    if query
        .server
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.ends_with("langserver") || s == "typescript-language-server")
    {
        cmd.arg("--stdio");
    }
    let mut child = cmd
        .current_dir(&query.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let input = child.stdout.take().unwrap();
    let output = child.stdin.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(serve(query, input, output));
    });
    let result = rx
        .recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|_| {
            Err(invalid(
                "Language server did not respond within ten seconds.",
            ))
        });
    let _ = child.kill();
    let _ = child.wait();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_document_identity_preserves_drive_scope_and_case() {
        let url = file_uri(r"\\?\C:\Project Files\東京#1.cpp", true).unwrap();
        assert_eq!(url, "file:///C:/Project%20Files/%E6%9D%B1%E4%BA%AC%231.cpp");
        let alias = url.replace("C:", "c%3a");
        assert!(same_document(&alias, &url, true));
        assert!(!same_document(&alias, &url, false));
        for other in [
            url.replace("C:", "D:"),
            url.to_lowercase(),
            url.replace("///", "//remote/"),
        ] {
            assert!(!same_document(&other, &url, true));
        }
        for path in [
            r"\\server\share\a.cpp",
            r"\\?\UNC\server\share",
            "C:rel.cpp",
            r"\\.\pipe\test",
        ] {
            assert!(file_uri(path, true).is_err());
        }
    }

    #[test]
    fn file_uri_round_trips_escaped_local_names() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("東京 #50%.cpp");
        std::fs::write(&file, b"").unwrap();
        let file = file.canonicalize().unwrap();
        assert_eq!(local_path(&uri(&file).unwrap()).unwrap(), file);
        for uri in [
            "file://remote/a",
            "file:////remote",
            "file:///%2Fshare",
            "file:///%00",
            "file:///%+f",
            "file:///a?b",
        ] {
            assert!(decoded_uri(uri).is_err());
        }
    }

    #[test]
    fn local_completion_skips_duplicates_and_the_typed_prefix() {
        assert_eq!(
            local_words("a.東京駅 東京語 東京駅 東京 東京_東", "東京"),
            ["東京_東", "東京語", "東京駅"]
        );
    }
    #[test]
    #[ignore = "Needs a local clangd executable"]
    fn native_clangd_reports_syntax_errors() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("test case 東京.cpp");
        let source = "int main() { return missing_name; }".to_string();
        std::fs::write(&path, &source).unwrap();
        let query = Query {
            path,
            source,
            root,
            language: "cpp".into(),
            action: Action::Diagnostics,
            cursor: 0,
            rename: None,
            server: std::env::var_os("AIREDIT_TEST_CLANGD")
                .map(PathBuf::from)
                .unwrap_or_else(|| "clangd".into()),
        };
        let Answer::Problems(rows) = run(query).unwrap() else {
            panic!("Missing diagnostic response")
        };
        assert!(
            rows.iter()
                .any(|(message, line)| *line == 1 && message.contains("missing_name"))
        );
    }

    #[test]
    fn utf16_ranges_reject_partial_glyphs() {
        let location = |col| json!({"line":1,"character":col});
        let text = "fn\n𝕬bc";
        assert_eq!(
            offsets(text, &json!({"start":location(2),"end":location(4)})).unwrap(),
            7..9
        );
        assert!(offsets(text, &json!({"start":location(1),"end":location(4)})).is_err());
    }
    #[test]
    fn framed_messages_count_bytes() {
        let mut bytes = Vec::new();
        write(&mut bytes, json!({"result":"λ"})).unwrap();
        assert_eq!(
            read(&mut std::io::Cursor::new(bytes)).unwrap()["result"],
            "λ"
        );
    }
}
