// SPDX-License-Identifier: GPL-3.0-or-later
//! `model.import`, `model.list` and `model.remove`: symbols for imported models,
//! with a record of where each came from.
//!
//! An import is previewed first (`apply` false, the default) so the user reviews
//! the symbols, renames and license before anything changes; applying registers
//! the symbols under `downloaded/<library>/` and keeps the record. `model.remove`
//! takes back one import or a whole library in one step.

use std::collections::{BTreeMap, BTreeSet};

use ferroschem_sim::extmodel::inspect::{EntryKind, ModelEntry};
use ferroschem_sim::extmodel::lines::{split_logical, words};
use ferroschem_sim::extmodel::{LicenseClass, PinRole, inspect_model_text, pdk_mix, symbol};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{ModelFile, model_files, prepare, str_param};
use crate::library::builtin_fsym_text;
use crate::{EngineError, Session, parse_bool_param};

/// Folder of the library tree that holds imported models.
pub(crate) const DOWNLOADED_PREFIX: &str = "downloaded/";

/// Where an imported model came from and what was done to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ImportRecord {
    /// Symbol id in the library (`downloaded/<library>/<name>.sym`).
    pub id: String,
    pub library: String,
    /// Model name as used in the netlist (after any rename).
    pub model_name: String,
    /// Model name in the original file.
    pub original_name: String,
    pub part_kind: String,
    pub file_name: String,
    pub sha256_original: String,
    pub sha256_converted: String,
    /// Codes of the conversions applied.
    pub changes: Vec<String>,
    pub license: LicenseClass,
    pub redistributable: bool,
    /// Where the file was fetched from, as the caller gave it.
    pub source_url: Option<String>,
    /// Address after redirects.
    pub final_url: Option<String>,
    pub fetched_at: Option<String>,
    /// Who asked for the import (`user`, `assistant`...).
    pub requested_by: Option<String>,
    /// Files whose text was copied in for its includes or missing models.
    #[serde(default)]
    pub included: Vec<String>,
}

fn safe_name(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    if s.is_empty() { "models".to_owned() } else { s }
}

