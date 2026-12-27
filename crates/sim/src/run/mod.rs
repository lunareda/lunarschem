// SPDX-License-Identifier: GPL-3.0-or-later
//! Running a deck: the backend interface and the native `ngspice` runner.

pub mod backend;
pub(crate) mod broken_off;
pub mod install_guide;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod launch;
pub(crate) mod live;
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
pub(crate) mod parallel;
#[cfg(not(target_arch = "wasm32"))]
mod raw_columns;
#[cfg(not(target_arch = "wasm32"))]
mod written;
