// SPDX-License-Identifier: GPL-3.0-or-later
//! Connectivity extraction and netlisting (layer L1).
//!
//! Pure functions operating on [`ferroschem_core::Schematic`] and
//! [`ferroschem_core::SymbolResolver`], with zero UI or filesystem dependencies
//! so the crate compiles cleanly to `wasm32-unknown-unknown`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod bus;
pub mod connectivity;
pub mod geometry;
pub mod union_find;

use ferroschem_core::Schematic;

pub use bus::{
    ExpandedLabel, InstanceBusPin, MAX_BUS_DEPTH, MAX_BUS_WIDTH, derive_bus_tap_label,
    expand_label, map_pin_bus_to_instances,
};
pub use connectivity::{
    ConnectivityDiagnostic, ConnectivityGraph, GlobalKind, MAX_CONNECTIVITY_ENTITIES, Net, PinRef,
    PortInfo, SymbolRole, extract_connectivity,
};
pub use geometry::{COORD_EPSILON, point_on_segment, points_coincident, wires_touch};
pub use union_find::DisjointSet;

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
}

/// Generate a SPICE netlist.
pub fn spice(_schematic: &Schematic) -> Result<String, NetlistError> {
    Err(NetlistError::Unsupported("SPICE netlisting".into()))
}
