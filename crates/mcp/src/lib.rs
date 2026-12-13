// SPDX-License-Identifier: GPL-3.0-or-later
//! Model Context Protocol (MCP) JSON-RPC 2.0 server over `ferroschem-engine`.
//!
//! Layer `L3` (non-UI sibling to `ferroschem-ui-egui`): never depends on
//! `egui`, `eframe`, `winit`, `wgpu`, or `rfd`. Protocol framing in [`protocol`]
//! and [`server`] is `wasm32`-clean.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

// The folders are private; every module keeps its public path through these re-exports.
mod control_channel;
mod rpc;

#[cfg(not(target_arch = "wasm32"))]
pub use control_channel::control;
#[cfg(not(target_arch = "wasm32"))]
pub use control_channel::control_server;
pub use rpc::{protocol, server};

#[cfg(not(target_arch = "wasm32"))]
pub use control::{ControlClient, SessionDiscovery, default_session_file};
#[cfg(not(target_arch = "wasm32"))]
pub use control_server::{ControlRequest, ControlServer};
pub use protocol::{
    MAX_RPC_LINE_BYTES, MCP_PROTOCOL_VERSION, command_id_to_tool_name, mcp_tools_from_catalog,
    tool_name_to_command_id,
};
pub use server::{CommandBackend, LineRead, McpServer, read_bounded_line, write_json_line};
