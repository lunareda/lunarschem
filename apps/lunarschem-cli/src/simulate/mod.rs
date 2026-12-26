// SPDX-License-Identifier: GPL-3.0-or-later
//! Simulation commands, Verilog and VHDL runs, and the JSON bridge used by the web and Python hosts, with its Verilog-A part.

pub(crate) mod hdl_cmd;
pub(crate) mod http;
pub(crate) mod sim;
pub(crate) mod sim_bridge;
pub(crate) mod sim_bridge_hdl;
pub(crate) mod sim_bridge_layout;
pub(crate) mod sim_bridge_models;
pub(crate) mod sim_bridge_veriloga;
