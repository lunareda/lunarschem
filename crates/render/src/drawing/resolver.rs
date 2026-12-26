// SPDX-License-Identifier: GPL-3.0-or-later
//! Format- and filesystem-agnostic symbol and subcircuit schematic resolution,
//! re-exported from [`lunarschem_core::resolver`].

pub use lunarschem_core::resolver::{
    EmptyResolver, MemoryLibrary, SubcircuitTarget, SymbolResolver, expand_generator_ref,
    is_generator_ref, parse_generator_ref, resolve_instance_symbol, resolve_subcircuit_sheet,
};
