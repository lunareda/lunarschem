// SPDX-License-Identifier: GPL-3.0-or-later
//! An egui widget that shows a chip layout read by `ferroschem-layout-view`, read-only, with the
//! markers of a design rule check drawn over it.
//!
//! Like the FerroWave viewer widget, this crate knows nothing of FerroSchem: it depends only on
//! egui and the layout reader, and takes its chrome colours from the host. It is meant to move to
//! the FerroLayout repository once it is stable.
//!
//! ### Use
//! Keep a [`LayoutViewState`] per view and draw a [`LayoutView`] each frame:
//!
//! ```ignore
//! let shown = LayoutView::new(&layout, &hierarchy, "top")
//!     .styles(&styles)
//!     .markers(&markers)
//!     .show(ui, &mut state);
//! ```
//!
//! Drag to pan, scroll to zoom about the pointer, right-drag (or Shift+drag) to box-zoom,
//! double-click or press `F` to see the whole cell. [`LayoutViewState::zoom_to_um`] shows one
//! place, such as a violation.
//!
//! ### Module layout
//! - [`chrome`]: host-widget boundary (`LayoutViewStyle`, `ControlSink`, `LayoutEvent`).
//! - [`view`]: the widget, its state, input handling, and what it reports.
//! - [`overlay`]: adaptive micrometre grid, origin axes, scale bar, and box-zoom marquee.
//! - [`tess`]: polygons into triangles, kept between frames.
//! - [`stipple`]: repeating 8x8 stipple textures and layer swatches.
//! - [`layers`]: a searchable list of layers with stipple swatches, hide-empty, and solo controls.
//! - [`hierarchy`]: a searchable cell hierarchy tree browser.
//! - [`ruler`]: interactive point-to-point distance rulers with vertex/edge snapping.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod chrome;
pub mod controls;
pub mod hierarchy;
pub mod layers;
pub mod look;
pub mod overlay;
pub mod ruler;
pub mod stipple;
pub mod tess;
pub mod view;

pub use chrome::{ControlSink, LayoutEvent, LayoutViewStyle, NoopControlSink};
pub use controls::{Tool, view_tools};
pub use hierarchy::{HierarchyPanelState, cell_tree};
pub use layers::{LayerPanelState, layer_list, layer_list_with_counts};
pub use look::DisplayMode;
pub use ruler::{Ruler, RulerState};
pub use stipple::StippleAtlas;
pub use view::{AnalysisState, LayoutView, LayoutViewResponse, LayoutViewState, SectionState};
