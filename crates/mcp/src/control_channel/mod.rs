// SPDX-License-Identifier: GPL-3.0-or-later
//! The loopback control channel between a running app and its clients.

#[cfg(not(target_arch = "wasm32"))]
pub mod control;
#[cfg(not(target_arch = "wasm32"))]
pub mod control_server;
