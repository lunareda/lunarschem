// SPDX-License-Identifier: GPL-3.0-or-later
//! Checks on a workspace file that do not need the disk: unknown tool keys, secrets that
//! must not be written there, corners and testbenches that name each other, and members.
//! Each problem carries the file, the line where it can be found, and a fix where one is
//! clear, so the app and `lunarschem-cli check` can show it as it is.

use serde::{Deserialize, Serialize};

use lunarschem_toolpaths::Tool;

use crate::config::project::ProjectConfig;
use crate::config::workspace::{WorkspaceFiles, WorkspaceFormat};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Warning,
    Error,
}

/// One problem found in a workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub severity: Severity,
    pub file: String,
    pub line: Option<usize>,
    pub message: String,
    pub hint: Option<String>,
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let word = match self.severity {
            Severity::Warning => "warning",
            Severity::Error => "error",
        };
        write!(f, "{word}: {}", self.file)?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
        }
        write!(f, ": {}", self.message)?;
        if let Some(hint) = &self.hint {
            write!(f, "\n  fix: {hint}")?;
        }
        Ok(())
    }
}

/// Key names that hold secrets. They belong in the system keychain, never in a file that may
/// be committed and shared.
const SECRET_WORDS: [&str; 7] = [
    "api_key",
    "apikey",
    "secret",
    "password",
    "token",
    "bearer",
    "private_key",
];

fn is_secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase().replace('-', "_");
    SECRET_WORDS.iter().any(|w| k.contains(w))
}

/// The first key anywhere in `text` that looks like it holds a secret.
#[must_use]
pub fn find_secret_key(text: &str, format: WorkspaceFormat, file: &str) -> Option<Issue> {
    let value: Option<serde_json::Value> = match format {
        WorkspaceFormat::Toml => toml::from_str::<toml::Value>(text)
            .ok()
            .and_then(|v| serde_json::to_value(v).ok()),
        WorkspaceFormat::Yaml => serde_yaml_ng::from_str::<serde_json::Value>(text).ok(),
    };
    let key = first_secret(&value?, 0)?;
    Some(Issue {
        severity: Severity::Error,
        file: file.to_owned(),
        line: line_of(text, &key),
        message: format!("`{key}` looks like a secret, and workspace files never hold keys"),
        hint: Some(
            "remove it and enter the key in Preferences > AI, which keeps it in the system keychain"
                .to_owned(),
        ),
    })
}

fn first_secret(value: &serde_json::Value, depth: usize) -> Option<String> {
    if depth > 32 {
        return None;
    }
    match value {
        serde_json::Value::Object(map) => map.iter().find_map(|(k, v)| {
            if is_secret_key(k) {
                Some(k.clone())
            } else {
                first_secret(v, depth + 1)
            }
        }),
        serde_json::Value::Array(items) => items.iter().find_map(|v| first_secret(v, depth + 1)),
        _ => None,
    }
}

/// The first line (from 1) where `needle` appears as a key, else anywhere.
#[must_use]
pub fn line_of(text: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    let as_key = text.lines().position(|l| {
        let t = l.trim_start().trim_start_matches("- ");
        t.strip_prefix(needle)
            .or_else(|| t.strip_prefix(&format!("\"{needle}\"")))
            .is_some_and(|rest| {
                let rest = rest.trim_start();
                rest.starts_with('=') || rest.starts_with(':')
            })
            || t.starts_with(&format!("[{needle}]"))
            || t.ends_with(&format!(".{needle}]"))
    });
    as_key
        .or_else(|| text.lines().position(|l| l.contains(needle)))
        .map(|i| i + 1)
}

/// The settings in `text` that LunarSchem does not know, by their dotted names: it reads past them, so
/// a typing mistake would look like a setting that does nothing.
#[must_use]
pub fn unknown_settings(text: &str, format: WorkspaceFormat) -> Vec<String> {
    let raw: Option<serde_json::Value> = match format {
        WorkspaceFormat::Toml => toml::from_str::<toml::Value>(text)
            .ok()
            .and_then(|v| serde_json::to_value(v).ok()),
        WorkspaceFormat::Yaml => serde_yaml_ng::from_str(text).ok(),
    };
    let Some(raw) = raw else { return Vec::new() };
    // What was read, written out again: a setting that is not in it was not taken.
    let read = serde_json::from_value::<ProjectConfig>(raw.clone())
        .ok()
        .and_then(|config| serde_json::to_value(config).ok());
    let mut out = Vec::new();
    if let Some(read) = read {
        collect_unknown(&raw, &read, "", 0, &mut out);
    }
    out
}

