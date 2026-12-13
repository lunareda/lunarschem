// SPDX-License-Identifier: GPL-3.0-or-later
//! Project configuration, `xschemrc` / `ferroschem.toml` loading, and
//! [`ScriptHost`] bridge (`project.config.*`, `project.migrate_xschemrc`).

use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
use ferroschem_script::{
    DEFAULT_DISCOVERY_MAX_DEPTH, NativeVfs, ScriptVfs, discover_project_files,
};
use ferroschem_script::{MemoryVfs, ScriptError, ScriptHost};
use ferroschem_waveform::WaveformDataset;
use serde_json::{Value, json};

use crate::{EngineError, Session};

/// [`ScriptHost`] adapter reading transient simulation waveforms and hierarchy path
/// from [`Session`] without borrowing `script_runtime`.
pub(crate) struct SessionScriptHost<'a> {
    hier_path: String,
    sim_dataset: Option<&'a WaveformDataset>,
    settings: BTreeMap<String, String>,
}

impl<'a> SessionScriptHost<'a> {
    pub(crate) fn new(hier_path: String, sim_dataset: Option<&'a WaveformDataset>) -> Self {
        Self {
            hier_path,
            sim_dataset,
            settings: BTreeMap::new(),
        }
    }
}

impl ScriptHost for SessionScriptHost<'_> {
    fn get_setting(&self, key: &str) -> Option<String> {
        if let Some(v) = self.settings.get(key) {
            return Some(v.clone());
        }
        if key == "sim_sch_path" {
            return Some(self.hier_path.clone());
        }
        None
    }

    fn set_setting(&mut self, key: &str, value: &str) -> Result<(), ScriptError> {
        self.settings.insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn raw_value(&self, signal: &str, idx: i64) -> Option<String> {
        let dataset = self.sim_dataset?;
        for plot in &dataset.plots {
            if let Some((_, sig)) = plot.signal_by_name(signal) {
                let len = sig.data.len();
                if len == 0 {
                    return None;
                }
                let sample_idx = if idx < 0 {
                    len - 1
                } else {
                    usize::try_from(idx).ok()?.min(len - 1)
                };
                let val = sig.data.real_at(sample_idx)?;
                if val.is_finite() {
                    return Some(val.to_string());
                }
            }
        }
        None
    }
}

/// Platform-appropriate [`ScriptVfs`] (`NativeVfs` on Desktop/CLI, `MemoryVfs` on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn default_session_vfs() -> NativeVfs {
    NativeVfs
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn default_session_vfs() -> MemoryVfs {
    MemoryVfs::default()
}

impl Session {
    pub(crate) fn cmd_project_config_get(&self) -> Result<Value, EngineError> {
        let config = serde_json::to_value(&self.script_runtime.config).map_err(|e| {
            EngineError::InvalidParams(format!("failed to serialize project config: {e}"))
        })?;
        Ok(json!({
            "config": config,
            "loaded_sources": self.script_runtime.loaded_sources,
        }))
    }

    pub(crate) fn cmd_project_config_load_toml(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let text = params
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `text`".into()))?;
        let max_bytes = self.script_runtime.limits.max_script_bytes;
        if text.len() > max_bytes {
            return Err(EngineError::Script(
                ferroschem_script::ScriptError::InputTooLarge {
                    size: text.len(),
                    max: max_bytes,
                },
            ));
        }
        let source =
            match params.get("source") {
                None | Some(Value::Null) => Some("inline:ferroschem.toml"),
                Some(v) => Some(v.as_str().ok_or_else(|| {
                    EngineError::InvalidParams("`source` must be a string".into())
                })?),
            };
        let reset = params
            .get("reset")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if reset {
            self.script_runtime.reset();
        }
        self.script_runtime.apply_toml(text, source)?;
        self.script_runtime.config.strip_privileged_flags();
        if let Some(provider) = &self.library_provider {
            self.script_runtime
                .sync_pdk_vars(&provider.pdk_environment().vars, false);
        }
        self.bump_revision();
        self.cmd_project_config_get()
    }

    pub(crate) fn cmd_project_config_load_xschemrc(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let text = params
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `text`".into()))?;
        let max_bytes = self.script_runtime.limits.max_script_bytes;
        if text.len() > max_bytes {
            return Err(EngineError::Script(
                ferroschem_script::ScriptError::InputTooLarge {
                    size: text.len(),
                    max: max_bytes,
                },
            ));
        }
        let path = match params.get("path") {
            None | Some(Value::Null) => "/project/xschemrc",
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`path` must be a string".into()))?,
        };
        let reset = params
            .get("reset")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let vfs = build_memory_vfs_from_params(path, text, params, max_bytes)?;
        if reset {
            self.script_runtime.reset();
        }
        let hier_path = self.hier_path();
        let mut host = SessionScriptHost::new(hier_path, self.sim_dataset.as_ref());
        self.script_runtime.load_xschemrc(path, &vfs, &mut host)?;
        self.script_runtime.config.strip_privileged_flags();
        if let Some(provider) = &self.library_provider {
            self.script_runtime
                .sync_pdk_vars(&provider.pdk_environment().vars, false);
        }
        self.bump_revision();
        self.cmd_project_config_get()
    }

