// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing the open layout (`layout.*`): a new one, its contents for saving, and every command of
//! LunarLayout's editor, which has its own undo history beside the schematic's.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use lunarlayout::tech::builtin::by_name;
use lunarlayout::{CellChange, WriteOptions, changed_cells, gzip};
use lunarlayout_engine::Editor;
use lunarlayout_verify::{
    FileStamp, LayoutSource, OpenedLayout, ToolHost, find_pdk, open_layout, with_pdk,
};
use serde::Serialize;
use serde_json::{Value, json};

use super::{LoadedLayout, invalid, optional_str};
use crate::registry::CommandMeta;
use crate::review::BatchStep;
use crate::{EngineError, Session, base64, parse_bool_param, parse_f64_param};

/// Tells contents of a file apart, within one run of the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FileMark(u64);

impl FileMark {
    fn of(bytes: &[u8]) -> Self {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        Self(hasher.finish())
    }
}

/// A layout written as GDSII, on its way to its file.
#[derive(Debug, Clone)]
pub struct LayoutCopy {
    pub bytes: Vec<u8>,
    pub state: SavedLayout,
}

/// Which open layout was written, and in which state it was then.
#[derive(Debug, Clone, Copy)]
pub struct SavedLayout {
    editor: u64,
    step: u64,
    mark: FileMark,
}

impl LoadedLayout {
    /// Whether it has changes that are in no file.
    #[must_use]
    pub fn is_modified(&self) -> bool {
        self.editor.is_modified()
    }

    /// The layout as the contents of a `.gds` file, or of a packed one when `file` ends in `.gz`.
    /// `now` is the time in seconds since 1970; without it the file keeps its date.
    ///
    /// # Errors
    /// When GDSII cannot hold something in it, such as the layers of a `.mag` file.
    pub fn to_gds(&self, file: &str, now: Option<u64>) -> Result<LayoutCopy, EngineError> {
        let options = now.map_or_else(WriteOptions::default, WriteOptions::at);
        let mut bytes = self.editor.to_gds(&options)?;
        if file.to_ascii_lowercase().ends_with(".gz") {
            bytes = gzip(&bytes);
        }
        Ok(LayoutCopy {
            state: SavedLayout {
                editor: self.editor.id(),
                step: self.editor.step(),
                mark: FileMark::of(&bytes),
            },
            bytes,
        })
    }

    /// `written` is now in the file `path`, which looks like `on_disk`. Later changes still count as
    /// unsaved. Returns `false` when it was another layout.
    pub fn mark_saved(
        &mut self,
        written: &SavedLayout,
        path: Option<String>,
        on_disk: Option<FileStamp>,
    ) -> bool {
        if written.editor != self.editor.id() {
            return false;
        }
        self.editor.mark_step_saved(written.step);
        self.saved = Some(written.mark);
        self.data = None;
        if path.is_some() {
            self.path = path;
            self.on_disk = on_disk;
        }
        true
    }

    /// Its file as it was when it was read, or written here.
    #[must_use]
    pub const fn on_disk(&self) -> Option<FileStamp> {
        self.on_disk
    }

    /// Whether another program changed or removed its file since. Saving would undo that.
    #[must_use]
    pub fn changed_on_disk(&self, host: &dyn ToolHost) -> bool {
        self.path
            .as_deref()
            .is_some_and(|path| self.on_disk.is_some() && host.stamp(path) != self.on_disk)
    }

    /// This is work kept from an earlier run. It belongs to the file `path`, but is not in it, and
    /// was drawn on top of what that file was at `on_disk`.
    pub fn mark_recovered(&mut self, path: Option<String>, on_disk: Option<FileStamp>) {
        self.path = path;
        self.on_disk = on_disk;
        self.data = None;
        self.editor.mark_unsaved();
    }

    /// A layout with a new cell above `top`, or without it, is about another cell.
    fn follow_top(&mut self, was_top: bool) {
        let layout = self.editor.layout();
        let tops = layout.top_cells();
        if layout.cell(&self.top).is_some() && (!was_top || tops.contains(&self.top.as_str())) {
            return;
        }
        let above = tops
            .iter()
            .find(|t| layout.contains_cell(t, self.editor.cell()));
        if let Some(top) = above.or_else(|| tops.first()) {
            self.top = (*top).to_owned();
            self.markers.clear();
            self.marker_rows.clear();
        }
    }
}

/// Commands of the editor that LunarSchem has under another name.
const LEFT_OUT: [&str; 1] = ["layout.commands"];

/// Commands that need a netlist: here that of the open schematic, when none is given.
const OF_SCHEMATIC: [&str; 3] = [
    "layout.probe",
    "layout.devices.place",
    "layout.devices.update",
];

