// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing the open layout (`layout.*`): a new one, its contents for saving, and every command of
//! FerroLayout's editor, which has its own undo history beside the schematic's.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use ferrolayout::{Layout, WriteOptions, gzip};
use ferrolayout_engine::{EditError, Editor};
use ferroschem_verify::{LayoutSource, OpenedLayout, find_pdk, open_layout, with_pdk};
use serde_json::{Value, json};

use super::{LoadedLayout, invalid, optional_str};
use crate::registry::CommandMeta;
use crate::{EngineError, Session, base64, parse_bool_param, parse_f64_param};

/// Size of a database unit in a new layout: 1 nm, as in the PDKs FerroLayout knows.
const NEW_DBU_UM: f64 = 0.001;
/// Drawing grid of a new layout, in micrometres: the manufacturing grid of those PDKs.
const NEW_GRID_UM: f64 = 0.005;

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

    /// `written` is now in the file `path`. Later changes still count as unsaved. Returns `false`
    /// when it was another layout.
    pub fn mark_saved(&mut self, written: &SavedLayout, path: Option<String>) -> bool {
        if written.editor != self.editor.id() {
            return false;
        }
        self.editor.mark_step_saved(written.step);
        self.saved = Some(written.mark);
        self.data = None;
        if path.is_some() {
            self.path = path;
        }
        true
    }

    /// This is work kept from an earlier run. It belongs to the file `path`, but is not in it.
    pub fn mark_recovered(&mut self, path: Option<String>) {
        self.path = path;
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

/// Commands of the editor that FerroSchem has under another name.
const LEFT_OUT: [&str; 1] = ["layout.commands"];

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
                    "dbu_um": { "type": "number", "description": "Size of its unit; 0.001 by default" },
                    "grid_um": { "type": "number", "description": "Drawing grid; 0.005 by default" },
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
        ferrolayout_engine::catalog()
            .into_iter()
            .filter(|c| !LEFT_OUT.contains(&c.id))
            .map(|c| {
                let label = match c.id {
                    "layout.undo" => "Undo Layout Edit",
                    "layout.redo" => "Redo Layout Edit",
                    _ => c.label,
                };
                meta(c.id, label, c.params_schema)
            }),
    );
    all
}

/// Whether `id` changes a layout. Such commands are no part of a schematic's batch, script or
/// proposal: those are undone with the schematic.
pub(crate) fn changes_layout(id: &str) -> bool {
    matches!(id, "layout.new" | "layout.load" | "layout.close")
        || (id.starts_with("layout.")
            && ferrolayout_engine::catalog()
                .iter()
                .any(|c| c.edits && c.id == id))
}

/// A layout to check, and whether it is the open one as it is.
pub(crate) struct ToCheck {
    pub opened: OpenedLayout,
    pub is_open: bool,
}

impl Session {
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
        let dbu_um = parse_f64_param(params, "dbu_um", NEW_DBU_UM)?;
        let grid_um = parse_f64_param(params, "grid_um", NEW_GRID_UM)?;
        let choice = self.pdk_choice(params)?;
        // Without a PDK named, one that is not installed only means that no layers are offered.
        let pdk = match (&self.tool_host, choice.name) {
            (Some(host), Some(name)) => Some(find_pdk(host.as_ref(), Some(name), choice.root)?),
            (Some(host), None) => find_pdk(host.as_ref(), choice.project, choice.root).ok(),
            (None, Some(_)) => {
                self.require_tool_host()?;
                None
            }
            (None, None) => None,
        };
        let styles = self.read_styles(pdk.and_then(|p| p.layer_properties).as_deref())?;
        let mut layout = Layout::new(name, dbu_um).map_err(EditError::from)?;
        layout.create_cell(cell).map_err(EditError::from)?;
        let mut editor = Editor::new(layout, None)?;
        editor.execute("layout.grid.set", &json!({ "um": grid_um }))?;
        self.put_layout(LoadedLayout {
            editor,
            styles: Arc::new(styles),
            path: None,
            data: None,
            top: cell.to_owned(),
            markers: Vec::new(),
            marker_rows: Vec::new(),
            saved: None,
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

    /// Run a command of FerroLayout's editor on the open layout.
    pub(super) fn edit_layout(&mut self, id: &str, params: &Value) -> Result<Value, EngineError> {
        if !ferrolayout_engine::catalog().iter().any(|c| c.id == id) {
            return Err(EngineError::UnknownCommand(id.to_owned()));
        }
        self.require_layout()?;
        let Some(l) = self.layout.as_mut() else {
            return Err(EngineError::UnknownCommand(id.to_owned()));
        };
        let (revision, edits) = (l.editor.revision(), l.editor.edits());
        let was_top = l.layout().top_cells().contains(&l.top.as_str());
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
        let Some(l) = open else {
            let path = asked
                .ok_or_else(|| invalid("no layout: pass `layout` or run `layout.load` first"))?;
            return Ok(ToCheck {
                opened: open_layout(host.as_ref(), path, choice)?,
                is_open: false,
            });
        };
        let source = match (&l.path, l.is_modified()) {
            (Some(path), false) => {
                let source = LayoutSource::find(host.as_ref(), path)?;
                let same = l.saved.is_some_and(|saved| {
                    host.read_file(&source.path, ferrolayout::MAX_GDS_BYTES)
                        .is_ok_and(|bytes| FileMark::of(&bytes) == saved)
                });
                if !same {
                    return Ok(ToCheck {
                        opened: open_layout(host.as_ref(), path, choice)?,
                        is_open: false,
                    });
                }
                source
            }
            _ => LayoutSource::unsaved(
                l.path.as_deref().unwrap_or(&l.layout().name),
                l.to_gds("", None)?.bytes,
            ),
        };
        Ok(ToCheck {
            opened: with_pdk(host.as_ref(), source, (**l.layout()).clone(), choice)?,
            is_open: true,
        })
    }
}
