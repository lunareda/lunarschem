// SPDX-License-Identifier: GPL-3.0-or-later
//! A LunarSchem workspace: a folder with a shared settings file (`lunarschem.toml` or
//! `lunarschem.yaml`, committed with the design) and an optional local file beside it
//! (`lunarschem.local.toml` / `.yaml`, kept out of version control for this machine's own
//! paths).
//!
//! Both formats read into the same [`ProjectConfig`]. A folder with both a TOML and a YAML
//! file of the same kind is an error rather than a silent choice. A member folder listed in
//! its parent's `[workspace] members` takes the parent's settings first, then its own.
//!
//! Everything here goes through [`ScriptVfs`], so the web app can read a workspace from the
//! folder a person opened in the browser.

use std::collections::BTreeMap;
use std::fmt;

use lunarschem_toolpaths::Tool;

use crate::config::project::ProjectConfig;
use crate::config::sections::WORKSPACE_SCHEMA;
use crate::config::validate::{Issue, Severity, line_of};
use crate::host::ScriptVfs;

/// The largest workspace file read.
pub const MAX_WORKSPACE_FILE_BYTES: usize = 1024 * 1024;
/// How many parent folders are searched for a workspace that lists this one as a member.
const MAX_MEMBER_PARENT_DEPTH: usize = 4;

/// The shared file names, in the order they are reported.
/// The last is the name from when the project was called FerroSchem: it is read, never made.
pub const SHARED_FILE_NAMES: [&str; 4] = [
    "lunarschem.toml",
    "lunarschem.yaml",
    "lunarschem.yml",
    OLD_FILE_NAME,
];
/// The settings file of a workspace made by FerroSchem.
pub const OLD_FILE_NAME: &str = "ferroschem.toml";
/// The local file names.
pub const LOCAL_FILE_NAMES: [&str; 4] = [
    "lunarschem.local.toml",
    "lunarschem.local.yaml",
    "lunarschem.local.yml",
    "ferroschem.local.toml",
];
/// The lock file `lunarschem-cli lock` writes.
pub const LOCK_FILE_NAME: &str = "lunarschem.lock";

/// The two formats a workspace file can be written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WorkspaceFormat {
    #[default]
    Toml,
    Yaml,
}

impl WorkspaceFormat {
    /// The format a file name's extension says.
    #[must_use]
    pub fn from_path(path: &str) -> Option<Self> {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".toml") {
            Some(Self::Toml)
        } else if lower.ends_with(".yaml") || lower.ends_with(".yml") {
            Some(Self::Yaml)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Toml => "toml",
            Self::Yaml => "yaml",
        }
    }

    /// The format named by `name` (`toml`, `yaml` or `yml`).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "toml" => Some(Self::Toml),
            "yaml" | "yml" => Some(Self::Yaml),
            _ => None,
        }
    }
}

/// A problem that stops a workspace from loading, with where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceError {
    pub file: String,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub message: String,
    /// What to do about it, when that is clear.
    pub hint: Option<String>,
}

impl fmt::Display for WorkspaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.file)?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
            if let Some(col) = self.column {
                write!(f, ":{col}")?;
            }
        }
        write!(f, ": {}", self.message)?;
        if let Some(hint) = &self.hint {
            write!(f, " ({hint})")?;
        }
        Ok(())
    }
}

impl std::error::Error for WorkspaceError {}

impl WorkspaceError {
    pub(crate) fn new(file: &str, message: impl Into<String>) -> Self {
        Self {
            file: file.to_owned(),
            line: None,
            column: None,
            message: message.into(),
            hint: None,
        }
    }
}

/// The workspace files found in one folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceFiles {
    pub root: String,
    pub shared: Option<(String, WorkspaceFormat)>,
    pub local: Option<(String, WorkspaceFormat)>,
}

