// SPDX-License-Identifier: GPL-3.0-or-later
//! FerroSchem framework-agnostic 2D rendering math and offscreen pipeline (layer L1).
//!
//! `ferroschem-render` depends strictly on [`ferroschem_core`] (L0) with zero GUI or
//! windowing dependencies (`egui`, `wgpu`, `winit`, `rfd`), so it compiles cleanly to
//! `wasm32-unknown-unknown` as well as headless native CLI/test targets.
//!
//! ### Module Layout
//! - [`bbox`] — Axis-aligned [`BoundingBox`], [`HasBounds`], and instance transforms.
//! - [`camera`] — [`Camera2d`], [`ViewportRect`], [`YAxisDirection`], and `world ↔ screen` math.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod bbox;
pub mod camera;

pub use bbox::{BoundingBox, HasBounds, symbol_body_bounds, transform_symbol_point};
pub use camera::{
    Camera2d, DEFAULT_FALLBACK_SPAN, MAX_ZOOM, MIN_ZOOM, ViewportRect, YAxisDirection,
};
