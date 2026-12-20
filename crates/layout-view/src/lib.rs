// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only layout files: what a chip layout contains, where, and how to draw it.
//!
//! Like the FerroWave crates did before they moved out, this crate sits at layer `L0` with no `ferroschem-*` or UI
//! dependency, so it can move to a repository of its own. It never touches the file system:
//! callers pass bytes in, which also keeps it usable in the browser.
//!
//! ### Module layout
//! - [`model`]: [`Layout`], [`Cell`], [`Shape`], [`CellRef`], [`Transform`].
//! - [`gds`]: the GDSII stream reader ([`parse_gds`]).
//! - [`mag`]: the Magic `.mag` reader ([`parse_mag`], [`load_mag`]).
//! - [`lyrdb`]: KLayout marker databases ([`parse_lyrdb`]).
//! - [`lyp`]: KLayout layer properties, for layer names and colours ([`parse_lyp`]).
//! - [`hier`]: bounding boxes and flat shape counts over the cell hierarchy.
//! - [`display`]: the bounded, culled list of shapes to draw ([`build_display`]).
//! - [`render`]: SVG and PNG output.
//! - [`net`], [`devices`], [`section`]: tracing a net, finding transistor gates, and cutting a
//!   cross-section, all over a [`DisplayList`].
//! - [`tech`]: what each layer is ([`TechMap`]): role, stack height, and what joins what.
//!
//! Every file is treated as hostile: sizes and counts are checked, hierarchies are walked without
//! recursion, and reference loops are reported instead of followed.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use thiserror::Error;

// The folders are private; every module keeps its public path through these re-exports.
pub mod model;
mod readers;
pub mod tech;
mod view;

use readers::xml;
pub use readers::{gds, lyp, lyrdb, mag};
use view::geom;
pub use view::{devices, display, hier, net, path, query, render, section};

pub use devices::{Gate, Gates, find_gates};
pub use display::{DisplayItem, DisplayList, DisplayOptions, build_display};
pub use gds::{MAX_GDS_BYTES, parse_gds};
pub use hier::{ChildSummary, Hierarchy, LayerCount};
pub use lyp::{LayerStyle, StipplePattern, parse_lyp};
pub use lyrdb::{Marker, MarkerDb, MarkerShape, parse_lyrdb};
pub use mag::{MagCell, load_mag, parse_mag};
pub use model::{
    ArraySpec, BBox, Cell, CellRef, Layer, LayerId, Layout, PathEnds, Point, Shape, ShapeKind,
    Transform,
};
pub use net::{NetTrace, conductor_at, trace_net};
pub use query::{HitResult, SpatialIndex, hit_test_display, snap_display};
pub use render::{LayerLook, RenderOptions, layer_looks, render_png, render_svg};
pub use section::{SectionBar, cross_section};
pub use tech::{Doping, LayerRole, LayerTech, TechMap};

/// Why a layout file could not be read or drawn.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LayoutError {
    /// The bytes do not follow the format; `offset` is a byte (GDSII) or line (text) position.
    #[error("{format}: {message} (at {offset})")]
    Malformed {
        format: &'static str,
        offset: usize,
        message: String,
    },
    #[error("layout limit exceeded: {0}")]
    LimitExceeded(String),
    #[error("{0}")]
    NotFound(String),
    #[error("render error: {0}")]
    Render(String),
}