/// Find the workspace files directly in `dir`. Both a TOML and a YAML file of one kind is an
/// error naming both.
pub fn find_workspace_files(
    dir: &str,
    vfs: &dyn ScriptVfs,
) -> Result<WorkspaceFiles, WorkspaceError> {
    let root = trim_dir(dir);
    let pick = |names: &[&str]| -> Result<Option<(String, WorkspaceFormat)>, WorkspaceError> {
        let found: Vec<String> = names
            .iter()
            .map(|n| join(&root, n))
            .filter(|p| vfs.is_file(p))
            .collect();
        let has_toml = found.iter().any(|p| p.ends_with(".toml"));
        let has_yaml = found
            .iter()
            .any(|p| p.ends_with(".yaml") || p.ends_with(".yml"));
        if (has_toml && has_yaml) || found.len() > 1 {
            let mut err = WorkspaceError::new(
                &root,
                format!("more than one workspace file: {}", found.join(", ")),
            );
            err.hint = Some("keep one format, TOML or YAML, and delete the other".to_owned());
            return Err(err);
        }
        Ok(found
            .into_iter()
            .next()
            .and_then(|p| WorkspaceFormat::from_path(&p).map(|f| (p, f))))
    };
    Ok(WorkspaceFiles {
        shared: pick(&SHARED_FILE_NAMES)?,
        local: pick(&LOCAL_FILE_NAMES)?,
        root,
    })
}

/// Parse workspace text of either format, reporting the line and column of a mistake, then
/// migrate it to the current schema. `file` names it in errors.
pub fn parse_workspace_text(
    text: &str,
    format: WorkspaceFormat,
    file: &str,
) -> Result<ProjectConfig, WorkspaceError> {
    if text.len() > MAX_WORKSPACE_FILE_BYTES {
        return Err(WorkspaceError::new(
            file,
            format!(
                "file is larger than {} KiB",
                MAX_WORKSPACE_FILE_BYTES / 1024
            ),
        ));
    }
    if let Some(issue) = crate::config::validate::find_secret_key(text, format, file) {
        return Err(WorkspaceError {
            file: file.to_owned(),
            line: issue.line,
            column: None,
            message: issue.message,
            hint: issue.hint,
        });
    }
    let mut config = match format {
        WorkspaceFormat::Toml => toml::from_str::<ProjectConfig>(text).map_err(|e| {
            let (line, column) = e
                .span()
                .map_or((None, None), |span| line_col(text, span.start));
            WorkspaceError {
                file: file.to_owned(),
                line,
                column,
                message: e.message().trim().to_owned(),
                hint: None,
            }
        })?,
        WorkspaceFormat::Yaml => {
            if text.trim().is_empty() {
                ProjectConfig::default()
            } else {
                serde_yaml_ng::from_str::<ProjectConfig>(text).map_err(|e| {
                    let loc = e.location();
                    WorkspaceError {
                        file: file.to_owned(),
                        line: loc.as_ref().map(serde_yaml_ng::Location::line),
                        column: loc.as_ref().map(serde_yaml_ng::Location::column),
                        message: strip_yaml_location(&e.to_string()),
                        hint: None,
                    }
                })?
            }
        }
    };
    migrate(&mut config, text, file)?;
    Ok(config)
}

/// Bring an older file up to [`WORKSPACE_SCHEMA`]. Schema 0 (no `[workspace]` section) is a
/// project file from before workspaces and needs no change. A newer schema is refused.
fn migrate(config: &mut ProjectConfig, text: &str, file: &str) -> Result<(), WorkspaceError> {
    match config.workspace.schema {
        Some(found) if found > WORKSPACE_SCHEMA => Err(WorkspaceError {
            file: file.to_owned(),
            line: line_of(text, "schema"),
            column: None,
            message: format!(
                "this file uses workspace schema {found}, newer than this LunarSchem reads ({WORKSPACE_SCHEMA})"
            ),
            hint: Some("update LunarSchem to open it".to_owned()),
        }),
        _ => Ok(()),
    }
}

