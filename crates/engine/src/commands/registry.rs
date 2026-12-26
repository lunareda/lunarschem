// SPDX-License-Identifier: GPL-3.0-or-later
//! Command metadata registry (`CommandMeta`), enablement rules, and `cmd.list`.

use crate::layout::edit::edits_layout;
use crate::simulation::hdl_sources::edits_sources;
use crate::simulation::with_layouts::with_parameters;
use serde_json::{Value, json};

use crate::Session;

/// Declarative metadata describing one command exposed by [`Session::execute`].
#[derive(Debug, Clone)]
pub struct CommandMeta {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub mutates_document: bool,
    pub params_schema: Value,
}

impl CommandMeta {
    /// Whether it edits the document, the open layout or a source, so that an assistant's use of it is staged for review.
    #[must_use]
    pub fn edits(&self) -> bool {
        self.mutates_document || edits_layout(self.id) || edits_sources(self.id)
    }
}

/// Whether a command works with the whole circuit, so that the sheets below the open one have to be
/// loaded before it runs. A program that loads sheets only when they are needed asks this first.
#[must_use]
pub fn needs_sheets_below(id: &str) -> bool {
    matches!(
        id,
        "netlist.spice"
            | "netlist.verilog"
            | "netlist.vhdl"
            | "net.highlight.boundary"
            | "doc.export_xschem"
            | "sim.prepare"
            | "sim.layouts.list"
            | "sim.run"
            | "sim.corners.prepare"
            | "sim.corners.run"
            | "script.eval"
    ) || id.starts_with("layout.devices.")
        || id == "layout.probe"
        || id.starts_with("verify.")
        || id.starts_with("hdl.")
}

/// Return metadata and JSON parameter schemas for every command supported by [`Session::execute`].
#[must_use]
pub fn command_catalog() -> Vec<CommandMeta> {
    let mut all = schematic_catalog();
    all.extend(crate::layout::catalog());
    all.extend(crate::verify::catalog());
    all.push(crate::simulation::with_layouts::catalog());
    all.extend(crate::simulation::hdl::catalog());
    all.extend(crate::library::fetch::catalog());
    all.extend(crate::workspace::catalog());
    all.extend(crate::app_update::catalog());
    all
}

