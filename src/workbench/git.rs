mod changes;
mod history;
use super::{Line, Mark};
pub(super) use changes::ChangePage;
pub(super) use history::HistoryPage;
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
};

const OUTPUT_LIMIT: u64 = 2 * 1024 * 1024;
pub(super) const CHANGE_LIMIT: usize = 1000;

#[derive(Clone, Debug)]
pub struct Repo {
    pub root: PathBuf,
    pub branch: String,
}

pub struct Opening {
    pub repo: Repo,
    pub file: Option<PathBuf>,
    pub result: ResultData,
}

pub fn opening(
    repo: Repo,
    history: bool,
    file: Option<&Path>,
    scoped: bool,
) -> Result<Opening, String> {
    let file = file.and_then(|path| {
        // Git resolves the worktree root. Resolve aliases such as /var -> /private/var
        // on the parent only, so a tracked symlink keeps its own history.
        let directory = path.parent()?.canonicalize().ok()?;
        Some(
            directory
                .strip_prefix(&repo.root)
                .ok()?
                .join(path.file_name()?),
        )
    });
    if scoped && file.is_none() {
        return Err("This file is outside the selected repository.".to_owned());
    }
    let request = if history {
        Request::History {
            branch: repo.branch.clone(),
            query: String::new(),
            path: if scoped { file.clone() } else { None },
        }
    } else {
        ChangePage::default().refresh(None)
    };
    let result = execute(&repo, &request)?;
    Ok(Opening { repo, file, result })
}

#[derive(Clone, Debug)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub subject: String,
    pub author: String,
    pub date: String,
    pub day: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: PathBuf,
    pub status: char,
    pub staged: bool,
    pub stats: Option<Stats>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stats {
    Text { added: usize, removed: usize },
    Binary,
}

#[derive(Default)]
pub struct Overview {
    pub branches: Vec<String>,
    pub revision: String,
    pub commits: Vec<Commit>,
    pub(super) page: Option<Box<HistoryPage>>,
    pub selection: FileSelection,
    pub(super) changes: Option<Box<ChangePage>>,
}

#[derive(Default)]
pub struct FileSelection {
    pub files: Vec<File>,
    pub initial: Option<(usize, Result<Patch, String>)>,
    pub(super) differences: Vec<usize>,
}

#[derive(Clone, Default)]
pub struct Patch {
    pub lines: Vec<Line>,
    pub positions: Vec<usize>,
    header: String,
    hunks: Vec<String>,
}

#[derive(Clone)]
pub enum Request {
    Changes(Box<changes::Load>),
    History {
        branch: String,
        query: String,
        path: Option<PathBuf>,
    },
    HistoryPage(Box<HistoryPage>),
    CommitDetail(String, Option<PathBuf>),
    Patch {
        file: File,
        commit: Option<String>,
    },
    StageAll,
    StageFile(File),
    StageHunk {
        file: File,
        patch: Arc<Patch>,
        hunk: usize,
    },
    Commit(String),
}

pub enum ResultData {
    Overview(Overview),
    CommitDetail(String, FileSelection),
    Patch(File, Patch),
    Changed,
}

fn command(root: &Path) -> Command {
    let mut git = Command::new("git");
    git.current_dir(root)
        .args(["--no-pager", "--literal-pathspecs", "-c", "color.ui=false"])
        .env("GIT_TERMINAL_PROMPT", "0");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        git.creation_flags(0x08000000);
    }
    git
}

fn run(
    root: &Path,
    args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    input: Option<&str>,
) -> Result<String, String> {
    let mut error_file = tempfile::tempfile().map_err(|e| e.to_string())?;
    let stderr = error_file.try_clone().map_err(|e| e.to_string())?;
    let mut child = command(root)
        .args(args)
        .stderr(Stdio::from(stderr))
        .stdout(Stdio::piped())
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .spawn()
        .map_err(|error| format!("Could not start Git: {error}"))?;
    if let Some(input) = input
        && let Some(mut stdin) = child.stdin.take()
        && let Err(error) = stdin.write_all(input.as_bytes())
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error.to_string());
    }
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .expect("Git stdout")
        .take(OUTPUT_LIMIT + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() as u64 > OUTPUT_LIMIT {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|error| error.to_string())?;
    read.map_err(|error| error.to_string())?;
    if bytes.len() as u64 > OUTPUT_LIMIT {
        return Err("Git view exceeds the 2 MiB output limit.".into());
    }
    if !status.success() {
        use std::io::{Seek, SeekFrom};
        error_file
            .seek(SeekFrom::Start(0))
            .map_err(|error| error.to_string())?;
        let mut stderr = Vec::new();
        error_file
            .take(8192)
            .read_to_end(&mut stderr)
            .map_err(|error| error.to_string())?;
        let message = String::from_utf8_lossy(&stderr).trim().to_owned();
        return Err(if message.is_empty() {
            format!("Git exited with {status}.")
        } else {
            message
        });
    }
    String::from_utf8(bytes)
        .map_err(|_| "This Git output contains paths or source text that are not UTF-8.".into())
}

