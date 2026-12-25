// SPDX-License-Identifier: GPL-3.0-or-later
//! Following the `.include` and `.lib <file>` lines of a model being imported, and
//! finding the file that defines a model or subcircuit the model uses but does not
//! define.
//!
//! Where a file is looked for, in order:
//! 1. the archive the model came in (the path as written, then a unique file name);
//! 2. files the user added by hand (`add_files`, by file name);
//! 3. on desktop, the model's own folder (`base_dir`) and the open project's
//!    folders (`search_dirs`).
//!
//! A path that leads anywhere else on the computer is read only once the user has
//! allowed that real path (`allow_paths`), checked after links are followed. Every
//! file passes the model safety check before its text is copied in.

use ferroschem_sim::extmodel::{
    Found, IncludeLimits, IncludeResolver, IncludeState, IncludeStatus, clean_path, defined_names,
    end_line, included_file_problem, inline_includes, inspect_model_text,
};
use serde_json::Value;

use super::{ModelFile, Origin};
use crate::EngineError;
use ferroschem_sim::extmodel::MAX_MODEL_FILE_BYTES;

/// Most files a user can add by hand in one call.
const MAX_ADDED_FILES: usize = 32;
/// How many rounds of "this file uses a model defined elsewhere" are followed.
const MAX_FILL_ROUNDS: usize = 3;

/// A file found by name, with its text.
#[derive(Debug, Clone)]
struct Named {
    name: String,
    text: String,
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn parent(path: &str) -> String {
    let clean = clean_path(path);
    clean
        .rsplit_once('/')
        .map(|(dir, _)| dir.to_owned())
        .unwrap_or_default()
}

fn strings(params: &Value, key: &str) -> Result<Vec<String>, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str().map(str::to_owned).ok_or_else(|| {
                    EngineError::InvalidParams(format!("`{key}` must be a list of paths"))
                })
            })
            .collect(),
        Some(_) => Err(EngineError::InvalidParams(format!(
            "`{key}` must be a list of paths"
        ))),
    }
}

fn added_files(params: &Value) -> Result<Vec<Named>, EngineError> {
    let bad = || EngineError::InvalidParams("`add_files` must be a list of {name, text}".into());
    let items = match params.get("add_files") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(items)) => items,
        Some(_) => return Err(bad()),
    };
    if items.len() > MAX_ADDED_FILES {
        return Err(EngineError::InvalidParams(format!(
            "at most {MAX_ADDED_FILES} added files"
        )));
    }
    items
        .iter()
        .map(|item| {
            let name = item.get("name").and_then(Value::as_str).ok_or_else(bad)?;
            let text = item.get("text").and_then(Value::as_str).ok_or_else(bad)?;
            if text.len() > MAX_MODEL_FILE_BYTES {
                return Err(EngineError::InvalidParams(format!(
                    "`{name}` is larger than {MAX_MODEL_FILE_BYTES} bytes"
                )));
            }
            Ok(Named {
                name: file_name(name).to_owned(),
                text: text.to_owned(),
            })
        })
        .collect()
}

/// Finds included files for one import.
struct Resolver {
    members: Vec<Named>,
    added: Vec<Named>,
    /// Folders whose files are read without asking (desktop).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    roots: Vec<String>,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    allowed: Vec<String>,
    /// Files read from disk, to keep with the import.
    pulled: Vec<Named>,
}

impl Resolver {
    fn member(&self, full: &str, name: &str) -> Option<Found> {
        let exact = self.members.iter().find(|m| clean_path(&m.name) == full);
        let by_name = || {
            let mut hits = self
                .members
                .iter()
                .filter(|m| file_name(&m.name).eq_ignore_ascii_case(name));
            match (hits.next(), hits.next()) {
                (Some(one), None) => Some(one),
                _ => None,
            }
        };
        exact.or_else(by_name).map(|m| Found::File {
            key: format!("zip:{}", m.name),
            shown: m.name.clone(),
            dir: format!("zip:{}", parent(&m.name)),
            text: m.text.clone(),
        })
    }

