// SPDX-License-Identifier: GPL-3.0-or-later
//! Turning a layout into pictures: the cell hierarchy, path outlines, the list of shapes to
//! draw, spatial queries, and SVG and PNG output.

pub mod devices;
pub mod display;
pub(crate) mod geom;
pub mod hier;
pub mod net;
pub mod path;
pub mod query;
pub mod render;
pub mod section;