/// Locate the nearest worktree boundary without launching Git or loading its config.
pub fn worktree(path: &Path) -> Option<PathBuf> {
    let canonical = path.canonicalize().ok()?;
    canonical
        .ancestors()
        .find(|parent| parent.join(".git").symlink_metadata().is_ok())
        .map(Path::to_path_buf)
}

pub fn discover(path: &Path) -> Result<Repo, String> {
    let root = run(path, ["rev-parse", "--show-toplevel"], None)?;
    let root = PathBuf::from(root.trim_end_matches(['\r', '\n']))
        .canonicalize()
        .map_err(|error| format!("Could not open repository folder. {error}"))?;
    let branch = run(&root, ["symbolic-ref", "--quiet", "--short", "HEAD"], None)
        .or_else(|_| run(&root, ["rev-parse", "--short", "HEAD"], None))?;
    Ok(Repo {
        root,
        branch: branch.trim().to_owned(),
    })
}

pub fn execute(repo: &Repo, request: &Request) -> Result<ResultData, String> {
    let root = &repo.root;
    match request {
        Request::Changes(load) => load.execute(root),
        Request::History {
            branch,
            query,
            path,
        } => history::first(root, branch, query, path.as_deref()),
        Request::HistoryPage(page) => history::load(root, page.clone(), Vec::new()),
        Request::CommitDetail(id, path) => Ok(ResultData::CommitDetail(
            id.clone(),
            commit_selection(root, id, path.as_deref())?,
        )),
        Request::Patch { file, commit } => Ok(ResultData::Patch(
            file.clone(),
            Patch::read(root, file, commit.as_deref())?,
        )),
        Request::StageAll => {
            run(root, ["add", "-A", "--", "."], None)?;
            Ok(ResultData::Changed)
        }
        Request::StageFile(file) => {
            // The single-path form only changes the index. It uses the empty
            // tree on an unborn branch, where restore --staged cannot read HEAD.
            // Keep the literal path after -- even when it starts with a dash.
            if file.path.file_name().is_none() {
                return Err("Select a file to change its staging state.".into());
            }
            let (action, option) = if file.staged {
                ("reset", "--quiet")
            } else {
                ("add", "-A")
            };
            run(
                root,
                [
                    OsStr::new(action),
                    OsStr::new(option),
                    OsStr::new("--"),
                    file.path.as_os_str(),
                ],
                None,
            )?;
            Ok(ResultData::Changed)
        }
        Request::StageHunk { file, patch, hunk } => {
            if file.status != 'M' {
                return Err("Stage this file as a whole.".into());
            }
            let latest = Patch::read(root, file, None)?;
            if latest.header != patch.header || latest.hunks != patch.hunks {
                return Err("The patch changed. Refresh before changing the index.".into());
            }
            let hunk = patch.hunks.get(*hunk).ok_or("No text hunk is selected.")?;
            let input = format!("{}{hunk}", patch.header);
            let mut args = vec!["apply", "--cached", "--whitespace=nowarn"];
            if file.staged {
                args.push("--reverse");
            }
            args.push("-");
            run(root, args, Some(&input))?;
            Ok(ResultData::Changed)
        }
        Request::Commit(message) => {
            if message.trim().is_empty() {
                return Err("Enter a commit message.".into());
            }
            run(root, ["commit", "-F", "-"], Some(message))?;
            Ok(ResultData::Changed)
        }
    }
}

// Compute distinguishing components once on the Git worker, never on a
// scroll or a paint. Preserve exact paths for reads and index operations.
pub(super) fn qualified(file: &File) -> String {
    let name = file.path.file_name().unwrap_or_default().to_string_lossy();
    let dir = file
        .path
        .parent()
        .unwrap_or(Path::new(""))
        .to_string_lossy();
    let folder = if dir.is_empty() { "." } else { &dir };
    format!("{name} · {folder}")
}