    pub(crate) fn cmd_project_migrate_xschemrc(
        &self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let text = params
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `text`".into()))?;
        let path = match params.get("path") {
            None | Some(Value::Null) => "/project/xschemrc",
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`path` must be a string".into()))?,
        };
        let max_bytes = self.script_runtime.limits.max_script_bytes;
        if text.len() > max_bytes {
            return Err(EngineError::Script(
                ferroschem_script::ScriptError::InputTooLarge {
                    size: text.len(),
                    max: max_bytes,
                },
            ));
        }
        let vfs = build_memory_vfs_from_params(path, text, params, max_bytes)?;
        let toml_text = ferroschem_script::tcl::migrate_xschemrc_to_toml(path, &vfs)?;
        let cfg = ferroschem_script::ProjectConfig::from_toml(&toml_text)?;
        Ok(json!({
            "toml": toml_text,
            "config": cfg,
        }))
    }

    /// Load explicit `xschemrc` and/or `ferroschem.toml` files from disk (`NativeVfs`),
    /// layering `ferroschem.toml` over `xschemrc` if both are supplied.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_project_files_from_disk(
        &mut self,
        rc_path: Option<&Path>,
        toml_path: Option<&Path>,
    ) -> Result<(), EngineError> {
        let vfs = NativeVfs;
        if let Some(rc) = rc_path {
            let rc_str = rc.to_string_lossy();
            let hier_path = self.hier_path();
            let mut host = SessionScriptHost::new(hier_path, self.sim_dataset.as_ref());
            self.script_runtime
                .load_xschemrc(rc_str.as_ref(), &vfs, &mut host)?;
        }
        if let Some(toml_file) = toml_path {
            let toml_str = toml_file.to_string_lossy();
            let content = vfs.read_to_string(
                toml_str.as_ref(),
                self.script_runtime.limits.max_script_bytes,
            )?;
            self.script_runtime
                .apply_toml(&content, Some(toml_str.as_ref()))?;
        }
        self.script_runtime.config.strip_privileged_flags();
        if let Some(provider) = &self.library_provider {
            self.script_runtime
                .sync_pdk_vars(&provider.pdk_environment().vars, false);
        }
        if rc_path.is_some() || toml_path.is_some() {
            self.bump_revision();
        }
        Ok(())
    }

    /// Discover the nearest project root walking upward from `start_dir` (unless
    /// overridden via `rc_override` / `toml_override` or disabled via `no_rcfile`)
    /// and load its configuration into this [`Session`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn discover_and_load_project_files(
        &mut self,
        start_dir: &Path,
        rc_override: Option<&Path>,
        toml_override: Option<&Path>,
        no_rcfile: bool,
    ) -> Result<(), EngineError> {
        if no_rcfile && rc_override.is_none() && toml_override.is_none() {
            return Ok(());
        }

        let vfs = NativeVfs;
        let resolved_start = std::fs::canonicalize(start_dir).unwrap_or_else(|_| {
            if start_dir.is_relative() {
                std::env::current_dir()
                    .map_or_else(|_| start_dir.to_path_buf(), |cwd| cwd.join(start_dir))
            } else {
                start_dir.to_path_buf()
            }
        });
        let discovered = if rc_override.is_none() && toml_override.is_none() && !no_rcfile {
            discover_project_files(
                resolved_start.to_string_lossy().as_ref(),
                &vfs,
                DEFAULT_DISCOVERY_MAX_DEPTH,
            )
        } else {
            Default::default()
        };

        let rc_buf = rc_override.map(Path::to_path_buf).or_else(|| {
            (!no_rcfile)
                .then_some(discovered.xschemrc)
                .flatten()
                .map(Into::into)
        });
        let toml_buf = toml_override
            .map(Path::to_path_buf)
            .or_else(|| discovered.ferroschem_toml.map(Into::into));

        self.load_project_files_from_disk(rc_buf.as_deref(), toml_buf.as_deref())
    }

    /// Resolve `libraries.search_paths` from the active project config, checking
    /// relative paths against loaded config directories first, then `fallback_dir`,
    /// the folder of the sheet. A `.` entry is the sheet's folder, as in xschem.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn resolve_project_lib_dirs(&self, fallback_dir: &Path) -> Vec<std::path::PathBuf> {
        let mut bases: Vec<std::path::PathBuf> = self
            .script_runtime
            .loaded_sources
            .iter()
            .filter_map(|src| {
                Path::new(src)
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
            })
            .map(Path::to_path_buf)
            .collect();
        bases.push(fallback_dir.to_path_buf());

        let mut out = Vec::new();
        for raw_dir in &self.script_runtime.config.libraries.search_paths {
            let candidate = std::path::PathBuf::from(raw_dir);
            // xschem reads `.` in the library path as the sheet's own folder.
            let resolved = if matches!(raw_dir.as_str(), "." | "./") {
                fallback_dir.is_dir().then(|| fallback_dir.to_path_buf())
            } else if candidate.is_absolute() && candidate.is_dir() {
                Some(candidate)
            } else {
                bases
                    .iter()
                    .map(|b| b.join(raw_dir))
                    .find(|p| p.is_dir())
                    .or_else(|| candidate.is_dir().then_some(candidate))
            };
            if let Some(dir) = resolved
                && !out.iter().any(|existing| existing == &dir)
            {
                out.push(dir);
            }
        }
        out
    }
}