/// `schema` without `netlist` among what must be given.
fn netlist_optional(mut schema: Value) -> Value {
    if let Some(required) = schema.get_mut("required").and_then(Value::as_array_mut) {
        required.retain(|key| key != "netlist");
    }
    if let Some(netlist) = schema.pointer_mut("/properties/netlist") {
        netlist["description"] =
            json!("The SPICE netlist of the schematic; that of the open schematic when left out");
    }
    schema
}

pub(super) fn catalog() -> Vec<CommandMeta> {
    let meta = |id, label, params_schema| CommandMeta {
        id,
        label,
        category: "layout",
        mutates_document: false,
        params_schema,
    };
    let mut all = vec![
        meta(
            "layout.new",
            "New Layout",
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Name of the layout" },
                    "cell": { "type": "string", "description": "Its first cell; `top` by default" },
                    "pdk": { "type": "string", "description": "PDK whose layers are offered; the project's by default" },
                    "pdk_root": { "type": "string" },
                    "grid_um": { "type": "number", "description": "Drawing grid; that of the PDK by default" },
                    "discard": { "type": "boolean", "description": "Also when the open layout has unsaved changes" }
                }
            }),
        ),
        meta(
            "layout.export",
            "Export Layout",
            json!({
                "type": "object",
                "properties": {
                    "packed": { "type": "boolean", "description": "As `.gds.gz`" }
                }
            }),
        ),
    ];
    all.extend(
        lunarlayout_engine::catalog()
            .into_iter()
            .filter(|c| !LEFT_OUT.contains(&c.id))
            .map(|c| {
                let label = match c.id {
                    "layout.undo" => "Undo Layout Edit",
                    "layout.redo" => "Redo Layout Edit",
                    _ => c.label,
                };
                let schema = if OF_SCHEMATIC.contains(&c.id) {
                    netlist_optional(c.params_schema)
                } else {
                    c.params_schema
                };
                meta(c.id, label, schema)
            }),
    );
    all
}

/// Whether `id` puts another layout, or another step of its history, in place of the open one. A batch, a
/// script or a proposal works on what is open, as it does for the schematic.
pub(crate) fn replaces_layout(id: &str) -> bool {
    matches!(
        id,
        "layout.new" | "layout.load" | "layout.close" | "layout.undo" | "layout.redo"
    )
}

/// Whether `id` edits the open layout.
pub(crate) fn edits_layout(id: &str) -> bool {
    id.starts_with("layout.")
        && !replaces_layout(id)
        && lunarlayout_engine::catalog()
            .iter()
            .any(|c| c.edits && c.id == id)
}

/// Whether `id` sets what later layout commands work on: the cell, the selection, the grid or the PDK.
pub(crate) fn sets_up_layout(id: &str) -> bool {
    id.starts_with("layout.select.")
        || matches!(
            id,
            "layout.cell.open" | "layout.grid.set" | "layout.tech.set"
        )
}

/// The open layout before a batch, a script or the trial run of a proposal. A clone shares the shapes.
pub(crate) struct LayoutBefore {
    layout: LoadedLayout,
    changed: bool,
}

/// Which layout a proposal is for, and what it does to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LayoutProposal {
    pub name: String,
    /// What changes, cell by cell.
    pub changes: Vec<CellChange>,
    /// The open layout and its step, as the proposal was made for.
    #[serde(skip)]
    base: (u64, u64),
}

impl LayoutProposal {
    /// In one line: `Layout inv: cell inv: 2 shapes added`.
    #[must_use]
    pub fn summary(&self) -> String {
        let all: Vec<String> = self.changes.iter().map(ToString::to_string).collect();
        if all.is_empty() {
            return format!("Layout {}: no change", self.name);
        }
        format!("Layout {}: {}", self.name, all.join("; "))
    }
}

/// How the open layout is related to that of a proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutMatch {
    Same,
    /// It was changed since.
    Changed,
    /// Another layout is open, or none.
    Other,
}

/// A layout to check, and whether it is the open one as it is.
pub(crate) struct ToCheck {
    pub opened: OpenedLayout,
    /// The file before it was read.
    pub on_disk: Option<FileStamp>,
    pub is_open: bool,
}