fn schematic_catalog() -> Vec<CommandMeta> {
    vec![
        CommandMeta {
            id: "cmd.list",
            label: "List Commands",
            category: "system",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "sch.wire.count",
            label: "Count Wires",
            category: "query",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "sch.wire.add",
            label: "Add Wire",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["a", "b"],
                "properties": {
                    "a": { "description": "Start point: [x, y], { x, y }, or a pin reference such as \"R1:2\" or { \"pin\": \"R1:2\" } (instance name, colon, pin name or 1-based pin number)" },
                    "b": { "description": "End point, in the same forms as `a`" },
                    "lab": { "type": "string", "description": "Name the net: places the same net label part as the Net Label tool on the new wire (once per net); the wire itself carries no name" },
                    "props": { "type": "object" },
                    "snap": { "type": "boolean" },
                    "route": { "type": "string", "enum": ["auto", "direct", "manhattan_h", "manhattan_v"], "description": "auto (the default when an end is a pin reference) goes round parts and never joins another pin or wire. The others are drawn as asked: they join the pins they pass, and skip the stretch through a part that would short it" },
                    "split": { "type": "boolean", "description": "Default true: split wires where they join and skip stretches that would short a part. false draws exactly the segments asked for" }
                }
            }),
        },
        CommandMeta {
            id: "sch.wire.move",
            label: "Move Wires",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["dx", "dy"],
                "properties": {
                    "indices": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "snap": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "sch.wire.label",
            label: "Add Net Label",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["index"],
                "properties": {
                    "index": { "type": "integer", "minimum": 0, "description": "The wire whose net to name" },
                    "lab": { "type": "string", "description": "The net name. Left out: the label already on the net is selected, or one with the default name is placed for the user to rename" }
                }
            }),
        },
        CommandMeta {
            id: "sch.wire.delete",
            label: "Delete Wires",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": { "indices": { "type": "array", "items": { "type": "integer", "minimum": 0 } } }
            }),
        },
        CommandMeta {
            id: "sch.instance.place",
            label: "Place Instance",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["symbol"],
                "properties": {
                    "symbol": { "type": "string" },
                    "pos": { "description": "Origin [x, y] or { x, y }, or \"auto\" (the default) to place the part in free space without overlapping others" },
                    "near": { "type": "string", "description": "With automatic placement, the name of an instance to place the new part next to, such as \"R1\"" },
                    "name": { "type": "string", "description": "Optional instance designator alias for props.name. Must not be in use by another part" },
                    "name_in_use": { "type": "string", "enum": ["error", "next"], "description": "When the given name is taken: refuse (the default), or use the next free one" },
                    "rot": { "type": "integer", "minimum": 0, "maximum": 3 },
                    "flip": { "type": "boolean" },
                    "props": { "type": "object" },
                    "auto_name": { "type": "boolean" },
                    "snap": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "sch.instance.move",
            label: "Move Instances",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "indices": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "pos": { "description": "Absolute target [x, y] or { x, y }" },
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "snap": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "sch.instance.rotate",
            label: "Rotate Instances",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "indices": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "turns": { "type": "integer" }
                }
            }),
        },
        CommandMeta {
            id: "sch.instance.flip",
            label: "Flip Instances",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "indices": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "axis": { "type": "string", "enum": ["x", "y"] }
                }
            }),
        },
        CommandMeta {
            id: "sch.instance.delete",
            label: "Delete Instances",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": { "indices": { "type": "array", "items": { "type": "integer", "minimum": 0 } } }
            }),
        },
        CommandMeta {
            id: "sch.instance.move_label",
            label: "Move Component Label",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["label_index"],
                "properties": {
                    "instance": { "type": "integer", "minimum": 0 },
                    "label_index": { "type": "integer", "minimum": 0 },
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "offset": { "description": "Direct local [dx, dy] offset" },
                    "snap": { "type": "boolean" },
                    "grid": { "type": "number", "exclusiveMinimum": 0 }
                }
            }),
        },
        CommandMeta {
            id: "sch.instance.reset_labels",
            label: "Reset Component Label Positions",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "instance": { "type": "integer", "minimum": 0 },
                    "label_index": { "type": "integer", "minimum": 0 }
                }
            }),
        },
        CommandMeta {
            id: "sch.instance.set_label_visibility",
            label: "Show/Hide Component Labels",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["visible"],
                "properties": {
                    "instance": { "type": "integer", "minimum": 0 },
                    "label_index": { "type": "integer", "minimum": 0 },
                    "label_indices": {
                        "type": "array",
                        "items": { "type": "integer", "minimum": 0 }
                    },
                    "visible": { "type": "boolean" },
                    "all": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "sch.subcircuit.make",
            label: "Make Subcircuit",
            category: "schematic",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Name of the new cell, without an ending" },
                    "indices": {
                        "type": "array",
                        "items": { "type": "integer", "minimum": 0 },
                        "description": "Instances to move into it; the selection when left out"
                    }
                },
                "required": ["name"]
            }),
        },
        CommandMeta {
            id: "sch.subcircuit.dissolve",
            label: "Dissolve Subcircuit",
            category: "schematic",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "instance": { "type": "string" },
                    "index": { "type": "integer", "minimum": 0 }
                },
                "description": "Puts the parts inside one subcircuit in its place; the selected instance when neither is given"
            }),
        },
        CommandMeta {
            id: "sch.prop.set",
            label: "Set Property",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["key", "value"],
                "properties": {
                    "target": {
                        "type": "object",
                        "description": "{ kind, index } or { kind: 'instance'|'pin', name }"
                    },
                    "key": { "type": "string" },
                    "value": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "sch.prop.remove",
            label: "Remove Property",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["key"],
                "properties": {
                    "target": {
                        "type": "object",
                        "description": "{ kind, index } or { kind: 'instance'|'pin', name }"
                    },
                    "key": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "doc.new",
            label: "New Blank Document",
            category: "document",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["schematic", "symbol"] },
                    "name": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "doc.load",
            label: "Load Document",
            category: "document",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["text"],
                "properties": { "text": { "type": "string" }, "name": { "type": "string" } }
            }),
        },
        CommandMeta {
            id: "doc.netlist_block.set",
            label: "Set Document Netlist Block",
            category: "document",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["key", "value"],
                "properties": { "key": { "type": "string" }, "value": { "type": "string" } }
            }),
        },
        CommandMeta {
            id: "doc.netlist_block.remove",
            label: "Remove Document Netlist Block",
            category: "document",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["key"],
                "properties": { "key": { "type": "string" } }
            }),
        },
        CommandMeta {
            id: "doc.export",
            label: "Export Document",
            category: "document",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "format": { "type": "string", "enum": ["native", "xschem"] },
                    "sheet": { "type": "string", "enum": ["shown", "top"] }
                }
            }),
        },
        CommandMeta {
            id: "doc.export_xschem",
            label: "Export Design for xschem",
            category: "document",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "doc.grid.set",
            label: "Configure Grid & Snap",
            category: "document",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "spacing": { "type": "number", "exclusiveMinimum": 0 },
                    "snap": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "doc.find",
            label: "Find Across Sheet / Hierarchy",
            category: "document",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": { "type": "string" },
                    "scope": { "type": "string", "enum": ["sheet", "hierarchy"] },
                    "regex": { "type": "boolean" },
                    "case_sensitive": { "type": "boolean" },
                    "whole_word": { "type": "boolean" },
                    "prop_key": { "type": "string" },
                    "targets": { "type": "array", "items": { "type": "string" } },
                    "max_results": { "type": "integer", "minimum": 1, "maximum": 5000 }
                }
            }),
        },
        CommandMeta {
            id: "doc.replace",
            label: "Find & Replace Across Sheet / Hierarchy",
            category: "document",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["query", "replacement"],
                "properties": {
                    "query": { "type": "string" },
                    "replacement": { "type": "string" },
                    "scope": { "type": "string", "enum": ["sheet", "hierarchy"] },
                    "regex": { "type": "boolean" },
                    "case_sensitive": { "type": "boolean" },
                    "whole_word": { "type": "boolean" },
                    "prop_key": { "type": "string" },
                    "targets": { "type": "array", "items": { "type": "string" } },
                    "dry_run": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "doc.referenced_symbols",
            label: "List Referenced Symbols",
            category: "document",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "doc.instances",
            label: "List Instances",
            category: "document",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "doc.sheets.unsaved",
            label: "List Unsaved Subcircuit Sheets",
            category: "document",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "doc.sheets.mark_saved",
            label: "Mark Subcircuit Sheets Saved",
            category: "document",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "names": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["names"]
            }),
        },
        CommandMeta {
            id: "doc.subcircuit_refs",
            label: "List Missing Subcircuit Sheets and Symbols",
            category: "document",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "lib.register_symbol",
            label: "Register Library Symbol",
            category: "library",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["name", "text"],
                "properties": {
                    "name": { "type": "string" },
                    "text": { "type": "string" },
                    "unsaved": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "lib.register_schematic",
            label: "Register Library Schematic",
            category: "library",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["name", "text"],
                "properties": {
                    "name": { "type": "string" },
                    "text": { "type": "string" },
                    "unsaved": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "lib.register_generator",
            label: "Register Generator Script",
            category: "library",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["name", "text"],
                "properties": { "name": { "type": "string" }, "text": { "type": "string" } }
            }),
        },
        CommandMeta {
            id: "lib.list",
            label: "List Component Libraries",
            category: "library",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "library": { "type": "string" },
                    "category": { "type": "string" },
                    "kind": { "type": "string", "enum": ["project", "pdk", "user", "builtin"] },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 1000 },
                    "offset": { "type": "integer", "minimum": 0 }
                }
            }),
        },
        CommandMeta {
            id: "lib.search",
            label: "Search Component Libraries",
            category: "library",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": { "type": "string" },
                    "library": { "type": "string" },
                    "category": { "type": "string" },
                    "kind": { "type": "string", "enum": ["project", "pdk", "user", "builtin"] },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200 }
                }
            }),
        },
        CommandMeta {
            id: "lib.inspect",
            label: "Inspect Library Component",
            category: "library",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "render_png": { "type": "boolean" },
                    "width": { "type": "integer", "minimum": 32, "maximum": 1024 },
                    "height": { "type": "integer", "minimum": 32, "maximum": 1024 },
                    "palette": { "type": "string", "enum": ["dark_ic", "light_cad", "paper"] }
                }
            }),
        },
        CommandMeta {
            id: "hier.descend",
            label: "Descend Into Subcircuit",
            category: "hierarchy",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "instance": { "type": "string" },
                    "index": { "type": "integer", "minimum": 0 }
                }
            }),
        },
        CommandMeta {
            id: "hier.ascend",
            label: "Ascend To Parent Sheet",
            category: "hierarchy",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "hier.navigate",
            label: "Navigate To Hierarchy Path",
            category: "hierarchy",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": { "path": { "type": "array", "items": { "type": "string" } } }
            }),
        },
        CommandMeta {
            id: "net.list",
            label: "List Nets & Ports",
            category: "netlist",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "net.inspect",
            label: "Inspect Net",
            category: "netlist",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["name"],
                "properties": { "name": { "type": "string" } }
            }),
        },
        CommandMeta {
            id: "net.highlight.add",
            label: "Highlight Net",
            category: "netlist",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["net"],
                "properties": {
                    "net": { "type": "string" },
                    "color": { "type": "integer", "minimum": 0, "maximum": 7 }
                }
            }),
        },
        CommandMeta {
            id: "net.highlight.remove",
            label: "Unhighlight Net",
            category: "netlist",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["net"],
                "properties": { "net": { "type": "string" } }
            }),
        },
        CommandMeta {
            id: "net.highlight.clear",
            label: "Clear Net Highlights",
            category: "netlist",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "net.highlight.list",
            label: "List Highlighted Nets",
            category: "netlist",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "net.highlight.boundary",
            label: "Highlight Analog and Digital Boundary Nets",
            category: "netlist",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "erc.run",
            label: "Run Electrical Rule Check (ERC)",
            category: "netlist",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "hierarchy": { "type": "boolean" },
                    "check_grid": { "type": "boolean" },
                    "grid_spacing": { "type": "number", "exclusiveMinimum": 0 },
                    "strict_drivers": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "netlist.spice",
            label: "Generate SPICE Netlist",
            category: "netlist",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "top_name": { "type": "string" },
                    "top_is_subckt": { "type": "boolean" },
                    "uppercase_subckt": { "type": "boolean" },
                    "spiceprefix": { "type": "boolean" },
                    "hierarchical": { "type": "boolean" },
                    "strict_scripts": { "type": "boolean" },
                    "lvs_netlist": { "type": "boolean" },
                    "lvs_ignore": { "type": "boolean" },
                    "hdl_cells": { "type": "boolean", "description": "Write Verilog and VHDL blocks as cells of a layout, not as code to run; always with `lvs_netlist`" },
                    "whole_document": { "type": "boolean", "description": "From the top sheet, also when a subcircuit's sheet is shown" },
                    "simulator": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "netlist.verilog",
            label: "Generate Verilog Netlist",
            category: "netlist",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "top_name": { "type": "string" },
                    "hierarchical": { "type": "boolean" },
                    "verilog_2001": { "type": "boolean" },
                    "bitblast": { "type": "boolean" },
                    "split_files": { "type": "boolean" },
                    "strict_scripts": { "type": "boolean" },
                    "lvs_ignore": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "netlist.vhdl",
            label: "Generate VHDL Netlist",
            category: "netlist",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "top_name": { "type": "string" },
                    "hierarchical": { "type": "boolean" },
                    "split_files": { "type": "boolean" },
                    "strict_scripts": { "type": "boolean" },
                    "lvs_ignore": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "view.render",
            label: "Render SVG / PNG",
            category: "view",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "format": { "type": "string", "enum": ["svg", "png"] },
                    "palette": { "type": "string", "enum": ["dark_ic", "light_cad", "paper"] },
                    "width": { "type": "integer", "minimum": 1 },
                    "height": { "type": "integer", "minimum": 1 },
                    "padding": { "type": "number" },
                    "grid": { "type": "boolean" },
                    "show_hidden_text": { "type": "boolean" },
                    "show_pins": { "type": "boolean" },
                    "show_param_labels": { "type": "boolean" },
                    "text_scale_percent": { "type": "integer", "minimum": 50, "maximum": 300 }
                }
            }),
        },
        CommandMeta {
            id: "view.compact_helpers",
            label: "Compact Helper Blocks",
            category: "view",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "enabled": { "type": "boolean" }
                },
                "required": ["enabled"]
            }),
        },
        CommandMeta {
            id: "ui.layout.reset",
            label: "Reset Layout",
            category: "view",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "sel.get",
            label: "Get Selection",
            category: "selection",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "sel.set",
            label: "Set Selection",
            category: "selection",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "wires": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "instances": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "pins": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "lines": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "rects": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "arcs": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "polygons": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "texts": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "mode": { "type": "string", "enum": ["replace", "add", "remove", "toggle"] }
                }
            }),
        },
        CommandMeta {
            id: "sel.clear",
            label: "Clear Selection",
            category: "selection",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "sel.all",
            label: "Select All",
            category: "selection",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "sel.box",
            label: "Select By Box",
            category: "selection",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["min", "max"],
                "properties": {
                    "min": { "description": "Point [x, y] or { x, y }" },
                    "max": { "description": "Point [x, y] or { x, y }" },
                    "crossing": { "type": "boolean" },
                    "mode": { "type": "string", "enum": ["replace", "add", "remove", "toggle"] }
                }
            }),
        },
        CommandMeta {
            id: "edit.delete",
            label: "Delete Selection",
            category: "edit",
            mutates_document: true,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "edit.copy",
            label: "Copy Selection",
            category: "edit",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "edit.cut",
            label: "Cut Selection",
            category: "edit",
            mutates_document: true,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "edit.paste",
            label: "Paste Clipboard Snippet",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "snippet": { "type": "string" },
                    "pos": { "description": "Point [x, y] or { x, y }" },
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "rot": { "type": "integer" },
                    "flip": { "type": "boolean" },
                    "renumber": { "type": "boolean" },
                    "snap": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "edit.duplicate",
            label: "Duplicate Selection",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "renumber": { "type": "boolean" },
                    "snap": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "edit.rotate",
            label: "Rotate Selection",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "quarter_turns": { "type": "integer" },
                    "pivot": { "description": "Point [x, y] or { x, y }" },
                    "snap": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "edit.flip",
            label: "Flip Selection",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "axis": { "type": "string", "enum": ["x", "y"] },
                    "pivot": { "description": "Point [x, y] or { x, y }" },
                    "snap": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "edit.move",
            label: "Move Selection",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["dx", "dy"],
                "properties": {
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "snap": { "type": "boolean" },
                    "rubberband": { "type": "string", "enum": ["off", "straight", "orthogonal"] },
                    "rot": { "type": "integer" },
                    "flip_x": { "type": "boolean" },
                    "flip_y": { "type": "boolean" },
                    "pivot": { "description": "Point [x, y] or { x, y }" }
                }
            }),
        },
        CommandMeta {
            id: "edit.batch",
            label: "Run Atomic Edit Batch",
            category: "edit",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["commands"],
                "properties": {
                    "label": { "type": "string" },
                    "summary": { "type": "string" },
                    "source": { "type": "string", "enum": ["user", "ai", "assistant", "agent"] },
                    "commands": {
                        "type": "array",
                        "description": "Steps run in order as one undo step. Each step is {\"id\": dotted command id, \"params\": object}, for example {\"id\": \"sch.wire.add\", \"params\": {\"a\": \"R1:2\", \"b\": \"C1:1\"}}",
                        "items": {
                            "type": "object",
                            "required": ["id"],
                            "properties": {
                                "id": { "type": "string", "description": "Dotted command id such as sch.instance.place or sch.wire.add" },
                                "params": { "type": "object", "description": "Parameters of that command" }
                            }
                        }
                    }
                }
            }),
        },
        CommandMeta {
            id: "edit.undo",
            label: "Undo",
            category: "history",
            mutates_document: true,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "edit.redo",
            label: "Redo",
            category: "history",
            mutates_document: true,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "edit.history.list",
            label: "List History Snapshots",
            category: "history",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "edit.history.goto",
            label: "Jump To History Snapshot",
            category: "history",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["index"],
                "properties": { "index": { "type": "integer", "minimum": 0 } }
            }),
        },
        CommandMeta {
            id: "edit.history.diff",
            label: "Diff History Snapshots",
            category: "history",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "from": { "type": "integer", "minimum": 0 },
                    "to": { "type": "integer", "minimum": 0 }
                }
            }),
        },
        CommandMeta {
            id: "edit.history.bookmark",
            label: "Bookmark History Snapshot",
            category: "history",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["index"],
                "properties": {
                    "index": { "type": "integer", "minimum": 0 },
                    "name": { "type": ["string", "null"] }
                }
            }),
        },
        CommandMeta {
            id: "edit.history.restore",
            label: "Restore History Snapshot as New Edit",
            category: "history",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["index"],
                "properties": { "index": { "type": "integer", "minimum": 0 } }
            }),
        },
        CommandMeta {
            id: "edit.history.restore_branch",
            label: "Recover Overwritten History Branch",
            category: "history",
            mutates_document: true,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "edit.history.export",
            label: "Export History For Keeping",
            category: "history",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["fingerprint"],
                "properties": {
                    "fingerprint": { "type": "string" },
                    "max_entries": { "type": "integer", "minimum": 1 },
                    "max_bytes": { "type": "integer", "minimum": 1 }
                }
            }),
        },
        CommandMeta {
            id: "edit.history.import",
            label: "Import Kept History",
            category: "history",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["history", "fingerprint"],
                "properties": {
                    "history": { "type": "object" },
                    "fingerprint": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "edit.history.clear",
            label: "Clear History",
            category: "history",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "ai.config.get",
            label: "Get AI Review Config",
            category: "ai",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "ai.config.set",
            label: "Set AI Review Config",
            category: "ai",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["review_before_apply"],
                "properties": { "review_before_apply": { "type": "boolean" } }
            }),
        },
        CommandMeta {
            id: "ai.proposal.stage",
            label: "Stage AI Edit Proposal",
            category: "ai",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["commands"],
                "properties": {
                    "label": { "type": "string" },
                    "summary": { "type": "string" },
                    "source": { "type": "string" },
                    "commands": {
                        "type": "array",
                        "description": "Steps run in order as one undo step. Each step is {\"id\": dotted command id, \"params\": object}, for example {\"id\": \"sch.wire.add\", \"params\": {\"a\": \"R1:2\", \"b\": \"C1:1\"}}",
                        "items": {
                            "type": "object",
                            "required": ["id"],
                            "properties": {
                                "id": { "type": "string", "description": "Dotted command id such as sch.instance.place or sch.wire.add" },
                                "params": { "type": "object", "description": "Parameters of that command" }
                            }
                        }
                    }
                }
            }),
        },
        CommandMeta {
            id: "ai.proposal.list",
            label: "List Staged AI Proposals",
            category: "ai",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "ai.proposal.approve",
            label: "Approve Staged AI Proposal",
            category: "ai",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "force": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "ai.proposal.reject",
            label: "Reject Staged AI Proposal",
            category: "ai",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "all": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "sim.config.get",
            label: "Get Simulation Config",
            category: "sim",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "sim.config.set",
            label: "Set Simulation Config",
            category: "sim",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["auto", "op", "dc", "ac", "tran", "custom"] },
                    "tran": { "type": "object" },
                    "ac": { "type": "object" },
                    "dc": { "type": "object" },
                    "custom_directives": { "type": ["string", "null"] },
                    "save_signals": { "type": "array", "items": { "type": "string" } },
                    "extra_options": { "type": "array", "items": { "type": "string" } },
                    "save_currents": { "type": "boolean" },
                    "timeout_ms": { "type": ["integer", "null"] },
                    "method": { "type": ["string", "null"], "enum": ["trap", "gear", null], "description": "Integration method of a transient analysis; null uses the project's [sim] method, else ngspice's trap" },
                    "trtol": { "type": ["number", "null"], "description": "ngspice's trtol, 7 by default; smaller takes smaller time steps" }
                }
            }),
        },
        CommandMeta {
            id: "sim.prepare",
            label: "Prepare SPICE Simulation Deck",
            category: "sim",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "deck": { "type": "string" },
                    "top_name": { "type": "string" },
                    "config": { "type": "object" },
                    "spiceinit": { "type": "string" },
                    "strict_scripts": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "sim.run",
            label: "Run SPICE Simulation",
            category: "sim",
            mutates_document: false,
            params_schema: with_parameters(json!({
                "type": "object",
                "properties": {
                    "deck": { "type": "string" },
                    "top_name": { "type": "string" },
                    "working_dir": { "type": "string" },
                    "project_dir": { "type": "string", "description": "Project folder; includes outside it get a warning" },
                    "config": { "type": "object" }
                }
            })),
        },
        CommandMeta {
            id: "sim.load_raw",
            label: "Load Simulation .raw Data",
            category: "sim",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "raw_base64": { "type": "string" },
                    "raw_ascii": { "type": "string" },
                    "log": { "type": "string" },
                    "append": { "type": "boolean" },
                    "prepared": { "type": "boolean", "description": "Results of the last verify.pex.decks: keep which circuit they are of" },
                    "corner": { "type": "string" },
                    "max_points": { "type": "integer", "minimum": 2 },
                    "signals": { "type": "array", "items": { "type": "string" } }
                }
            }),
        },
        CommandMeta {
            id: "wave.load",
            label: "Load Waveform File (.raw, .vcd, .fst)",
            category: "sim",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "bytes_base64": { "type": "string" },
                    "text": { "type": "string" },
                    "path": { "type": "string" },
                    "name": { "type": "string" },
                    "format": { "type": "string", "enum": ["auto", "raw", "vcd", "fst"] },
                    "log": { "type": "string" },
                    "append": { "type": "boolean" },
                    "corner": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "sim.clear",
            label: "Clear Simulation Results",
            category: "sim",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "sim.corners.list",
            label: "List Simulation Corners",
            category: "sim",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "sim.corners.set",
            label: "Set Simulation Corners",
            category: "sim",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "preset": { "type": "string", "enum": ["pvt"] },
                    "corners": { "type": "array", "items": { "type": "object" } }
                }
            }),
        },
        CommandMeta {
            id: "sim.corners.prepare",
            label: "Prepare Multi-Corner SPICE Decks",
            category: "sim",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "deck": { "type": "string" },
                    "top_name": { "type": "string" },
                    "spiceinit": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "sim.corners.run",
            label: "Run Multi-Corner Simulation",
            category: "sim",
            mutates_document: false,
            params_schema: with_parameters(json!({
                "type": "object",
                "properties": {
                    "deck": { "type": "string" },
                    "top_name": { "type": "string" },
                    "spiceinit": { "type": "string" },
                    "working_dir": { "type": "string" },
                    "project_dir": { "type": "string", "description": "Project folder; includes outside it get a warning" }
                }
            })),
        },
        CommandMeta {
            id: "sim.signals",
            label: "List Simulation Signals",
            category: "sim",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "sim.sample",
            label: "Sample Simulation Waveform",
            category: "sim",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["signal"],
                "properties": {
                    "signal": { "type": "string" },
                    "plot": { "type": ["integer", "string"] },
                    "x": { "type": "number" },
                    "x_min": { "type": "number" },
                    "x_max": { "type": "number" },
                    "max_points": { "type": "integer", "minimum": 1, "maximum": 4096 }
                }
            }),
        },
        CommandMeta {
            id: "sim.measure",
            label: "Measure Waveform Metrics",
            category: "sim",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["signal"],
                "properties": {
                    "signal": { "type": "string" },
                    "ref_signal": { "type": "string" },
                    "plot": { "type": ["integer", "string"] },
                    "window": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "threshold": { "type": "number" },
                    "edge": { "type": "string", "enum": ["rising", "falling", "both"] },
                    "cursor_a": { "type": "number" },
                    "cursor_b": { "type": "number" },
                    "all_corners": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "sim.plot.render",
            label: "Render Waveform Plot",
            category: "sim",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "plot": { "type": ["integer", "string"] },
                    "plots": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "corners": { "type": "array", "items": { "type": "string" } },
                    "signals": { "type": "array", "items": { "type": "string" } },
                    "format": { "type": "string", "enum": ["png", "svg"] },
                    "theme": { "type": "string", "enum": ["dark", "light", "paper"] },
                    "width": { "type": "integer", "minimum": 64, "maximum": 4096 },
                    "height": { "type": "integer", "minimum": 64, "maximum": 4096 },
                    "x_scale": { "type": "string", "enum": ["linear", "log10"] },
                    "x_range": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "cursors": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "show_grid": { "type": "boolean" },
                    "show_legend": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "sim.op.summary",
            label: "Operating Point Summary",
            category: "sim",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "plot": { "type": ["integer", "string"] }
                }
            }),
        },
        CommandMeta {
            id: "sim.behavioral.presets",
            label: "List Behavioral B-Source Presets",
            category: "simulation",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "category": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "sim.behavioral.validate",
            label: "Validate Behavioral B-Source Equation",
            category: "simulation",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["expr"],
                "properties": {
                    "expr": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "sim.behavioral.place",
            label: "Place Behavioral Block",
            category: "simulation",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["pos"],
                "properties": {
                    "pos": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "preset": { "type": "string" },
                    "symbol": { "type": "string" },
                    "func": { "type": "string" },
                    "name": { "type": "string" },
                    "rot": { "type": "integer", "minimum": 0, "maximum": 3 },
                    "flip": { "type": "boolean" },
                    "snap": { "type": "boolean" },
                    "props": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "model.inspect",
            label: "Inspect External SPICE Model File",
            category: "simulation",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "download": { "type": "integer", "description": "A finished model.fetch download, in place of the file" },
                    "text": { "type": "string", "description": "Model file text (.lib, .mod, .sub, .cir...)" },
                    "file_name": { "type": "string" },
                    "archive_base64": { "type": "string", "description": "A zip of model files, base64" },
                    "path": { "type": "string", "description": "Desktop only: a model file or zip on disk" },
                    "archive_path": { "type": "string", "description": "Desktop only: a zip on disk" },
                    "add_files": { "type": "array", "items": { "type": "object", "properties": { "name": { "type": "string" }, "text": { "type": "string" } } }, "description": "Files the user picked for includes or models the file uses but does not define" },
                    "base_dir": { "type": "string", "description": "Desktop only: the model's folder, when given as text" },
                    "search_dirs": { "type": "array", "items": { "type": "string" }, "description": "Desktop only: project folders searched for included files" },
                    "allow_paths": { "type": "array", "items": { "type": "string" }, "description": "Desktop only: real paths outside those folders that the user allowed" },
                    "license": { "type": "string", "description": "License the source page states, if any" }
                }
            }),
        },
        CommandMeta {
            id: "model.convert",
            label: "Convert External SPICE Model for ngspice",
            category: "simulation",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "download": { "type": "integer", "description": "A finished model.fetch download, in place of the file" },
                    "text": { "type": "string" },
                    "file_name": { "type": "string" },
                    "archive_base64": { "type": "string" },
                    "path": { "type": "string" },
                    "archive_path": { "type": "string" },
                    "add_files": { "type": "array", "items": { "type": "object" } },
                    "base_dir": { "type": "string" },
                    "search_dirs": { "type": "array", "items": { "type": "string" } },
                    "allow_paths": { "type": "array", "items": { "type": "string" } },
                    "member": { "type": "string", "description": "File inside the archive" },
                    "lib_section": { "type": "string", "description": "The one .lib section to keep" },
                    "approve": { "type": "array", "items": { "type": "string" }, "description": "Codes of approximate changes the user approved" },
                    "approve_all": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "model.validate",
            label: "Test External SPICE Model in a Small Circuit",
            category: "simulation",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "download": { "type": "integer", "description": "A finished model.fetch download, in place of the file" },
                    "text": { "type": "string" },
                    "file_name": { "type": "string" },
                    "archive_base64": { "type": "string" },
                    "path": { "type": "string" },
                    "archive_path": { "type": "string" },
                    "add_files": { "type": "array", "items": { "type": "object" } },
                    "base_dir": { "type": "string" },
                    "search_dirs": { "type": "array", "items": { "type": "string" } },
                    "allow_paths": { "type": "array", "items": { "type": "string" } },
                    "member": { "type": "string" },
                    "entry": { "type": "string", "description": "Model or subcircuit name" },
                    "roles": { "type": "array", "items": { "type": "string" }, "description": "Pin roles in pin order (in_plus, in_minus, supply_pos, supply_neg, output, reg_in, ground, adjust, enable...)" },
                    "lib_section": { "type": "string" },
                    "approve": { "type": "array", "items": { "type": "string" } },
                    "approve_all": { "type": "boolean" },
                    "run": { "type": "boolean", "description": "false: return the test circuit only, for hosts that run it themselves" }
                }
            }),
        },
        CommandMeta {
            id: "model.validate.judge",
            label: "Judge a Model Test Circuit Run",
            category: "simulation",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["bench"],
                "properties": {
                    "bench": { "type": "object", "description": "The bench model.validate returned" },
                    "raw_base64": { "type": "string" },
                    "log": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "model.import",
            label: "Import External SPICE Model as Symbols",
            category: "library",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "download": { "type": "integer", "description": "A finished model.fetch download, in place of the file" },
                    "text": { "type": "string" },
                    "file_name": { "type": "string" },
                    "archive_base64": { "type": "string" },
                    "path": { "type": "string" },
                    "archive_path": { "type": "string" },
                    "add_files": { "type": "array", "items": { "type": "object" } },
                    "base_dir": { "type": "string" },
                    "search_dirs": { "type": "array", "items": { "type": "string" } },
                    "allow_paths": { "type": "array", "items": { "type": "string" } },
                    "member": { "type": "string" },
                    "library": { "type": "string", "description": "Folder under downloaded/ (default: file name)" },
                    "entries": { "type": "array", "items": { "type": "string" } },
                    "roles": { "type": "object", "description": "Model name to pin roles in pin order" },
                    "lib_section": { "type": "string" },
                    "approve": { "type": "array", "items": { "type": "string" } },
                    "approve_all": { "type": "boolean" },
                    "license": { "type": "string" },
                    "source": {
                        "type": "object",
                        "properties": {
                            "url": { "type": "string" },
                            "final_url": { "type": "string" },
                            "fetched_at": { "type": "string" },
                            "requested_by": { "type": "string" }
                        }
                    },
                    "apply": { "type": "boolean", "description": "false (default): preview only" }
                }
            }),
        },
        CommandMeta {
            id: "model.list",
            label: "List Imported External Models",
            category: "library",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "model.remove",
            label: "Remove Imported External Models",
            category: "library",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "library": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "sim.veriloga.inspect",
            label: "Inspect Verilog-A Module & Generate OSDI Symbol",
            category: "simulation",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "source": { "type": "string" },
                    "path": { "type": "string" },
                    "osdi_path": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "sim.veriloga.compile",
            label: "Compile Verilog-A (.va) via OpenVAF to OSDI",
            category: "simulation",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "source": { "type": "string" },
                    "path": { "type": "string" },
                    "filename": { "type": "string" },
                    "cache_dir": { "type": "string" },
                    "openvaf_bin": { "type": "string" },
                    "register_symbol": { "type": "boolean" },
                    "symbol_name": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "sim.xspice.compile",
            label: "Compile XSPICE Code Model (.cm)",
            category: "simulation",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["path", "name", "allowed_dirs"],
                "properties": {
                    "path": { "type": "string" },
                    "name": { "type": "string" },
                    "allowed_dirs": { "type": "array", "items": { "type": "string" } },
                    "cache_dir": { "type": "string" },
                    "compiler": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "project.config.get",
            label: "Get Project Configuration",
            category: "project",
            mutates_document: false,
            params_schema: json!({ "type": "object", "properties": {} }),
        },
        CommandMeta {
            id: "project.config.load_toml",
            label: "Load lunarschem.toml Configuration",
            category: "project",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["text"],
                "properties": {
                    "text": { "type": "string" },
                    "source": { "type": "string" },
                    "reset": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "project.config.load_xschemrc",
            label: "Load Legacy xschemrc Configuration",
            category: "project",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["text"],
                "properties": {
                    "text": { "type": "string" },
                    "path": { "type": "string" },
                    "env": { "type": "object" },
                    "files": { "type": "object" },
                    "reset": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "project.migrate_xschemrc",
            label: "Migrate xschemrc to lunarschem.toml",
            category: "project",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "required": ["text"],
                "properties": {
                    "text": { "type": "string" },
                    "path": { "type": "string" },
                    "env": { "type": "object" },
                    "files": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "script.eval",
            label: "Evaluate Script (Lua / Tcl)",
            category: "script",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["code"],
                "properties": {
                    "code": { "type": "string" },
                    "lang": { "type": "string", "enum": ["lua", "tcl"] },
                    "label": { "type": "string" },
                    "source": { "type": "string", "enum": ["user", "ai", "assistant", "agent"] },
                    "summary": { "type": "string" }
                }
            }),
        },
        CommandMeta {
            id: "gfx.line.add",
            label: "Add Graphic Line",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["a", "b"],
                "properties": {
                    "a": { "description": "Point [x, y] or { x, y }" },
                    "b": { "description": "Point [x, y] or { x, y }" },
                    "layer": { "description": "LayerRole string or custom integer" },
                    "snap": { "type": "boolean" },
                    "props": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "gfx.line.update",
            label: "Update Graphic Line",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["index"],
                "properties": {
                    "index": { "type": "integer", "minimum": 0 },
                    "a": { "description": "Point [x, y] or { x, y }" },
                    "b": { "description": "Point [x, y] or { x, y }" },
                    "layer": { "description": "LayerRole string or custom integer" },
                    "snap": { "type": "boolean" },
                    "props": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "gfx.line.delete",
            label: "Delete Graphic Lines",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "index": { "type": "integer", "minimum": 0 },
                    "indices": { "type": "array", "items": { "type": "integer", "minimum": 0 } }
                }
            }),
        },
        CommandMeta {
            id: "gfx.rect.add",
            label: "Add Graphic Rectangle",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["a", "b"],
                "properties": {
                    "a": { "description": "Point [x, y] or { x, y }" },
                    "b": { "description": "Point [x, y] or { x, y }" },
                    "layer": { "description": "LayerRole string or custom integer" },
                    "snap": { "type": "boolean" },
                    "props": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "gfx.rect.update",
            label: "Update Graphic Rectangle",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["index"],
                "properties": {
                    "index": { "type": "integer", "minimum": 0 },
                    "a": { "description": "Point [x, y] or { x, y }" },
                    "b": { "description": "Point [x, y] or { x, y }" },
                    "layer": { "description": "LayerRole string or custom integer" },
                    "snap": { "type": "boolean" },
                    "props": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "gfx.rect.delete",
            label: "Delete Graphic Rectangles",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "index": { "type": "integer", "minimum": 0 },
                    "indices": { "type": "array", "items": { "type": "integer", "minimum": 0 } }
                }
            }),
        },
        CommandMeta {
            id: "gfx.arc.add",
            label: "Add Graphic Arc / Circle",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["center", "radius"],
                "properties": {
                    "center": { "description": "Point [x, y] or { x, y }" },
                    "radius": { "type": "number", "exclusiveMinimum": 0 },
                    "start_angle": { "type": "number" },
                    "arc_angle": { "type": "number" },
                    "layer": { "description": "LayerRole string or custom integer" },
                    "snap": { "type": "boolean" },
                    "props": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "gfx.arc.update",
            label: "Update Graphic Arc / Circle",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["index"],
                "properties": {
                    "index": { "type": "integer", "minimum": 0 },
                    "center": { "description": "Point [x, y] or { x, y }" },
                    "radius": { "type": "number", "exclusiveMinimum": 0 },
                    "start_angle": { "type": "number" },
                    "arc_angle": { "type": "number" },
                    "layer": { "description": "LayerRole string or custom integer" },
                    "snap": { "type": "boolean" },
                    "props": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "gfx.arc.delete",
            label: "Delete Graphic Arcs",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "index": { "type": "integer", "minimum": 0 },
                    "indices": { "type": "array", "items": { "type": "integer", "minimum": 0 } }
                }
            }),
        },
        CommandMeta {
            id: "gfx.polygon.add",
            label: "Add Graphic Polygon / Polyline",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["points"],
                "properties": {
                    "points": { "type": "array", "minItems": 2 },
                    "closed": { "type": "boolean" },
                    "layer": { "description": "LayerRole string or custom integer" },
                    "snap": { "type": "boolean" },
                    "props": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "gfx.polygon.update",
            label: "Update Graphic Polygon / Polyline",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["index"],
                "properties": {
                    "index": { "type": "integer", "minimum": 0 },
                    "points": { "type": "array", "minItems": 2 },
                    "closed": { "type": "boolean" },
                    "layer": { "description": "LayerRole string or custom integer" },
                    "snap": { "type": "boolean" },
                    "props": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "gfx.polygon.delete",
            label: "Delete Graphic Polygons",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "index": { "type": "integer", "minimum": 0 },
                    "indices": { "type": "array", "items": { "type": "integer", "minimum": 0 } }
                }
            }),
        },
        CommandMeta {
            id: "gfx.text.add",
            label: "Add Graphic Text",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["text", "pos"],
                "properties": {
                    "text": { "type": "string" },
                    "pos": { "description": "Point [x, y] or { x, y }" },
                    "rot": { "type": "integer", "enum": [0, 90, 180, 270] },
                    "flip": { "type": "boolean" },
                    "xscale": { "type": "number", "exclusiveMinimum": 0 },
                    "yscale": { "type": "number", "exclusiveMinimum": 0 },
                    "layer": { "description": "LayerRole string or custom integer" },
                    "snap": { "type": "boolean" },
                    "props": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "gfx.text.update",
            label: "Update Graphic Text",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["index"],
                "properties": {
                    "index": { "type": "integer", "minimum": 0 },
                    "text": { "type": "string" },
                    "pos": { "description": "Point [x, y] or { x, y }" },
                    "rot": { "type": "integer", "enum": [0, 90, 180, 270] },
                    "flip": { "type": "boolean" },
                    "xscale": { "type": "number", "exclusiveMinimum": 0 },
                    "yscale": { "type": "number", "exclusiveMinimum": 0 },
                    "layer": { "description": "LayerRole string or custom integer" },
                    "snap": { "type": "boolean" },
                    "props": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "gfx.text.delete",
            label: "Delete Graphic Texts",
            category: "graphics",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "index": { "type": "integer", "minimum": 0 },
                    "indices": { "type": "array", "items": { "type": "integer", "minimum": 0 } }
                }
            }),
        },
        CommandMeta {
            id: "sym.pin.add",
            label: "Add Symbol Pin",
            category: "symbol",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["name", "pos"],
                "properties": {
                    "name": { "type": "string" },
                    "dir": { "type": "string" },
                    "pos": { "description": "Point [x, y] or { x, y }" },
                    "size": { "description": "Point [w, h] or { x, y }" },
                    "snap": { "type": "boolean" },
                    "props": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "sym.pin.update",
            label: "Update Symbol Pin",
            category: "symbol",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["index"],
                "properties": {
                    "index": { "type": "integer", "minimum": 0 },
                    "name": { "type": "string" },
                    "dir": { "type": "string" },
                    "pos": { "description": "Point [x, y] or { x, y }" },
                    "size": { "description": "Point [w, h] or { x, y }" },
                    "snap": { "type": "boolean" },
                    "props": { "type": "object" }
                }
            }),
        },
        CommandMeta {
            id: "sym.pin.move",
            label: "Move Symbol Pins",
            category: "symbol",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "required": ["dx", "dy"],
                "properties": {
                    "indices": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "snap": { "type": "boolean" }
                }
            }),
        },
        CommandMeta {
            id: "sym.pin.delete",
            label: "Delete Symbol Pins",
            category: "symbol",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "index": { "type": "integer", "minimum": 0 },
                    "indices": { "type": "array", "items": { "type": "integer", "minimum": 0 } }
                }
            }),
        },
        CommandMeta {
            id: "sym.pin.reorder",
            label: "Reorder Symbol Pins",
            category: "symbol",
            mutates_document: true,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "from": { "type": "integer", "minimum": 0 },
                    "to": { "type": "integer", "minimum": 0 },
                    "order": { "type": "array", "items": { "type": "integer", "minimum": 0 } }
                }
            }),
        },
        CommandMeta {
            id: "sym.generate_from_schematic",
            label: "Make Symbol from Schematic",
            category: "symbol",
            mutates_document: false,
            params_schema: json!({
                "type": "object",
                "properties": {
                    "symbol_name": { "type": "string" },
                    "format": { "type": "string", "enum": ["native", "xschem"] },
                    "pin_layout": { "type": "string", "enum": ["classic", "power_tb"] },
                    "width": { "type": "number", "minimum": 40 },
                    "spacing": { "type": "number", "minimum": 10 },
                    "preserve_existing_props": { "type": "boolean" },
                    "existing_symbol_text": { "type": "string" },
                    "register": { "type": "boolean" }
                }
            }),
        },
    ]
}

