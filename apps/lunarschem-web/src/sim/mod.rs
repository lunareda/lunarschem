// SPDX-License-Identifier: GPL-3.0-or-later
//! Simulation in a web worker or through the local bridge.

pub mod sim_web;
#[cfg(target_arch = "wasm32")]
pub(crate) mod sim_web_wasm;
