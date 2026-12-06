// SPDX-License-Identifier: GPL-3.0-or-later
//! Canonical FerroSchem project configuration (`ferroschem.toml`) and overlay semantics.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::ScriptError;

/// Canonical, format-independent project configuration (`ferroschem.toml`).
///
/// Both FerroSchem's native TOML manifest and legacy `xschemrc` scripts populate this
/// same struct. When both exist in a project, `ferroschem.toml` overlays and overrides
/// values derived from `xschemrc`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectConfig {
    pub project: ProjectMeta,
    pub pdk: PdkConfig,
    pub libraries: LibraryConfig,
    pub netlist: NetlistConfig,
    pub sim: SimConfig,
    pub scripts: ScriptConfig,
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
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScriptConfig {
    pub startup: Vec<String>,
    pub allow_tcl_fallback: bool,
    pub allow_python: bool,
}

impl ProjectConfig {
    /// Parse canonical `ProjectConfig` from TOML text (`ferroschem.toml`).
    pub fn from_toml(text: &str) -> Result<Self, ScriptError> {
        toml::from_str(text).map_err(|e| ScriptError::Eval(format!("invalid ferroschem.toml: {e}")))
    }

    /// Serialize this `ProjectConfig` into clean, human-readable TOML.
    pub fn to_toml(&self) -> Result<String, ScriptError> {
        toml::to_string_pretty(self)
            .map_err(|e| ScriptError::Eval(format!("failed to serialize ferroschem.toml: {e}")))
    }

    /// Layer `overlay` on top of `self` (`ferroschem.toml` over `xschemrc`).
    pub fn merge_overlay(&mut self, overlay: Self) {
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

        extend_unique(&mut self.scripts.startup, overlay.scripts.startup);
        if overlay.scripts.allow_tcl_fallback {
            self.scripts.allow_tcl_fallback = true;
        }
        if overlay.scripts.allow_python {
            self.scripts.allow_python = true;
        }
    }

    /// Clear host-execution privilege flags (`allow_tcl_fallback` / `allow_python`) so
    /// auto-discovered or untrusted project configs cannot silently enable subprocesses.
    pub fn strip_privileged_flags(&mut self) {
        self.scripts.allow_tcl_fallback = false;
        self.scripts.allow_python = false;
    }
}

fn extend_unique(dst: &mut Vec<String>, src: Vec<String>) {
    let mut seen: BTreeSet<String> = dst.iter().cloned().collect();
    for item in src {
        if !item.is_empty() && seen.insert(item.clone()) {
            dst.push(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_ferroschem_toml_and_applies_overlay_precedence() {
        let mut base = ProjectConfig::default();
        base.project.start_window = Some("sky130_tests/top.sch".into());
        base.pdk
            .vars
            .insert("SKYWATER_MODELS".into(), "/old/models".into());
        base.libraries.search_paths.push("/pdk/xschem".into());
        base.libraries
            .dir_colors
            .insert("sky130_fd_pr$".into(), "blue".into());

        let toml_text = r#"
[project]
name = "sky130-bandgap"
start_window = "tb_bandgap.fsch"

[pdk]
name = "sky130A"

[pdk.vars]
SKYWATER_MODELS = "/Users/me/pdks/sky130A/libs.tech/ngspice"

[libraries]
search_paths = ["./libs", "/pdk/xschem"]

[netlist]
local_netlist_dir = true
bus_replacement_char = "<>"

[sim]
extra_options = ["option klu"]
"#;
        let Ok(overlay) = ProjectConfig::from_toml(toml_text) else {
            assert!(ProjectConfig::from_toml(toml_text).is_ok());
            return;
        };
        base.merge_overlay(overlay);

        assert_eq!(base.project.name.as_deref(), Some("sky130-bandgap"));
        assert_eq!(
            base.project.start_window.as_deref(),
            Some("tb_bandgap.fsch")
        );
        assert_eq!(
            base.pdk.vars.get("SKYWATER_MODELS").map(String::as_str),
            Some("/Users/me/pdks/sky130A/libs.tech/ngspice")
        );
        assert_eq!(base.libraries.search_paths, vec!["/pdk/xschem", "./libs"]);
        assert_eq!(base.netlist.local_netlist_dir, Some(true));
        assert_eq!(base.netlist.bus_replacement_char.as_deref(), Some("<>"));

        let Ok(serialized) = base.to_toml() else {
            assert!(base.to_toml().is_ok());
            return;
        };
        let Ok(reparsed) = ProjectConfig::from_toml(&serialized) else {
            assert!(ProjectConfig::from_toml(&serialized).is_ok());
            return;
        };
        assert_eq!(reparsed, base);
    }
}