fn label_differences(files: &[File]) -> Vec<usize> {
    let labels: Vec<_> = files.iter().map(qualified).collect();
    crate::ui::titles::differences(&labels)
}

fn file_selection(
    root: &Path,
    files: Vec<File>,
    commit: Option<&str>,
    preferred: Option<(&Path, bool)>,
) -> FileSelection {
    // Resolve the target before reading a patch. Scoped History can point to a
    // file far down the list. Staging can move the same path to another group.
    let first = preferred
        .and_then(|(path, staged)| {
            files
                .iter()
                .position(|file| file.path == path && file.staged == staged)
                .or_else(|| files.iter().position(|file| file.path == path))
        })
        .or_else(|| (!files.is_empty()).then_some(0));
    let initial = first.map(|index| (index, Patch::read(root, &files[index], commit)));
    let differences = label_differences(&files);
    FileSelection {
        files,
        initial,
        differences,
    }
}

fn commit_selection(root: &Path, id: &str, path: Option<&Path>) -> Result<FileSelection, String> {
    if !valid_commit(id) {
        return Err("Invalid commit.".into());
    }
    let output = run(
        root,
        [
            "diff-tree",
            "--root",
            "--diff-merges=first-parent",
            "--no-ext-diff",
            "--no-textconv",
            "--no-commit-id",
            "--no-renames",
            "--abbrev=8",
            "--raw",
            "--numstat",
            "-z",
            "-r",
            id,
            "--",
        ],
        None,
    )?;
    let files = commit_files(&output)?;
    Ok(file_selection(
        root,
        files,
        Some(id),
        path.map(|p| (p, false)),
    ))
}

// One bounded Git read for both status and line counts. With -z and no
// rename pairing, paths (including newlines and tabs) are literal in both
// sections. Check the association before showing counts against a file.
fn commit_files(output: &str) -> Result<Vec<File>, String> {
    let invalid = "Could not match Git's file list with its change counts.";
    let mut fields = output.split_terminator('\0').peekable();
    let mut files = Vec::new();
    while fields.peek().is_some_and(|field| field.starts_with(':')) {
        let status = fields
            .next()
            .and_then(|raw| raw.chars().last())
            .ok_or(invalid)?;
        let path = fields.next().ok_or(invalid)?.into();
        files.push(File {
            path,
            status,
            staged: false,
            stats: None,
        });
    }
    for file in &mut files {
        let mut stat = fields.next().ok_or(invalid)?.splitn(3, '\t');
        let added = stat.next().ok_or(invalid)?;
        let removed = stat.next().ok_or(invalid)?;
        let path = stat.next().ok_or(invalid)?;
        if file.path.as_os_str() != path {
            return Err(invalid.into());
        }
        file.stats = Some(if added == "-" && removed == "-" {
            Stats::Binary
        } else {
            Stats::Text {
                added: added.parse().map_err(|_| invalid)?,
                removed: removed.parse().map_err(|_| invalid)?,
            }
        });
    }
    if fields.next().is_some() {
        return Err(invalid.into());
    }
    Ok(files)
}

