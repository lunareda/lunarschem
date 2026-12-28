// SPDX-License-Identifier: GPL-3.0-or-later
//! The layers of tool settings and the rule that picks one value from them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

use serde::{Deserialize, Serialize};

use crate::search::find_program;
use crate::tool::{Tool, ToolKind};

/// A layer a host can fill. Later variants win over earlier ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    /// The app's Preferences (desktop `prefs.json`).
    Preferences,
    /// The shared workspace file, committed with the design.
    Workspace,
    /// The local file beside it, kept out of version control.
    Local,
    /// A `--tool key=path` flag.
    CommandLine,
}

impl Layer {
    /// Highest first, the order they are looked at.
    pub const BY_PRIORITY: [Self; 4] = [
        Self::CommandLine,
        Self::Local,
        Self::Workspace,
        Self::Preferences,
    ];
}

/// Where the value in use came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Bundled inside the application package (lowest priority fallback).
    Bundled,
    /// Found on `PATH`, the login shell's `PATH` or a usual install folder.
    Auto,
    /// The tool's environment variable.
    Env,
    /// The tool's environment variable as the user's login shell sets it, for an app started
    /// from a file manager that did not inherit it.
    LoginShell,
    Preferences,
    Workspace,
    Local,
    CommandLine,
}

impl Source {
    /// Short words for the app and `doctor`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Bundled => "bundled with LunarSchem",
            Self::Auto => "found automatically",
            Self::Env => "environment variable",
            Self::LoginShell => "login shell environment",
            Self::Preferences => "Preferences",
            Self::Workspace => "workspace file",
            Self::Local => "local workspace file",
            Self::CommandLine => "command line",
        }
    }
}

impl From<Layer> for Source {
    fn from(layer: Layer) -> Self {
        match layer {
            Layer::Preferences => Self::Preferences,
            Layer::Workspace => Self::Workspace,
            Layer::Local => Self::Local,
            Layer::CommandLine => Self::CommandLine,
        }
    }
}

/// The value one tool resolved to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedTool {
    pub tool: Tool,
    pub path: PathBuf,
    pub source: Source,
}

/// All layers that hosts set, plus extra folders to search after `PATH`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolPaths {
    layers: BTreeMap<Layer, BTreeMap<Tool, String>>,
    extra_dirs: Vec<PathBuf>,
    bundled: BTreeMap<Tool, PathBuf>,
    /// Tool environment variables read from the login shell.
    login_env: BTreeMap<String, String>,
}

impl ToolPaths {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            layers: BTreeMap::new(),
            extra_dirs: Vec::new(),
            bundled: BTreeMap::new(),
            login_env: BTreeMap::new(),
        }
    }

    /// Replace one layer. Empty values are dropped, so a blank field means "not set".
    pub fn set_layer(&mut self, layer: Layer, values: BTreeMap<Tool, String>) {
        let values: BTreeMap<Tool, String> = values
            .into_iter()
            .map(|(k, v)| (k, v.trim().to_owned()))
            .filter(|(_, v)| !v.is_empty())
            .collect();
        if values.is_empty() {
            self.layers.remove(&layer);
        } else {
            self.layers.insert(layer, values);
        }
    }

    #[must_use]
    pub fn layer(&self, layer: Layer) -> BTreeMap<Tool, String> {
        self.layers.get(&layer).cloned().unwrap_or_default()
    }

    pub fn set_extra_dirs(&mut self, dirs: Vec<PathBuf>) {
        let mut out: Vec<PathBuf> = Vec::new();
        for dir in dirs {
            if !dir.as_os_str().is_empty() && !out.contains(&dir) {
                out.push(dir);
            }
        }
        self.extra_dirs = out;
    }

    #[must_use]
    pub fn extra_dirs(&self) -> &[PathBuf] {
        &self.extra_dirs
    }

    /// Replace the bundled fallback paths (used only when no higher layer or PATH entry matches).
    pub fn set_bundled(&mut self, values: BTreeMap<Tool, PathBuf>) {
        self.bundled = values
            .into_iter()
            .filter(|(_, p)| !p.as_os_str().is_empty())
            .collect();
    }

    /// Replace the tool environment variables read from the login shell; blank ones are dropped.
    pub fn set_login_env(&mut self, values: BTreeMap<String, String>) {
        self.login_env = values
            .into_iter()
            .filter(|(_, v)| !v.trim().is_empty())
            .collect();
    }

    #[must_use]
    pub fn bundled(&self) -> &BTreeMap<Tool, PathBuf> {
        &self.bundled
    }

    /// Pick the value for `tool`: the highest layer that names it, else its environment
    /// variable (`env`, then the login shell's), else what is found automatically (for a
    /// program the first match that `find` reports, for a folder see [`crate::folders`]), else
    /// the bundled copy.
    ///
    /// A bare program name in any layer (`ngspice-45`) is looked up with `find` too; if that
    /// fails the name is kept, so the run reports the program as missing by that name.
    pub fn resolve_with(
        &self,
        tool: Tool,
        env: &dyn Fn(&str) -> Option<String>,
        find: &dyn Fn(&str) -> Option<PathBuf>,
    ) -> Option<ResolvedTool> {
        let pick = |raw: &str, source: Source| -> ResolvedTool {
            let env_or_login = |name: &str| env(name).or_else(|| self.login_env.get(name).cloned());
            let path = if tool.kind() == ToolKind::Program && is_bare_name(raw) {
                find(raw).unwrap_or_else(|| PathBuf::from(raw))
            } else {
                crate::search::expand_path(raw, None, &env_or_login)
                    .map(|path| match tool.kind() {
                        ToolKind::Program => from_any_folder(path),
                        ToolKind::Folder => from_any_folder(Path::new(".").join(path)),
                    })
                    .unwrap_or_else(|_| PathBuf::from(raw))
            };
            let path = if tool.kind() == ToolKind::Program && path.is_dir() {
                crate::search::find_program_in_dir(&path, tool.program_names()).unwrap_or(path)
            } else {
                path
            };
            let path = match tool {
                Tool::Ngspice => crate::search::console_twin(path),
                _ => path,
            };
            ResolvedTool { tool, path, source }
        };
        for layer in Layer::BY_PRIORITY {
            if let Some(raw) = self.layers.get(&layer).and_then(|l| l.get(&tool)) {
                return Some(pick(raw, layer.into()));
            }
        }
        if let Some(raw) = env(tool.env_var()).filter(|v| !v.trim().is_empty()) {
            return Some(pick(raw.trim(), Source::Env));
        }
        if let Some(raw) = self.login_env.get(tool.env_var()) {
            return Some(pick(raw.trim(), Source::LoginShell));
        }
        let found = match tool.program_name() {
            Some(_) => tool.program_names().iter().find_map(|name| find(name)),
            None => {
                let ngspice = match tool {
                    Tool::NgspiceScripts | Tool::NgspiceLibs => {
                        self.resolve_with(Tool::Ngspice, env, find).map(|r| r.path)
                    }
                    _ => None,
                };
                let env_or_login =
                    |name: &str| env(name).or_else(|| self.login_env.get(name).cloned());
                crate::folders::auto_folder(tool, ngspice.as_deref(), &env_or_login)
            }
        };
        if let Some(path) = found {
            return Some(ResolvedTool {
                tool,
                path,
                source: Source::Auto,
            });
        }
        self.bundled.get(&tool).map(|path| ResolvedTool {
            tool,
            path: path.clone(),
            source: Source::Bundled,
        })
    }

    /// [`Self::resolve_with`] over the real environment and `PATH` plus [`Self::extra_dirs`].
    #[must_use]
    pub fn resolve(&self, tool: Tool) -> Option<ResolvedTool> {
        let env = |name: &str| std::env::var(name).ok();
        let find = |name: &str| find_program(name, &self.extra_dirs);
        self.resolve_with(tool, &env, &find)
    }
}

