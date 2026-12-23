// SPDX-License-Identifier: GPL-3.0-or-later
//! The Layout Checks panel (DRC, LVS and extraction runs and what they found) and the Layout
//! panel, which shows and edits the layout with the DRC markers on it.

pub mod actions;
pub mod cells;
pub(crate) mod cross_probe;
pub(crate) mod editing;
pub(crate) mod open_layouts;
mod overlay;
pub mod panel;
mod results;
pub mod state;
pub mod viewer;
