// SPDX-License-Identifier: GPL-3.0-or-later
//! Ways for other programs to drive the CLI: the MCP server, JSON-RPC, the control channel client and command scripts.

pub(crate) mod connect;
pub(crate) mod exec;
pub(crate) mod mcp;
pub(crate) mod rpc;
