// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading and writing single settings: the rows of the workspace settings view and
//! `ferroschem config get/set`.
//!
//! A setting is named by its dotted key (`pdk.corner`, `tools.ngspice`,
//! `testbenches.bandgap.analysis`). Writing a TOML file keeps its comments and layout;
//! writing a YAML file rewrites it, since YAML has no editor that keeps comments.

use serde_json::Value;

use crate::config::project::ProjectConfig;
use crate::config::workspace::{
    LoadedWorkspace, WorkspaceError, WorkspaceFormat, parse_workspace_text,
};

/// Where a setting's value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SettingLayer {
    /// A parent workspace that lists this one as a member.
    Parent,
    /// The shared workspace file.
    Shared,
    /// The local file.
    Local,
}

impl SettingLayer {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Parent => "parent workspace",
            Self::Shared => "workspace file",
            Self::Local => "local file",
        }
    }
}

/// One setting with its value and the layer that set it.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingRow {
    pub key: String,
    pub value: Value,
    pub layer: SettingLayer,
}

/// Flatten `config` into dotted keys, leaving out empty values.
#[must_use]
pub fn flatten(config: &ProjectConfig) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    if let Ok(value) = serde_json::to_value(config) {
        walk("", &value, &mut out);
    }
    out
}

fn walk(prefix: &str, value: &Value, out: &mut Vec<(String, Value)>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                walk(&key, v, out);
            }
        }
        Value::Null => {}
        Value::Array(items) if items.is_empty() => {}
        Value::Bool(false) => {}
        other => out.push((prefix.to_owned(), other.clone())),
    }
}

impl LoadedWorkspace {
    /// Every setting in effect, each with the layer that set it last.
    #[must_use]
    pub fn settings(&self) -> Vec<SettingRow> {
        let mut layers: Vec<(SettingLayer, Vec<(String, Value)>)> = Vec::new();
        if let Some(parent) = &self.parent {
            layers.push((SettingLayer::Parent, flatten(&parent.merged)));
        }
        layers.push((SettingLayer::Shared, flatten(&self.shared)));
        layers.push((SettingLayer::Local, flatten(&self.local)));
        flatten(&self.merged)
            .into_iter()
            .map(|(key, value)| {
                let layer = layers
                    .iter()
                    .rev()
                    .find(|(_, rows)| rows.iter().any(|(k, _)| *k == key))
                    .map_or(SettingLayer::Shared, |(l, _)| *l);
                SettingRow { key, value, layer }
            })
            .collect()
    }

    /// The value in effect for `key`, which may name a whole section.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<Value> {
        let mut value = serde_json::to_value(&self.merged).ok()?;
        for part in key.split('.').filter(|p| !p.is_empty()) {
            value = value.get(part)?.clone();
        }
        (!value.is_null()).then_some(value)
    }

    /// The file a setting goes into, its format, and whether it exists yet. A new local file
    /// takes the shared file's format; a folder with no shared file gets `ferroschem.toml`.
    #[must_use]
    pub fn settings_file(&self, local: bool) -> (String, WorkspaceFormat, bool) {
        let chosen = if local {
            &self.files.local
        } else {
            &self.files.shared
        };
        if let Some((path, format)) = chosen {
            return (path.clone(), *format, true);
        }
        let format = self
            .files
            .shared
            .as_ref()
            .map_or(WorkspaceFormat::Toml, |(_, f)| *f);
        let name = if local {
            "ferroschem.local"
        } else {
            "ferroschem"
        };
        let root = self.root.trim_end_matches('/');
        (
            format!("{root}/{name}.{}", format.extension()),
            format,
            false,
        )
    }
}

/// Read a value written on the command line: a TOML value (`true`, `27`, `["a", "b"]`,
/// `"text"`), or plain text.
#[must_use]
pub fn parse_value(raw: &str) -> Value {
    let probe = format!("v = {raw}");
    toml::from_str::<toml::Table>(&probe)
        .ok()
        .and_then(|t| t.get("v").cloned())
        .and_then(|v| serde_json::to_value(v).ok())
        .unwrap_or_else(|| Value::String(raw.to_owned()))
}

/// Set (or with `None`, remove) `key` in a workspace file's `text`, and return the new text
/// after checking it still reads as a workspace file.
pub fn set_in_text(
    text: &str,
    format: WorkspaceFormat,
    file: &str,
    key: &str,
    value: Option<&Value>,
) -> Result<String, WorkspaceError> {
    let parts: Vec<&str> = key.split('.').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err(WorkspaceError::new(file, "empty setting name"));
    }
    let out = match format {
        WorkspaceFormat::Toml => {
            set_toml(text, &parts, value).map_err(|m| WorkspaceError::new(file, m))?
        }
        WorkspaceFormat::Yaml => {
            set_yaml(text, &parts, value).map_err(|m| WorkspaceError::new(file, m))?
        }
    };
    parse_workspace_text(&out, format, file)?;
    Ok(out)
}

fn set_toml(text: &str, parts: &[&str], value: Option<&Value>) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    let (last, path) = parts.split_last().ok_or("empty setting name")?;
    let mut table = doc.as_table_mut();
    for part in path {
        let entry = table
            .entry(part)
            .or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()));
        if entry.is_inline_table() {
            let inline = entry.as_inline_table().cloned().unwrap_or_default();
            *entry = toml_edit::Item::Table(inline.into_table());
        }
        table = entry
            .as_table_mut()
            .ok_or_else(|| format!("`{part}` is a value, not a section"))?;
    }
    match value {
        None => {
            table.remove(last);
        }
        Some(v) => {
            let item = json_to_toml_item(v)?;
            table.insert(last, item);
        }
    }
    Ok(doc.to_string())
}

fn json_to_toml_item(value: &Value) -> Result<toml_edit::Item, String> {
    let as_toml: toml::Value = serde_json::from_value(value.clone()).map_err(|e| format!("{e}"))?;
    let parsed: toml_edit::Value = as_toml
        .to_string()
        .parse()
        .map_err(|e| format!("this value cannot be written in TOML: {e}"))?;
    Ok(toml_edit::Item::Value(parsed))
}

fn set_yaml(text: &str, parts: &[&str], value: Option<&Value>) -> Result<String, String> {
    let mut root: serde_yaml_ng::Value = if text.trim().is_empty() {
        serde_yaml_ng::Value::Mapping(serde_yaml_ng::Mapping::new())
    } else {
        serde_yaml_ng::from_str(text).map_err(|e| format!("{e}"))?
    };
    let (last, path) = parts.split_last().ok_or("empty setting name")?;
    let mut node = &mut root;
    for part in path {
        let map = node
            .as_mapping_mut()
            .ok_or_else(|| format!("`{part}` is inside a value, not a section"))?;
        node = map
            .entry(serde_yaml_ng::Value::String((*part).to_owned()))
            .or_insert_with(|| serde_yaml_ng::Value::Mapping(serde_yaml_ng::Mapping::new()));
    }
    let map = node
        .as_mapping_mut()
        .ok_or_else(|| format!("`{last}` is inside a value, not a section"))?;
    let k = serde_yaml_ng::Value::String((*last).to_owned());
    match value {
        None => {
            map.remove(&k);
        }
        Some(v) => {
            let y = serde_yaml_ng::to_value(v).map_err(|e| format!("{e}"))?;
            map.insert(k, y);
        }
    }
    serde_yaml_ng::to_string(&root).map_err(|e| format!("{e}"))
}
