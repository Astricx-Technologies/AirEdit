//! Portable inspection flow for the desktop harness.
use super::*;
use crate::tools;
const XML: &str = "<a><b>7</b><c>8</c></a>";
const SQL: &str = "select id, name from shipments where id = 7";
fn filter(editor: &mut Editor, query: &str) {
    editor.ui.palette_input.set_value(query);
    editor.refresh_palette(true);
}

const LANDSCAPE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 360 208">
<defs><linearGradient id="sky" x2="0" y2="1">
<stop stop-color="#46358d"/><stop offset="1" stop-color="#ffb398"/></linearGradient></defs>
<rect width="360" height="208" fill="url(#sky)"/>
<circle cx="238" cy="107" r="42" fill="#ffe2b3"/>
<path d="M0 122L68 63L165 154L205 127L260 159L315 100L360 141V208H0" fill="#6266af"/>
<path d="M0 125L50 106L180 186L293 119L360 150V208H0" fill="#35376d"/>
<path d="M0 145L153 183L287 160L360 126V208H0" fill="#18234c"/>
</svg>"##;

impl Run {
    pub(super) fn check_inspection(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use crate::{folder_ui::Event, icons::Control};
        if editor.tool_running || editor.ui.check_strip()? {
            return Ok(false);
        }
        use crate::workbench::grid::View;
        let id = editor.document().id;
        if self.state == "data-view" && editor.grids.get(&id).is_some_and(|g| g.qa_projecting()) {
            return Ok(false);
        }
        const CSV: &str = "Order,Price\nA,310\nB,129\nC,257\n";
        match (self.state.as_str(), self.review_step) {
            ("workspace-layout", 0) => {
                let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
                let folder = temp.path().canonicalize().map_err(|e| e.to_string())?;
                let paths = [folder.join("before.txt"), folder.join("after.txt")];
                for (index, path) in paths.iter().enumerate() {
                    std::fs::write(path, format!("AirEdit {index}\n"))
                        .map_err(|e| e.to_string())?;
                    let id = editor.next_id();
                    let file = crate::files::load(path, None).map_err(|e| e.to_string())?;
                    editor.documents.push(Document::loaded(id, file));
                }
                editor.restoring = Some(crate::session::Workspace {
                    name: "Orders".into(),
                    paths: paths.iter().cloned().map(|p| (p, 0)).collect(),
                    root: None,
                    selected: paths[1].clone(),
                    split: None,
                    layout: Some(crate::session::WorkspaceLayout {
                        compact: true,
                        order: vec![3, 0],
                        find: Some("AirEdit".into()),
                        comparison: Some(paths[0].clone()),
                        ..Default::default()
                    }),
                });
                self.scratch = Some(temp);
                editor.finish_workspace();
            }
            ("workspace-layout", 1) => {
                let Some(view) = editor.pages.get(&id).and_then(|p| p.comparison.as_ref()) else {
                    return Ok(false);
                };
                if !editor.ui.find_open()
                    || editor.ui.find.value() != "AirEdit"
                    || !editor.preferences.compact.get()
                    || !editor.ui.toolbar_order.starts_with(&[3, 0])
                    || view.source().modified != "after.txt"
                {
                    return Err("Workspace failed to restore comparison, search or layout".into());
                }
                eprintln!(
                    "PASS named workspace restores Find after comparison, toolbar and density"
                );
            }
            ("data-view", 0) => {
                editor.open_draft("Prices.csv".into(), CSV);
                editor.action(Action::Table);
                let page = editor.document().id;
                let grid = editor.grids.get_mut(&page).ok_or("No table")?;
                grid.qa_pin_headers();
            }
            ("data-view", 1) => {
                let g = editor.grids.get_mut(&id).unwrap();
                g.qa_table().set_selection(1, 1, 1, 1);
                #[cfg(target_os = "macos")]
                if native::background() {
                    native::select_menu_item("");
                    g.qa_open_view_menu();
                    native::select_menu_item("Sort ascending");
                    g.qa_open_view_menu();
                } else {
                    g.view(id, View::Ascending, String::new(), editor.sender)?;
                }
                #[cfg(not(target_os = "macos"))]
                g.view(id, View::Ascending, String::new(), editor.sender)?;
            }
            ("data-view", 2) => {
                let g = editor.grids.get_mut(&id).unwrap();
                let mut table = g.qa_table();
                table.set_selection(1, 1, 1, 1);
                if g.selected_text()? != "129" {
                    return Err("Table not sorted numerically".into());
                }
                g.view(id, View::Freeze, String::new(), editor.sender)?;
                if table.row_header_width() < 100 {
                    return Err("Frozen field unavailable".into());
                }
                g.view(id, View::Filter, "2".into(), editor.sender)?;
            }
            ("data-view", 3) => {
                let g = &editor.grids[&id];
                let mut table = g.qa_table();
                table.set_selection(2, 1, 2, 1);
                if table.rows() != 3 || g.selected_text()? != "257" {
                    return Err("Filtered view dropped the wrong data".into());
                }
                let source = g.source;
                editor.edit_cell(id, 2, 1, Some("187".into()));
                if editor
                    .documents
                    .iter()
                    .find(|d| d.id == source)
                    .unwrap()
                    .buffer
                    .text()
                    != CSV.replace("257", "187")
                {
                    return Err("Edit did not preserve source order".into());
                }
                eprintln!("PASS mapped edit with headers, numerical sort, freeze and filter");
            }
            ("file-types" | "scope-tree", 0) => {
                editor.open_draft("Orders.xml".into(), XML);
                editor.search_in_folder(self.root.clone(), false);
                editor
                    .folder_state
                    .view
                    .as_mut()
                    .unwrap()
                    .query
                    .set_value("shipment");
                editor.folder_event(Event::Filters);
            }
            ("file-types" | "scope-tree", 1) => {
                if editor.folder_state.inventory.is_none() {
                    return Ok(false);
                }
                editor.ui.qa_picker_icons(&[
                    Control::Check,
                    Control::Reload,
                    Control::OpenFolder,
                    Control::CheckedBox,
                ])?;
                editor.pick_palette(3);
                editor.ui.qa_picker_icons(&[
                    Control::Check,
                    Control::Reload,
                    Control::OpenFolder,
                    Control::EmptyBox,
                    Control::EmptyBox,
                ])?;
                filter(editor, ".java");
                editor.pick_palette(0);
                filter(editor, "");
                if !editor.folder_state.view.as_ref().unwrap().filters.value() {
                    return Err("Filter inactive".into());
                }
                if self.state == "scope-tree" {
                    editor.pick_palette(2);
                    editor.ui.qa_picker_icons(&[
                        Control::Check,
                        Control::Reload,
                        Control::Sliders,
                        Control::CheckedBox,
                    ])?;
                }
            }
            ("config-picker", 0) => {
                editor.open_draft(
                    "services.yaml".into(),
                    "service:\n  port: 443\n  api_key: example\n  region: west\n",
                );
                editor.action(Action::ValidateConfig);
            }
            ("config-picker", 1) => {
                if !editor.ui.qa_notice().contains("Valid YAML") {
                    return Err(editor.ui.qa_notice());
                }
                editor.action(Action::MaskConfig);
            }
            ("config-picker", 2) => {
                editor.ui.qa_picker_icons(&[Control::Lock; 4])?;
                #[cfg(target_os = "macos")]
                super::super::accessibility::qa_label(editor, "Masked values")?;
                filter(editor, "example");
                editor.pick_palette(0);
                if !editor.ui.palette_visible() {
                    return Err("Value searchable in key list".into());
                }
                filter(editor, "");
            }
            ("toolbar-pins", 0) => {
                editor.open_draft("Orders.sql".into(), SQL);
                editor.action(Action::SqlDialect);
                editor.pick_palette(1);
                if editor.document().sql_dialect != tools::SqlDialect::PostgreSql {
                    return Err("SQL choice failed".into());
                }
                editor.action(Action::CustomizeToolbar);
                editor.pick_palette(4);
                if !editor.ui.quick_actions || editor.ui.toolbar_pins != 16 {
                    return Err("Toolbar pin failed".into());
                }
                if !editor.ui.palette_visible() || !editor.ui.palette_input.has_focus() {
                    return Err("Toolbar closed or lost keyboard focus after pinning".into());
                }
                filter(editor, "print");
                editor.pick_palette(0);
                if editor.ui.toolbar_pins != 16 | (1 << 9)
                    || editor.ui.palette_input.value() != "print"
                {
                    return Err(
                        "Filtered toolbar action was lost or applied to a different slot".into(),
                    );
                }
                filter(editor, "");
            }
            ("svg-static", 0) => {
                editor.open_draft("Dusk.svg".into(), LANDSCAPE);
                editor.action(Action::PreviewSvg);
            }
            ("raster-static", 0) => {
                let path = self.capture.with_extension("fixture.png");
                image::DynamicImage::new_rgb8(150, 120)
                    .save(&path)
                    .map_err(|e| e.to_string())?;
                editor.open(path);
            }
            ("raster-static", 1) => {
                if !editor.ui.palette_visible() {
                    return Ok(false);
                }
                editor.pick_palette(0);
            }
            ("svg-static" | "raster-static", _) => {
                if !editor.pages.contains_key(&editor.document().id) || !editor.document().read_only
                {
                    return Err(format!("Preview failed: {}", editor.ui.qa_notice()));
                }
                if self.state == "svg-static"
                    && !editor
                        .documents
                        .iter()
                        .any(|d| d.buffer.text() == LANDSCAPE)
                {
                    return Err("Original SVG changed".into());
                }
                app::flush();
                capture_client(&mut editor.ui.window, &self.capture)?;
                editor.close(editor.active);
                if !editor.ui.editor.has_focus() {
                    return Err("Source lost keyboard focus after closing the preview".into());
                }
                eprintln!("PASS read-only {} and keyboard return", self.state);
                return Ok(true);
            }
            _ => {
                app::flush();
                capture_client(&mut editor.ui.window, &self.capture)?;
                eprintln!("PASS picker {}", self.state);
                return Ok(true);
            }
        }
        self.review_step += 1;
        Ok(false)
    }
}
