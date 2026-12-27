//! Keyboard, pointer and scroll regressions using the disposable PlanStudio project.
use super::*;
use crate::workspace::{Entry, Index};
use fltk::prelude::*;

const BATCH: &str = "tests/PlansForEnterpriseTeamsWithAdditionalUserLicenses";
const LAST: &str = "zzPlansForEnterpriseTeamsWithAdditionalUserLicenses-02.java";
const PREVIOUS: &str = "zzPlansForEnterpriseTeamsWithAdditionalUserLicenses-01.java";

fn populated(editor: &mut Editor, root: &Path, count: usize) -> Result<(), String> {
    let mut files = editor.index.files.clone();
    for name in [LAST, PREVIOUS] {
        files.push(Entry::new(root.join(name), Some(root)));
    }
    for i in 0..count {
        let path = format!(
            "{BATCH}/{:03}/AccountBillingSummaryForCurrentMonth{i:06}.java",
            i / 1000
        );
        files.push(Entry::new(root.join(path), Some(root)));
    }
    let index = Index {
        files,
        limited: false,
    };
    let tree =
        crate::ui::ProjectTree::prepare(root, &index, &crate::ui::measure_letters(), || true)
            .ok_or("Could not prepare the test project")?;
    editor.ui.index_project(tree);
    native::render(&editor.ui.window)?;
    Ok(())
}

fn focus_tree(editor: &Editor) -> Result<(), String> {
    let mut table = editor.ui.project_target().ok_or("Missing Files")?;
    crate::appearance::reveal_focus();
    table.take_focus().map_err(|e| e.to_string())
}

fn selected(editor: &Editor, name: &str) -> Result<(), String> {
    editor.ui.qa_tree_cursor(name)
}

