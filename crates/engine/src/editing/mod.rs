// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing a document: wires, instances, graphics, symbols, moves and rotations, the clipboard, and making a symbol from a schematic.

pub(crate) mod edit;
pub(crate) mod edit_clipboard;
pub(crate) mod edit_gfx;
pub(crate) mod edit_instance;
pub(crate) mod edit_sym;
pub(crate) mod edit_transform;
pub(crate) mod edit_wire;
pub(crate) mod make_symbol;
pub(crate) mod placement;
pub(crate) mod subcircuit;
pub(crate) mod wire_label;
pub(crate) mod wire_route;
