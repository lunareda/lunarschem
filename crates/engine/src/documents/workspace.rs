// SPDX-License-Identifier: GPL-3.0-or-later
//! The open workspace (`workspace.*`) and the tool paths in effect (`tools.*`).
//!
//! A workspace is a folder with `lunarschem.toml` or `lunarschem.yaml`, and an optional
//! local file beside it. Opening one layers its merged settings over the project config and,
//! once the host trusts it, puts its tool paths into the shared tool lookup. Tool paths and
//! scripts in a workspace someone else wrote could run programs, so they wait for trust;
//! everything else (PDK, libraries, simulation defaults) applies at once.

use lunarschem_script::{Issue, LoadedWorkspace, MemoryVfs, Severity, load_workspace};
use lunarschem_toolpaths::{Layer, Tool};
use serde_json::{Value, json};

use crate::registry::CommandMeta;
use crate::{EngineError, Session};

/// The workspace a [`Session`] has open.
#[derive(Debug, Clone)]
pub struct WorkspaceState {
    pub(crate) loaded: LoadedWorkspace,
    /// The host trusts this workspace's tool paths (see the module docs).
    pub(crate) tools_trusted: bool,
}

const MAX_WORKSPACE_PARAM_FILES: usize = 64;

pub(crate) fn catalog() -> Vec<CommandMeta> {
    let meta = |id, label, params_schema| CommandMeta {
        id,
        label,
        category: "workspace",
        mutates_document: false,
        params_schema,
    };
    let empty = json!({ "type": "object", "properties": {} });
    vec![
        meta("workspace.info", "Workspace Information", empty.clone()),
        meta(
            "workspace.load",
            "Load Workspace from Files",
            json!({
                "type": "object",
                "required": ["root", "files"],
                "properties": {
                    "root": { "type": "string", "description": "The workspace folder" },
                    "files": {
                        "type": "object",
                        "description": "File path to text, for the workspace files and any parent's",
                        "additionalProperties": { "type": "string" }
                    },
                    "trust_tools": { "type": "boolean" }
                }
            }),
        ),
        meta("workspace.close", "Close Workspace", empty.clone()),
        meta(
            "workspace.trust_tools",
            "Trust Workspace Tool Paths",
            json!({
                "type": "object",
                "required": ["trusted"],
                "properties": { "trusted": { "type": "boolean" } }
            }),
        ),
        meta("workspace.settings", "Workspace Settings", empty.clone()),
        meta("workspace.check", "Check Workspace", empty),
        meta(
            "tools.status",
            "Tool Paths in Use",
            json!({
                "type": "object",
                "properties": {
                    "versions": { "type": "boolean", "description": "Ask each found program for its version" }
                }
            }),
        ),
    ]
}

/// The value of a variable in a tool path. The paths are shown, so it does not give a likely secret.
fn env_lookup(name: &str) -> Option<String> {
    if lunarschem_script::is_private_env(name) {
        return None;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::var(name).ok()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = name;
        None
    }
}

fn issue_json(issue: &Issue) -> Value {
    json!({
        "severity": match issue.severity { Severity::Error => "error", Severity::Warning => "warning" },
        "file": issue.file,
        "line": issue.line,
        "message": issue.message,
        "hint": issue.hint,
    })
}

