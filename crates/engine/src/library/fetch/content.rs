// SPDX-License-Identifier: GPL-3.0-or-later
//! A finished download's file (ADR 0031). The engine keeps its bytes for a
//! while, so `model.inspect`, `model.validate`, `model.convert` and
//! `model.import` take `"download": <id>` the same way on desktop and in the
//! browser, and it checks the file once so an agent reads a summary of it:
//! the models it defines, their pins, the license, whether it is encrypted and
//! what needs converting. Agents never get the file's text: they cannot call
//! `model.convert`, and a call by download leaves the text and the test
//! circuit out of its answer.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::{DownloadKind, DownloadState};
use crate::{EngineError, Session};

/// Most bytes of downloaded files kept at once; the oldest go first.
pub(super) const MAX_KEPT_BYTES: usize = 64 * 1024 * 1024;
/// Longest model or pin name shown in a summary.
const MAX_NAME_CHARS: usize = 64;
/// Most models listed per file in a summary.
const MAX_SUMMARY_ENTRIES: usize = 40;
/// Most issue messages listed per file in a summary.
const MAX_SUMMARY_ISSUES: usize = 5;

/// Keep `bytes` for download `id`, dropping the oldest other files past the limit.
pub(super) fn keep(contents: &mut BTreeMap<u64, Vec<u8>>, id: u64, bytes: Vec<u8>) {
    contents.insert(id, bytes);
    while contents.values().map(Vec::len).sum::<usize>() > MAX_KEPT_BYTES {
        let Some(oldest) = contents.keys().copied().find(|k| *k != id) else {
            break;
        };
        contents.remove(&oldest);
    }
}

impl Session {
    /// The bytes of a finished download, while they are kept.
    #[must_use]
    pub fn model_download_content(&self, id: u64) -> Option<&[u8]> {
        self.model_fetch.contents.get(&id).map(Vec::as_slice)
    }

    /// Run a `model.*` file command on a finished download: `download` is
    /// replaced by the file, and the answer leaves out the file's text.
    pub(crate) fn execute_on_model_download(
        &mut self,
        command_id: &str,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let resolved = self.model_download_params(command_id, params)?;
        let mut out = self.execute(command_id, &resolved)?;
        if let Some(map) = out.as_object_mut() {
            map.remove("text");
            if let Some(bench) = map.get_mut("bench").and_then(Value::as_object_mut) {
                bench.remove("deck");
            }
        }
        Ok(out)
    }

    /// `params` with `download` replaced by the file's `text` or `archive_base64`.
    fn model_download_params(
        &self,
        command_id: &str,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let id = params
            .get("download")
            .and_then(Value::as_u64)
            .ok_or_else(|| EngineError::InvalidParams("`download` must be a download id".into()))?;
        let download = self
            .model_fetch
            .downloads
            .iter()
            .find(|d| d.id == id)
            .ok_or_else(|| EngineError::InvalidParams(format!("no download with id {id}")))?;
        let DownloadState::Done(file) = &download.state else {
            return Err(EngineError::InvalidParams(format!(
                "download {id} is {}, not done",
                download.state.as_str()
            )));
        };
        let bytes = self.model_fetch.contents.get(&id).ok_or_else(|| {
            EngineError::InvalidParams(format!(
                "the file of download {id} is no longer kept; ask for it again"
            ))
        })?;
        let mut map: Map<String, Value> = params.as_object().cloned().unwrap_or_default();
        for key in ["download", "text", "archive_base64", "path", "archive_path"] {
            map.remove(key);
        }
        map.insert("file_name".into(), json!(file.file_name));
        if file.kind == DownloadKind::Zip {
            map.insert("archive_base64".into(), json!(crate::base64::encode(bytes)));
        } else {
            map.insert("text".into(), json!(String::from_utf8_lossy(bytes)));
        }
        if command_id == "model.import" && !map.contains_key("source") {
            map.insert(
                "source".into(),
                json!({ "url": download.url, "final_url": file.final_url, "requested_by": "assistant" }),
            );
        }
        Ok(Value::Object(map))
    }

    /// Check a finished download with `model.inspect` and keep a short summary.
    pub(super) fn inspect_model_download(&mut self, id: u64) {
        let summary =
            match self.execute_on_model_download("model.inspect", &json!({ "download": id })) {
                Ok(inspect) => compact_summary(&inspect),
                Err(e) => json!({ "error": e.to_string() }),
            };
        if let Some(download) = self.model_fetch.downloads.iter_mut().find(|d| d.id == id) {
            download.summary = Some(summary);
        }
    }
}

fn short(value: Option<&Value>) -> Value {
    match value.and_then(Value::as_str) {
        Some(s) => json!(s.chars().take(MAX_NAME_CHARS).collect::<String>()),
        None => Value::Null,
    }
}

/// What an agent and the card see of `model.inspect`'s answer: no file text,
/// names cut short, long lists capped.
fn compact_summary(inspect: &Value) -> Value {
    let files: Vec<Value> = inspect
        .get("files")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|f| {
            if let Some(error) = f.get("error") {
                return json!({ "file_name": short(f.get("file_name")), "error": error });
            }
            let entries = f.get("entries").and_then(Value::as_array);
            let listed: Vec<Value> = entries
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .take(MAX_SUMMARY_ENTRIES)
                .map(|e| {
                    let pins: Vec<Value> = e
                        .get("pins")
                        .and_then(Value::as_array)
                        .map(Vec::as_slice)
                        .unwrap_or_default()
                        .iter()
                        .map(|p| json!({ "name": short(p.get("name")), "role": short(p.get("role")) }))
                        .collect();
                    json!({
                        "name": short(e.get("name")),
                        "kind": e.get("kind"),
                        "part_kind": e.get("part_kind"),
                        "pins": pins,
                        "missing": e.get("missing"),
                    })
                })
                .collect();
            let issues = f.get("issues").and_then(Value::as_array);
            let messages: Vec<Value> = issues
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .take(MAX_SUMMARY_ISSUES)
                .map(|i| json!({ "line": i.get("line"), "severity": i.get("severity"), "message": i.get("message") }))
                .collect();
            json!({
                "file_name": short(f.get("file_name")),
                "dialect": f.get("dialect"),
                "encrypted": f.get("encrypted"),
                "usable": f.get("usable"),
                "license": f.get("license"),
                "redistributable": f.get("redistributable"),
                "needs_approval": f.get("needs_approval"),
                "lib_sections": f.get("lib_sections"),
                "entry_count": entries.map_or(0, Vec::len),
                "entries": listed,
                "issue_count": issues.map_or(0, Vec::len),
                "issues": messages,
            })
        })
        .collect();
    let skipped = inspect
        .get("skipped")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    json!({ "files": files, "skipped_in_archive": skipped })
}