/// Entry text plus every other entry of the file it uses, in file order.
fn text_with_dependencies(text: &str, entries: &[ModelEntry], root: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let range_of = |e: &ModelEntry| {
        let split = split_logical(text);
        let last = match e.end_line {
            Some(end) => end,
            None => split
                .lines
                .iter()
                .find(|l| l.line == e.line)
                .map_or(e.line, |l| l.last_line),
        };
        (e.line, last)
    };
    let names: BTreeMap<String, usize> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| (e.name.to_ascii_lowercase(), i))
        .collect();
    let mut wanted = BTreeSet::new();
    let mut queue: Vec<usize> = names
        .get(&root.to_ascii_lowercase())
        .copied()
        .into_iter()
        .collect();
    while let Some(i) = queue.pop() {
        if !wanted.insert(i) {
            continue;
        }
        let Some(e) = entries.get(i) else { continue };
        let (a, b) = range_of(e);
        let body = lines
            .get(a.saturating_sub(1)..b.min(lines.len()))
            .unwrap_or(&[])
            .join("\n");
        for line in split_logical(&body).lines {
            for w in words(&line.text) {
                let key = w
                    .trim_start_matches("ako:")
                    .trim_start_matches("AKO:")
                    .to_ascii_lowercase();
                if let Some(&j) = names.get(&key)
                    && j != i
                {
                    queue.push(j);
                }
            }
        }
    }
    // Nested entries (a `.model` inside a `.subckt`) are already in their parent.
    let ranges: Vec<(usize, usize)> = wanted
        .iter()
        .filter_map(|&i| entries.get(i))
        .map(range_of)
        .collect();
    let mut out = String::new();
    for (idx, &(a, b)) in ranges.iter().enumerate() {
        let inside_other = ranges
            .iter()
            .enumerate()
            .any(|(j, &(c, d))| j != idx && c < a && b <= d);
        if inside_other {
            continue;
        }
        for l in lines
            .get(a.saturating_sub(1)..b.min(lines.len()))
            .unwrap_or(&[])
        {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

/// Symbol text for `entry` of model file `text`, carrying the entry and every
/// other entry of the file it uses: a drawn symbol for a `.subckt` (pins placed by
/// `roles`), the matching built-in symbol for a `.model`. `None` for a `.model`
/// of a device type that has no built-in symbol.
pub(crate) fn entry_symbol_text(
    text: &str,
    entries: &[ModelEntry],
    entry: &ModelEntry,
    roles: &[PinRole],
    description: &str,
) -> Option<String> {
    entry_symbol_text_with_builtin(text, entries, entry, roles, description, None)
}

pub(crate) fn entry_symbol_text_with_builtin(
    text: &str,
    entries: &[ModelEntry],
    entry: &ModelEntry,
    roles: &[PinRole],
    description: &str,
    builtin_override: Option<&str>,
) -> Option<String> {
    let body = text_with_dependencies(text, entries, &entry.name);
    match entry.kind {
        EntryKind::Subckt => Some(symbol::subckt_symbol(entry, roles, &body, description)),
        EntryKind::Model => {
            let builtin = builtin_override
                .or_else(|| entry.part_kind.builtin_symbol())
                .and_then(builtin_fsym_text)?;
            Some(symbol::primitive_symbol(
                builtin,
                &entry.name,
                entry.device_type.as_deref().unwrap_or(""),
                &body,
                description,
            ))
        }
    }
}

/// Records with their symbol text, and notes for the user.
type ImportPlan = (Vec<(ImportRecord, String)>, Vec<String>);

impl Session {
    fn imported_model_names(&self) -> BTreeMap<String, String> {
        self.imported_models
            .values()
            .map(|r| {
                (
                    r.model_name.to_ascii_lowercase(),
                    r.sha256_converted.clone(),
                )
            })
            .collect()
    }

    fn plan_import(&self, file: &ModelFile, params: &Value) -> Result<ImportPlan, EngineError> {
        let p = prepare(file, params)?;
        let library = safe_name(str_param(params, "library")?.unwrap_or_else(|| {
            file.name
                .rsplit('/')
                .next()
                .unwrap_or(&file.name)
                .split('.')
                .next()
                .unwrap_or("models")
        }));
        let mut notes = Vec::new();
        // Names another import already uses for different text get this library's prefix.
        let taken = self.imported_model_names();
        let clashes: Vec<String> = p
            .summary
            .entries
            .iter()
            .filter(|e| {
                taken
                    .get(&e.name.to_ascii_lowercase())
                    .is_some_and(|sha| *sha != p.summary.sha256)
            })
            .map(|e| e.name.clone())
            .collect();
        let mut text = p.text.clone();
        let mut renamed = BTreeMap::new();
        if !clashes.is_empty() {
            let prefix = pdk_mix::library_prefix(&library);
            let renames: Vec<(String, String)> = clashes
                .iter()
                .map(|n| (n.clone(), format!("{prefix}{n}")))
                .collect();
            text = pdk_mix::rename_models(&text, &renames);
            for (from, to) in renames {
                notes.push(format!(
                    "`{from}` is already imported with other text, so this one is named `{to}`"
                ));
                renamed.insert(to.to_ascii_lowercase(), from);
            }
        }
        let summary = inspect_model_text(&file.name, &text)?;
        let wanted: Option<Vec<String>> = match params.get("entries") {
            None | Some(Value::Null) => None,
            Some(v) => Some(serde_json::from_value(v.clone()).map_err(|_| {
                EngineError::InvalidParams("`entries` must be a list of model names".into())
            })?),
        };
        let roles: BTreeMap<String, Vec<PinRole>> = match params.get("roles") {
            None | Some(Value::Null) => BTreeMap::new(),
            Some(v) => serde_json::from_value(v.clone()).map_err(|e| {
                EngineError::InvalidParams(format!(
                    "`roles` must map model names to pin roles: {e}"
                ))
            })?,
        };
        let source = |k: &str| {
            params
                .get("source")
                .and_then(|s| s.get(k))
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        let mut out = Vec::new();
        for entry in &summary.entries {
            let original = renamed
                .get(&entry.name.to_ascii_lowercase())
                .cloned()
                .unwrap_or_else(|| entry.name.clone());
            if let Some(list) = &wanted
                && !list.iter().any(|w| {
                    w.eq_ignore_ascii_case(&original) || w.eq_ignore_ascii_case(&entry.name)
                })
            {
                continue;
            }
            if !entry.missing.is_empty() {
                notes.push(format!("`{}` uses {} that the file does not define; import the file that has them first", entry.name, entry.missing.join(", ")));
                continue;
            }
            let description = format!(
                "{:?} model {} from {}",
                entry.part_kind, original, file.name
            );
            let r = match entry.kind {
                EntryKind::Subckt => {
                    let r = roles
                        .iter()
                        .find(|(k, _)| {
                            k.eq_ignore_ascii_case(&original) || k.eq_ignore_ascii_case(&entry.name)
                        })
                        .map(|(_, v)| v.clone())
                        .unwrap_or_else(|| entry.pins.iter().map(|p| p.role).collect());
                    if r.len() != entry.pins.len() {
                        return Err(EngineError::InvalidParams(format!(
                            "`{}` has {} pins but {} roles were given",
                            entry.name,
                            entry.pins.len(),
                            r.len()
                        )));
                    }
                    r
                }
                EntryKind::Model => Vec::new(),
            };
            let Some(fsym) = entry_symbol_text(&text, &summary.entries, entry, &r, &description)
            else {
                notes.push(format!("`{}` is a {} model, which has no symbol yet; it stays usable from other imported parts", entry.name, entry.device_type.as_deref().unwrap_or("?")));
                continue;
            };
            let id = format!(
                "{DOWNLOADED_PREFIX}{library}/{}.sym",
                safe_name(&entry.name)
            );
            out.push((
                ImportRecord {
                    id,
                    library: library.clone(),
                    model_name: entry.name.clone(),
                    original_name: original,
                    part_kind: format!("{:?}", entry.part_kind).to_ascii_lowercase(),
                    file_name: file.name.clone(),
                    sha256_original: p.original_sha256.clone(),
                    sha256_converted: p.summary.sha256.clone(),
                    changes: p.applied.clone(),
                    license: p.license.clone(),
                    redistributable: p.license.redistributable(),
                    source_url: source("url"),
                    final_url: source("final_url"),
                    fetched_at: source("fetched_at"),
                    requested_by: source("requested_by"),
                    included: file
                        .includes
                        .iter()
                        .filter(|s| s.state == ferroschem_sim::extmodel::IncludeState::Included)
                        .filter_map(|s| s.found_at.clone())
                        .collect(),
                },
                fsym,
            ));
        }
        let why = match p.license {
            LicenseClass::Open(_) => None,
            LicenseClass::VendorTerms => Some("The maker's terms do not allow sharing this file"),
            LicenseClass::Unknown => Some("No license was found, so do not share this file"),
        };
        if let Some(why) = why {
            notes.push(format!("{why}. It is kept for your own use."));
        }
        Ok((out, notes))
    }

    pub(crate) fn cmd_model_import(&mut self, params: &Value) -> Result<Value, EngineError> {
        let (files, _) = model_files(params)?;
        let member = str_param(params, "member")?;
        let mut planned = Vec::new();
        let mut notes = Vec::new();
        let mut includes = Vec::new();
        let mut included_files = Vec::new();
        for file in files.iter().filter(|f| member.is_none_or(|m| m == f.name)) {
            includes.extend(file.includes.iter().cloned());
            match self.plan_import(file, params) {
                Ok((items, n)) => {
                    planned.extend(items);
                    notes.extend(n);
                    included_files.extend(
                        file.pulled
                            .iter()
                            .map(|(name, text)| json!({ "name": name, "text": text })),
                    );
                }
                Err(e) if files.len() > 1 => notes.push(format!("`{}` skipped: {e}", file.name)),
                Err(e) => return Err(e),
            }
        }
        if planned.is_empty() {
            return Err(EngineError::InvalidParams(format!(
                "nothing to import: {}",
                notes.join("; ")
            )));
        }
        let mut symbols = Vec::new();
        for (record, fsym) in &planned {
            let sym = ferroschem_format::parse_symbol(fsym)?;
            symbols.push(json!({
                "id": record.id,
                "model_name": record.model_name,
                "pins": sym.pins.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
                "fsym": fsym,
            }));
        }
        let apply = parse_bool_param(params, "apply", false)?;
        if apply {
            for (record, fsym) in planned.iter() {
                let sym = ferroschem_format::parse_symbol(fsym)?;
                self.library.insert_symbol(&record.id, sym);
                self.imported_models
                    .insert(record.id.clone(), record.clone());
            }
            self.bump_revision();
        }
        let records: Vec<&ImportRecord> = planned.iter().map(|(r, _)| r).collect();
        Ok(json!({
            "applied": apply,
            "symbols": symbols,
            "records": records,
            "notes": notes,
            "includes": includes,
            "included_files": included_files,
        }))
    }

    pub(crate) fn cmd_model_list(&self) -> Value {
        let records: Vec<&ImportRecord> = self.imported_models.values().collect();
        json!({ "imports": records })
    }

    pub(crate) fn cmd_model_remove(&mut self, params: &Value) -> Result<Value, EngineError> {
        let id = str_param(params, "id")?;
        let library = str_param(params, "library")?;
        if id.is_none() && library.is_none() {
            return Err(EngineError::InvalidParams("give `id` or `library`".into()));
        }
        let gone: Vec<String> = self
            .imported_models
            .values()
            .filter(|r| id.is_some_and(|i| i == r.id) || library.is_some_and(|l| l == r.library))
            .map(|r| r.id.clone())
            .collect();
        for key in &gone {
            self.imported_models.remove(key);
            self.library.remove_symbol(key);
        }
        if !gone.is_empty() {
            self.bump_revision();
        }
        Ok(json!({ "removed": gone }))
    }
}