impl Session {
    pub(crate) fn execute_workspace(
        &mut self,
        id: &str,
        params: &Value,
    ) -> Result<Value, EngineError> {
        match id {
            "workspace.info" => Ok(self.workspace_info()),
            "workspace.load" => self.cmd_workspace_load(params),
            "workspace.close" => {
                self.close_workspace();
                Ok(self.workspace_info())
            }
            "workspace.trust_tools" => {
                let trusted = params
                    .get("trusted")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| {
                        EngineError::InvalidParams("missing boolean `trusted`".into())
                    })?;
                self.trust_workspace_tools(trusted);
                Ok(self.workspace_info())
            }
            "workspace.settings" => Ok(self.workspace_settings()),
            "workspace.check" => Ok(self.workspace_check()),
            "tools.status" => {
                let versions = params
                    .get("versions")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                Ok(tools_status(versions))
            }
            other => Err(EngineError::UnknownCommand(other.to_owned())),
        }
    }

    pub(crate) fn workspace_enabled(&self, id: &str) -> bool {
        match id {
            "workspace.info" | "workspace.load" | "tools.status" => true,
            "workspace.close"
            | "workspace.trust_tools"
            | "workspace.settings"
            | "workspace.check" => self.workspace.is_some(),
            _ => false,
        }
    }

    /// The open workspace, if any.
    #[must_use]
    pub fn workspace(&self) -> Option<&LoadedWorkspace> {
        self.workspace.as_ref().map(|w| &w.loaded)
    }

    /// The open workspace's folder, then each parent workspace's folder out to the outermost
    /// one. Empty when no workspace is open. Model includes are looked for in all of them.
    #[must_use]
    pub fn workspace_folders(&self) -> Vec<String> {
        let mut folders = Vec::new();
        let mut next = self.workspace();
        while let Some(ws) = next {
            let root = ws.root.replace('\\', "/");
            if !root.is_empty() && !folders.contains(&root) {
                folders.push(root);
            }
            next = ws.parent.as_deref();
        }
        folders
    }

    /// Open `loaded`: replace the project config with its merged settings and keep it as the
    /// session's workspace. Its tool paths wait for [`Session::trust_workspace_tools`].
    pub fn install_workspace(&mut self, loaded: LoadedWorkspace) {
        let mut sources: Vec<String> = Vec::new();
        let mut parent = loaded.parent.as_deref();
        while let Some(p) = parent {
            sources.extend(p.files.shared.iter().map(|(path, _)| path.clone()));
            parent = p.parent.as_deref();
        }
        sources.reverse();
        sources.extend(loaded.files.shared.iter().map(|(p, _)| p.clone()));
        sources.extend(loaded.files.local.iter().map(|(p, _)| p.clone()));
        let label = sources.pop();
        for s in &sources {
            if !self.script_runtime.loaded_sources.contains(s) {
                self.script_runtime.loaded_sources.push(s.clone());
            }
        }
        let before = self.pdk_environment().vars;
        self.script_runtime
            .apply_config(loaded.merged.clone(), label.as_deref());
        self.script_runtime.config.strip_privileged_flags();
        self.use_pdk_of_config(&before);
        self.workspace = Some(WorkspaceState {
            loaded,
            tools_trusted: false,
        });
        self.apply_workspace_tools();
        self.bump_revision();
    }

    /// Close the workspace: drop its settings and its tool paths.
    pub fn close_workspace(&mut self) {
        if self.workspace.take().is_some() {
            self.script_runtime.reset();
            self.apply_workspace_tools();
            self.bump_revision();
        }
    }

    /// Trust (or stop trusting) the open workspace's tool paths, and update the lookup.
    pub fn trust_workspace_tools(&mut self, trusted: bool) {
        if let Some(state) = &mut self.workspace {
            state.tools_trusted = trusted;
        }
        self.apply_workspace_tools();
    }

    /// Put this session's workspace tool paths into the shared lookup, or take them out.
    /// Hosts with several sessions call this when a session becomes the active one.
    pub fn apply_workspace_tools(&self) {
        match &self.workspace {
            Some(state) if state.tools_trusted => {
                let (shared, _) = state.loaded.tool_layer(false, &env_lookup);
                let (local, _) = state.loaded.tool_layer(true, &env_lookup);
                lunarschem_toolpaths::set_layer(Layer::Workspace, shared);
                lunarschem_toolpaths::set_layer(Layer::Local, local);
            }
            _ => {
                lunarschem_toolpaths::clear_layer(Layer::Workspace);
                lunarschem_toolpaths::clear_layer(Layer::Local);
            }
        }
    }

    fn cmd_workspace_load(&mut self, params: &Value) -> Result<Value, EngineError> {
        let root = params
            .get("root")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string `root`".into()))?;
        let files = params
            .get("files")
            .and_then(Value::as_object)
            .ok_or_else(|| EngineError::InvalidParams("missing object `files`".into()))?;
        if files.len() > MAX_WORKSPACE_PARAM_FILES {
            return Err(EngineError::InvalidParams(format!(
                "at most {MAX_WORKSPACE_PARAM_FILES} files"
            )));
        }
        let mut vfs = MemoryVfs::new(root);
        for (path, text) in files {
            let text = text.as_str().ok_or_else(|| {
                EngineError::InvalidParams(format!("`files.{path}` must be text"))
            })?;
            vfs.insert_file(path.clone(), text);
        }
        let loaded = load_workspace(root, &vfs)?;
        self.script_runtime.reset();
        self.install_workspace(loaded);
        let trust = params
            .get("trust_tools")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.trust_workspace_tools(trust);
        Ok(self.workspace_info())
    }

    /// The open workspace as JSON: its folder, files, problems, and whether its tool paths
    /// are trusted.
    #[must_use]
    pub fn workspace_info(&self) -> Value {
        let Some(state) = &self.workspace else {
            return json!({ "open": false });
        };
        let ws = &state.loaded;
        let fingerprint = ws.tools_fingerprint();
        let (_, mut tool_issues) = ws.tool_layer(false, &env_lookup);
        tool_issues.extend(ws.tool_layer(true, &env_lookup).1);
        let issues: Vec<Value> = ws
            .issues
            .iter()
            .chain(&tool_issues)
            .map(issue_json)
            .collect();
        json!({
            "open": true,
            "root": ws.root,
            "name": ws.name(),
            "shared_file": ws.files.shared.as_ref().map(|(p, _)| p),
            "local_file": ws.files.local.as_ref().map(|(p, _)| p),
            "format": ws.files.shared.as_ref().map(|(_, f)| f.extension()),
            "parent_root": ws.parent.as_ref().map(|p| &p.root),
            "members": ws.member_dirs(),
            "corners": ws.merged.corners.keys().collect::<Vec<_>>(),
            "testbenches": ws.merged.testbenches.keys().collect::<Vec<_>>(),
            "pdk": { "name": ws.merged.pdk.name, "corner": ws.merged.pdk.corner },
            "fingerprint": fingerprint,
            "tools_trusted": state.tools_trusted,
            "needs_trust": !fingerprint.is_empty() && !state.tools_trusted,
            "issues": issues,
        })
    }

    fn workspace_settings(&self) -> Value {
        let Some(state) = &self.workspace else {
            return json!({ "settings": [] });
        };
        let rows: Vec<Value> = state
            .loaded
            .settings()
            .into_iter()
            .map(|row| json!({ "key": row.key, "value": row.value, "layer": row.layer.label() }))
            .collect();
        json!({ "settings": rows })
    }

    /// The workspace's problems, plus tool paths it sets that do not exist.
    #[must_use]
    pub fn workspace_check(&self) -> Value {
        let Some(state) = &self.workspace else {
            return json!({ "ok": true, "errors": 0, "warnings": 0, "issues": [] });
        };
        let ws = &state.loaded;
        let mut issues: Vec<Issue> = ws.issues.clone();
        for local in [false, true] {
            let (tools, tool_issues) = ws.tool_layer(local, &env_lookup);
            issues.extend(tool_issues);
            let file = if local {
                &ws.files.local
            } else {
                &ws.files.shared
            };
            let file = file.as_ref().map(|(p, _)| p.clone()).unwrap_or_default();
            for (tool, path) in tools {
                if let Some(message) = missing_tool(tool, &path) {
                    issues.push(Issue {
                        severity: Severity::Error,
                        file: file.clone(),
                        line: None,
                        message,
                        hint: Some(format!(
                            "fix the path, or remove `{}` to use the one found automatically",
                            tool.key()
                        )),
                    });
                }
            }
        }
        let errors = issues
            .iter()
            .filter(|i| i.severity == Severity::Error)
            .count();
        let warnings = issues.len() - errors;
        json!({
            "ok": errors == 0,
            "errors": errors,
            "warnings": warnings,
            "issues": issues.iter().map(issue_json).collect::<Vec<_>>(),
        })
    }
}