fn collect_unknown(
    raw: &serde_json::Value,
    read: &serde_json::Value,
    at: &str,
    depth: usize,
    out: &mut Vec<String>,
) {
    let (Some(raw), Some(read)) = (raw.as_object(), read.as_object()) else {
        return;
    };
    for (key, value) in raw {
        let name = if at.is_empty() {
            key.clone()
        } else {
            format!("{at}.{key}")
        };
        // The app's own list of open files leaves out what is empty.
        if value.is_null() || name == "session" || depth > 32 {
            continue;
        }
        match read.get(key) {
            Some(known) => collect_unknown(value, known, &name, depth + 1, out),
            None => out.push(name),
        }
    }
}

/// Checks on one file's own settings.
#[must_use]
pub fn validate(config: &ProjectConfig, text: &str, file: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut push = |severity, needle: &str, message: String, hint: Option<String>| {
        issues.push(Issue {
            severity,
            file: file.to_owned(),
            line: line_of(text, needle),
            message,
            hint,
        });
    };
    let yaml = [".yaml", ".yml"].iter().any(|end| file.ends_with(end));
    let format = if yaml {
        WorkspaceFormat::Yaml
    } else {
        WorkspaceFormat::Toml
    };
    for name in unknown_settings(text, format) {
        let key = name.rsplit('.').next().unwrap_or(&name);
        push(
            Severity::Warning,
            key,
            format!("LunarSchem does not know the setting `{name}`, so it does nothing"),
            Some("check its spelling, or remove it".to_owned()),
        );
    }
    for key in config.tools.keys() {
        if Tool::from_key(key).is_none() {
            let known: Vec<&str> = Tool::ALL.iter().map(|t| t.key()).collect();
            let hint = closest(key, &known).map_or_else(
                || format!("known tools: {}", known.join(", ")),
                |c| format!("did you mean `{c}`?"),
            );
            push(
                Severity::Error,
                key,
                format!("unknown tool `{key}` in [tools]"),
                Some(hint),
            );
        }
    }
    for member in &config.workspace.members {
        let norm = member.replace('\\', "/");
        if norm.starts_with('/') || norm.split('/').any(|s| s == "..") || norm.contains(':') {
            push(
                Severity::Error,
                member,
                format!("member `{member}` must be a folder inside the workspace"),
                Some("write it relative to this file, without `..`".to_owned()),
            );
        }
    }
    for (name, tb) in &config.testbenches {
        if tb.file.trim().is_empty() {
            push(
                Severity::Error,
                name,
                format!("testbench `{name}` has no `file`"),
                Some("set `file` to the testbench schematic or netlist".to_owned()),
            );
        }
        if let Some(circuit) = &tb.circuit
            && !["schematic", "layout", "both"].contains(&circuit.as_str())
        {
            push(
                Severity::Error,
                circuit,
                format!("testbench `{name}` has the unknown `circuit` `{circuit}`"),
                Some("use `schematic`, `layout` or `both`".to_owned()),
            );
        }
        for (measure, limit) in &tb.limits {
            if limit.min.is_none() && limit.max.is_none() {
                push(
                    Severity::Warning,
                    measure,
                    format!("limit `{measure}` of testbench `{name}` has neither min nor max"),
                    None,
                );
            }
        }
    }
    issues
}

/// Checks that need the merged settings: names that refer to each other across files.
#[must_use]
pub fn validate_merged(config: &ProjectConfig, files: &WorkspaceFiles) -> Vec<Issue> {
    let file = files
        .shared
        .as_ref()
        .or(files.local.as_ref())
        .map(|(p, _)| p.clone())
        .unwrap_or_default();
    let mut issues = Vec::new();
    let corner_names: Vec<&str> = config.corners.keys().map(String::as_str).collect();
    if let Some(corner) = &config.pdk.corner
        && !config.corners.is_empty()
        && !config.corners.contains_key(corner)
    {
        issues.push(Issue {
            severity: Severity::Error,
            file: file.clone(),
            line: None,
            message: format!("default corner `{corner}` is not defined in [corners]"),
            hint: Some(format!("defined corners: {}", corner_names.join(", "))),
        });
    }
    for (name, tb) in &config.testbenches {
        for corner in &tb.corners {
            if !config.corners.contains_key(corner) {
                issues.push(Issue {
                    severity: Severity::Error,
                    file: file.clone(),
                    line: None,
                    message: format!(
                        "testbench `{name}` uses corner `{corner}`, which is not defined"
                    ),
                    hint: closest(corner, &corner_names).map(|c| format!("did you mean `{c}`?")),
                });
            }
        }
    }
    issues
}

/// The candidate within two edits of `word`, if one is.
fn closest<'a>(word: &str, candidates: &[&'a str]) -> Option<&'a str> {
    candidates
        .iter()
        .map(|c| (edit_distance(word, c), *c))
        .filter(|(d, _)| *d <= 2)
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev.get(j).copied().unwrap_or(0) + usize::from(ca != *cb);
            let del = prev.get(j + 1).copied().unwrap_or(0) + 1;
            let ins = cur.get(j).copied().unwrap_or(0) + 1;
            cur.push(sub.min(del).min(ins));
        }
        prev = cur;
    }
    prev.last().copied().unwrap_or(0)
}