fn valid_commit(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn status(root: &Path) -> Result<Vec<File>, String> {
    let output = run(
        root,
        [
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--no-renames",
            "--",
        ],
        None,
    )?;
    let mut files: Vec<_> = output
        .split_terminator('\0')
        .filter_map(|entry| {
            let row = entry.as_bytes();
            let path = entry.get(3..)?;
            if row.starts_with(b"??") {
                return Some(vec![File {
                    path: path.into(),
                    status: 'A',
                    staged: false,
                    stats: None,
                }]);
            }
            Some(
                [true, false]
                    .into_iter()
                    .zip(&row[..2])
                    .filter(|(_, status)| **status != b' ')
                    .map(|(staged, &status)| File {
                        path: path.into(),
                        status: char::from(status),
                        staged,
                        stats: None,
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect();
    files.sort_by(|a, b| b.staged.cmp(&a.staged).then_with(|| a.path.cmp(&b.path)));
    Ok(files)
}

impl Patch {
    fn read(root: &Path, file: &File, commit: Option<&str>) -> Result<Self, String> {
        if let Some(id) = commit
            && !valid_commit(id)
        {
            return Err("Invalid commit.".into());
        }
        let command = if commit.is_some() { "show" } else { "diff" };
        let mut args: Vec<OsString> = [
            command,
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--no-color",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        if let Some(id) = commit {
            args.extend([
                "--format=".into(),
                "--diff-merges=first-parent".into(),
                id.into(),
            ]);
        } else if file.staged {
            args.push("--cached".into());
        }
        args.extend(["--".into(), file.path.as_os_str().to_owned()]);
        let output = run(root, args, None)?;
        if output.is_empty() && file.status == 'A' && !file.staged && commit.is_none() {
            let target = root.join(&file.path);
            if target.symlink_metadata().is_ok_and(|info| info.is_file()) {
                let text = crate::files::load_limited(&target, None, OUTPUT_LIMIT)
                    .map_err(|e| e.to_string())?
                    .text;
                let lines = text
                    .lines()
                    .enumerate()
                    .map(|(index, text)| Line {
                        old: None,
                        new: Some(index + 1),
                        text: text.into(),
                        style: Vec::new(),
                        mark: Mark::Added,
                    })
                    .collect();
                return Ok(Self {
                    lines,
                    ..Self::default()
                });
            }
        }
        Ok(Self::parse(&output, &file.path))
    }

    fn parse(text: &str, path: &Path) -> Self {
        let mut patch = Self::default();
        let mut hunk = None;
        let mut old = 0;
        let mut new = 0;
        for line in text.split_inclusive('\n') {
            if line.starts_with("@@ ") {
                let mut fields = line.split_whitespace().skip(1);
                old = hunk_start(fields.next());
                new = hunk_start(fields.next());
                patch.positions.push(patch.lines.len());
                patch.lines.push(Line {
                    old: None,
                    new: None,
                    text: line.trim_end().into(),
                    style: Vec::new(),
                    mark: Mark::Header,
                });
                patch.hunks.push(line.into());
                hunk = Some(patch.hunks.len() - 1);
                continue;
            }
            let Some(hunk) = hunk else {
                patch.header.push_str(line);
                continue;
            };
            patch.hunks[hunk].push_str(line);
            let (mark, old_line, new_line) = match line.as_bytes().first() {
                Some(b' ') => (Mark::Normal, Some(old), Some(new)),
                Some(b'+') => (Mark::Added, None, Some(new)),
                Some(b'-') => (Mark::Removed, Some(old), None),
                _ => continue,
            };
            old += usize::from(old_line.is_some());
            new += usize::from(new_line.is_some());
            patch.lines.push(Line {
                old: old_line,
                new: new_line,
                text: line[1..].trim_end_matches(['\n', '\r']).to_owned(),
                style: Vec::new(),
                mark,
            });
        }
        if patch.lines.is_empty() && !text.is_empty() {
            patch.lines.push(Line {
                old: None,
                new: None,
                text: "Binary or metadata-only change".into(),
                style: Vec::new(),
                mark: Mark::Header,
            });
        }
        let source: String = patch
            .lines
            .iter()
            .map(|line| {
                format!(
                    "{}\n",
                    if line.mark == Mark::Header {
                        ""
                    } else {
                        &line.text
                    }
                )
            })
            .collect();
        if source.len() <= crate::syntax::MAX_STYLED_BYTES {
            let styles = crate::syntax::Highlighter::default().compute(
                0,
                crate::syntax::guess(Some(path)),
                source,
            );
            let mut offset = 0;
            for line in &mut patch.lines {
                if line.mark == Mark::Header {
                    offset += 1;
                    continue;
                }
                let end = offset + line.text.len();
                line.style = styles[offset..end].to_vec();
                offset = end + 1;
            }
        }
        patch
    }
}

fn hunk_start(field: Option<&str>) -> usize {
    field
        .and_then(|number| number.get(1..)?.split(',').next()?.parse().ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, Repo) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        run(root, ["init", "--initial-branch=main"], None).unwrap();
        run(root, ["config", "user.name", "AirEdit Test"], None).unwrap();
        run(root, ["config", "user.email", "test@example.invalid"], None).unwrap();
        run(root, ["config", "commit.gpgsign", "false"], None).unwrap();
        run(root, ["config", "core.autocrlf", "false"], None).unwrap();
        let repo = discover(root).unwrap();
        (temp, repo)
    }

    #[test]
    fn changes_retain_the_full_count_and_unstaged_state_beyond_the_view_limit() {
        let mut entries = vec![
            File {
                path: "sample".into(),
                staged: true,
                status: 'M',
                stats: None,
            };
            CHANGE_LIMIT + 1
        ];
        entries.last_mut().unwrap().staged = false;
        let summary = ChangePage::new(entries);
        assert_eq!(summary.slice().len(), CHANGE_LIMIT);
        assert_eq!(summary.total(), CHANGE_LIMIT + 1);
        assert!(summary.has_unstaged());
        assert!(!ChangePage::new(summary.slice()).has_unstaged());
        assert!(!ChangePage::default().has_unstaged());
    }

    fn read_history(repo: &Repo, request: Request) -> Overview {
        let ResultData::Overview(view) = execute(repo, &request).unwrap() else {
            panic!("Expected history");
        };
        view
    }

    #[test]
    fn pages_keep_the_snapshot_file_and_literal_search_when_branch_advances() {
        let (_temp, repo) = fixture();
        let root = &repo.root;
        let mut stream = String::new();
        for i in 0..184 {
            let path = if i % 20 == 0 {
                "other.txt"
            } else {
                "changes[1].txt"
            };
            let title = if i % 19 == 0 {
                format!("skip {i}")
            } else {
                format!("Fix [x] {i}\x1fok")
            };
            let value = format!("{i}\n");
            stream.push_str(&format!(
                "commit refs/heads/main\ncommitter Example <local@example.invalid> {} +0000\ndata {}\n{title}\nM 100644 inline {path}\ndata {}\n{value}\n",
                1700000000+i, title.len(), value.len()
            ));
        }
        run(root, ["fast-import", "--quiet"], Some(&stream)).unwrap();
        let search = Request::History {
            branch: "main".into(),
            query: "fix [x]".into(),
            path: Some("changes[1].txt".into()),
        };
        let current = read_history(&repo, search.clone());
        let page = current.page.as_ref().unwrap();
        assert_eq!(current.commits.len(), 160);
        assert!(page.adjacent(false).is_none());
        let tip = current.commits[0].id.clone();
        run(
            root,
            [
                "restore",
                "--source=HEAD",
                "--staged",
                "--worktree",
                "--",
                ".",
            ],
            None,
        )
        .unwrap();
        std::fs::write(root.join("changes[1].txt"), "one more").unwrap();
        run(root, ["commit", "-am", "Fix [x] later"], None).unwrap();
        assert_ne!(read_history(&repo, search).commits[0].id, tip);
        let older = read_history(&repo, Request::HistoryPage(page.adjacent(true).unwrap()));
        let end = older.page.as_ref().unwrap();
        assert_eq!(end.start, 160);
        assert!(end.adjacent(true).is_none());
        assert_eq!(end.query(), "fix [x]");
        assert_eq!(end.path(), Some("changes[1].txt".into()));
        assert!(older.selection.initial.as_ref().unwrap().1.is_ok());
        let subjects = current
            .commits
            .iter()
            .chain(&older.commits)
            .map(|c| c.subject.clone())
            .collect::<Vec<_>>();
        let expected = (0..184)
            .rev()
            .filter(|i| i % 20 != 0 && i % 19 != 0)
            .map(|i| format!("Fix [x] {i}\x1fok"))
            .collect::<Vec<_>>();
        assert_eq!(subjects, expected);
        let newer = read_history(&repo, Request::HistoryPage(end.adjacent(false).unwrap()));
        assert_eq!(newer.commits[0].id, tip);
        assert_eq!(newer.commits[0].day, "2023-11-14");
    }

    #[test]
    fn history_handles_unborn_detached_missing_and_empty_results() {
        let (_temp, repo) = fixture();
        let request = |branch: &str, query: &str| Request::History {
            branch: branch.into(),
            query: query.into(),
            path: None,
        };
        let empty = read_history(&repo, request("main", ""));
        assert!(empty.commits.is_empty() && empty.page.is_none());
        run(&repo.root, ["commit", "--allow-empty", "-m", "Base"], None).unwrap();
        run(&repo.root, ["checkout", "--detach", "HEAD"], None).unwrap();
        let detached = discover(&repo.root).unwrap();
        let first = read_history(&detached, request(&detached.branch, ""));
        assert_eq!(first.commits[0].subject, "Base");
        assert_eq!(first.revision, detached.branch);
        assert!(
            read_history(&detached, request("main", "none"))
                .commits
                .is_empty()
        );
        assert!(execute(&detached, &request("gone", "")).is_err());
    }

    #[test]
    fn unstage_one_path_before_first_commit_preserves_other_files_and_edits() {
        let (_temp, repo) = fixture();
        let root = &repo.root;
        let name = "-item[1].txt";
        let other = "-item1.txt";
        let path = root.join(name);
        std::fs::write(&path, "first\n").unwrap();
        std::fs::write(root.join(other), "keep staged\n").unwrap();
        execute(&repo, &Request::StageAll).unwrap();

        let unstage = || {
            let file = status(root)
                .unwrap()
                .into_iter()
                .find(|file| file.staged && file.path == Path::new(name))
                .unwrap();
            execute(&repo, &Request::StageFile(file)).unwrap();
        };
        unstage();
        assert_eq!(
            run(root, ["ls-files", "-z"], None).unwrap(),
            format!("{other}\0")
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first\n");
        execute(&repo, &Request::StageAll).unwrap();
        execute(&repo, &Request::Commit("Initial files".into())).unwrap();

        // The same operation must honor a literal filename on a normal branch.
        std::fs::write(&path, "staged\n").unwrap();
        std::fs::write(root.join(other), "another change\n").unwrap();
        execute(&repo, &Request::StageAll).unwrap();
        std::fs::write(&path, "still editing\n").unwrap();
        unstage();
        assert_eq!(
            run(root, ["show", ":-item[1].txt"], None).unwrap(),
            "first\n"
        );
        assert_eq!(
            run(root, ["show", ":-item1.txt"], None).unwrap(),
            "another change\n"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "still editing\n");
    }

    #[test]
    fn scoped_commit_retains_the_requested_patch_and_reports_binary_and_text_stats() {
        let (_temp, repo) = fixture();
        let root = &repo.root;
        let path = Path::new("z report.txt");
        for text in ["first\nsecond\n", "third\n"] {
            std::fs::write(root.join("a.txt"), format!("start\n{text}")).unwrap();
            std::fs::write(root.join("b.bin"), format!("\0{text}")).unwrap();
            std::fs::write(root.join(path), text).unwrap();
            execute(&repo, &Request::StageAll).unwrap();
            execute(&repo, &Request::Commit("Batch edit".into())).unwrap();
        }
        let ResultData::Overview(history) =
            opening(repo.clone(), true, Some(&root.join(path)), true)
                .unwrap()
                .result
        else {
            panic!()
        };
        let selection = &history.selection;
        assert_eq!(selection.files.len(), 3);
        assert_eq!(selection.files[1].stats, Some(Stats::Binary));
        assert_eq!(
            selection.files[2].stats,
            Some(Stats::Text {
                added: 1,
                removed: 2
            })
        );
        assert_eq!(selection.initial.as_ref().unwrap().0, 2);
        let request = Request::CommitDetail(history.commits[1].id.clone(), Some(path.into()));
        let ResultData::CommitDetail(_, older) = execute(&repo, &request).unwrap() else {
            panic!()
        };
        let (index, patch) = older.initial.unwrap();
        assert_eq!(older.files[index].path, path);
        assert_eq!(older.files[index].status, 'A');
        assert_eq!(
            older.files[index].stats,
            Some(Stats::Text {
                added: 2,
                removed: 0
            })
        );
        assert_eq!(patch.unwrap().lines[1].text, "first");
    }

    #[test]
    fn commit_stats_require_matching_literal_names() {
        let files = commit_files(":raw M\0tab\tline\nbreak\x001\t2\ttab\tline\nbreak\0").unwrap();
        assert_eq!(files[0].path, Path::new("tab\tline\nbreak"));
        assert_eq!(
            files[0].stats,
            Some(Stats::Text {
                added: 1,
                removed: 2
            })
        );
        for bad in [
            ":raw M\0a\0",
            ":raw A\0a\x001\t2\tb\0",
            "1\t2\tc\0",
            ":raw D\0a\0-\t2\ta\0",
        ] {
            assert!(commit_files(bad).is_err());
        }
        assert!(commit_files("").unwrap().is_empty());
    }

    #[test]
    fn reverse_one_hunk_preserves_other_staged_lines_and_rejects_stale_patches() {
        let (_temp, repo) = fixture();
        let path = repo.root.join("test.txt");
        let text: String = (0..40).map(|i| format!("row {i}\n")).collect();
        std::fs::write(&path, &text).unwrap();
        execute(&repo, &Request::StageAll).unwrap();
        execute(&repo, &Request::Commit("First".into())).unwrap();
        let both = text
            .replace("row 1\n", "first\n")
            .replace("row 30\n", "last\n");
        std::fs::write(&path, &both).unwrap();
        execute(&repo, &Request::StageAll).unwrap();
        let file = status(&repo.root).unwrap().remove(0);
        assert!(file.staged);
        let patch = Arc::new(Patch::read(&repo.root, &file, None).unwrap());
        assert_eq!(patch.hunks.len(), 2);
        let request = Request::StageHunk {
            file: file.clone(),
            patch,
            hunk: 1,
        };
        execute(&repo, &request).unwrap();
        let index = run(&repo.root, ["show", ":test.txt"], None).unwrap();
        assert_eq!(index, text.replace("row 1\n", "first\n"));
        assert!(execute(&repo, &request).is_err());
        assert_eq!(run(&repo.root, ["show", ":test.txt"], None).unwrap(), index);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), both);
        for staged in [false, true] {
            let ResultData::Overview(view) = execute(
                &repo,
                &ChangePage::default().refresh(Some(File {
                    staged,
                    ..file.clone()
                })),
            )
            .unwrap() else {
                panic!()
            };
            assert_eq!(
                view.selection.files[view.selection.initial.unwrap().0].staged,
                staged
            );
        }
    }

    #[test]
    fn status_history_and_hunk_staging_use_the_local_index() {
        let (_temp, repo) = fixture();
        let root = &repo.root;
        let path = root.join("source.rs");
        let before: String = (0..30).map(|line| format!("// row {line}\n")).collect();
        std::fs::write(&path, &before).unwrap();
        execute(&repo, &Request::StageAll).unwrap();
        execute(&repo, &Request::Commit("Initial test fixture".into())).unwrap();
        run(root, ["branch", "feature/side"], None).unwrap();
        let file_view = opening(repo.clone(), true, Some(&path), true).unwrap();
        let ResultData::Overview(scoped) = file_view.result else {
            panic!("Expected file history")
        };
        assert_eq!(scoped.commits.len(), 1);
        assert!(scoped.branches.iter().any(|name| name == "feature/side"));
        let ResultData::Overview(second) = execute(
            &repo,
            &Request::History {
                branch: "feature/side".into(),
                query: String::new(),
                path: None,
            },
        )
        .unwrap() else {
            panic!("Expected branch history")
        };
        assert_eq!(second.revision, "feature/side");
        assert!(second.selection.initial.is_some());
        let after = before
            .replace("// row 1\n", "// first change\n")
            .replace("// row 27\n", "// second change\n");
        std::fs::write(&path, &after).unwrap();
        let file = status(root)
            .unwrap()
            .into_iter()
            .find(|file| !file.staged)
            .unwrap();
        let patch = Patch::read(root, &file, None).unwrap();
        assert_eq!(patch.hunks.len(), 2);
        execute(
            &repo,
            &Request::StageHunk {
                file,
                patch: Arc::new(patch),
                hunk: 0,
            },
        )
        .unwrap();
        let index = run(root, ["show", ":source.rs"], None).unwrap();
        assert!(index.contains("first change"));
        assert!(!index.contains("second change"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), after);
        let ResultData::Overview(history) = execute(
            &repo,
            &Request::History {
                branch: "main".into(),
                query: "Initial".into(),
                path: None,
            },
        )
        .unwrap() else {
            panic!("Expected history");
        };
        assert_eq!(history.commits[0].subject, "Initial test fixture");
        assert!(
            history
                .selection
                .initial
                .as_ref()
                .is_some_and(|(_, patch)| patch.is_ok())
        );
        let ResultData::CommitDetail(_, selection) = execute(
            &repo,
            &Request::CommitDetail(history.commits[0].id.clone(), None),
        )
        .unwrap() else {
            panic!("Expected committed files");
        };
        assert_eq!(selection.files[0].path, Path::new("source.rs"));
    }
}

#[cfg(test)]
#[test]
fn worktree_detection_uses_nearest_metadata_boundary() {
    let root = tempfile::tempdir().unwrap();
    let nested = root.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    std::fs::create_dir(root.path().join(".git")).unwrap();
    assert_eq!(worktree(&nested), Some(root.path().canonicalize().unwrap()));
    std::fs::write(nested.join(".git"), "fixture: metadata file").unwrap();
    assert_eq!(worktree(&nested), Some(nested.canonicalize().unwrap()));
}
