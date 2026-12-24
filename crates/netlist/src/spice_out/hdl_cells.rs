// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL blocks as cells of a layout: for LVS, and to find the parts of a schematic in a layout.
//!
//! There a block is no code to run but a cell with pins, so it is written as a call of a subcircuit named
//! like its module. The subcircuit is written with its pins only; what is in it comes from the layout that
//! was made from the module.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use ferroschem_core::{Instance, Symbol};

use crate::cosim::{block_module, is_cosim_block};
use crate::spice_out::spice::expand_signal_list;
use crate::spice_out::spice_format::is_pin_spice_ignored;

/// The blocks used so far: each module with its pins, bit by bit.
#[derive(Debug, Default)]
pub(crate) struct HdlCells(BTreeMap<String, Vec<String>>);

impl HdlCells {
    /// `sym` as it is written when `inst` is a block: as a call of its cell.
    pub(crate) fn as_cell(&mut self, inst: &Instance, sym: &Symbol) -> Option<Symbol> {
        if !is_cosim_block(inst, sym) {
            return None;
        }
        let module = block_module(inst, sym);
        let name = inst.instance_name().unwrap_or_default().trim_start();
        // A name such as `U1` would say what the device is.
        let letter = if name.starts_with(['x', 'X']) {
            ""
        } else {
            "X"
        };
        let mut cell = sym.clone();
        cell.props
            .set("format", format!("{letter}@name @pinlist {module}"));
        let pins = sym.pins.iter().filter(|pin| !is_pin_spice_ignored(pin));
        let pins = pins.flat_map(|pin| expand_signal_list(&pin.name));
        self.0.entry(module).or_insert_with(|| pins.collect());
        Some(cell)
    }

    /// Write the subcircuits, and return their names. A sheet of the same name was written already.
    pub(crate) fn write(&self, out: &mut String, written: &[String]) -> Vec<String> {
        let mut names = Vec::new();
        for (module, pins) in &self.0 {
            if written.contains(module) {
                continue;
            }
            let _ = writeln!(
                out,
                "\n* {module}, made from Verilog or VHDL\n.subckt {module} {}\n.ends",
                pins.join(" ")
            );
            names.push(module.clone());
        }
        names
    }
}
