// SPDX-License-Identifier: GPL-3.0-or-later
//! Engine (layer L2): the single command surface used by the UI, CLI, MCP
//! server, scripts and the built-in assistant.
//!
//! Command ids are our own dotted lower-case names: `<area>.<thing>[.<variant>]`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod base64;
mod history;
mod query;
mod registry;
mod selection;
mod sheet;

use ferroschem_core::{Document, Point, Schematic};
use ferroschem_render::MemoryLibrary;
use serde_json::Value;

pub use history::{History, HistoryEntry, MAX_HISTORY_ENTRIES, MAX_HISTORY_OBJECTS};
pub use registry::{CommandMeta, command_catalog};
pub use selection::{SelectionMode, SelectionSet};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("unknown command: {0}")]
    UnknownCommand(String),
    #[error("invalid parameters: {0}")]
    InvalidParams(String),
    #[error("format error: {0}")]
    Format(#[from] ferroschem_format::FormatError),
    #[error("netlist error: {0}")]
    Netlist(#[from] ferroschem_netlist::NetlistError),
    #[error("render error: {0}")]
    Render(#[from] ferroschem_render::RenderError),
}

/// An open design, its symbol/subcircuit library, canonical selection, undo history,
/// and active hierarchy stack.
#[derive(Debug)]
pub struct Session {
    pub document: Document,
    pub document_name: Option<String>,
    pub library: MemoryLibrary,
    pub selection: SelectionSet,
    pub grid_spacing: f64,
    pub snap_to_grid: bool,
    history: History,
    hierarchy_stack: Vec<sheet::HierarchyEntry>,
    revision: u64,
}

impl Default for Session {
    fn default() -> Self {
        let document = Document::Schematic(Schematic::default());
        let selection = SelectionSet::default();
        let initial_entry = HistoryEntry {
            label: "Empty".to_owned(),
            command_id: "session.init".to_owned(),
            is_group: false,
            step_count: 1,
            document: document.clone(),
            document_name: None,
            selection: selection.clone(),
        };
        Self {
            document,
            document_name: None,
            library: MemoryLibrary::new(),
            selection,
            grid_spacing: 20.0,
            snap_to_grid: true,
            history: History::new(initial_entry),
            hierarchy_stack: Vec::new(),
            revision: 0,
        }
    }
}

impl Session {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Monotonic counter incremented whenever document, history, library, or hierarchy changes.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) const fn bump_revision(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }

    /// Read-only view of the active sheet's bounded undo/history timeline.
    #[must_use]
    pub const fn history(&self) -> &History {
        &self.history
    }

    /// Return the active hierarchy path (e.g. `""` at root, `"x1."` inside `x1`).
    #[must_use]
    pub fn hier_path(&self) -> String {
        let mut out = String::new();
        for entry in &self.hierarchy_stack {
            out.push_str(&entry.instance_name);
            out.push('.');
        }
        out
    }

    /// Run a command by id with JSON parameters. Never opens a dialog.
    pub fn execute(&mut self, id: &str, params: &Value) -> Result<Value, EngineError> {
        match id {
            "cmd.list" => Ok(self.cmd_list()),
            "sch.wire.count" => {
                let count = self
                    .document
                    .as_schematic()
                    .map_or(0, |sch| sch.wires.len());
                Ok(Value::from(count))
            }
            "doc.load" => self.cmd_doc_load(params),
            "doc.referenced_symbols" => Ok(self.cmd_doc_referenced_symbols()),
            "doc.instances" => Ok(self.cmd_doc_instances()),
            "lib.register_symbol" => self.cmd_lib_register_symbol(params),
            "lib.register_schematic" => self.cmd_lib_register_schematic(params),
            "hier.descend" => self.cmd_hier_descend(params),
            "hier.ascend" => self.cmd_hier_ascend(),
            "net.list" => self.cmd_net_list(),
            "net.inspect" => self.cmd_net_inspect(params),
            "netlist.spice" => self.cmd_netlist_spice(params),
            "view.render" => self.cmd_view_render(params),
            "sel.get" => Ok(self.cmd_sel_get()),
            "sel.set" => self.cmd_sel_set(params),
            "sel.clear" => Ok(self.cmd_sel_clear()),
            "sel.all" => Ok(self.cmd_sel_all()),
            "sel.box" => self.cmd_sel_box(params),
            "edit.undo" => self.cmd_edit_undo(),
            "edit.redo" => self.cmd_edit_redo(),
            "edit.history.list" => Ok(self.cmd_edit_history_list()),
            "edit.history.goto" => self.cmd_edit_history_goto(params),
            other => Err(EngineError::UnknownCommand(other.to_owned())),
        }
    }
}

pub(crate) fn parse_u32_param(params: &Value, key: &str, default: u32) -> Result<u32, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a positive u32"))),
    }
}

pub(crate) fn parse_f64_param(params: &Value, key: &str, default: f64) -> Result<f64, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a finite number"))),
    }
}

pub(crate) fn parse_bool_param(
    params: &Value,
    key: &str,
    default: bool,
) -> Result<bool, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a boolean"))),
    }
}

pub(crate) fn parse_point_param(params: &Value, key: &str) -> Result<Point, EngineError> {
    let raw = params
        .get(key)
        .ok_or_else(|| EngineError::InvalidParams(format!("missing point parameter `{key}`")))?;
    let (x, y) =
        if let Some(arr) = raw.as_array() {
            if arr.len() != 2 {
                return Err(EngineError::InvalidParams(format!(
                    "`{key}` array must have exactly 2 elements [x, y]"
                )));
            }
            let x = arr.first().and_then(Value::as_f64).ok_or_else(|| {
                EngineError::InvalidParams(format!("`{key}[0]` must be a number"))
            })?;
            let y = arr.get(1).and_then(Value::as_f64).ok_or_else(|| {
                EngineError::InvalidParams(format!("`{key}[1]` must be a number"))
            })?;
            (x, y)
        } else if let Some(obj) = raw.as_object() {
            let x = obj
                .get("x")
                .and_then(Value::as_f64)
                .ok_or_else(|| EngineError::InvalidParams(format!("`{key}.x` must be a number")))?;
            let y = obj
                .get("y")
                .and_then(Value::as_f64)
                .ok_or_else(|| EngineError::InvalidParams(format!("`{key}.y` must be a number")))?;
            (x, y)
        } else {
            return Err(EngineError::InvalidParams(format!(
                "`{key}` must be [x, y] or {{ x, y }}"
            )));
        };
    let pt = Point::new(x, y);
    if !pt.is_finite() {
        return Err(EngineError::InvalidParams(format!(
            "`{key}` coordinates must be finite"
        )));
    }
    Ok(pt)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn rejects_unknown_command_or_bad_render_params() {
        let mut s = Session::new();
        assert!(matches!(
            s.execute("nope", &Value::Null),
            Err(EngineError::UnknownCommand(_))
        ));
        assert!(matches!(
            s.execute("view.render", &json!({ "format": "bmp" })),
            Err(EngineError::InvalidParams(_))
        ));
        assert!(matches!(
            s.execute("view.render", &json!({ "palette": "neon" })),
            Err(EngineError::InvalidParams(_))
        ));
        assert_eq!(
            parse_point_param(&json!({ "p": { "x": 10.0, "y": -20.0 } }), "p").ok(),
            Some(Point::new(10.0, -20.0))
        );
        assert!(parse_point_param(&json!({ "p": [1.0] }), "p").is_err());
    }
}
