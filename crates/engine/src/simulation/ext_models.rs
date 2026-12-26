// SPDX-License-Identifier: GPL-3.0-or-later
//! `model.*` commands: third-party SPICE models (op-amps, transistors, diodes,
//! regulators, references) read, checked, converted, tested and imported next to
//! PDK devices.
//!
//! - `model.inspect` lists what a file (or a zip of files) holds, what it needs
//!   converted and whether anything in it is refused.
//! - `model.convert` returns the ngspice-ready text; approximate changes are
//!   applied only when their codes are approved.
//! - `model.validate` builds a small test circuit for one model and, with a
//!   synchronous backend, runs it in an empty folder and judges the result.
//!   Async hosts pass `run: false`, run the returned deck themselves and call
//!   `model.validate.judge`.
//! - `model.import` previews (default) or applies symbols for the models, with a
//!   provenance record; `model.list` and `model.remove` manage what was imported
//!   (`ext_models/import.rs`).
//!
//! Nothing here renders model text as markup; it travels as plain strings.

#[cfg(not(target_arch = "wasm32"))]
use std::io::Read as _;

use lunarschem_sim::extmodel::IncludeStatus;
use lunarschem_sim::extmodel::testbench::{
    TESTBENCH_TIMEOUT_MS, TestBench, build_testbench, judge,
};
use lunarschem_sim::extmodel::{
    ArchiveLimits, LicenseClass, MAX_MODEL_FILE_BYTES, ModelError, ModelSummary, PinRole,
    apply_conversions, classify_license, inspect_model_text, pdk_mix, plan_conversions, read_zip,
};
use lunarschem_sim::install_guide::{NGSPICE_DOWNLOAD_PAGE, is_ngspice_missing};
use lunarschem_sim::{SimError, SimRequest, parse_raw_bytes};
use serde_json::{Value, json};

use crate::{EngineError, Session, parse_bool_param};

#[path = "ext_models/import.rs"]
mod import;
#[path = "ext_models/includes.rs"]
mod includes;
pub(crate) use import::{ImportRecord, entry_symbol_text_with_builtin};

/// One model file handed to a `model.*` command.
pub(super) struct ModelFile {
    pub(super) name: String,
    pub(super) text: String,
    /// The include lines followed or still open, and files added for missing names.
    pub(super) includes: Vec<IncludeStatus>,
    /// Files read from disk for this one (name, text), kept with the import so it
    /// still loads when those files move.
    pub(super) pulled: Vec<(String, String)>,
}

impl ModelFile {
    fn new(name: String, text: String) -> Self {
        Self {
            name,
            text,
            includes: Vec::new(),
            pulled: Vec::new(),
        }
    }
}

pub(super) fn str_param<'a>(params: &'a Value, key: &str) -> Result<Option<&'a str>, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(Some)
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a string"))),
    }
}

