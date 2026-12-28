// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing a layout in its tab: running the canvas's commands, a new layout, saving, and what is
//! kept for when the app stops first.
//!
//! The canvas asks for `layout.*` commands and the active session runs them, as it does for an
//! agent, so [`LunarSchemUi::settle_layouts`] takes the result into the tab either way. Saving goes
//! through the host like a document's ([`crate::app::saving`]): a request with a `save_id`, then
//! the contents when the file is known, then the answer.

use lunarlayout_egui::LayoutCommand;
use lunarschem_engine::{FileStamp, LoadedLayout, SavedLayout};
use serde_json::{Value, json};

use crate::app::LunarSchemUi;
use crate::app::file_tabs::{FileTab, FileTabKind};
use crate::app::saving::PendingReplace;
use crate::app::tabs::{PendingTabClose, PlatformRequest, file_name_from_path};
use crate::components::toast::Severity;
use crate::layout_checks::open_layouts::LayoutOwner;

/// The newest save of one layout still waiting for the host's answer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingLayoutSave {
    save_id: u64,
    /// Close the tab once this save is written.
    close: bool,
    /// What was handed to the host to write.
    written: Option<SavedLayout>,
}

/// A layout with changes that are in no file, for the host to keep in case the app stops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsavedLayout {
    pub tab_id: u64,
    pub name: String,
    pub path: Option<String>,
    /// The file at `path` as this layout knows it.
    pub on_disk: Option<FileStamp>,
    /// Changes with every edit.
    pub edits: u64,
}

/// What saving a layout or a design does about its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SaveTo {
    /// The file it has; ask first when another program changed that.
    Its,
    /// The file it has, whatever is in it now.
    Over,
    /// One the user picks.
    Picked,
}

/// Whether a layout can be saved to the file `name`: GDSII, also gzipped.
fn is_gds(name: &str) -> bool {
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    ["gds", "gds2", "gdsii", "gz"].contains(&ending.to_ascii_lowercase().as_str())
}

/// A name for Save As: `inv.gds` for `inv.mag` or `inv.def`, and for a new layout `inv`.
fn gds_name(name: &str) -> String {
    let ending = |ending: &str| {
        let endings = ["mag", "gds", "def", "lef", "tlef"];
        endings.iter().any(|e| ending.eq_ignore_ascii_case(e))
    };
    let stem = name.rsplit_once('.').filter(|(_, e)| ending(e));
    format!("{}.gds", stem.map_or(name, |(stem, _)| stem))
}

impl LunarSchemUi {
    /// The layout tab in front, if one is.
    pub(crate) fn front_layout(&self) -> Option<u64> {
        // A panel drawn for another document has nothing to do with the tab in front.
        if self.loan.is_some() {
            return None;
        }
        self.active_file_tab()
            .filter(|tab| tab.layout().is_some())
            .map(FileTab::id)
    }

    /// Run what the canvas asked for on the current layout.
    pub(crate) fn run_layout_commands(&mut self, commands: Vec<LayoutCommand>) {
        if commands.is_empty() {
            return;
        }
        for LayoutCommand { id, params } in commands {
            let done = self.session.execute(id, &params);
            match done {
                Ok(result) => {
                    let checks = &mut self.layout_checks;
                    checks.schematic.notice = checks.view.command_done(id, &result);
                }
                Err(e) => {
                    self.layout_checks.schematic.notice = None;
                    self.report_error(e.to_string());
                    break;
                }
            }
        }
        self.settle_layouts();
    }

    pub(crate) fn undo_layout(&mut self, redo: bool) {
        let id = if redo { "layout.redo" } else { "layout.undo" };
        self.run_layout_commands(vec![LayoutCommand {
            id,
            params: Value::Null,
        }]);
    }

    /// Show the cell that checks and their markers are about.
    pub(crate) fn open_checked_cell(&mut self) {
        if let Some(top) = self.session.loaded_layout().map(|l| l.top.clone()) {
            self.open_layout_cell(&top);
        }
    }

