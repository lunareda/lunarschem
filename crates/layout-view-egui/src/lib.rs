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
//! Drag to pan, scroll to zoom about the pointer, double-click to see the whole cell.
//! [`LayoutViewState::zoom_to_um`] shows one place, such as a violation.
//!
//! ### Module layout
//! - [`view`]: the widget, its state and what it reports.
//! - [`tess`]: polygons into triangles, kept between frames.
//! - [`layers`]: a list of the layers with their colours, to show or hide each.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod layers;
pub mod tess;
pub mod view;

pub use layers::layer_list;
pub use view::{LayoutView, LayoutViewResponse, LayoutViewState, LayoutViewStyle};