impl Run {
    pub(super) fn navigator_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if !native::background() {
            return Err("Use the isolated client".into());
        }
        if editor.index_loading
            || editor.ui.qa_filter_pending()
            || self.issued_at.elapsed() < Duration::from_millis(175)
        {
            return Ok(false);
        }
        let window = editor.ui.window.clone();
        let key = |code| native::filter_key(&window, code);
        let java = self.root.join("src/main/java");
        let plan = java.join("PlanService.java");
        let step = self.review_step;
        match (self.state.as_str(), step) {
            ("files-keys", 0) => native::click(&window, editor.ui.qa_project_row(&java)?)?,
            ("files-keys", 1) => {
                selected(editor, "java")?;
                if editor.ui.qa_project_row(&plan).is_ok() {
                    return Err("Click did not close java".into());
                }
                native::history_page_key(&window, true)?;
                key(125)?;
                selected(editor, "Application.java")?;
                key(125)?;
                selected(editor, "PlanService.java")?;
                native::select_menu_item("Select for Compare");
                key(109)?;
            }
            ("files-keys", _) => {
                if editor.ui.selected_for_compare().as_ref() != Some(&plan)
                    || editor.document().name != "Application.java"
                {
                    return Err("Shift+F10 did not act on the keyboard cursor".into());
                }
                selected(editor, "PlanService.java")?;
                eprintln!(
                    "PASS folder click, arrow keys, Shift+F10 and comparison mark without opening"
                );
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
            ("files-pan", 0) => {
                populated(editor, &self.root, 80)?;
                focus_tree(editor)?;
                key(119)?;
                selected(editor, LAST)?;
                editor.ui.qa_set_tree_scroll(82., None)?;
                native::select_menu_item("Select for Compare");
                key(109)?;
            }
            ("files-pan", 1) => {
                if editor.ui.selected_for_compare() != Some(self.root.join(LAST)) {
                    return Err("Menu at the last file targeted another row".into());
                }
                editor.ui.qa_expect_tree_scroll(82., None, "Shift+F10")?;
                key(126)?;
                selected(editor, PREVIOUS)?;
                editor
                    .ui
                    .qa_expect_tree_scroll(82., None, "move up to another long name")?;
                capture_client(&mut editor.ui.window, &self.capture)?;
                key(126)?;
                selected(editor, "tracking.json")?;
            }
            ("files-pan", _) => {
                editor
                    .ui
                    .qa_expect_tree_scroll(0., None, "move to a short name")?;
                eprintln!(
                    "PASS keyboard menu and adjacent long filenames kept horizontal scroll, short name revealed"
                );
                return Ok(true);
            }
            ("files-fold", 0) => {
                populated(editor, &self.root, 1200)?;
                editor.ui.set_project_open(false);
            }
            ("files-fold", 1) => {
                // Move both scrollbars during opening, before the final
                // animation tick. The last frame must not erase the scroll.
                editor.ui.set_project_open(true);
                native::render(&window)?;
                editor.ui.qa_set_tree_scroll(72., Some(124.))?;
            }
            ("files-fold", 2..=3) => {
                let folder = self.root.join(BATCH).join("000");
                let context = if step == 2 {
                    "finish opening"
                } else {
                    "collapse"
                };
                editor.ui.qa_expect_tree_scroll(72., Some(124.), context)?;
                native::click(&window, editor.ui.qa_project_row(&folder)?)?;
                let child = folder.join("AccountBillingSummaryForCurrentMonth000000.java");
                if editor.ui.qa_project_row(&child).is_ok() != (step == 3) {
                    return Err("Incorrect expansion".into());
                }
            }
            ("files-fold", _) => {
                editor.ui.qa_expect_tree_scroll(72., Some(124.), "expand")?;
                selected(editor, "000")?;
                eprintln!(
                    "PASS expanding and collapsing retained both scroll offsets and focus after scrolling during open"
                );
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
            ("files-type", 0) => {
                populated(editor, &self.root, 1200)?;
                focus_tree(editor)?;
                editor.ui.qa_set_tree_scroll(72., Some(124.))?;
                native::printable(&window, "q")?;
                native::printable(&window, "u")?;
            }
            ("files-type", 1) => {
                editor.ui.qa_filter_check(1, Some("query.sql"))?;
                if editor.ui.filter_input_for_qa() != "qu" || editor.document().dirty() {
                    return Err("Typing from Files lost a character or changed the document".into());
                }
                capture_client(&mut editor.ui.window, &self.capture)?;
                key(125)?;
            }
            ("files-type", 2) => {
                selected(editor, "query.sql")?;
                key(53)?;
            }
            ("files-type", 3) => {
                editor
                    .ui
                    .qa_expect_tree_scroll(72., Some(124.), "clear filter")?;
                if !editor.ui.filter_input_for_qa().is_empty() || editor.ui.editor.has_focus() {
                    return Err("Escape left a stale filter or jumped past Files".into());
                }
                key(53)?;
            }
            ("files-type", _) => {
                if !editor.ui.editor.has_focus()
                    || editor.document().dirty()
                    || editor.document().name != "Application.java"
                {
                    return Err("Second Escape did not return to the document".into());
                }
                eprintln!(
                    "PASS typing in Files filtered rows, Down browsed and two Escapes restored focus"
                );
                return Ok(true);
            }
            ("files-bench", 0) => {
                populated(editor, &self.root, 100_000)?;
                crate::motion::reduce_motion(true);
            }
            ("files-bench", _) => {
                let folder = self.root.join(BATCH).join("000");
                let item = folder.join("AccountBillingSummaryForCurrentMonth000000.java");
                let mut samples = Vec::new();
                for i in 0..24 {
                    native::render(&window)?;
                    let point = editor.ui.qa_project_row(&folder)?;
                    let start = Instant::now();
                    native::click(&window, point)?;
                    let ms = start.elapsed().as_secs_f64() * 1e3;
                    if i >= 4 {
                        samples.push(ms);
                    }
                    if editor.ui.qa_project_row(&item).is_ok() != (i % 2 == 1) {
                        return Err("Toggle missed its target".into());
                    }
                }
                samples.sort_by(f64::total_cmp);
                eprintln!(
                    "PASS 100000 files, 1000 affected per toggle, 20 pointer dispatches, median {:.3} ms, p95 {:.3} ms, max {:.3} ms",
                    (samples[9] + samples[10]) / 2.,
                    samples[18],
                    samples[19]
                );
                capture_client(&mut editor.ui.window, &self.capture)?;
                return Ok(true);
            }
            _ => return Err("Unknown file navigation state".into()),
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }
}