    fn added(&self, name: &str) -> Option<Found> {
        self.added
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
            .map(|a| Found::File {
                key: format!("added:{}", a.name),
                shown: a.name.clone(),
                dir: "added:".to_owned(),
                text: a.text.clone(),
            })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_disk(&mut self, dir: &str, path: &str, name: &str) -> Option<Found> {
        use std::path::{Path, PathBuf};
        let absolute = Path::new(path).is_absolute()
            || path.starts_with('/')
            || path.as_bytes().get(1) == Some(&b':');
        let mut candidates: Vec<PathBuf> = Vec::new();
        if absolute {
            candidates.push(PathBuf::from(path));
        } else {
            match dir.strip_prefix("fs:") {
                Some(d) => candidates.push(Path::new(d).join(path)),
                None => {
                    if let Some(base) = self.roots.first() {
                        candidates.push(Path::new(base).join(path));
                    }
                }
            }
            for root in &self.roots {
                candidates.push(Path::new(root).join(path));
                candidates.push(Path::new(root).join(name));
            }
        }
        for candidate in candidates {
            let Ok(real) = ferroschem_files::real_path(&candidate) else {
                continue;
            };
            if !real.is_file() {
                continue;
            }
            let shown = real.display().to_string();
            let inside =
                self.roots.iter().any(|root| {
                    ferroschem_files::real_path(root).is_ok_and(|r| real.starts_with(r))
                }) || self
                    .allowed
                    .iter()
                    .any(|a| ferroschem_files::real_path(a).is_ok_and(|a| a == real));
            if !inside {
                return Some(Found::NeedsApproval { real_path: shown });
            }
            let text = match super::read_capped(&shown, MAX_MODEL_FILE_BYTES)
                .and_then(|bytes| super::text_from_bytes(&shown, bytes))
            {
                Ok(text) => text,
                Err(e) => return Some(Found::Refused(e.to_string())),
            };
            self.pulled.push(Named {
                name: file_name(&shown).to_owned(),
                text: text.clone(),
            });
            let dir = real
                .parent()
                .map(|p| format!("fs:{}", p.display()))
                .unwrap_or_default();
            return Some(Found::File {
                key: shown.clone(),
                shown,
                dir,
                text,
            });
        }
        None
    }

    /// Model files under the allowed folders (desktop), for names no file defines.
    #[cfg(not(target_arch = "wasm32"))]
    fn disk_candidates(&self) -> Vec<String> {
        const MAX_FILES: usize = 200;
        const MAX_DEPTH: usize = 3;
        let mut out = Vec::new();
        let mut stack: Vec<(std::path::PathBuf, usize)> = self
            .roots
            .iter()
            .map(|r| (std::path::PathBuf::from(r), 0))
            .collect();
        let mut seen = std::collections::BTreeSet::new();
        while let Some((dir, depth)) = stack.pop() {
            let Ok(real) = ferroschem_files::real_path(&dir) else {
                continue;
            };
            if !seen.insert(real.clone()) {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&real) else {
                continue;
            };
            for entry in entries.flatten() {
                if out.len() >= MAX_FILES {
                    return out;
                }
                let path = entry.path();
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    if depth + 1 < MAX_DEPTH {
                        stack.push((path, depth + 1));
                    }
                    continue;
                }
                let ext = path
                    .extension()
                    .map(|e| e.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                let small = entry
                    .metadata()
                    .is_ok_and(|m| m.len() <= MAX_MODEL_FILE_BYTES as u64);
                if kind.is_file()
                    && small
                    && ferroschem_sim::extmodel::MODEL_EXTENSIONS.contains(&ext.as_str())
                {
                    out.push(path.display().to_string());
                }
            }
        }
        out
    }
}

impl IncludeResolver for Resolver {
    fn resolve(&mut self, dir: &str, path: &str) -> Found {
        let clean = clean_path(path);
        let name = file_name(&clean).to_owned();
        if let Some(vdir) = dir.strip_prefix("zip:") {
            let full = if vdir.is_empty() {
                clean.clone()
            } else {
                clean_path(&format!("{vdir}/{clean}"))
            };
            if let Some(found) = self.member(&full, &name) {
                return found;
            }
        } else if let Some(found) = self.member(&clean, &name) {
            return found;
        }
        if let Some(found) = self.added(&name) {
            return found;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(found) = self.on_disk(dir, path, &name) {
            return found;
        }
        Found::Missing
    }
}

/// Follow the includes of every model file, then look for the files that define
/// models or subcircuits they use but nothing defines.
pub(super) fn follow_includes(
    files: Vec<ModelFile>,
    origin: &Origin,
    params: &Value,
) -> Result<Vec<ModelFile>, EngineError> {
    let mut roots: Vec<String> = origin.base_dir.iter().cloned().collect();
    roots.extend(strings(params, "search_dirs")?);
    let mut resolver = Resolver {
        members: if origin.from_zip {
            files
                .iter()
                .map(|f| Named {
                    name: f.name.clone(),
                    text: f.text.clone(),
                })
                .collect()
        } else {
            Vec::new()
        },
        added: added_files(params)?,
        roots,
        allowed: strings(params, "allow_paths")?,
        pulled: Vec::new(),
    };
    let mut out = Vec::with_capacity(files.len());
    for file in files {
        let dir = if origin.from_zip {
            format!("zip:{}", parent(&file.name))
        } else {
            origin
                .base_dir
                .as_ref()
                .map(|b| format!("fs:{b}"))
                .unwrap_or_default()
        };
        resolver.pulled.clear();
        let (text, mut includes) = inline_includes(
            &file.text,
            &file.name,
            &dir,
            &mut resolver,
            IncludeLimits::default(),
        );
        let mut text = text;
        fill_definitions(&file, &mut text, &mut includes, &mut resolver);
        let pulled = std::mem::take(&mut resolver.pulled);
        out.push(ModelFile {
            name: file.name,
            text,
            includes,
            pulled: pulled.into_iter().map(|n| (n.name, n.text)).collect(),
        });
    }
    Ok(out)
}

/// Names the file's entries use that nothing in it defines, in lower case.
fn undefined_names(name: &str, text: &str) -> Vec<String> {
    let Ok(summary) = inspect_model_text(name, text) else {
        return Vec::new();
    };
    let mut names: Vec<String> = summary
        .entries
        .iter()
        .flat_map(|e| e.missing.iter().map(|m| m.to_ascii_lowercase()))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Append the files that define names `text` uses but does not define, looking in
/// the archive, the added files and (desktop) the allowed folders.
fn fill_definitions(
    file: &ModelFile,
    text: &mut String,
    includes: &mut Vec<IncludeStatus>,
    resolver: &mut Resolver,
) {
    let mut used: Vec<String> = vec![file.name.clone()];
    let mut added_bytes = 0usize;
    for _ in 0..MAX_FILL_ROUNDS {
        let wanted = undefined_names(&file.name, text);
        if wanted.is_empty() {
            return;
        }
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        // disk files are added on native only
        let mut candidates: Vec<Named> = resolver
            .members
            .iter()
            .chain(resolver.added.iter())
            .filter(|c| !used.contains(&c.name) && c.text != file.text)
            .cloned()
            .collect();
        #[cfg(not(target_arch = "wasm32"))]
        for path in resolver.disk_candidates() {
            if used.contains(&path) {
                continue;
            }
            if let Ok(t) = super::read_capped(&path, MAX_MODEL_FILE_BYTES)
                .and_then(|b| super::text_from_bytes(&path, b))
                && t != file.text
            {
                candidates.push(Named {
                    name: path,
                    text: t,
                });
            }
        }
        let mut progress = false;
        for candidate in candidates {
            let defines = defined_names(&candidate.text);
            let hits: Vec<&String> = wanted.iter().filter(|w| defines.contains(*w)).collect();
            if hits.is_empty() {
                continue;
            }
            used.push(candidate.name.clone());
            let mut status = IncludeStatus {
                line: 0,
                in_file: file.name.clone(),
                path: candidate.name.clone(),
                state: IncludeState::Included,
                found_at: Some(candidate.name.clone()),
                message: Some(format!(
                    "defines {}",
                    hits.iter()
                        .map(|h| h.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            };
            added_bytes = added_bytes.saturating_add(candidate.text.len());
            if let Some(why) = included_file_problem(&candidate.text, &candidate.name) {
                status.state = IncludeState::Refused;
                status.message = Some(why);
            } else if added_bytes > MAX_MODEL_FILE_BYTES {
                status.state = IncludeState::Refused;
                status.message = Some("too many or too large included files".to_owned());
            } else {
                let dir = if resolver.members.iter().any(|m| m.name == candidate.name) {
                    format!("zip:{}", parent(&candidate.name))
                } else if candidate.name.contains(['/', '\\']) {
                    format!("fs:{}", parent(&candidate.name))
                } else {
                    "added:".to_owned()
                };
                let (mut inner, more) = inline_includes(
                    &candidate.text,
                    &candidate.name,
                    &dir,
                    resolver,
                    IncludeLimits::default(),
                );
                if candidate.name.contains(['/', '\\'])
                    && !resolver.members.iter().any(|m| m.name == candidate.name)
                {
                    resolver.pulled.push(Named {
                        name: file_name(&candidate.name).to_owned(),
                        text: candidate.text.clone(),
                    });
                }
                end_line(&mut inner);
                end_line(text);
                text.push_str(&format!(
                    "* begin included file {0}\n{inner}* end included file {0}\n",
                    candidate.name
                ));
                includes.extend(more);
                progress = true;
            }
            includes.push(status);
        }
        if !progress {
            return;
        }
    }
}

/// Why an import must wait: an include that was not found, not allowed or refused.
pub(super) fn open_include(file: &ModelFile) -> Option<String> {
    let open = file
        .includes
        .iter()
        .find(|s| s.state != IncludeState::Included)?;
    let place = if open.line == 0 {
        format!("`{}`", open.in_file)
    } else {
        format!("`{}` line {}", open.in_file, open.line)
    };
    Some(match open.state {
        IncludeState::Missing => format!(
            "{place} includes `{}`, which was not found; add that file",
            open.path
        ),
        IncludeState::NeedsApproval => format!(
            "{place} includes `{}`, which is outside the model's folder; allow reading it first",
            open.found_at.as_deref().unwrap_or(&open.path)
        ),
        _ => format!(
            "{place}: {}",
            open.message
                .as_deref()
                .unwrap_or("the included file was refused")
        ),
    })
}
