// SPDX-License-Identifier: GPL-3.0-or-later
//! The workspace sections of `lunarschem.toml` / `lunarschem.yaml`: the schema version and
//! members, tool paths, named corners, testbenches with limits, and the AI provider choice.
//!
//! ```toml
//! [workspace]
//! schema = 1
//! members = ["analog", "digital"]      # sub-folders with their own workspace file
//!
//! [tools]                              # paths are relative to this file; ~ and $VAR work
//! ngspice = "~/.local/bin/ngspice"
//! ghdl = "$TOOLS/ghdl/bin/ghdl"
//!
//! [corners.tt]
//! lib = "tt"                           # the model library section
//! temperature = 27
//! supply = 1.8
//! vars = { VDD = "1.8" }
//!
//! [testbenches.inv_tran]
//! file = "tb/inv_tb.sch"
//! analysis = "tran 10p 20n"
//! corners = ["tt", "ss"]
//! limits = { tpd = { max = "120p" }, vout_high = { min = 1.7 } }
//!
//! [ai]
//! provider = "local"                   # which provider from Preferences; never a key
//! model = "small-coder"
//! ```
//!
//! Numbers are kept as text, like the `[digital]` section, so `1.8`, `"1.8"` and `"120p"`
//! read the same and are checked where they are used.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::config::digital::text_or_number;

/// The schema this LunarSchem writes. Files without `[workspace] schema` are schema 0, the
/// project files written before workspaces, and read the same.
pub const WORKSPACE_SCHEMA: u32 = 1;

/// The `[workspace]` section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceMeta {
    pub schema: Option<u32>,
    /// Sub-folders that are workspaces of their own and take this file's settings first.
    pub members: Vec<String>,
}

/// One `[corners.<name>]` entry: process, temperature and supply used together.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CornerConfig {
    /// The model library section, such as `tt` or `ff`.
    pub lib: Option<String>,
    #[serde(deserialize_with = "text_or_number")]
    pub temperature: Option<String>,
    #[serde(deserialize_with = "text_or_number")]
    pub supply: Option<String>,
    /// Extra parameters set for this corner (`.param NAME=value`).
    pub vars: BTreeMap<String, String>,
}

/// One `[testbenches.<name>]` entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TestbenchConfig {
    /// The testbench schematic or netlist, relative to the workspace.
    pub file: String,
    /// The analysis as on a SPICE line without the dot: `op`, `tran 10p 20n`, `ac dec 10 1 1g`.
    pub analysis: Option<String>,
    /// Corners to run; none means the workspace's default corner, or none at all.
    pub corners: Vec<String>,
    /// Measured values and their limits; each name is a `.meas` result or a signal.
    pub limits: BTreeMap<String, LimitConfig>,
    /// Signals to keep in the result.
    pub signals: Vec<String>,
    /// `schematic`, `layout` for the cells with a layout as extracted from it, or `both`.
    pub circuit: Option<String>,
    #[serde(deserialize_with = "text_or_number")]
    pub timeout: Option<String>,
}

/// The allowed range of one measured value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LimitConfig {
    #[serde(deserialize_with = "text_or_number")]
    pub min: Option<String>,
    #[serde(deserialize_with = "text_or_number")]
    pub max: Option<String>,
}

/// The `[ai]` section: which provider and model this workspace prefers. Keys stay in the
/// system keychain and are refused in the file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiChoice {
    pub provider: Option<String>,
    pub model: Option<String>,
}

/// Folder state kept in the local file: what was open, so it reopens with the workspace.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    /// Open files, relative to the workspace.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub open: Vec<String>,
    /// The file shown last.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    /// What Run simulates, by schematic; those that run as drawn are left out.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub runs: BTreeMap<String, RunChoice>,
}

/// Which circuit Run simulates for one testbench.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunChoice {
    /// `layout` or `both`.
    pub circuit: String,
    /// Cells that stay as their schematic, though they have a layout.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<String>,
    /// The layout file of a cell, where another one than the first found is meant.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub layouts: BTreeMap<String, String>,
}

impl SessionState {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.open.is_empty() && self.active.is_none() && self.runs.is_empty()
    }
}