    pub(crate) fn open_layout_cell(&mut self, name: &str) {
        let open = self.session.loaded_layout().map(|l| l.editor.cell());
        if open.is_some_and(|open| open != name) {
            self.run_layout_commands(vec![LayoutCommand {
                id: "layout.cell.open",
                params: json!({ "name": name }),
            }]);
        }
    }

    /// Start an empty layout in a tab of its own, with the layers of the project's PDK to draw on.
    pub fn new_layout(&mut self) {
        if !self.room_for_file_tab() {
            return;
        }
        // `inv` for the schematic `inv.lsch`, so that the two go together.
        let base = self
            .has_schematic()
            .then(|| self.session.document_name.clone())
            .flatten()
            .and_then(|name| name.rsplit_once('.').map(|(stem, _)| stem.to_owned()))
            .filter(|stem| !stem.is_empty())
            .unwrap_or_else(|| "untitled".to_owned());
        let taken = |name: &str| {
            let file = format!("{name}.gds");
            let mut tabs = self.file_tabs.iter().filter(|tab| tab.layout().is_some());
            tabs.any(|tab| tab.name == name || tab.name == file)
        };
        let mut name = base.clone();
        let mut n = 2;
        while taken(&name) {
            name = format!("{base}-{n}");
            n += 1;
        }
        // The names of cells are free of the characters a file name may have.
        let cell: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        self.lend_layout_tool_host();
        let mut params = json!({ "name": name, "cell": cell });
        self.name_pdk(&mut params);
        match self.layout_into_tab("layout.new", &params) {
            Ok(_) => {
                self.layout_checks.editing = true;
                self.layout_checks.show_layers = true;
            }
            Err(e) => self.report_error(format!("Could not make a new layout: {e}")),
        }
    }

    /// The pointer is over the drawing, which then takes the keys.
    pub(crate) fn pointer_over_layout(&self, ctx: &egui::Context) -> bool {
        let view = self.last_layout.control_rects.get("layout.view");
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        view.zip(pointer).is_some_and(|(view, p)| view.contains(p))
    }

    /// Close the tab of file `id`, after a question if it has unsaved changes.
    pub(crate) fn request_close_file_tab(&mut self, id: u64) {
        let Some(tab) = self.file_tab(id) else {
            return;
        };
        if !self.file_tab_modified(tab) {
            self.close_file_tab(id);
            return;
        }
        let title = tab.name.clone();
        // Only the question is answered while it is asked.
        self.command_palette_open = false;
        self.command_palette_query.clear();
        self.close_component_picker();
        self.pending_tab_close = Some(PendingTabClose {
            index: usize::MAX,
            tab_id: id,
            title,
        });
    }

    /// Save layout `id` to its file, or to one the user picks when it has none. Magic files are only
    /// read, so those are saved as GDSII.
    pub(crate) fn save_layout(&mut self, id: u64, close: bool, to: SaveTo) {
        self.settle_layouts();
        let Some(tab) = self.file_tab(id).filter(|tab| tab.layout().is_some()) else {
            return;
        };
        let pick = to == SaveTo::Picked;
        let path = tab.path.clone().filter(|path| !pick && is_gds(path));
        let changed = self
            .layout_tool_host
            .0
            .as_ref()
            .zip(tab.layout())
            .is_some_and(|(host, layout)| layout.changed_on_disk(host.as_ref()));
        if path.is_some() && changed && to == SaveTo::Its {
            self.pending_replace = Some(PendingReplace {
                tab_id: id,
                files: vec![tab.name.clone()],
                close,
                save_as: true,
                picked: None,
                stored: false,
            });
            return;
        }
        let suggested_name = gds_name(&tab.name);
        let save_id = self.next_save_id;
        self.next_save_id = self.next_save_id.saturating_add(1);
        self.open_layouts.saves.insert(
            id,
            PendingLayoutSave {
                save_id,
                close,
                written: None,
            },
        );
        self.platform_requests.push(PlatformRequest::SaveLayout {
            save_id,
            tab_id: id,
            path,
            suggested_name,
        });
    }