/// Serialize `config` in `format`, leaving out settings that are not set, so the file
/// holds only what someone chose.
pub fn to_text(config: &ProjectConfig, format: WorkspaceFormat) -> Result<String, String> {
    let mut value = serde_json::to_value(config).map_err(|e| e.to_string())?;
    prune(&mut value);
    // Sections in the order of the struct, `[workspace]` first, one at a time, since the
    // value's own map would sort them by name.
    let mut parts = Vec::new();
    for section in SECTION_ORDER {
        let Some(body) = value.get(*section) else {
            continue;
        };
        let one = serde_json::json!({ *section: body });
        let text = match format {
            WorkspaceFormat::Toml => {
                let table: toml::Table = serde_json::from_value(one).map_err(|e| e.to_string())?;
                toml::to_string_pretty(&table).map_err(|e| e.to_string())?
            }
            WorkspaceFormat::Yaml => serde_yaml_ng::to_string(&one).map_err(|e| e.to_string())?,
        };
        parts.push(text.trim_end().to_owned());
    }
    let separator = match format {
        WorkspaceFormat::Toml => "\n\n",
        WorkspaceFormat::Yaml => "\n",
    };
    Ok(format!("{}\n", parts.join(separator)))
}

/// The order sections are written in.
const SECTION_ORDER: &[&str] = &[
    "workspace",
    "project",
    "pdk",
    "libraries",
    "netlist",
    "sim",
    "scripts",
    "digital",
    "tools",
    "corners",
    "testbenches",
    "ai",
    "session",
];

/// Drop nulls, `false`, and empty lists and tables, from the leaves up.
fn prune(value: &mut serde_json::Value) {
    use serde_json::Value;
    match value {
        Value::Object(map) => {
            for v in map.values_mut() {
                prune(v);
            }
            map.retain(|_, v| match v {
                Value::Null | Value::Bool(false) => false,
                Value::Array(a) => !a.is_empty(),
                Value::Object(o) => !o.is_empty(),
                _ => true,
            });
        }
        Value::Array(items) => {
            for v in items.iter_mut() {
                prune(v);
            }
            items.retain(|v| !v.is_null());
        }
        _ => {}
    }
}

/// A loaded workspace: each file's own settings, and the merged view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadedWorkspace {
    /// The workspace folder.
    pub root: String,
    pub files: WorkspaceFiles,
    /// A parent workspace that lists this folder as a member, loaded first.
    pub parent: Option<Box<LoadedWorkspace>>,
    pub shared: ProjectConfig,
    pub local: ProjectConfig,
    /// Parent, then shared, then local.
    pub merged: ProjectConfig,
    /// Problems that do not stop loading, from [`crate::config::validate`].
    pub issues: Vec<Issue>,
}

/// Load the workspace in `dir`: its shared and local files, and a parent workspace that
/// lists it as a member. A folder with no workspace file loads as an empty workspace.
pub fn load_workspace(dir: &str, vfs: &dyn ScriptVfs) -> Result<LoadedWorkspace, WorkspaceError> {
    load_inner(dir, vfs, true)
}