const MAX_PARAM_VFS_ENTRIES: usize = 256;

fn build_memory_vfs_from_params(
    rc_path: &str,
    rc_text: &str,
    params: &Value,
    max_total_bytes: usize,
) -> Result<MemoryVfs, EngineError> {
    let cwd = rc_path.rsplit_once('/').map_or(
        "/",
        |(parent, _)| if parent.is_empty() { "/" } else { parent },
    );
    let mut vfs = MemoryVfs::new(cwd);
    let mut total_bytes = rc_text.len();
    vfs.insert_file(rc_path, rc_text);

    if let Some(env_val) = params.get("env")
        && !env_val.is_null()
    {
        let obj = env_val.as_object().ok_or_else(|| {
            EngineError::InvalidParams("`env` must be an object mapping strings to strings".into())
        })?;
        if obj.len() > MAX_PARAM_VFS_ENTRIES {
            return Err(EngineError::InvalidParams(format!(
                "`env` exceeds max {MAX_PARAM_VFS_ENTRIES} entries"
            )));
        }
        for (k, v) in obj {
            let val_str = v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams(format!("`env.{k}` must be a string")))?;
            total_bytes = total_bytes
                .saturating_add(k.len())
                .saturating_add(val_str.len());
            if total_bytes > max_total_bytes {
                return Err(EngineError::Script(
                    ferroschem_script::ScriptError::InputTooLarge {
                        size: total_bytes,
                        max: max_total_bytes,
                    },
                ));
            }
            vfs.env.insert(k.clone(), val_str.to_owned());
        }
    }

    if let Some(files_val) = params.get("files")
        && !files_val.is_null()
    {
        let obj = files_val.as_object().ok_or_else(|| {
            EngineError::InvalidParams(
                "`files` must be an object mapping virtual paths to text".into(),
            )
        })?;
        if obj.len() > MAX_PARAM_VFS_ENTRIES {
            return Err(EngineError::InvalidParams(format!(
                "`files` exceeds max {MAX_PARAM_VFS_ENTRIES} entries"
            )));
        }
        for (p, v) in obj {
            let content = v.as_str().ok_or_else(|| {
                EngineError::InvalidParams(format!("`files.{p}` must be a string"))
            })?;
            total_bytes = total_bytes
                .saturating_add(p.len())
                .saturating_add(content.len());
            if total_bytes > max_total_bytes {
                return Err(EngineError::Script(
                    ferroschem_script::ScriptError::InputTooLarge {
                        size: total_bytes,
                        max: max_total_bytes,
                    },
                ));
            }
            vfs.insert_file(p.clone(), content.to_owned());
        }
    }

    Ok(vfs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_xschemrc_overlays_ferroschem_toml_and_migrates() -> Result<(), EngineError> {
        let mut s = Session::new();
        let rc = r#"
set XSCHEM_LIBRARY_PATH /pdk/sky130A/libs.tech/xschem
set SKYWATER_MODELS /pdk/sky130A/libs.tech/ngspice
set bus_replacement_char {<>}
"#;
        let res = s.execute(
            "project.config.load_xschemrc",
            &json!({
                "path": "/pdk/sky130A/libs.tech/xschem/xschemrc",
                "text": rc
            }),
        )?;
        assert_eq!(
            res["config"]["pdk"]["vars"]["SKYWATER_MODELS"],
            "/pdk/sky130A/libs.tech/ngspice"
        );
        assert_eq!(res["config"]["netlist"]["bus_replacement_char"], "<>");

        // Overlay ferroschem.toml on top; TOML wins for overridden fields.
        let toml_res = s.execute(
            "project.config.load_toml",
            &json!({
                "source": "/proj/ferroschem.toml",
                "text": "[project]\nname = \"bandgap\"\n[pdk.vars]\nSKYWATER_MODELS = \"/override/models\"\n"
            }),
        )?;
        assert_eq!(toml_res["config"]["project"]["name"], "bandgap");
        assert_eq!(
            toml_res["config"]["pdk"]["vars"]["SKYWATER_MODELS"],
            "/override/models"
        );
        assert_eq!(toml_res["config"]["netlist"]["bus_replacement_char"], "<>");
        assert_eq!(
            toml_res["loaded_sources"],
            json!([
                "/pdk/sky130A/libs.tech/xschem/xschemrc",
                "/proj/ferroschem.toml"
            ])
        );

        let migrated = s.execute(
            "project.migrate_xschemrc",
            &json!({ "path": "/pdk/sky130A/libs.tech/xschem/xschemrc", "text": rc }),
        )?;
        let toml_out = migrated["toml"].as_str().unwrap_or("");
        assert!(toml_out.contains("SKYWATER_MODELS"));
        assert!(toml_out.contains("bus_replacement_char"));
        Ok(())
    }

    #[test]
    fn netlist_and_render_evaluate_tcleval_and_honor_strict_mode() -> Result<(), EngineError> {
        let mut s = Session::new();
        s.execute(
            "project.config.load_xschemrc",
            &json!({
                "path": "/pdk/sky130A/libs.tech/xschem/xschemrc",
                "text": "set SKYWATER_MODELS /pdk/sky130A/libs.tech/ngspice\nset IGNORE 1\n"
            }),
        )?;

        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/res.sym",
                "text": "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist tcleval(R=[to_eng [ev \\{ @val * 2 \\}]])\" template=\"name=R1 val=500\"}\nT {tcleval(@name=[to_eng [ev \\{@val * 2\\}]])} 0 0 0 0 0.2 0.2 {}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
            }),
        )?;
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/code.sym",
                "text": "v {xschem version=3.4.8}\nK {type=netlist_commands format=\"tcleval(@value)\" template=\"name=TT\"}\n"
            }),
        )?;

        let sch = "v {xschem version=3.4.8}\n\
            N 0 -30 40 -30 {lab=IN}\n\
            N 0 30 40 30 {lab=0}\n\
            C {devices/res.sym} 0 0 0 0 {name=R1 val=500}\n\
            C {devices/res.sym} 100 0 0 0 {name=Rskip spice_ignore=\"tcleval([if \\{$IGNORE == 1\\} \\{return \\{true\\}\\} else \\{return \\{false\\}\\}])\"}\n\
            C {devices/code.sym} 200 0 0 0 {name=LIB value=\".lib $::SKYWATER_MODELS/sky130.lib.spice tt\"}\n";
        s.execute("doc.load", &json!({ "name": "top.sch", "text": sch }))?;

        let spice = s.execute("netlist.spice", &json!({}))?;
        let spice_text = spice["spice"].as_str().unwrap_or("");
        assert!(spice_text.contains("R1 IN 0 R=1k"), "spice:\n{spice_text}");
        assert!(
            spice_text.contains(".lib /pdk/sky130A/libs.tech/ngspice/sky130.lib.spice tt"),
            "spice:\n{spice_text}"
        );
        assert!(!spice_text.contains("Rskip"), "spice:\n{spice_text}");

        let svg = s.execute("view.render", &json!({ "format": "svg" }))?;
        let svg_text = svg["svg"].as_str().unwrap_or("");
        assert!(svg_text.contains("R1=1k"), "svg:\n{svg_text}");

        // Broken `tcleval(` emits diagnostic in default mode and fails in strict mode.
        s.execute(
            "sch.instance.place",
            &json!({
                "symbol": "devices/code.sym",
                "pos": [300, 0],
                "props": { "name": "BAD", "value": "tcleval([unknown_proc_xyz])" }
            }),
        )?;
        let non_strict = s.execute("netlist.spice", &json!({}))?;
        let diags = non_strict["diagnostics"].as_array().map_or(0, Vec::len);
        assert!(diags >= 1);

        let strict_err = s.execute("netlist.spice", &json!({ "strict_scripts": true }));
        assert!(matches!(strict_err, Err(EngineError::Netlist(_))));
        Ok(())
    }
}
