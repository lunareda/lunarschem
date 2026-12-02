// SPDX-License-Identifier: GPL-3.0-or-later
//! Format-agnostic EDA waveform dataset, engineering measurements, plot layout,
//! and pure-Rust offscreen SVG/PNG renderer (extract-ready for FerroWave).
//!
//! This crate intentionally lives at layer `L0` with **zero dependencies on
//! any `ferroschem-*` or UI crate** so it can graduate cleanly into the
//! standalone `ferro-eda/ferrowave` repository.
//!
//! ### Module Layout
//! - [`model`] — [`WaveformDataset`], [`Plot`], [`Signal`], [`SignalData`], [`Complex64`],
//!   [`SignalKind`], and [`ScaleMode`].
//! - [`units`] — Engineering SI prefix formatting ([`format_si`]) and linear / log10 axis ticks.
//! - [`measure`] — Non-uniform trapezoidal [`compute_stats`], [`value_at_x`], [`find_crossings`],
//!   [`analyze_bode`], and dual-cursor evaluation ([`evaluate_cursors`]).
//! - [`spec`] — Declarative [`PlotSpec`], [`PaneSpec`], [`TraceSpec`], [`PlotTheme`], and screen geometry types.
//! - [`layout`] — Renderer-agnostic [`PlotLayout`] builder, automatic Bode pane splitting, and min-max decimation.
//! - [`render`] — Pure-Rust offscreen [`render_plot_svg`] and [`render_plot_png`] (`tiny-skia`).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use thiserror::Error;

pub mod layout;
pub mod measure;
pub mod model;
pub mod render;
pub mod spec;
pub mod stroke_text;
pub mod units;

pub use layout::{
    LayoutCursor, LayoutPane, LayoutPolyline, LayoutTick, PlotLayout, build_plot_layout,
};
pub use measure::{
    BodeSummary, CursorReadout, EdgeKind, ScalarStats, TraceCursorDelta, analyze_bode,
    compute_stats, evaluate_cursors, find_crossings, value_at_x,
};
pub use model::{
    Complex64, DigitalLevel, MAX_PLOTS_PER_DATASET, MAX_POINTS_PER_SIGNAL, MAX_SIGNALS_PER_PLOT,
    Plot, ScaleMode, Signal, SignalData, SignalKind, WaveformDataset,
};
pub use render::{render_plot_png, render_plot_svg};
pub use spec::{
    MAX_PLOT_DIM, MIN_PLOT_DIM, PaneSpec, PlotColor, PlotPoint, PlotRect, PlotSpec, PlotTheme,
    ThemePalette, TraceProjection, TraceSpec,
};
pub use units::{AxisTick, MAX_TICKS, compute_linear_ticks, compute_log10_ticks, format_si};

/// Errors produced while validating datasets, computing plot layouts, or rendering waveforms.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum WaveformError {
    #[error("waveform dataset has no plots")]
    EmptyDataset,
    #[error("plot not found")]
    PlotNotFound,
    #[error("signal not found: {0}")]
    SignalNotFound(String),
    #[error("invalid render dimensions {width}x{height} (must be 64..={max})")]
    InvalidDimensions { width: u32, height: u32, max: u32 },
    #[error("waveform limit exceeded: {0}")]
    LimitExceeded(&'static str),
    #[error("signal `{signal}` length {actual} does not match plot point count {expected}")]
    InconsistentLength {
        signal: String,
        expected: usize,
        actual: usize,
    },
    #[error("plot X axis contains non-finite values")]
    NonFiniteAxis,
    #[error("invalid or empty axis range")]
    InvalidRange,
    #[error("PNG encoding failed: {0}")]
    EncodeFailed(String),
}