/// `path` as it is found from any folder, because a tool runs in the design's: one that is relative to
/// the current folder gets that in front. A name alone stays, to be looked up.
#[must_use]
pub fn from_any_folder(path: PathBuf) -> PathBuf {
    if path.has_root() || path.components().count() <= 1 {
        return path;
    }
    std::path::absolute(&path).unwrap_or(path)
}

fn is_bare_name(raw: &str) -> bool {
    !raw.starts_with('~')
        && !raw.contains('$')
        && Path::new(raw).components().count() <= 1
        && !raw.contains(['/', '\\'])
}

static PATHS: RwLock<ToolPaths> = RwLock::new(ToolPaths::new());

/// Replace one layer of the process-wide settings.
pub fn set_layer(layer: Layer, values: BTreeMap<Tool, String>) {
    PATHS
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .set_layer(layer, values);
}

/// Empty one layer of the process-wide settings.
pub fn clear_layer(layer: Layer) {
    set_layer(layer, BTreeMap::new());
}

/// One layer of the process-wide settings.
#[must_use]
pub fn layer(layer: Layer) -> BTreeMap<Tool, String> {
    PATHS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .layer(layer)
}

/// Folders searched after `PATH`, such as the login shell's `PATH`.
pub fn set_extra_dirs(dirs: Vec<PathBuf>) {
    PATHS
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .set_extra_dirs(dirs);
}

/// Tool environment variables read from the login shell (see [`crate::search`]).
pub fn set_login_env(values: BTreeMap<String, String>) {
    PATHS
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .set_login_env(values);
}

/// Replace the bundled fallback tool paths for the process-wide resolver.
pub fn set_bundled(values: BTreeMap<Tool, PathBuf>) {
    PATHS
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .set_bundled(values);
}

#[must_use]
pub fn extra_dirs() -> Vec<PathBuf> {
    PATHS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .extra_dirs()
        .to_vec()
}

/// A copy of the process-wide settings.
#[must_use]
pub fn snapshot() -> ToolPaths {
    PATHS.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The value in use for `tool` and where it came from; `None` when nothing names it and
/// it was not found.
#[must_use]
pub fn resolve(tool: Tool) -> Option<ResolvedTool> {
    snapshot().resolve(tool)
}

/// The program to start for `tool`: as resolved, else its usual name so the error names it.
/// A folder tool with nothing set gives an empty path.
#[must_use]
pub fn program(tool: Tool) -> PathBuf {
    resolve(tool).map_or_else(
        || PathBuf::from(tool.program_name().unwrap_or_default()),
        |r| r.path,
    )
}
