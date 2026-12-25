// SPDX-License-Identifier: GPL-3.0-or-later
//! FerroSchem canonical domain model (layer L0).
//!
//! 100% format-agnostic, with no UI, I/O, or platform dependencies, so it compiles
//! cleanly to `wasm32-unknown-unknown`.
//!
//! ### Module Layout
//! - [`geometry`] — 2D coordinate primitives ([`Point`], [`Rotation`], [`transform_symbol_point`]).
//! - [`props`] — Deterministic, insertion-ordered key-value [`Properties`], [`Property`], and
//!   [`parse_template_props`].
//! - [`graphics`] — Semantic [`LayerRole`] and 2D drawing primitives ([`Graphics`], [`Line`],
//!   [`Rect`], [`Arc`], [`Polygon`], [`Text`]).
//! - [`document`] — Electrical domain objects ([`Pin`], [`PinDirection`], [`Wire`], [`Instance`])
//!   and top-level [`Symbol`], [`Schematic`], and [`Document`] types.
//! - [`resolver`] — Format- and I/O-agnostic [`SymbolResolver`], [`MemoryLibrary`], and
//!   [`resolve_subcircuit_sheet`].
//! - [`symbol_view`] — Display-only [`symbol_view::compact_view`] badges of helper blocks.
//! - [`text_metrics`] — Text size in world units, shared by the renderer and symbol views.
//! - [`hash`] — Zero-dependency [`sha256_hex`] for compile-cache keys.
//! - [`eval`] — Language-agnostic [`EvalContext`] and [`InlineEvaluator`] port.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod document;
pub mod eval;
pub mod geometry;
pub mod graphics;
pub mod hash;
pub mod props;
pub mod resolver;
pub mod symbol_view;
pub mod text_metrics;

pub use document::{
    DEFAULT_PIN_SIZE, Document, Instance, LIVE_WIRE_LABEL, Pin, PinDirection, Schematic, Symbol,
    Wire, sim_pin_number, sim_pin_order,
};
pub use eval::{EvalContext, InlineEvaluator};
pub use geometry::{Point, Rotation, inverse_symbol_delta, transform_symbol_point};
pub use graphics::{Arc, Graphics, LayerRole, Line, Polygon, Rect, Text};
pub use hash::sha256_hex;
pub use props::{Properties, Property, file_list, file_list_entry, parse_template_props};
pub use resolver::{
    DisplayResolver, EmptyResolver, InstanceDrillKind, MemoryLibrary, SubcircuitTarget,
    SymbolResolver, classify_instance_drill, expand_generator_ref, instance_schematic_ref,
    is_generator_ref, is_sheet_ref, order_pins_like, parse_generator_ref, resolve_instance_symbol,
    resolve_subcircuit_sheet, same_ref_path, sheet_pins, static_symbol_ref,
};