fn load_inner(
    dir: &str,
    vfs: &dyn ScriptVfs,
    look_for_parent: bool,
) -> Result<LoadedWorkspace, WorkspaceError> {
    let files = find_workspace_files(dir, vfs)?;
    let read = |entry: &Option<(String, WorkspaceFormat)>| -> Result<(ProjectConfig, String), WorkspaceError> {
        match entry {
            Some((path, format)) => {
                let text = vfs
                    .read_to_string(path, MAX_WORKSPACE_FILE_BYTES)
                    .map_err(|e| WorkspaceError::new(path, format!("cannot read: {e}")))?;
                Ok((parse_workspace_text(&text, *format, path)?, text))
            }
            None => Ok((ProjectConfig::default(), String::new())),
        }
    };
    let (shared, shared_text) = read(&files.shared)?;
    let (local, local_text) = read(&files.local)?;

    let parent = if look_for_parent {
        find_parent_workspace(&files.root, vfs)?.map(Box::new)
    } else {
        None
    };
    let mut merged = parent
        .as_ref()
        .map(|p| p.merged.clone())
        .unwrap_or_default();
    // A member does not inherit the parent's member list or open files.
    merged.workspace.members.clear();
    merged.session = Default::default();
    merged.merge_overlay(shared.clone());
    merged.merge_overlay(local.clone());

    let mut issues = Vec::new();
    if let Some((path, _)) = &files.shared {
        issues.extend(crate::config::validate::validate(
            &shared,
            &shared_text,
            path,
        ));
    }
    if let Some((path, _)) = &files.local {
        issues.extend(crate::config::validate::validate(&local, &local_text, path));
        if !local.workspace.members.is_empty() {
            issues.push(Issue {
                severity: Severity::Warning,
                file: path.clone(),
                line: line_of(&local_text, "members"),
                message: "members in the local file are ignored".to_owned(),
                hint: Some("list members in the shared file".to_owned()),
            });
        }
    }
    issues.extend(crate::config::validate::validate_merged(&merged, &files));
    Ok(LoadedWorkspace {
        root: files.root.clone(),
        files,
        parent,
        shared,
        local,
        merged,
        issues,
    })
}

fn find_parent_workspace(
    root: &str,
    vfs: &dyn ScriptVfs,
) -> Result<Option<LoadedWorkspace>, WorkspaceError> {
    let mut child = root.to_owned();
    for _ in 0..MAX_MEMBER_PARENT_DEPTH {
        let Some(parent) = parent_of(&child) else {
            return Ok(None);
        };
        let files = find_workspace_files(&parent, vfs)?;
        if let Some((path, format)) = &files.shared {
            let text = vfs
                .read_to_string(path, MAX_WORKSPACE_FILE_BYTES)
                .map_err(|e| WorkspaceError::new(path, format!("cannot read: {e}")))?;
            let cfg = parse_workspace_text(&text, *format, path)?;
            let rel = root
                .strip_prefix(&parent)
                .unwrap_or(root)
                .trim_start_matches('/');
            let listed = cfg
                .workspace
                .members
                .iter()
                .any(|m| trim_dir(m).trim_start_matches("./") == rel);
            return if listed {
                load_inner(&parent, vfs, true).map(Some)
            } else {
                Ok(None)
            };
        }
        child = parent;
    }
    Ok(None)
}

impl LoadedWorkspace {
    /// The workspace's name: `[project] name`, else the folder's name.
    #[must_use]
    pub fn name(&self) -> String {
        self.merged.project.name.clone().unwrap_or_else(|| {
            self.root
                .rsplit('/')
                .find(|s| !s.is_empty())
                .unwrap_or("workspace")
                .to_owned()
        })
    }

    /// Whether any workspace file was found.
    #[must_use]
    pub const fn exists(&self) -> bool {
        self.files.shared.is_some() || self.files.local.is_some()
    }