    /// Save layout `id` to the file `path`, which the user named.
    pub(crate) fn save_layout_at(&mut self, id: u64, close: bool, path: String) {
        self.settle_layouts();
        let path = gds_name(&path);
        let save_id = self.next_save_id;
        self.next_save_id = self.next_save_id.saturating_add(1);
        self.open_layouts.saves.insert(
            id,
            PendingLayoutSave {
                save_id,
                close,
                written: None,
            },
        );
        self.platform_requests.push(PlatformRequest::SaveLayout {
            save_id,
            tab_id: id,
            suggested_name: file_name_from_path(&path).to_owned(),
            path: Some(path),
        });
    }

    /// Take the record of `save_id`, if it is still the newest save of layout `tab_id`, and
    /// return whether it closes the tab.
    pub(crate) fn take_layout_save(&mut self, tab_id: u64, save_id: u64) -> Option<bool> {
        let saves = &mut self.open_layouts.saves;
        let close = saves.get(&tab_id).filter(|p| p.save_id == save_id)?.close;
        saves.remove(&tab_id);
        Some(close)
    }

    /// The contents to write to `file` for save `save_id` of layout `tab_id`, packed when the name
    /// ends in `.gz`. The host answers with [`Self::finish_layout_save`] or
    /// [`Self::abandon_layout_save`].
    ///
    /// # Errors
    /// The tab is gone, a newer save was asked for, or the format cannot hold the layout.
    pub fn layout_to_write(
        &mut self,
        tab_id: u64,
        save_id: u64,
        file: &str,
    ) -> Result<Vec<u8>, String> {
        self.settle_layouts();
        if !is_gds(file) {
            return Err("Layouts are saved as .gds or .gds.gz".to_owned());
        }
        let layout = self
            .file_tab(tab_id)
            .and_then(FileTab::layout)
            .ok_or("the layout was closed")?;
        let copy = layout
            .to_gds(file, Some((self.clock)()))
            .map_err(|e| format!("Could not save the layout: {e}"))?;
        let pending = self.open_layouts.saves.get_mut(&tab_id);
        let pending = pending
            .filter(|p| p.save_id == save_id)
            .ok_or("a newer save replaced this one")?;
        pending.written = Some(copy.state);
        Ok(copy.bytes)
    }

    /// The host wrote `save_id` to `path`. Changes made since stay unsaved, and keep the tab open.
    pub fn finish_layout_save(&mut self, tab_id: u64, save_id: u64, path: &str) {
        if self.layout_written(tab_id, save_id, Some(path)) {
            self.record_recent(path, file_name_from_path(path));
        }
    }

    /// The browser was handed `save_id` as a download called `name`. It does not say whether the
    /// file arrived, so the tab stays open.
    pub fn finish_layout_download(&mut self, tab_id: u64, save_id: u64, name: &str) {
        if let Some(pending) = self.open_layouts.saves.get_mut(&tab_id) {
            pending.close = false;
        }
        if self.layout_written(tab_id, save_id, None) {
            self.toasts.push(
                Severity::Info,
                format!("Downloaded {name}. Check the file, then close the tab."),
            );
        }
    }

