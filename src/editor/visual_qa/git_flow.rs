//! Exercise staging only against a new repository owned by this test.
use super::{Editor, Run, native};
use crate::workbench::git;
use std::path::Path;
use std::process::Command;

fn local(root: &Path, args: &[&str]) -> Result<String, String> {
    let result = Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=AirEdit QA",
            "-c",
            "user.email=qa@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err(String::from_utf8_lossy(&result.stderr).into_owned());
    }
    String::from_utf8(result.stdout).map_err(|e| e.to_string())
}

fn source(first: bool, second: bool) -> String {
    let rate = if first { "0.16" } else { "0.12" };
    let limit = if second { "500" } else { "100" };
    format!(
        "package com.airedit.cargo;\n\npublic class Pricing {{\n    private static final double RATE = {rate};\n\n    public double subtotal(Order order) {{\n        return order.quantity() * order.price();\n    }}\n\n    public double shipping(Order order) {{\n        return subtotal(order) * RATE;\n    }}\n\n    public boolean needsApproval(Order order) {{\n        return subtotal(order) > {limit};\n    }}\n}}\n"
    )
}

impl Run {
    pub(super) fn prepare_git(&mut self, editor: &mut Editor) -> Result<(), String> {
        if !native::background()
            || std::env::vars_os().any(|(name, _)| {
                matches!(
                    name.to_str(),
                    Some(
                        "GIT_DIR"
                            | "GIT_WORK_TREE"
                            | "GIT_INDEX_FILE"
                            | "GIT_COMMON_DIR"
                            | "GIT_OBJECT_DIRECTORY"
                    )
                )
            })
        {
            return Err("Git review test requires an isolated inactive preview.".into());
        }
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let root = temp.path();
        local(root, &["init", "--initial-branch=main"])?;
        let repo = git::discover(root)?;
        if repo.root != root.canonicalize().map_err(|e| e.to_string())? {
            return Err("Git fixture escaped the temporary directory".into());
        }
        if matches!(self.state.as_str(), "git-pages" | "git-pages-small") {
            prepare_pages(root).map_err(|e| e.to_string())?;
            self.scratch = Some(temp);
            editor.finish_open_git(false, false, git::opening(repo, false, None, false));
            return Ok(());
        }
        if matches!(self.state.as_str(), "git-file-scope" | "git-page-keys") {
            for (name, subject) in [
                ("Pricing.java", "Calculate order totals"),
                ("Tax.java", "Add local tax"),
            ] {
                std::fs::write(
                    root.join(name),
                    source(false, false).replace("Pricing", name.trim_end_matches(".java")),
                )
                .map_err(|e| e.to_string())?;
                local(root, &["add", "--", name])?;
                local(root, &["commit", "-m", subject])?;
            }
            local(root, &["branch", "qa/prices", "HEAD~1"])?;
            for name in ["Pricing.java", "Tax.java"] {
                std::fs::write(
                    root.join(name),
                    source(true, true).replace("Pricing", name.trim_end_matches(".java")),
                )
                .map_err(|e| e.to_string())?;
            }
            editor.trusted_repositories.insert(repo.root.clone());
            self.scratch = Some(temp);
            editor.finish_open_git(false, false, git::opening(repo, false, None, false));
            return Ok(());
        }
        let path = root.join("Pricing.java");
        std::fs::write(&path, source(false, false)).map_err(|e| e.to_string())?;
        local(root, &["add", "--", "Pricing.java"])?;
        local(root, &["commit", "-m", "Add pricing policy"])?;
        std::fs::write(&path, source(true, true)).map_err(|e| e.to_string())?;
        self.scratch = Some(temp);
        editor.finish_open_git(false, false, git::opening(repo, false, None, false));
        Ok(())
    }

