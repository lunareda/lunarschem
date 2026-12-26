// SPDX-License-Identifier: GPL-3.0-or-later
//! Compiled device models: Verilog-A parsing, OpenVAF compilation to OSDI, the symbols
//! generated for them, and XSPICE code models.

#[cfg(not(target_arch = "wasm32"))]
pub mod foreign_osdi;
#[cfg(not(target_arch = "wasm32"))]
pub mod openvaf;
pub mod osdi_fsym;
pub mod veriloga;
#[cfg(not(target_arch = "wasm32"))]
pub mod xspice_cm;
