// SPDX-License-Identifier: GPL-3.0-or-later
//! Project configuration, `xschemrc` / `lunarschem.toml` loading, and
//! [`ScriptHost`] bridge (`project.config.*`, `project.migrate_xschemrc`).

use std::collections::BTreeMap;
use std::path::Path;

use lunarschem_script::{ConfinedVfs, MemoryVfs, ScriptError, ScriptHost};
#[cfg(not(target_arch = "wasm32"))]
use lunarschem_script::{
    DEFAULT_DISCOVERY_MAX_DEPTH, NativeVfs, PdkVfs, ProjectConfig, ScriptVfs,
    discover_project_files,
};
use lunarwave::WaveformDataset;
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

/// The files of the computer. A browser has none.
#[cfg(not(target_arch = "wasm32"))]
type HostVfs = NativeVfs;
#[cfg(target_arch = "wasm32")]
type HostVfs = MemoryVfs;

impl Session {
    /// The files and variables that the Tcl in the open sheets may read: those of the project, its
    /// libraries and the PDK.
    pub(crate) fn sheet_vfs(&self) -> ConfinedVfs<HostVfs> {
        let runtime = &self.script_runtime;
        let config = &runtime.config;
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let sources = runtime.loaded_sources.iter().map(Path::new);
        let mut folders: Vec<String> = sources.filter_map(Path::parent).map(text).collect();
        folders.extend(runtime.include_dirs.iter().map(|dir| text(dir)));
        folders.extend(config.libraries.search_paths.iter().cloned());
        folders.extend(config.pdk.root.iter().cloned());
        let of_pdk = ["PDK_ROOT", "PDKPATH", "XSCHEM_SHAREDIR"];
        folders.extend(
            of_pdk
                .iter()
                .filter_map(|name| config.pdk.vars.get(*name))
                .cloned(),
        );
        folders.extend(self.workspace.iter().map(|open| open.loaded.root.clone()));
        folders.retain(|folder| !folder.trim().is_empty());
        #[allow(clippy::default_constructed_unit_structs)]
        ConfinedVfs::for_sheets(HostVfs::default(), folders)
    }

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
                lunarschem_script::ScriptError::InputTooLarge {
                    size: text.len(),
                    max: max_bytes,
                },
            ));
        }
        let source =
            match params.get("source") {
                None | Some(Value::Null) => Some("inline:lunarschem.toml"),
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
        let before = self.pdk_environment().vars;
        self.script_runtime.apply_toml(text, source)?;
        self.script_runtime.config.strip_privileged_flags();
        self.use_pdk_of_config(&before);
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
                lunarschem_script::ScriptError::InputTooLarge {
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
        let before = self.pdk_environment().vars;
        let hier_path = self.hier_path();
        let mut host = SessionScriptHost::new(hier_path, self.sim_dataset.as_deref());
        self.script_runtime.load_xschemrc(path, &vfs, &mut host)?;
        self.script_runtime.config.strip_privileged_flags();
        self.use_pdk_of_config(&before);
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
                lunarschem_script::ScriptError::InputTooLarge {
                    size: text.len(),
                    max: max_bytes,
                },
            ));
        }
        let vfs = build_memory_vfs_from_params(path, text, params, max_bytes)?;
        let toml_text = lunarschem_script::tcl::migrate_xschemrc_to_toml(path, &vfs)?;
        let cfg = lunarschem_script::ProjectConfig::from_toml(&toml_text)?;
        Ok(json!({
            "toml": toml_text,
            "config": cfg,
        }))
    }

    /// Load explicit `xschemrc` and/or `lunarschem.toml` files from disk (`NativeVfs`),
    /// layering `lunarschem.toml` over `xschemrc` if both are supplied.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_project_files_from_disk(
        &mut self,
        rc_path: Option<&Path>,
        toml_path: Option<&Path>,
    ) -> Result<(), EngineError> {
        let overlay = match toml_path {
            Some(file) => {
                let text = NativeVfs.read_to_string(
                    &file.to_string_lossy(),
                    self.script_runtime.limits.max_script_bytes,
                )?;
                Some(ProjectConfig::from_toml(&text)?)
            }
            None => None,
        };
        let pdk = overlay.as_ref().and_then(|cfg| cfg.pdk.name.clone());
        self.load_files_from_disk(rc_path, pdk)?;
        if let (Some(file), Some(overlay)) = (toml_path, overlay) {
            let before = self.pdk_environment().vars;
            self.script_runtime
                .apply_config(overlay, Some(&file.to_string_lossy()));
            self.script_runtime.config.strip_privileged_flags();
            self.use_pdk_of_config(&before);
            self.bump_revision();
        }
        Ok(())
    }

    /// Load the `xschemrc` at `rc_path`, for a project whose own settings name `pdk`.
    #[cfg(not(target_arch = "wasm32"))]
    fn load_files_from_disk(
        &mut self,
        rc_path: Option<&Path>,
        pdk: Option<String>,
    ) -> Result<(), EngineError> {
        let before = self.pdk_environment().vars;
        let vfs = PdkVfs {
            inner: NativeVfs,
            pdk,
        };
        if let Some(rc) = rc_path {
            let rc_str = rc.to_string_lossy();
            let hier_path = self.hier_path();
            let mut host = SessionScriptHost::new(hier_path, self.sim_dataset.as_deref());
            self.script_runtime
                .load_xschemrc(rc_str.as_ref(), &vfs, &mut host)?;
        }
        self.script_runtime.config.strip_privileged_flags();
        self.use_pdk_of_config(&before);
        if rc_path.is_some() {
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
        let resolved_start = lunarschem_files::real_path(start_dir).unwrap_or_else(|_| {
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
                .then_some(discovered.xschemrc.clone())
                .flatten()
                .map(Into::into)
        });
        if toml_override.is_none() {
            // A found workspace (TOML or YAML, with its local file and any parent that
            // lists it as a member) loads as a whole, over the `xschemrc` beside it.
            let workspace_file = discovered
                .lunarschem_toml
                .as_ref()
                .or(discovered.workspace_yaml.as_ref())
                .or(discovered.local.as_ref());
            if let Some(file) = workspace_file
                && let Some(root) = Path::new(file).parent()
            {
                let loaded = lunarschem_script::load_workspace(&root.to_string_lossy(), &vfs)?;
                self.load_files_from_disk(rc_buf.as_deref(), loaded.merged.pdk.name.clone())?;
                self.install_workspace(loaded);
                return Ok(());
            }
        }
        let toml_buf = toml_override.map(Path::to_path_buf);
        self.load_project_files_from_disk(rc_buf.as_deref(), toml_buf.as_deref())
    }

    /// Open the workspace in `dir` (File > Open Workspace, `--workspace <dir>`): reset the
    /// project config, load the `xschemrc` there if any, then the workspace files. The
    /// folder need not have a workspace file yet. Tool paths wait for
    /// [`Session::trust_workspace_tools`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_workspace(&mut self, dir: &Path) -> Result<Value, EngineError> {
        let vfs = NativeVfs;
        let dir = lunarschem_files::real_path(dir).map_err(|e| {
            EngineError::InvalidParams(format!("cannot open the folder {}: {e}", dir.display()))
        })?;
        if !dir.is_dir() {
            return Err(EngineError::InvalidParams(format!(
                "{} is not a folder",
                dir.display()
            )));
        }
        let loaded = lunarschem_script::load_workspace(&dir.to_string_lossy(), &vfs)?;
        self.workspace = None;
        self.script_runtime.reset();
        let rc = dir.join("xschemrc");
        self.load_files_from_disk(
            rc.is_file().then_some(rc.as_path()),
            loaded.merged.pdk.name.clone(),
        )?;
        self.install_workspace(loaded);
        Ok(self.workspace_info())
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
                    lunarschem_script::ScriptError::InputTooLarge {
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
                    lunarschem_script::ScriptError::InputTooLarge {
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
mod tests;
