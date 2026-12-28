// SPDX-License-Identifier: GPL-3.0-or-later
//! Connectivity extraction and netlisting (layer L1).
//!
//! Pure functions operating on [`lunarschem_core::Schematic`] and
//! [`lunarschem_core::SymbolResolver`], with zero UI or filesystem dependencies
//! so the crate compiles cleanly to `wasm32-unknown-unknown`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

// The folders are private; every module keeps its public path through these re-exports.
mod connect;
pub mod erc;
mod expand;
mod hdl_out;
mod spice_out;

pub use connect::{connectivity, geometry, union_find};
pub use expand::{bus, expr};
pub use hdl_out::{hdl, verilog, verilog_format, vhdl, vhdl_format};
pub use spice_out::{
    cosim, cosim_copies, cosim_ports, cosim_rules, spice, spice_flatten, spice_format,
};

use lunarschem_core::{EmptyResolver, Schematic};

pub use bus::{
    ExpandedLabel, InstanceBusPin, MAX_BUS_DEPTH, MAX_BUS_WIDTH, derive_bus_tap_label,
    expand_label, map_pin_bus_to_instances,
};
pub use connectivity::{
    ConnectivityDiagnostic, ConnectivityGraph, ConnectivityOptions, GlobalKind, InstanceIgnoreMode,
    MAX_CONNECTIVITY_ENTITIES, Net, PinRef, PortInfo, SymbolRole, extract_connectivity,
    extract_connectivity_with_options,
};
pub use cosim::{
    COSIM_PLACEHOLDER, CosimBlockUse, CosimReport, DEFAULT_LOGIC_FAMILY, DigitalNode,
    InsertedBridge, LogicFamily, cosim_placeholder_modules, is_cosim_block,
    replace_cosim_placeholders,
};
pub use cosim_copies::{MAX_COSIM_BLOCKS, separate_cosim_blocks};
pub use cosim_ports::{
    COSIM_PORTS_COMMENT, CosimBlockLine, CosimPortList, apply_cosim_bit_order,
    apply_cosim_port_order, cosim_block_lines,
};
pub use cosim_rules::{ConnectRule, glob_match};
pub use erc::{
    DEFAULT_MAX_ERC_ISSUES, ErcIssue, ErcOptions, ErcReport, ErcRule, ErcSeverity, run_erc,
    run_erc_hierarchical,
};
pub use expr::eval_expr;
pub use geometry::{COORD_EPSILON, point_on_segment, points_coincident, wires_touch};
pub use spice::{
    MAX_SUBCKT_DEPTH, SpiceNetlist, SpiceOptions, generate_spice, generate_spice_with_evaluator,
};
pub use spice_flatten::{MAX_FLAT_LINES, flatten_spice_netlist};
pub use spice_format::{
    format_spice_instance, instance_symbol_ref, is_pin_spice_ignored, is_spice_ignored,
    subcircuit_default_params, subcircuit_port_names, symbol_cell_name,
};
pub use union_find::DisjointSet;
pub use verilog::{
    VerilogNetlist, VerilogOptions, generate_verilog, generate_verilog_with_evaluator,
};
pub use verilog_format::{
    VerilogFormatConfig, VerilogParamDecl, VerilogPortDecl, extract_verilog_params,
    format_verilog_instance, is_pin_verilog_ignored,
};
pub use vhdl::{VhdlNetlist, VhdlOptions, generate_vhdl, generate_vhdl_with_evaluator};
pub use vhdl_format::{
    VhdlGenericDecl, VhdlPortDecl, VhdlSignalDecl, collapse_vhdl_bus, collect_vhdl_signals,
    emit_vhdl_header, extract_vhdl_generics, format_vhdl_instance, format_vhdl_vector_type,
    is_pin_vhdl_ignored, to_vhdl_round_brackets,
};

#[derive(Debug, thiserror::Error)]
pub enum NetlistError {
    #[error("not supported yet: {0}")]
    Unsupported(String),
    #[error("connectivity limit exceeded: {actual} entities exceeds cap of {limit}")]
    LimitExceeded { limit: usize, actual: usize },
    #[error("invalid bus expression `{input}`: {message}")]
    BusSyntax { input: String, message: String },
    #[error("bus width mismatch on `{instance}` pin `{pin}`: expected {expected}, got {actual}")]
    BusWidthMismatch {
        instance: String,
        pin: String,
        expected: usize,
        actual: usize,
    },
    #[error("recursive subcircuit cycle detected: {}", chain.join(" -> "))]
    SubcircuitCycle { chain: Vec<String> },
    #[error("maximum subcircuit nesting depth ({limit}) exceeded")]
    SubcircuitDepthExceeded { limit: usize },
    #[error("script evaluation error: {0}")]
    ScriptEval(String),
}

/// Generate a SPICE netlist with default options and an [`EmptyResolver`].
pub fn spice(schematic: &Schematic) -> Result<String, NetlistError> {
    generate_spice(schematic, &EmptyResolver, &SpiceOptions::default()).map(|n| n.text)
}

/// Generate a Verilog netlist with default options and an [`EmptyResolver`].
pub fn verilog(schematic: &Schematic) -> Result<String, NetlistError> {
    generate_verilog(schematic, &EmptyResolver, &VerilogOptions::default()).map(|n| n.text)
}

/// Generate a VHDL netlist with default options and an [`EmptyResolver`].
pub fn vhdl(schematic: &Schematic) -> Result<String, NetlistError> {
    generate_vhdl(schematic, &EmptyResolver, &VhdlOptions::default()).map(|n| n.text)
}

/// Normalize a schematic sheet reference into a cycle-detection key while preserving
/// directory components so `top.sch` and `sub/top.sch` stay distinct.
pub(crate) fn sheet_cycle_key(raw: &str) -> String {
    let norm = raw.trim().replace('\\', "/");
    let stripped = norm.strip_prefix("./").unwrap_or(&norm);
    stripped
        .strip_suffix(".sch")
        .or_else(|| stripped.strip_suffix(".lsch"))
        .or_else(|| stripped.strip_suffix(".fsch"))
        .unwrap_or(stripped)
        .to_owned()
}
