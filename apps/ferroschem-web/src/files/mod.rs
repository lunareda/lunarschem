// SPDX-License-Identifier: GPL-3.0-or-later
//! Opening, saving and importing files in the browser.

pub mod file_io;
#[cfg(target_arch = "wasm32")]
pub(crate) mod file_io_wasm;
pub mod library_web;
pub mod workspace_web;