    /// The tool paths one file sets (shared or local, including a parent workspace's shared
    /// settings for `local == false`), with `~`, `$VAR` and relative paths expanded against
    /// the workspace folder. Entries that do not expand are left out and reported.
    pub fn tool_layer(
        &self,
        local: bool,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> (BTreeMap<Tool, String>, Vec<Issue>) {
        let mut out = BTreeMap::new();
        let mut issues = Vec::new();
        if !local && let Some(parent) = &self.parent {
            let (parent_tools, parent_issues) = parent.tool_layer(false, env);
            out.extend(parent_tools);
            issues.extend(parent_issues);
        }
        let (config, file) = if local {
            (&self.local, self.files.local.as_ref())
        } else {
            (&self.shared, self.files.shared.as_ref())
        };
        let file = file.map(|(p, _)| p.clone()).unwrap_or_default();
        let mut entries: Vec<(Tool, &String)> = config
            .tools
            .iter()
            .filter_map(|(k, v)| Tool::from_key(k).map(|t| (t, v)))
            .collect();
        if let Some(root) = &config.pdk.root {
            entries.push((Tool::PdkRoot, root));
        }
        for (tool, raw) in entries {
            if raw.trim().is_empty() {
                continue;
            }
            // A bare program name stays a name, so it is looked up on PATH.
            let bare = tool.program_name().is_some() && !raw.contains(['/', '\\', '~', '$']);
            if bare {
                out.insert(tool, raw.trim().to_owned());
                continue;
            }
            match lunarschem_toolpaths::expand_path(
                raw,
                Some(std::path::Path::new(&self.root)),
                env,
            ) {
                Ok(path) => {
                    out.insert(tool, path.to_string_lossy().into_owned());
                }
                Err(message) => issues.push(Issue {
                    severity: Severity::Error,
                    file: file.clone(),
                    line: None,
                    message: format!("tools.{}: {message}", tool.key()),
                    hint: None,
                }),
            }
        }
        (out, issues)
    }

    /// A short fingerprint of every tool path the workspace sets, so an app can ask again
    /// before trusting the workspace when they change.
    #[must_use]
    pub fn tools_fingerprint(&self) -> String {
        let mut text = String::new();
        let mut add = |cfg: &ProjectConfig, label: &str| {
            for (k, v) in &cfg.tools {
                text.push_str(&format!("{label}:{k}={v}\n"));
            }
            if let Some(root) = &cfg.pdk.root {
                text.push_str(&format!("{label}:pdk_root={root}\n"));
            }
            for s in &cfg.scripts.startup {
                text.push_str(&format!("{label}:startup={s}\n"));
            }
        };
        if let Some(parent) = &self.parent {
            add(&parent.shared, "parent");
        }
        add(&self.shared, "shared");
        add(&self.local, "local");
        if text.is_empty() {
            return String::new();
        }
        lunarschem_core::sha256_hex(text.as_bytes())
            .get(..16)
            .unwrap_or_default()
            .to_owned()
    }

    /// The member folders, as paths under the workspace.
    #[must_use]
    pub fn member_dirs(&self) -> Vec<String> {
        self.shared
            .workspace
            .members
            .iter()
            .map(|m| join(&self.root, trim_dir(m).trim_start_matches("./")))
            .collect()
    }
}

/// Walk up from `start_dir` to the nearest folder holding a workspace file (stopping at a
/// version control root or the home folder, like project discovery), and return it.
#[must_use]
pub fn find_workspace_root(
    start_dir: &str,
    vfs: &dyn ScriptVfs,
    max_depth: usize,
) -> Option<String> {
    let found = crate::config::discover::discover_project_files(start_dir, vfs, max_depth);
    [found.lunarschem_toml, found.workspace_yaml, found.local]
        .into_iter()
        .flatten()
        .next()
        .and_then(|p| parent_of(&p))
}

/// The line and column (from 1) of byte `offset` in `text`.
#[must_use]
pub fn line_col(text: &str, offset: usize) -> (Option<usize>, Option<usize>) {
    let before = text.get(..offset.min(text.len())).unwrap_or_default();
    let line = before.matches('\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .map_or(1, |l| l.chars().count() + 1);
    (Some(line), Some(column))
}

fn strip_yaml_location(message: &str) -> String {
    message
        .split(" at line ")
        .next()
        .unwrap_or(message)
        .trim()
        .to_owned()
}

pub(crate) fn trim_dir(dir: &str) -> String {
    let norm = dir.trim().replace('\\', "/");
    if norm == "/" {
        norm
    } else {
        norm.trim_end_matches('/').to_owned()
    }
}

pub(crate) fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() || dir == "." {
        name.to_owned()
    } else if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

pub(crate) fn parent_of(path: &str) -> Option<String> {
    let path = trim_dir(path);
    let (parent, _) = path.rsplit_once('/')?;
    if parent.is_empty() {
        Some("/".to_owned())
    } else {
        Some(parent.to_owned())
    }
}
