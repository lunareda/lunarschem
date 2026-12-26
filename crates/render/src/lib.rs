// SPDX-License-Identifier: GPL-3.0-or-later
//! LunarSchem framework-agnostic 2D rendering math and offscreen pipeline (layer L1).
//!
//! `lunarschem-render` depends strictly on [`lunarschem_core`] (L0) with zero GUI or
//! windowing dependencies (`egui`, `wgpu`, `winit`, `rfd`), so it compiles cleanly to
//! `wasm32-unknown-unknown` as well as headless native CLI/test targets.
//!
//! ### Module Layout
//! - [`bbox`] — Axis-aligned [`BoundingBox`], [`HasBounds`], and instance transforms.
//! - [`camera`] — [`Camera2d`], [`ViewportRect`], [`YAxisDirection`], and `world ↔ screen` math.
//! - [`palette`] — Decoupled canvas [`LayerPalette`] presets (`DarkIc`, `LightCad`, `Paper`).
//! - [`scene`] — UI-agnostic [`Scene2d`] display list and [`DrawItem`] primitives.
//! - [`options`] — Shared [`RenderOptions`], [`RenderError`], and camera resolution.
//! - [`stroke_font`] — Built-in `wasm32`-clean vector stroke font for offscreen raster text.
//! - [`transform`] — Hierarchical 2D orient/mirror [`Transform2d`] and bounded [`TransformStack`].
//! - [`template`] — `@prop` attribute template parser and expander ([`expand_template`]).
//! - [`resolver`] — [`SymbolResolver`], [`MemoryLibrary`], and multi-sheet subcircuit lookup.
//! - [`spatial`] — Static flat 2D BVH ([`Bvh2d`]) and pre-indexed [`IndexedScene`] for culling & snap.
//! - [`svg`] — Pure-Rust SVG vector exporter (`render_svg`).
//! - [`raster`] — Pure-Rust PNG offscreen rasterizer via `tiny-skia` (`render_png`).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

// The folders are private; every module keeps its public path through these re-exports.
mod drawing;
mod output;
mod space;
mod style;

pub use drawing::{resolver, scene, spatial, template};
pub use output::{options, raster, svg};
pub use space::{bbox, camera, transform};
pub use style::{palette, stroke_font};

pub use bbox::{BoundingBox, HasBounds, symbol_body_bounds, transform_symbol_point};
pub use camera::{
    Camera2d, DEFAULT_FALLBACK_SPAN, MAX_ZOOM, MIN_ZOOM, ViewportRect, YAxisDirection,
};
pub use options::{MAX_RENDER_DIM, RenderError, RenderOptions};
pub use palette::{Color, LayerPalette, PalettePreset};
pub use raster::render_png;
pub use resolver::{
    EmptyResolver, MemoryLibrary, SubcircuitTarget, SymbolResolver, expand_generator_ref,
    is_generator_ref, parse_generator_ref, resolve_instance_symbol, resolve_subcircuit_sheet,
};
pub use scene::{
    DrawItem, InstanceLabelBox, InstanceLabelInfo, Scene2d, SceneOptions, StrokeStyle,
    TEXT_SCALE_PERCENT_RANGE, draw_item_bounds, instance_label_boxes, instance_label_info,
    is_parameter_text, resolved_schematic_bounds,
};
pub use spatial::{Bvh2d, IndexedEntity, IndexedScene, WorldPinEntry, instance_world_bounds};
pub use svg::render_svg;
pub use template::{
    TemplateContext, expand_template, expand_template_with_evaluator, parse_template_props,
};
pub use transform::{MAX_TRANSFORM_DEPTH, Transform2d, TransformStack};