impl Session {
    /// The open layout as it is, when one of the commands `ids` can change it.
    pub(crate) fn layout_before<'a>(
        &self,
        mut ids: impl Iterator<Item = &'a str>,
    ) -> Option<LayoutBefore> {
        if !ids.any(|id| edits_layout(id) || sets_up_layout(id)) {
            return None;
        }
        self.layout.clone().map(|layout| LayoutBefore {
            layout,
            changed: self.layout_changed,
        })
    }

    /// Put the layout back as it was.
    pub(crate) fn restore_layout(&mut self, before: Option<LayoutBefore>) {
        if let Some(before) = before {
            self.layout = Some(before.layout);
            self.layout_changed = before.changed;
        }
    }

    /// Make one step of the layout's history of all edits since `before`. Returns whether there were any.
    pub(crate) fn join_layout_steps(&mut self, before: Option<&LayoutBefore>, label: &str) -> bool {
        let layout = self.layout.as_mut().zip(before);
        layout.is_some_and(|(l, before)| l.editor.join_steps(&before.layout.editor, label))
    }

    /// What was done to the layout since `before`, for a proposal.
    pub(crate) fn layout_proposal(&self, before: Option<&LayoutBefore>) -> Option<LayoutProposal> {
        let (now, before) = (self.layout.as_ref()?, &before?.layout);
        let was = &before.editor;
        Some(LayoutProposal {
            name: before.layout().name.clone(),
            changes: changed_cells(was.layout(), now.layout()),
            base: (was.id(), was.step()),
        })
    }

    /// Steps that put the open cell and the selection back as they are now, before the steps of a proposal
    /// that is applied later.
    pub(crate) fn layout_set_up(&self) -> Vec<BatchStep> {
        let Some(l) = &self.layout else {
            return Vec::new();
        };
        let ids: Vec<u32> = l.editor.selection().iter().map(|id| id.0).collect();
        let step = |id: &str, params: Value| BatchStep {
            id: id.to_owned(),
            params,
        };
        vec![
            step("layout.cell.open", json!({ "name": l.editor.cell() })),
            step("layout.select.set", json!({ "ids": ids })),
        ]
    }

    /// Whether the open layout is still the one `proposal` was made for.
    #[must_use]
    pub fn layout_match(&self, proposal: &LayoutProposal) -> LayoutMatch {
        match &self.layout {
            Some(l) if (l.editor.id(), l.editor.step()) == proposal.base => LayoutMatch::Same,
            Some(l) if l.editor.id() == proposal.base.0 => LayoutMatch::Changed,
            _ => LayoutMatch::Other,
        }
    }

    /// Whether `layout.*` command `id` can do something now.
    pub(crate) fn layout_enabled(&self, id: &str) -> bool {
        let Some(l) = &self.layout else {
            return matches!(id, "layout.load" | "layout.new");
        };
        match id {
            "layout.undo" => l.editor.undo_label().is_some(),
            "layout.redo" => l.editor.redo_label().is_some(),
            "layout.edit.move" | "layout.edit.copy" | "layout.edit.turn" | "layout.edit.delete"
            | "layout.edit.layer" => !l.editor.selection().is_empty(),
            _ => true,
        }
    }

    /// Refuse to drop unsaved changes, unless told to.
    pub(crate) fn keep_unsaved_layout(&self, params: &Value) -> Result<(), EngineError> {
        let modified = self.layout.as_ref().is_some_and(LoadedLayout::is_modified);
        if modified && !parse_bool_param(params, "discard", false)? {
            return Err(invalid(
                "the open layout has unsaved changes; save it first, or pass `discard`",
            ));
        }
        Ok(())
    }

    pub(super) fn cmd_layout_new(&mut self, params: &Value) -> Result<Value, EngineError> {
        self.keep_unsaved_layout(params)?;
        let name = optional_str(params, "name")?.unwrap_or("untitled");
        let cell = optional_str(params, "cell")?.unwrap_or("top");
        let choice = self.pdk_choice(params)?;
        // The rules for drawing are built in for some PDKs. When such a one is not installed, or
        // nothing here can tell (as in a browser), only its layer properties are missing.
        let wanted = choice.name.or(choice.project);
        let found = self
            .require_tool_host()
            .and_then(|host| Ok(find_pdk(host.as_ref(), wanted, choice.root)?));
        let pdk = match (found, choice.name) {
            (Ok(pdk), _) => Some(pdk),
            (Err(e), Some(name)) if by_name(name).is_none() => return Err(e),
            (Err(_), _) => None,
        };
        let rules = pdk.as_ref().map(|p| p.name.clone());
        let rules = rules.or_else(|| wanted.map(str::to_owned));
        let styles = self.read_styles(pdk.and_then(|p| p.layer_properties).as_deref())?;
        let mut editor = Editor::blank(name, cell, rules.as_deref())?;
        if params.get("grid_um").is_some_and(|v| !v.is_null()) {
            let grid_um = parse_f64_param(params, "grid_um", 0.0)?;
            editor.execute("layout.grid.set", &json!({ "um": grid_um }))?;
        }
        self.put_layout(LoadedLayout {
            editor,
            styles: Arc::new(styles),
            path: None,
            data: None,
            top: cell.to_owned(),
            markers: Vec::new(),
            marker_rows: Vec::new(),
            saved: None,
            on_disk: None,
        });
        self.edit_layout("layout.info", &Value::Null)
    }

    pub(super) fn cmd_layout_export(&self, params: &Value) -> Result<Value, EngineError> {
        let l = self.require_layout()?;
        let packed = parse_bool_param(params, "packed", false)?;
        let copy = l.to_gds(if packed { ".gz" } else { "" }, None)?;
        Ok(json!({
            "name": l.layout().name,
            "size": copy.bytes.len(),
            "gds_base64": base64::encode(&copy.bytes),
        }))
    }

    /// `params` of a command that needs a netlist, or of a batch with such steps, with that of the open
    /// schematic where none is given.
    fn with_netlist(&mut self, id: &str, params: &Value) -> Result<Option<Value>, EngineError> {
        if id == "layout.batch" {
            let mut batch = params.clone();
            let steps = batch.get_mut("steps").and_then(Value::as_array_mut);
            for step in steps.into_iter().flatten() {
                let id = step["id"].as_str().unwrap_or_default().to_owned();
                let given = step.get("params").cloned().unwrap_or(Value::Null);
                if OF_SCHEMATIC.contains(&id.as_str())
                    && let Some(params) = self.with_netlist(&id, &given)?
                {
                    step["params"] = params;
                }
            }
            return Ok(Some(batch));
        }
        if !OF_SCHEMATIC.contains(&id) || optional_str(params, "netlist")?.is_some() {
            return Ok(None);
        }
        let probe = self.cross_probe(None)?;
        let mut params = params.as_object().cloned().unwrap_or_default();
        params.insert("netlist".to_owned(), json!(&**probe.netlist()));
        Ok(Some(Value::Object(params)))
    }

    /// Run a command of LunarLayout's editor on the open layout.
    pub(super) fn edit_layout(&mut self, id: &str, params: &Value) -> Result<Value, EngineError> {
        if !lunarlayout_engine::catalog().iter().any(|c| c.id == id) {
            return Err(EngineError::UnknownCommand(id.to_owned()));
        }
        self.require_layout()?;
        let with_netlist = self.with_netlist(id, params)?;
        let params = with_netlist.as_ref().unwrap_or(params);
        let cells = self.cell_files();
        let Some(l) = self.layout.as_mut() else {
            return Err(EngineError::UnknownCommand(id.to_owned()));
        };
        let (revision, edits) = (l.editor.revision(), l.editor.edits());
        let was_top = l.layout().top_cells().contains(&l.top.as_str());
        l.editor.use_files(cells);
        let out = l.editor.execute(id, params)?;
        if l.editor.edits() != edits {
            l.follow_top(was_top);
        }
        if l.editor.revision() != revision || id == "layout.grid.set" {
            self.layout_changed = true;
            self.bump_revision();
        }
        Ok(out)
    }

    /// Get the layout to check and find its PDK. The open layout is checked as it is on screen,
    /// saved or not. A file is always read again, as it may have changed since it was loaded; our
    /// own reader goes first, because it refuses broken files that the tools would quietly accept
    /// in part.
    pub(crate) fn layout_to_check(&self, params: &Value) -> Result<ToCheck, EngineError> {
        let host = self.require_tool_host()?;
        let choice = self.pdk_choice(params)?;
        let asked = optional_str(params, "layout")?;
        let open = self
            .loaded_layout()
            .filter(|l| asked.is_none() || l.path.as_deref() == asked);
        let read = |path: &str| -> Result<ToCheck, EngineError> {
            Ok(ToCheck {
                on_disk: host.stamp(&LayoutSource::find(host.as_ref(), path)?.path),
                opened: open_layout(host.as_ref(), path, choice)?,
                is_open: false,
            })
        };
        let Some(l) = open else {
            let path = asked
                .ok_or_else(|| invalid("no layout: pass `layout` or run `layout.load` first"))?;
            return read(path);
        };
        let source = match (&l.path, l.is_modified()) {
            (Some(path), false) => {
                let source = LayoutSource::find(host.as_ref(), path)?;
                let same = l.saved.is_some_and(|saved| {
                    host.read_file(&source.path, lunarlayout::MAX_GDS_BYTES)
                        .is_ok_and(|bytes| FileMark::of(&bytes) == saved)
                });
                if !same {
                    return read(path);
                }
                source
            }
            _ => LayoutSource::unsaved(
                l.path.as_deref().unwrap_or(&l.layout().name),
                l.to_gds("", None)?.bytes,
                l.layout(),
            ),
        };
        Ok(ToCheck {
            opened: with_pdk(host.as_ref(), source, (**l.layout()).clone(), choice)?,
            on_disk: l.on_disk,
            is_open: true,
        })
    }
}
