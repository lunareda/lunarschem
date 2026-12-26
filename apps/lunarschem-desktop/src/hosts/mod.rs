// SPDX-License-Identifier: GPL-3.0-or-later
//! Background work the app does for the UI: simulation, layout checks, scripts, the assistant,
//! probes, recent files and app updates.

pub(crate) mod agent_host;
pub(crate) mod assistant_host;
pub(crate) mod chat_host;
pub(crate) mod command_line;
pub(crate) mod env_probe;
pub(crate) mod hdl_host;
pub(crate) mod hdl_watch;
pub(crate) mod layout_flow_host;
pub(crate) mod layout_host;
pub(crate) mod local_tools_host;
pub(crate) mod long_runs;
pub(crate) mod model_fetch_host;
pub(crate) mod pdk_pack_host;
pub(crate) mod python_host;
pub(crate) mod recent_host;
pub(crate) mod sim_host;
pub(crate) mod stops;
pub(crate) mod update_host;