impl Session {
    /// Return whether command `id` is currently enabled for the active session state.
    #[must_use]
    pub fn is_enabled(&self, id: &str) -> bool {
        let sch_opt = self.document.as_schematic();
        let sym_opt = self.document.as_symbol();
        let is_schematic = sch_opt.is_some();
        let is_symbol = sym_opt.is_some();
        let has_wires = sch_opt.is_some_and(|s| !s.wires.is_empty());
        let has_instances = sch_opt.is_some_and(|s| !s.instances.is_empty());
        let has_pins = sym_opt.is_some_and(|s| !s.pins.is_empty());
        let graphics = match &self.document {
            lunarschem_core::Document::Schematic(s) => &s.graphics,
            lunarschem_core::Document::Symbol(s) => &s.graphics,
        };
        let has_lines = !graphics.lines.is_empty();
        let has_rects = !graphics.rects.is_empty();
        let has_arcs = !graphics.arcs.is_empty();
        let has_polygons = !graphics.polygons.is_empty();
        let has_texts = !graphics.texts.is_empty();

        match id {
            "cmd.list"
            | "doc.new"
            | "doc.load"
            | "doc.export"
            | "doc.export_xschem"
            | "doc.grid.set"
            | "doc.find"
            | "doc.replace"
            | "doc.netlist_block.set"
            | "doc.netlist_block.remove"
            | "lib.register_symbol"
            | "lib.register_schematic"
            | "lib.register_generator"
            | "lib.list"
            | "lib.search"
            | "lib.inspect"
            | "view.render"
            | "view.compact_helpers"
            | "ui.layout.reset"
            | "sel.get"
            | "sel.set"
            | "sel.all"
            | "sel.box"
            | "sch.prop.set"
            | "sch.prop.remove"
            | "gfx.line.add"
            | "gfx.rect.add"
            | "gfx.arc.add"
            | "gfx.polygon.add"
            | "gfx.text.add"
            | "edit.paste"
            | "edit.batch"
            | "edit.history.list"
            | "edit.history.diff"
            | "edit.history.bookmark"
            | "ai.config.get"
            | "ai.config.set"
            | "ai.proposal.stage"
            | "ai.proposal.list"
            | "sim.config.get"
            | "sim.config.set"
            | "sim.load_raw"
            | "wave.load"
            | "sim.clear"
            | "sim.corners.list"
            | "sim.corners.set"
            | "sim.behavioral.presets"
            | "sim.behavioral.validate"
            | "sim.veriloga.inspect"
            | "sim.veriloga.compile"
            | "model.inspect"
            | "model.convert"
            | "model.validate"
            | "model.validate.judge"
            | "model.import"
            | "model.list"
            | "sim.xspice.compile"
            | "project.config.get"
            | "project.config.load_toml"
            | "project.config.load_xschemrc"
            | "project.migrate_xschemrc"
            | "script.eval" => true,
            "sch.wire.count"
            | "sch.wire.add"
            | "sch.instance.place"
            | "doc.referenced_symbols"
            | "doc.instances"
            | "doc.sheets.unsaved"
            | "doc.sheets.mark_saved"
            | "doc.subcircuit_refs"
            | "net.list"
            | "net.inspect"
            | "net.highlight.add"
            | "net.highlight.remove"
            | "net.highlight.list"
            | "net.highlight.boundary"
            | "netlist.spice"
            | "netlist.verilog"
            | "netlist.vhdl"
            | "erc.run"
            | "hier.navigate"
            | "sim.prepare"
            | "sim.layouts.list"
            | "sim.run"
            | "sim.corners.prepare"
            | "sim.corners.run"
            | "sim.behavioral.place"
            | "sym.generate_from_schematic" => is_schematic,
            "sym.pin.add" => is_symbol,
            "sym.pin.update" | "sym.pin.move" | "sym.pin.delete" | "sym.pin.reorder" => has_pins,
            "gfx.line.update" | "gfx.line.delete" => has_lines,
            "gfx.rect.update" | "gfx.rect.delete" => has_rects,
            "gfx.arc.update" | "gfx.arc.delete" => has_arcs,
            "gfx.polygon.update" | "gfx.polygon.delete" => has_polygons,
            "gfx.text.update" | "gfx.text.delete" => has_texts,
            "model.remove" => !self.imported_models.is_empty(),
            "sim.signals" | "sim.sample" | "sim.measure" | "sim.plot.render" | "sim.op.summary" => {
                self.sim_dataset.is_some()
            }
            "sch.wire.move" | "sch.wire.delete" | "sch.wire.label" => has_wires,
            "sch.instance.move"
            | "sch.instance.rotate"
            | "sch.instance.flip"
            | "sch.instance.delete"
            | "sch.instance.move_label"
            | "sch.instance.reset_labels"
            | "sch.instance.set_label_visibility"
            | "sch.subcircuit.make"
            | "sch.subcircuit.dissolve"
            | "hier.descend" => has_instances,
            "hier.ascend" => !self.hierarchy_stack.is_empty(),
            "net.highlight.clear" => is_schematic && !self.highlighted_nets.is_empty(),
            "sel.clear" => !self.selection.is_empty(),
            "edit.copy" | "edit.cut" | "edit.duplicate" | "edit.rotate" | "edit.flip"
            | "edit.delete" | "edit.move" => !self.selection.is_empty(),
            "edit.undo" => self.history.can_undo(),
            "edit.redo" => self.history.can_redo(),
            "edit.history.goto" | "edit.history.restore" => self.history.len() > 1,
            "edit.history.restore_branch" => self.history.archived_branch().is_some(),
            "edit.history.export" => true,
            "edit.history.import" => self.hierarchy_stack.is_empty() && self.history.len() == 1,
            "edit.history.clear" => self.history_clearable(),
            "ai.proposal.approve" | "ai.proposal.reject" => !self.proposals.is_empty(),
            // These also take a file in place of the open schematic.
            "verify.drc.klayout"
            | "verify.drc.magic"
            | "verify.lvs.run"
            | "verify.pex.extract"
            | "verify.pex.simulate" => true,
            "verify.pex.decks" => self.last_pex.is_some() || is_schematic,
            // These read the sources they are given, or a project folder.
            "hdl.sources.list"
            | "hdl.inspect"
            | "hdl.outline"
            | "hdl.definition"
            | "hdl.rename"
            | "hdl.format"
            | "hdl.path.find"
            | "hdl.path.list"
            | "hdl.layout.find"
            | "hdl.layout.at"
            | "hdl.schematic.make"
            | "hdl.layout.run"
            | "hdl.layout.status"
            | "hdl.layout.report"
            | "hdl.sim.prepare"
            | "hdl.sim.status"
            | "hdl.symbol.generate" => true,
            "hdl.lint" | "hdl.sim.run" | "hdl.test.run" => !self.hdl_backends.is_empty(),
            id if id.starts_with("model.fetch.") || id.starts_with("model.sources.") => {
                self.is_model_fetch_enabled(id)
            }
            id if id.starts_with("workspace.") || id.starts_with("tools.") => {
                self.workspace_enabled(id)
            }
            id if id.starts_with("app.update.") => self.is_app_update_enabled(id),
            id if id.starts_with("layout.") => self.layout_enabled(id),
            _ => false,
        }
    }

    pub(crate) fn cmd_list(&self) -> Value {
        let commands: Vec<Value> = command_catalog()
            .into_iter()
            .map(|meta| {
                json!({
                    "id": meta.id,
                    "label": meta.label,
                    "category": meta.category,
                    "mutates": meta.edits(),
                    "enabled": self.is_enabled(meta.id),
                    "params_schema": meta.params_schema,
                })
            })
            .collect();
        json!({ "commands": commands })
    }
}

#[cfg(test)]
mod tests;