    fn layout_written(&mut self, tab_id: u64, save_id: u64, path: Option<&str>) -> bool {
        self.settle_layouts();
        let host = self.layout_tool_host.0.as_ref();
        let on_disk = host.zip(path).and_then(|(host, path)| host.stamp(path));
        let saves = &mut self.open_layouts.saves;
        if saves.get(&tab_id).is_none_or(|p| p.save_id != save_id) {
            return false;
        }
        let Some(pending) = saves.remove(&tab_id) else {
            return false;
        };
        let Some(tab) = self.file_tab_mut(tab_id) else {
            return false;
        };
        let FileTabKind::Layout { layout, .. } = &mut tab.kind else {
            return false;
        };
        let written = pending.written.as_ref();
        let path_now = path.map(str::to_owned);
        if !written.is_some_and(|state| layout.mark_saved(state, path_now, on_disk)) {
            return false;
        }
        let modified = layout.is_modified();
        if let Some(path) = path {
            tab.path = Some(path.to_owned());
            file_name_from_path(path).clone_into(&mut tab.name);
            let owner = LayoutOwner::File(tab_id);
            if self.open_layouts.owner == owner {
                path.clone_into(&mut self.layout_checks.layout_path);
                self.layout_checks.typed = false;
            }
            // An LVS result is found again by the file of its layout.
            if let Some(lvs) = self.lvs_result_mut(owner) {
                path.clone_into(&mut lvs.layout);
            }
        }
        self.forget_handed_layout();
        self.settle_layouts();
        if pending.close && !modified {
            self.close_file_tab(tab_id);
        }
        true
    }

    /// Save `save_id` was cancelled or failed. The layout stays open and changed.
    pub fn abandon_layout_save(&mut self, tab_id: u64, save_id: u64) {
        let saves = &mut self.open_layouts.saves;
        if saves.get(&tab_id).is_some_and(|p| p.save_id == save_id) {
            saves.remove(&tab_id);
        }
    }

    /// The layouts with changes that are in no file.
    #[must_use]
    pub fn unsaved_layouts(&self) -> Vec<UnsavedLayout> {
        self.file_tabs
            .iter()
            .filter_map(|tab| Some((tab, tab.layout()?)))
            .filter(|(_, layout)| layout.is_modified())
            .map(|(tab, layout)| UnsavedLayout {
                tab_id: tab.id,
                name: tab.name.clone(),
                path: tab.path.clone(),
                on_disk: layout.on_disk(),
                edits: layout.editor.edits(),
            })
            .collect()
    }

    /// Layout `tab_id` as GDSII, to keep in case the app stops before it is saved.
    ///
    /// # Errors
    /// The tab is gone, or the format cannot hold the layout.
    pub fn layout_contents(&self, tab_id: u64) -> Result<Vec<u8>, String> {
        let layout = self.file_tab(tab_id).and_then(FileTab::layout);
        let layout = layout.ok_or("the layout was closed")?;
        let copy = layout.to_gds("", None).map_err(|e| e.to_string())?;
        Ok(copy.bytes)
    }

    /// Open what was kept of an unsaved layout, as unsaved. It belongs to the file `path`, but is
    /// not in it; `on_disk` is what that file was when the work on it began.
    ///
    /// # Errors
    /// When it cannot be read.
    pub fn recover_layout(
        &mut self,
        name: &str,
        path: Option<&str>,
        on_disk: Option<FileStamp>,
        gds: &[u8],
    ) -> Result<(), String> {
        self.lend_layout_tool_host();
        let mut params = json!({
            "data_base64": lunarschem_engine::base64::encode(gds),
            "name": name,
        });
        self.name_pdk(&mut params);
        self.settle_layouts();
        self.session.show_layout(None);
        let loaded = self.session.execute("layout.load", &params);
        let layout = self.session.loaded_layout().cloned();
        self.session.show_layout(None);
        self.forget_handed_layout();
        loaded.map_err(|e| e.to_string())?;
        let mut layout: LoadedLayout = layout.ok_or("no layout was loaded")?;
        layout.mark_recovered(path.map(str::to_owned), on_disk);
        let kind = FileTabKind::Layout {
            layout: Box::new(layout),
            partner: None,
        };
        let id = self.add_file_tab(name.to_owned(), path.map(str::to_owned), kind);
        self.show_file_tab(id);
        Ok(())
    }

    /// The PDK set in the Layout Checks panel.
    pub(crate) fn name_pdk(&self, params: &mut Value) {
        for (key, value) in [
            ("pdk", &self.layout_checks.pdk),
            ("pdk_root", &self.layout_checks.pdk_root),
        ] {
            if !value.trim().is_empty() {
                params[key] = json!(value.trim());
            }
        }
    }
}