    pub(super) fn review_hunks(&mut self, editor: &Editor) -> Result<bool, String> {
        let temp = self
            .scratch
            .as_ref()
            .ok_or("Missing disposable Git fixture")?;
        let root = temp.path();
        let view = editor.pages[&editor.document().id]
            .git
            .as_ref()
            .ok_or("Changes page missing")?;
        if view.repo.root != root.canonicalize().map_err(|e| e.to_string())? {
            return Err("Test operation has the wrong repository".into());
        }
        let index = local(root, &["show", ":Pricing.java"])?;
        if std::fs::read_to_string(root.join("Pricing.java")).map_err(|e| e.to_string())?
            != source(true, true)
        {
            return Err("Hunk staging modified the working file".into());
        }
        if index
            != source(
                matches!(self.review_step, 7..=9 | 11),
                matches!(self.review_step, 1 | 2 | 11),
            )
        {
            return Err(format!("Unexpected index at Git step {}", self.review_step));
        }
        native::render(&editor.ui.window)?;
        match self.review_step {
            0 if view.serial == 0 => {
                native::click(&editor.ui.window, view.qa_hunk_point(false, 1)?)?
            }
            0 => return Err("Opening Changes ran a redundant refresh".into()),
            1 => native::click(&editor.ui.window, view.qa_staged_point()?)?,
            2 => native::click(&editor.ui.window, view.qa_hunk_point(true, 0)?)?,
            3 => native::click(&editor.ui.window, view.qa_group(false)?)?,
            4 => native::click(&editor.ui.window, view.qa_group(true)?)?,
            5 | 8 => {
                let (x, y) = view.qa_hunk_point(self.review_step == 8, 0)?;
                native::click(&editor.ui.window, (x - 160, y))?;
            }
            6 | 9 => native::review_hunk_key(&editor.ui.window)?,
            7 => native::click(&editor.ui.window, view.qa_staged_point()?)?,
            10 | 11 => native::click(
                &editor.ui.window,
                view.qa_file_action(self.review_step == 11)?,
            )?,
            _ => {
                view.qa_file_action(false)?;
                eprintln!("PASS whole-file staging and unstaging toggled Stage All and Commit");
                eprintln!("PASS Shift+Return staged and unstaged the first hunk only");
                view.qa_group(false)?;
                view.qa_hunk_point(false, 1)?;
                eprintln!(
                    "PASS collapsed and reopened unstaged group without hiding the patch or enabling stale actions"
                );
                eprintln!(
                    "PASS inline second hunk stage and unstage, other hunk and working file intact"
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        self.issued_at = std::time::Instant::now();
        Ok(false)
    }
}

const WEST: &str = "src/west/Pricing.java";

fn prepare_pages(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    for region in ["asia", "east", "west"] {
        let folder = root.join("src").join(region);
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join("Pricing.java"), source(false, false))?;
    }
    local(root, &["add", "--", "src"])?;
    local(root, &["commit", "-m", "Regional prices"])?;
    for region in ["asia", "east", "west"] {
        std::fs::write(
            root.join("src").join(region).join("Pricing.java"),
            source(true, region == "west"),
        )?;
    }
    std::fs::write(root.join("Notes.md"), "Review pricing\n")?;
    local(root, &["add", "--", "Notes.md"])?;
    for site in ["east", "west", "central"] {
        let dir = root.join("teams").join(site).join("shared/reports");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            dir.join("InternationalPricingRulesForRestrictedRoutes.java"),
            source(true, true),
        )?;
    }
    let folder = root.join("data");
    std::fs::create_dir(&folder)?;
    for i in 1..1000 {
        std::fs::write(folder.join(format!("sample-{i:04}.json")), "{}\n")?;
    }
    Ok(())
}

impl Run {
    pub(super) fn review_change_pages(&mut self, editor: &Editor) -> Result<bool, String> {
        use fltk::prelude::WidgetExt;
        use objc2_app_kit::NSEventModifierFlags as Mods;
        let root = self
            .scratch
            .as_ref()
            .ok_or("Missing review repository")?
            .path();
        let view = editor.pages[&editor.document().id]
            .git
            .as_ref()
            .ok_or("Changes page missing")?;
        if view.repo.root != root.canonicalize().map_err(|e| e.to_string())? {
            return Err("Wrong Git fixture".into());
        }
        let w = &editor.ui.window;
        let step = self.review_step;
        let expected = if step == 5 {
            "Notes.md\nsrc/west/Pricing.java\n"
        } else {
            "Notes.md\n"
        };
        if local(root, &["diff", "--cached", "--name-only", "--"])? != expected
            || std::fs::read_to_string(root.join(WEST)).map_err(|e| e.to_string())?
                != source(true, true)
        {
            return Err(format!("Unexpected index or working file at step {step}"));
        }
        if step == 1 {
            view.qa_compact(w.height())?;
        }
        let [action, query] = view.qa_change_page(step)?;
        let frame = native::render(w)?;
        let capture = |state: &str| {
            native::save_bitmap(&frame, &self.capture.with_extension(format!("{state}.png")))
        };
        let click = |p| native::click(w, p);
        match step {
            0 => click(action)?,
            1 => {
                capture("next")?;
                native::review_key(w, "\u{f702}", 123, Mods::Function | Mods::Shift)?;
            }
            2 => {
                click(query)?;
                native::input_text(w, "SrC/WeSt/", false)?;
            }
            3 => {
                capture("match")?;
                native::filter_key(w, 36)?;
            }
            4 | 5 => click(action)?,
            6 => {
                click(query)?;
                native::filter_key(w, 53)?;
            }
            7 => {
                click(query)?;
                native::input_text(w, "missing", false)?;
            }
            8 => {
                capture("empty")?;
                click(action)?;
            }
            9 => {
                if !w.visible_r() {
                    return Err("Lost test window".into());
                }
                eprintln!(
                    "PASS paged changes, filtered a duplicate path, guarded bulk actions, staged and unstaged the selected file, cleared empty results"
                );
                return Ok(true);
            }
            _ => unreachable!(),
        }
        eprintln!("PASS change list step {step}");
        self.review_step += 1;
        self.issued_at = std::time::Instant::now();
        Ok(false)
    }
}

impl Run {
    pub(super) fn review_scope(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let id = editor.document().id;
        let view = editor
            .pages
            .get_mut(&id)
            .and_then(|p| p.git.as_mut())
            .ok_or("Missing Git view")?;
        let root = self.scratch.as_ref().ok_or("Missing Git fixture")?.path();
        if root.canonicalize().map_err(|e| e.to_string())? != view.repo.root
            || local(root, &["branch", "--show-current"])?.trim() != "main"
        {
            return Err("Git history switched the working branch".into());
        }
        let frame = native::render(&editor.ui.window)?;
        match self.review_step {
            step @ (0 | 6) => {
                let file = if step == 0 {
                    "Pricing.java"
                } else {
                    "Tax.java"
                };
                native::click(&editor.ui.window, view.qa_open_history(file)?)?;
            }
            1 | 7 if !view.history => return Ok(false),
            1 => {
                view.qa_current_path("Pricing.java", false, "main")?;
                view.qa_choose_scope(true);
            }
            2 => {
                view.qa_current_path("Pricing.java", true, "main")?;
                if !view.qa_branch(true) {
                    return Err("Missing review branch".into());
                }
            }
            3 => {
                view.qa_current_path("Pricing.java", true, "qa/prices")?;
                native::save_bitmap(&frame, &self.capture.with_extension("branch.png"))?;
                if !view.qa_return_main() {
                    return Err("Missing main".into());
                }
            }
            4 => {
                view.qa_current_path("Pricing.java", true, "main")?;
                view.qa_choose_scope(false);
            }
            5 => {
                view.qa_current_path("Pricing.java", false, "main")?;
                let changes = editor
                    .documents
                    .iter()
                    .position(|d| d.name == "Changes · main")
                    .ok_or("Lost Changes tab")?;
                editor.activate(changes);
                editor.git_event(editor.document().id, crate::workbench::GitEvent::Pick(2));
            }
            7 => {
                view.qa_current_path("Tax.java", false, "main")?;
                view.qa_choose_scope(true);
            }
            8 => {
                view.qa_current_path("Tax.java", true, "main")?;
                if editor
                    .pages
                    .values()
                    .filter(|p| p.git.as_ref().is_some_and(|v| v.history))
                    .count()
                    != 1
                {
                    return Err("Duplicate history pages".into());
                }
                eprintln!(
                    "PASS Changes opened History on main, followed two file scopes, reviewed another branch without checkout and reused the history tab"
                );
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        self.issued_at = std::time::Instant::now();
        Ok(false)
    }
}