/// Why `path` set for `tool` cannot be used, or `None` when it can (or cannot be checked).
fn missing_tool(tool: Tool, path: &str) -> Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let p = std::path::Path::new(path);
        let bare = tool.program_name().is_some() && !path.contains(['/', '\\']);
        if bare {
            let found =
                lunarschem_toolpaths::find_program(path, &lunarschem_toolpaths::extra_dirs())
                    .is_some();
            return (!found).then(|| format!("tools.{}: `{path}` is not on PATH", tool.key()));
        }
        let ok = match tool.kind() {
            lunarschem_toolpaths::ToolKind::Program => {
                // A folder stands for the program inside, as when it is run.
                p.is_file()
                    || lunarschem_toolpaths::find_program_in_dir(p, tool.program_names()).is_some()
            }
            lunarschem_toolpaths::ToolKind::Folder => p.is_dir(),
        };
        (!ok).then(|| format!("tools.{}: `{path}` does not exist", tool.key()))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (tool, path);
        None
    }
}

/// Every tool's path in use, where it came from, and whether it was found.
#[must_use]
pub fn tools_status(versions: bool) -> Value {
    let rows: Vec<Value> = Tool::ALL
        .iter()
        .map(|&tool| {
            let st = lunarschem_toolpaths::status(tool, versions);
            json!({
                "tool": tool.key(),
                "label": tool.label(),
                "kind": match tool.kind() {
                    lunarschem_toolpaths::ToolKind::Program => "program",
                    lunarschem_toolpaths::ToolKind::Folder => "folder",
                },
                "env_var": tool.env_var(),
                "path": st.path().to_string_lossy(),
                "source": st.source().map(lunarschem_toolpaths::Source::label),
                "found": st.found,
                "version": st.version,
            })
        })
        .collect();
    json!({
        "tools": rows,
        "runs_programs": cfg!(not(target_arch = "wasm32")),
    })
}