fn codes_param(params: &Value) -> Result<Vec<String>, EngineError> {
    match params.get("approve") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str().map(str::to_owned).ok_or_else(|| {
                    EngineError::InvalidParams("`approve` must be a list of change codes".into())
                })
            })
            .collect(),
        Some(_) => Err(EngineError::InvalidParams(
            "`approve` must be a list of change codes".into(),
        )),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_capped(path: &str, cap: usize) -> Result<Vec<u8>, EngineError> {
    let file = std::fs::File::open(path)
        .map_err(|e| EngineError::InvalidParams(format!("cannot open `{path}`: {e}")))?;
    let mut buf = Vec::new();
    file.take(cap.saturating_add(1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| EngineError::InvalidParams(format!("cannot read `{path}`: {e}")))?;
    if buf.len() > cap {
        return Err(ModelError::TooLarge {
            what: "file",
            limit: cap,
        }
        .into());
    }
    Ok(buf)
}

#[cfg(not(target_arch = "wasm32"))]
fn file_name_of(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

#[cfg(not(target_arch = "wasm32"))]
fn text_from_bytes(name: &str, bytes: Vec<u8>) -> Result<String, EngineError> {
    if bytes.contains(&0) {
        return Err(ModelError::NotText(name.to_owned()).into());
    }
    Ok(String::from_utf8(bytes)
        .unwrap_or_else(|e| e.into_bytes().iter().map(|b| char::from(*b)).collect()))
}

/// Model files and the archive entries skipped, with why.
pub(super) type ModelFiles = (Vec<ModelFile>, Vec<(String, String)>);

/// The model files a command works on (`text`, `archive_base64`, or on desktop
/// `path` / `archive_path`), with their includes followed. Second value: archive
/// entries skipped, with why.
pub(super) fn model_files(params: &Value) -> Result<ModelFiles, EngineError> {
    let (files, skipped, origin) = raw_model_files(params)?;
    Ok((includes::follow_includes(files, &origin, params)?, skipped))
}

/// Where the model files came from, for finding what they include.
pub(super) struct Origin {
    /// The folder of a file or zip read from disk.
    pub(super) base_dir: Option<String>,
    pub(super) from_zip: bool,
}

/// Model files as read, before their includes are followed.
type RawModelFiles = (Vec<ModelFile>, Vec<(String, String)>, Origin);

fn raw_model_files(params: &Value) -> Result<RawModelFiles, EngineError> {
    let mut origin = Origin {
        base_dir: str_param(params, "base_dir")?.map(str::to_owned),
        from_zip: false,
    };
    let given_name = str_param(params, "file_name")?.map(str::to_owned);
    if let Some(text) = str_param(params, "text")? {
        if text.len() > MAX_MODEL_FILE_BYTES {
            return Err(ModelError::TooLarge {
                what: "model file",
                limit: MAX_MODEL_FILE_BYTES,
            }
            .into());
        }
        let name = given_name.unwrap_or_else(|| "model.lib".to_owned());
        return Ok((
            vec![ModelFile::new(name, text.to_owned())],
            Vec::new(),
            origin,
        ));
    }
    let limits = ArchiveLimits::default();
    let mut archive: Option<(String, Vec<u8>)> = None;
    if let Some(b64) = str_param(params, "archive_base64")? {
        if b64.len() / 4 * 3 > limits.max_archive_bytes {
            return Err(ModelError::TooLarge {
                what: "archive",
                limit: limits.max_archive_bytes,
            }
            .into());
        }
        let bytes = crate::base64::decode(b64.trim()).map_err(EngineError::InvalidParams)?;
        archive = Some((
            given_name
                .clone()
                .unwrap_or_else(|| "models.zip".to_owned()),
            bytes,
        ));
    }
    #[cfg(not(target_arch = "wasm32"))]
    if archive.is_none() {
        let on_disk = match str_param(params, "archive_path")? {
            Some(p) => Some(p),
            None => str_param(params, "path")?,
        };
        if let Some(dir) = on_disk
            .and_then(|p| std::path::Path::new(p).parent())
            .map(|d| d.to_string_lossy().into_owned())
            .filter(|d| !d.is_empty())
        {
            origin.base_dir = Some(dir);
        }
        if let Some(path) = str_param(params, "archive_path")? {
            archive = Some((
                file_name_of(path),
                read_capped(path, limits.max_archive_bytes)?,
            ));
        } else if let Some(path) = str_param(params, "path")? {
            let bytes = read_capped(path, MAX_MODEL_FILE_BYTES)?;
            let name = given_name.unwrap_or_else(|| file_name_of(path));
            if bytes.starts_with(b"PK\x03\x04") {
                archive = Some((name, bytes));
            } else {
                let text = text_from_bytes(&name, bytes)?;
                return Ok((vec![ModelFile::new(name, text)], Vec::new(), origin));
            }
        }
    }
    let Some((_name, bytes)) = archive else {
        return Err(EngineError::InvalidParams(
            "give the model as `text`, `archive_base64` or (desktop) `path` / `archive_path`"
                .into(),
        ));
    };
    let contents = read_zip(&bytes, limits)?;
    let files = contents
        .files
        .into_iter()
        .map(|f| ModelFile::new(f.path, f.text))
        .collect();
    origin.from_zip = true;
    Ok((files, contents.skipped, origin))
}

/// Keep one `.lib` section when the file has several (`lib_section`), so PDK corner
/// switches never reach the board model.
pub(super) fn select_section(text: &str, params: &Value) -> Result<String, EngineError> {
    let sections = pdk_mix::lib_sections(text);
    if sections.is_empty() {
        return Ok(text.to_owned());
    }
    match str_param(params, "lib_section")? {
        Some(sec) => Ok(pdk_mix::flatten_lib_section(text, sec)?),
        None if sections.len() == 1 => Ok(pdk_mix::flatten_lib_section(text, &sections[0])?),
        None => Err(EngineError::InvalidParams(format!(
            "the file has several `.lib` sections ({}); pick one with `lib_section`",
            sections.join(", ")
        ))),
    }
}

fn inspect_one(file: &ModelFile, declared_license: Option<&str>) -> Value {
    let summary = match inspect_model_text(&file.name, &file.text) {
        Ok(s) => s,
        Err(e) => return json!({ "file_name": file.name, "error": e.to_string() }),
    };
    let split = lunarschem_sim::extmodel::lines::split_logical(&file.text);
    let plan = plan_conversions(&split, summary.dialect);
    let license = classify_license(&file.text, declared_license);
    let entries: Vec<Value> = summary
        .entries
        .iter()
        .map(|e| {
            json!({
                "name": e.name,
                "kind": e.kind,
                "device_type": e.device_type,
                "part_kind": e.part_kind,
                "pins": e.pins,
                "param_count": e.params.len(),
                "line": e.line,
                "missing": e.missing,
                "symbol": e.part_kind.builtin_symbol().filter(|_| e.device_type.is_some()).unwrap_or("drawn"),
            })
        })
        .collect();
    json!({
        "file_name": summary.file_name,
        "bytes": summary.bytes,
        "sha256": summary.sha256,
        "dialect": summary.dialect,
        "dialect_evidence": summary.dialect_evidence,
        "encrypted": summary.encrypted,
        "usable": summary.is_safe() && includes::open_include(file).is_none(),
        "includes": file.includes,
        "issues": summary.issues,
        "entries": entries,
        "conversions": plan.changes,
        "needs_approval": plan.needs_approval(),
        "lib_sections": pdk_mix::lib_sections(&file.text),
        "license": license,
        "redistributable": license.redistributable(),
    })
}

/// Converted text and its summary, checked as usable.
pub(super) struct Prepared {
    pub(super) original_sha256: String,
    pub(super) text: String,
    pub(super) summary: ModelSummary,
    pub(super) applied: Vec<String>,
    pub(super) license: LicenseClass,
}

pub(super) fn prepare(file: &ModelFile, params: &Value) -> Result<Prepared, EngineError> {
    if let Some(open) = includes::open_include(file) {
        return Err(ModelError::Refused(open).into());
    }
    let first = inspect_model_text(&file.name, &file.text)?;
    if first.encrypted {
        return Err(ModelError::Refused(format!(
            "`{}` is encrypted; ngspice cannot read encrypted models",
            file.name
        ))
        .into());
    }
    let section = select_section(&file.text, params)?;
    let approve_all = parse_bool_param(params, "approve_all", false)?;
    let converted = apply_conversions(&section, &codes_param(params)?, approve_all)?;
    let summary = inspect_model_text(&file.name, &converted.text)?;
    if let Some(bad) = summary
        .issues
        .iter()
        .find(|i| i.severity == lunarschem_sim::extmodel::Severity::Refused)
    {
        return Err(ModelError::Refused(format!("line {}: {}", bad.line, bad.message)).into());
    }
    let license = classify_license(&file.text, str_param(params, "license")?);
    Ok(Prepared {
        original_sha256: first.sha256,
        text: converted.text,
        summary,
        applied: converted.applied.into_iter().map(|c| c.code).collect(),
        license,
    })
}

fn single_file(params: &Value) -> Result<ModelFile, EngineError> {
    let (mut files, _) = model_files(params)?;
    if files.len() == 1 {
        return files
            .pop()
            .ok_or_else(|| EngineError::InvalidParams("no model file".into()));
    }
    let want = str_param(params, "member")?.ok_or_else(|| {
        EngineError::InvalidParams(format!(
            "the archive holds {} model files; pick one with `member`",
            files.len()
        ))
    })?;
    files
        .into_iter()
        .find(|f| f.name == want)
        .ok_or_else(|| EngineError::InvalidParams(format!("`{want}` is not in the archive")))
}

fn parse_roles(params: &Value) -> Result<Option<Vec<PinRole>>, EngineError> {
    match params.get("roles") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|e| {
            EngineError::InvalidParams(format!("`roles` must be a list of pin roles: {e}"))
        }),
    }
}

