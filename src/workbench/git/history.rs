//! Bounded, read-only history. Resolve a selected branch once and page the
//! same commit even if a fetch or a commit changes the worktree meanwhile.
use super::*;

const PAGE_SIZE: usize = 160;

#[derive(Clone)]
struct Snapshot {
    branch: String,
    tip: String,
    query: String,
    path: Option<PathBuf>,
}

#[derive(Clone)]
pub(crate) struct HistoryPage {
    source: Arc<Snapshot>,
    pub(in crate::workbench) start: usize,
    pub(in crate::workbench) more: bool,
}

impl HistoryPage {
    pub(in crate::workbench) fn adjacent(&self, older: bool) -> Option<Box<Self>> {
        let start = if older {
            if !self.more {
                return None;
            }
            self.start.checked_add(PAGE_SIZE)?
        } else {
            self.start.checked_sub(PAGE_SIZE)?
        };
        Some(Box::new(Self {
            start,
            source: self.source.clone(),
            more: false,
        }))
    }

    pub(in crate::workbench) fn path(&self) -> Option<PathBuf> {
        self.source.path.clone()
    }

    pub(in crate::workbench) fn query(&self) -> &str {
        &self.source.query
    }
}

pub(super) fn first(
    root: &Path,
    branch: &str,
    query: &str,
    path: Option<&Path>,
) -> Result<ResultData, String> {
    let revision = if branch.is_empty() { "HEAD" } else { branch };
    let mut branches = Vec::new();
    let mut tip = None;
    let refs = run(
        root,
        [
            "for-each-ref",
            "--format=%(refname:short)%00%(objectname)",
            "refs/heads/",
            "refs/remotes/",
        ],
        None,
    )?;
    for line in refs.lines() {
        let Some((name, oid)) = line.split_once('\0') else {
            continue;
        };
        if name.ends_with("/HEAD") {
            continue;
        }
        if name == revision {
            tip = Some(oid.to_owned());
        }
        branches.push(name.to_owned());
    }
    let tip = if let Some(tip) = tip {
        tip
    } else {
        // Detached HEAD, a new repository or a branch removed since the
        // picker opened. Never silently show HEAD for a missing branch.
        branches.insert(0, revision.to_owned());
        let commit = format!("{revision}^{{commit}}");
        match run(
            root,
            ["rev-parse", "--verify", "--end-of-options", &commit],
            None,
        ) {
            Ok(value) => value.trim().to_owned(),
            Err(_)
                if run(root, ["symbolic-ref", "--quiet", "--short", "HEAD"], None)
                    .is_ok_and(|s| s.trim() == revision) =>
            {
                return Ok(ResultData::Overview(Overview {
                    branches,
                    revision: revision.into(),
                    ..Overview::default()
                }));
            }
            Err(error) => return Err(error),
        }
    };
    let source = Arc::new(Snapshot {
        branch: revision.to_owned(),
        tip,
        query: query.to_owned(),
        path: path.map(Path::to_owned),
    });
    load(
        root,
        Box::new(HistoryPage {
            source,
            start: 0,
            more: false,
        }),
        branches,
    )
}

pub(super) fn load(
    root: &Path,
    mut page: Box<HistoryPage>,
    branches: Vec<String>,
) -> Result<ResultData, String> {
    let source = &page.source;
    if !valid_commit(&source.tip) {
        return Err("Could not resolve the history revision.".into());
    }
    // Read one lookahead record instead of counting the entire history.
    // NUL fields preserve unit separators and tabs in commit subjects.
    let mut args: Vec<OsString> = [
        "log",
        "--topo-order",
        "--no-show-signature",
        "--date=short",
        "-z",
        "--format=%H%x00%P%x00%an%x00%ar%x00%ad%x00%s",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    args.push(format!("--max-count={}", PAGE_SIZE + 1).into());
    args.push(format!("--skip={}", page.start).into());
    if !source.query.is_empty() {
        args.extend([
            "--fixed-strings".into(),
            "--regexp-ignore-case".into(),
            format!("--grep={}", source.query).into(),
        ]);
    }
    args.extend([
        "--end-of-options".into(),
        source.tip.clone().into(),
        "--".into(),
    ]);
    if let Some(path) = &source.path {
        args.push(path.as_os_str().to_owned());
    }
    let output = run(root, args, None)?;
    let mut commits = parse(&output)?;
    page.more = commits.len() > PAGE_SIZE;
    commits.truncate(PAGE_SIZE);
    let selection = if let Some(first) = commits.first() {
        commit_selection(root, &first.id, source.path.as_deref())?
    } else {
        FileSelection::default()
    };
    Ok(ResultData::Overview(Overview {
        branches,
        revision: source.branch.clone(),
        page: Some(page),
        commits,
        selection,
        ..Overview::default()
    }))
}

fn parse(output: &str) -> Result<Vec<Commit>, String> {
    let mut parts = output.split_terminator('\0');
    let mut commits = Vec::new();
    const BAD_LOG: &str = "Git returned an incomplete commit record.";
    while let Some(id) = parts.next() {
        if !valid_commit(id) || commits.len() > PAGE_SIZE {
            return Err(BAD_LOG.into());
        }
        let parents = parts
            .next()
            .ok_or(BAD_LOG)?
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let author = parts.next().ok_or(BAD_LOG)?.to_owned();
        let date = parts.next().ok_or(BAD_LOG)?.to_owned();
        let day = parts.next().ok_or(BAD_LOG)?.to_owned();
        let subject = parts.next().ok_or(BAD_LOG)?;
        commits.push(Commit {
            id: id.into(),
            parents,
            author,
            date,
            day,
            subject: if subject.is_empty() {
                "Untitled commit"
            } else {
                subject
            }
            .to_owned(),
        });
    }
    Ok(commits)
}
