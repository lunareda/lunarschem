// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL: the sources and their tabs, the Digital panel with the run settings and the
//! simulator's messages, the waveform a run leaves, and the schematic blocks made from modules.

pub mod actions;
pub(crate) mod assist;
pub mod blocks;
pub(crate) mod browser;
pub(crate) mod drawing;
pub(crate) mod editor;
pub mod highlight;
pub mod layout_flow;
mod layout_section;
pub(crate) mod links;
pub mod panel;
mod shared;
pub mod sources;
pub mod state;
pub mod tests;
pub(crate) mod typing;
