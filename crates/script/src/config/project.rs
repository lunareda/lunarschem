// SPDX-License-Identifier: GPL-3.0-or-later
//! Canonical LunarSchem project configuration (`lunarschem.toml`) and overlay semantics.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::ScriptError;
use crate::config::digital::{DigitalConfig, text_or_number};
use crate::config::sections::{
    AiChoice, CornerConfig, SessionState, TestbenchConfig, WorkspaceMeta,
};

/// Canonical, format-independent project configuration (`lunarschem.toml`).
///
/// Both LunarSchem's native TOML manifest and legacy `xschemrc` scripts populate this
/// same struct. When both exist in a project, `lunarschem.toml` overlays and overrides
/// values derived from `xschemrc`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectConfig {
    pub workspace: WorkspaceMeta,
    pub project: ProjectMeta,
    pub pdk: PdkConfig,
    pub libraries: LibraryConfig,
    pub netlist: NetlistConfig,
    pub sim: SimConfig,
    pub scripts: ScriptConfig,
    pub digital: DigitalConfig,
    /// Paths of outside programs by tool key (`ngspice`, `ghdl`, ...), see
    /// `lunarschem_toolpaths::Tool`.
    pub tools: BTreeMap<String, String>,
    pub corners: BTreeMap<String, CornerConfig>,
    pub testbenches: BTreeMap<String, TestbenchConfig>,
    pub ai: AiChoice,
    /// What was open; only the local file keeps it.
    #[serde(skip_serializing_if = "SessionState::is_empty")]
    pub session: SessionState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectMeta {
    pub name: Option<String>,
    pub start_window: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PdkConfig {
    pub name: Option<String>,
    pub root: Option<String>,
    /// The corner used when a run names none (a key of `[corners]`).
    pub corner: Option<String>,
    pub vars: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryConfig {
    pub search_paths: Vec<String>,
    pub exclude_netlist: Vec<String>,
    pub dir_colors: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetlistConfig {
    pub netlist_dir: Option<String>,
    pub local_netlist_dir: Option<bool>,
    pub bus_replacement_char: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SimConfig {
    pub spiceinit: Option<String>,
    pub osdi_libs: Vec<String>,
    pub codemodels: Vec<String>,
    pub extra_options: Vec<String>,
    /// How ngspice steps a transient analysis: `trap` (its default) or `gear`.
    pub method: Option<String>,
    /// ngspice's `trtol`, 7 unless set.
    #[serde(deserialize_with = "text_or_number")]
    pub trtol: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScriptConfig {
    pub startup: Vec<String>,
    pub allow_tcl_fallback: bool,
    pub allow_python: bool,
}

impl ProjectConfig {
    /// Parse canonical `ProjectConfig` from TOML text (`lunarschem.toml`).
    pub fn from_toml(text: &str) -> Result<Self, ScriptError> {
        toml::from_str(text).map_err(|e| ScriptError::Eval(format!("invalid lunarschem.toml: {e}")))
    }

    /// Serialize this `ProjectConfig` into clean, human-readable TOML.
    pub fn to_toml(&self) -> Result<String, ScriptError> {
        toml::to_string_pretty(self)
            .map_err(|e| ScriptError::Eval(format!("failed to serialize lunarschem.toml: {e}")))
    }

    /// Layer `overlay` on top of `self` (`lunarschem.toml` over `xschemrc`, the local file
    /// over the shared one, a member's file over its workspace's).
    pub fn merge_overlay(&mut self, overlay: Self) {
        if overlay.workspace.schema.is_some() {
            self.workspace.schema = overlay.workspace.schema;
        }
        extend_unique(&mut self.workspace.members, overlay.workspace.members);
        self.tools.extend(overlay.tools);
        self.corners.extend(overlay.corners);
        self.testbenches.extend(overlay.testbenches);
        if overlay.ai.provider.is_some() {
            self.ai.provider = overlay.ai.provider;
        }
        if overlay.ai.model.is_some() {
            self.ai.model = overlay.ai.model;
        }
        if !overlay.session.is_empty() {
            self.session = overlay.session;
        }
        if overlay.pdk.corner.is_some() {
            self.pdk.corner = overlay.pdk.corner;
        }
        if overlay.project.name.is_some() {
            self.project.name = overlay.project.name;
        }
        if overlay.project.start_window.is_some() {
            self.project.start_window = overlay.project.start_window;
        }

        if overlay.pdk.name.is_some() {
            self.pdk.name = overlay.pdk.name;
        }
        if overlay.pdk.root.is_some() {
            self.pdk.root = overlay.pdk.root;
        }
        for (k, v) in overlay.pdk.vars {
            self.pdk.vars.insert(k, v);
        }

        extend_unique(
            &mut self.libraries.search_paths,
            overlay.libraries.search_paths,
        );
        extend_unique(
            &mut self.libraries.exclude_netlist,
            overlay.libraries.exclude_netlist,
        );
        for (k, v) in overlay.libraries.dir_colors {
            self.libraries.dir_colors.insert(k, v);
        }

        if overlay.netlist.netlist_dir.is_some() {
            self.netlist.netlist_dir = overlay.netlist.netlist_dir;
        }
        if overlay.netlist.local_netlist_dir.is_some() {
            self.netlist.local_netlist_dir = overlay.netlist.local_netlist_dir;
        }
        if overlay.netlist.bus_replacement_char.is_some() {
            self.netlist.bus_replacement_char = overlay.netlist.bus_replacement_char;
        }

        if overlay.sim.spiceinit.is_some() {
            self.sim.spiceinit = overlay.sim.spiceinit;
        }
        extend_unique(&mut self.sim.osdi_libs, overlay.sim.osdi_libs);
        extend_unique(&mut self.sim.codemodels, overlay.sim.codemodels);
        extend_unique(&mut self.sim.extra_options, overlay.sim.extra_options);
        if overlay.sim.method.is_some() {
            self.sim.method = overlay.sim.method;
        }
        if overlay.sim.trtol.is_some() {
            self.sim.trtol = overlay.sim.trtol;
        }

        extend_unique(&mut self.scripts.startup, overlay.scripts.startup);
        if overlay.scripts.allow_tcl_fallback {
            self.scripts.allow_tcl_fallback = true;
        }
        if overlay.scripts.allow_python {
            self.scripts.allow_python = true;
        }

        self.digital.merge_overlay(overlay.digital);
    }

    /// Clear host-execution privilege flags (`allow_tcl_fallback` / `allow_python`) so
    /// auto-discovered or untrusted project configs cannot silently enable subprocesses.
    pub fn strip_privileged_flags(&mut self) {
        self.scripts.allow_tcl_fallback = false;
        self.scripts.allow_python = false;
    }
}

pub(crate) fn extend_unique(dst: &mut Vec<String>, src: Vec<String>) {
    let mut seen: BTreeSet<String> = dst.iter().cloned().collect();
    for item in src {
        if !item.is_empty() && seen.insert(item.clone()) {
            dst.push(item);
        }
    }
}