impl Session {
    pub(crate) fn cmd_model_inspect(&self, params: &Value) -> Result<Value, EngineError> {
        let (files, skipped) = model_files(params)?;
        let declared = str_param(params, "license")?;
        let out: Vec<Value> = files.iter().map(|f| inspect_one(f, declared)).collect();
        let skipped: Vec<Value> = skipped
            .into_iter()
            .map(|(path, why)| json!({ "path": path, "reason": why }))
            .collect();
        Ok(json!({ "files": out, "skipped": skipped }))
    }

    pub(crate) fn cmd_model_convert(&self, params: &Value) -> Result<Value, EngineError> {
        let file = single_file(params)?;
        let p = prepare(&file, params)?;
        Ok(json!({
            "file_name": file.name,
            "text": p.text,
            "applied": p.applied,
            "sha256_original": p.original_sha256,
            "sha256_converted": p.summary.sha256,
        }))
    }

    pub(crate) fn cmd_model_validate(&self, params: &Value) -> Result<Value, EngineError> {
        let file = single_file(params)?;
        let p = prepare(&file, params)?;
        let want = str_param(params, "entry")?;
        let entry = match want {
            Some(name) => p
                .summary
                .entries
                .iter()
                .find(|e| e.name.eq_ignore_ascii_case(name)),
            None if p.summary.entries.len() == 1 => p.summary.entries.first(),
            None => None,
        }
        .ok_or_else(|| {
            EngineError::InvalidParams(match want {
                Some(n) => format!("`{n}` is not defined in `{}`", file.name),
                None => "the file holds several models; pick one with `entry`".into(),
            })
        })?;
        if !entry.missing.is_empty() {
            return Err(EngineError::InvalidParams(format!(
                "`{}` uses {} that the file does not define; test it together with the file that has them",
                entry.name,
                entry.missing.join(", ")
            )));
        }
        let roles = parse_roles(params)?;
        let bench = build_testbench(entry, &p.text, roles.as_deref())?;
        let run = parse_bool_param(params, "run", true)?;
        let backend = self.sim_backend.as_deref().filter(|_| run);
        let Some(backend) = backend else {
            return Ok(json!({ "entry": entry.name, "ran": false, "bench": bench }));
        };
        let output = backend.run(&SimRequest {
            deck: bench.deck.clone(),
            timeout_ms: TESTBENCH_TIMEOUT_MS,
            working_dir: None,
            extra_files: Vec::new(),
            spiceinit: None,
            cosim: lunarschem_sim::CosimRun::default(),
        });
        let (dataset, log, simulator) = match output {
            Ok(out) => (
                parse_raw_bytes(&out.raw_bytes).ok(),
                out.log,
                out.simulator_version,
            ),
            Err(SimError::BackendUnavailable(m)) => {
                let m = if is_ngspice_missing(&m) {
                    format!(
                        "{m}; install ngspice ({NGSPICE_DOWNLOAD_PAGE}) or set NGSPICE_BIN to its full path"
                    )
                } else {
                    m
                };
                return Err(SimError::BackendUnavailable(m).into());
            }
            Err(e) => (None, e.to_string(), None),
        };
        let verdict = judge(&bench, dataset.as_ref(), &log);
        Ok(json!({
            "entry": entry.name,
            "ran": true,
            "backend": backend.name(),
            "simulator_version": simulator,
            "bench": bench,
            "verdict": verdict,
        }))
    }

    pub(crate) fn cmd_model_validate_judge(&self, params: &Value) -> Result<Value, EngineError> {
        let bench: TestBench = serde_json::from_value(
            params.get("bench").cloned().unwrap_or(Value::Null),
        )
        .map_err(|e| {
            EngineError::InvalidParams(format!(
                "`bench` must be the bench from model.validate: {e}"
            ))
        })?;
        let log = str_param(params, "log")?.unwrap_or("");
        let dataset = match str_param(params, "raw_base64")? {
            Some(b64) => {
                let bytes =
                    crate::base64::decode(b64.trim()).map_err(EngineError::InvalidParams)?;
                Some(parse_raw_bytes(&bytes)?)
            }
            None => None,
        };
        Ok(json!({ "verdict": judge(&bench, dataset.as_ref(), log) }))
    }
}

#[cfg(test)]
#[path = "ext_models/tests.rs"]
mod tests;
