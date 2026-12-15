// SPDX-License-Identifier: GPL-3.0-or-later
//! Downloading SPICE model files with the user's approval (`model.fetch.*`,
//! `model.sources.*`; ADR 0031).
//!
//! An agent asks for a download with `model.fetch.request`. Nothing is
//! fetched until the user approves the request on its card
//! (`model.fetch.approve`, which agents cannot call). The engine only keeps
//! the queue: it has no network, so an approved request becomes a
//! [`HostRequest::ModelFetch`] that the desktop app or the web bridge answers
//! through [`Session::start_model_download`] and
//! [`Session::finish_model_download`]. The file lands in a quarantine folder
//! the host owns; agents see its name, size, kind, hash and a model check's
//! summary, never its text (`fetch/content.rs`).

mod content;
#[cfg(not(target_arch = "wasm32"))]
mod native;
mod policy;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use serde_json::{Value, json};

pub use policy::{
    CheckedUrl, DownloadKind, MAX_MODEL_ARCHIVE_BYTES, MAX_MODEL_REDIRECTS, MAX_MODEL_SOURCES,
    MAX_MODEL_TEXT_BYTES, MAX_MODEL_URL_LEN, ModelSource, UrlRefusal, check_model_url,
    default_model_source_entries, default_model_sources, download_file_name, parse_model_sources,
    resolve_redirect, sniff_download,
};

#[cfg(not(target_arch = "wasm32"))]
pub use native::{Fetcher, Reply, download_model, quarantine_dir};

use crate::host::HostRequest;
use crate::registry::CommandMeta;
use crate::{EngineError, Session};

/// Most requests that may wait on the user at once.
const MAX_AWAITING: usize = 5;
/// Most downloads remembered; the oldest finished ones are dropped first.
const MAX_REMEMBERED: usize = 50;
/// Longest reason an agent may give for a download.
const MAX_REASON_CHARS: usize = 300;

/// Where one download stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadState {
    /// Waiting for the user on the approval card.
    AwaitingApproval,
    /// Approved; the host has not started it yet.
    Approved,
    /// The host is fetching it.
    Downloading,
    /// In quarantine and ready to inspect.
    Done(DownloadedModel),
    /// The download or one of its checks failed.
    Failed(String),
    /// The user said no.
    Rejected,
}

impl DownloadState {
    const fn as_str(&self) -> &'static str {
        match self {
            Self::AwaitingApproval => "awaiting_approval",
            Self::Approved => "approved",
            Self::Downloading => "downloading",
            Self::Done(_) => "done",
            Self::Failed(_) => "failed",
            Self::Rejected => "rejected",
        }
    }

    /// True while the user or the host still owes this download something.
    #[must_use]
    pub const fn is_pending(&self) -> bool {
        matches!(
            self,
            Self::AwaitingApproval | Self::Approved | Self::Downloading
        )
    }
}

/// A file the host saved into quarantine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedModel {
    /// The address the file finally came from, after any redirects.
    pub final_url: String,
    /// Safe file name ([`download_file_name`]).
    pub file_name: String,
    /// Where the host saved it.
    pub path: String,
    /// What the file is.
    pub kind: DownloadKind,
    /// Size in bytes.
    pub bytes: u64,
    /// SHA-256 of the file, lower-case hex.
    pub sha256: String,
}

/// A downloaded file and its bytes, as a host hands it back.
pub type FetchedModel = (DownloadedModel, Vec<u8>);

/// One requested download.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelDownload {
    pub id: u64,
    /// The checked address ([`check_model_url`]).
    pub url: String,
    pub host: String,
    /// Why the agent wants it, shown on the card.
    pub reason: String,
    /// Whether the site was on the source list when the request was made.
    pub listed: bool,
    pub state: DownloadState,
    /// What a model check reported about the file, once one ran.
    pub summary: Option<Value>,
}

/// What the host needs to fetch one approved download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDownloadJob {
    pub id: u64,
    pub url: String,
    /// The source list to check every redirect against.
    pub sources: Vec<ModelSource>,
}

/// Downloads and the source list, kept on the [`Session`].
#[derive(Debug, Clone)]
pub struct ModelFetchState {
    downloads: Vec<ModelDownload>,
    next_id: u64,
    sources: Vec<ModelSource>,
    /// Bytes of finished downloads by id, oldest dropped past a size limit.
    contents: BTreeMap<u64, Vec<u8>>,
}

impl Default for ModelFetchState {
    fn default() -> Self {
        Self {
            downloads: Vec::new(),
            next_id: 1,
            sources: default_model_sources(),
            contents: BTreeMap::new(),
        }
    }
}

/// Command metadata for `model.fetch.*` and `model.sources.*`.
pub(crate) fn catalog() -> Vec<CommandMeta> {
    let meta = |id, label, params_schema| CommandMeta {
        id,
        label,
        category: "model",
        mutates_document: false,
        params_schema,
    };
    let id_only = json!({
        "type": "object",
        "properties": { "id": { "type": "integer", "minimum": 1 } },
        "required": ["id"],
    });
    vec![
        meta(
            "model.fetch.request",
            "Ask to Download a Model File",
            json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "https address of a SPICE model file or a zip of model files" },
                    "reason": { "type": "string", "description": "Which part the model is for, shown to the user on the approval card" },
                },
                "required": ["url"],
            }),
        ),
        meta(
            "model.fetch.list",
            "List Model Downloads",
            json!({ "type": "object", "properties": {} }),
        ),
        meta(
            "model.fetch.status",
            "Show a Model Download",
            id_only.clone(),
        ),
        meta(
            "model.fetch.approve",
            "Allow a Model Download",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "add_source": { "type": "boolean", "description": "Also add the site to the model sources (needed when it is not listed)" },
                },
                "required": ["id"],
            }),
        ),
        meta("model.fetch.reject", "Refuse a Model Download", id_only),
        meta(
            "model.sources.list",
            "List Model Download Sites",
            json!({ "type": "object", "properties": {} }),
        ),
        meta(
            "model.sources.set",
            "Set Model Download Sites",
            json!({
                "type": "object",
                "properties": {
                    "sources": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Sites as `host` or `host/path/prefix`",
                    },
                },
                "required": ["sources"],
            }),
        ),
    ]
}

impl Session {
    pub(crate) fn execute_model_fetch(
        &mut self,
        id: &str,
        params: &Value,
    ) -> Result<Value, EngineError> {
        match id {
            "model.fetch.request" => self.cmd_model_fetch_request(params),
            "model.fetch.list" => Ok(self.cmd_model_fetch_list()),
            "model.fetch.status" => self.cmd_model_fetch_status(params),
            "model.fetch.approve" => self.cmd_model_fetch_approve(params),
            "model.fetch.reject" => self.cmd_model_fetch_reject(params),
            "model.sources.list" => Ok(self.cmd_model_sources_list()),
            "model.sources.set" => self.cmd_model_sources_set(params),
            other => Err(EngineError::UnknownCommand(other.to_owned())),
        }
    }

    pub(crate) fn is_model_fetch_enabled(&self, id: &str) -> bool {
        match id {
            "model.fetch.approve" | "model.fetch.reject" => self
                .model_fetch
                .downloads
                .iter()
                .any(|d| d.state == DownloadState::AwaitingApproval),
            _ => true,
        }
    }

    /// Downloads, oldest first.
    #[must_use]
    pub fn model_downloads(&self) -> &[ModelDownload] {
        &self.model_fetch.downloads
    }

    /// The sites downloads may come from.
    #[must_use]
    pub fn model_sources(&self) -> &[ModelSource] {
        &self.model_fetch.sources
    }

    /// True while any of `ids` still waits on the user or the host.
    #[must_use]
    pub fn model_downloads_pending(&self, ids: &[u64]) -> bool {
        self.model_fetch
            .downloads
            .iter()
            .any(|d| ids.contains(&d.id) && d.state.is_pending())
    }

    /// Mark an approved download as started and return what the host needs.
    /// Returns `None` when `id` is not an approved download.
    pub fn start_model_download(&mut self, id: u64) -> Option<ModelDownloadJob> {
        let sources = self.model_fetch.sources.clone();
        let download = self.download_mut(id)?;
        if download.state != DownloadState::Approved {
            return None;
        }
        download.state = DownloadState::Downloading;
        Some(ModelDownloadJob {
            id,
            url: download.url.clone(),
            sources,
        })
    }

    /// Record how a started download ended, keep the file's bytes and check
    /// it once with `model.inspect`, so agents read a summary. Ignored unless
    /// `id` is downloading. Bytes that do not match the recorded hash fail it.
    pub fn finish_model_download(&mut self, id: u64, result: Result<FetchedModel, String>) {
        let Some(download) = self.download_mut(id) else {
            return;
        };
        if download.state != DownloadState::Downloading {
            return;
        }
        let result = result.and_then(|(file, bytes)| {
            if ferroschem_core::sha256_hex(&bytes) == file.sha256 {
                Ok((file, bytes))
            } else {
                Err("the downloaded file does not match its hash".to_owned())
            }
        });
        match result {
            Ok((file, bytes)) => {
                download.state = DownloadState::Done(file);
                content::keep(&mut self.model_fetch.contents, id, bytes);
                self.inspect_model_download(id);
            }
            Err(error) => download.state = DownloadState::Failed(error.chars().take(500).collect()),
        }
    }

    fn download_mut(&mut self, id: u64) -> Option<&mut ModelDownload> {
        self.model_fetch.downloads.iter_mut().find(|d| d.id == id)
    }

    fn cmd_model_fetch_request(&mut self, params: &Value) -> Result<Value, EngineError> {
        let url = params
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `url`".into()))?;
        let reason: String = params
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_REASON_CHARS)
            .collect();
        let (checked, listed) = match check_model_url(url, &self.model_fetch.sources) {
            Ok(checked) => (checked, true),
            Err(UrlRefusal::NotListed { .. }) => {
                // Any site passes the other checks; the card asks the user to add it.
                let all = [ModelSource {
                    host: url_host_for_listing(url),
                    path_prefix: String::new(),
                }];
                let checked = check_model_url(url, &all)
                    .map_err(|why| EngineError::InvalidParams(why.to_string()))?;
                (checked, false)
            }
            Err(why) => return Err(EngineError::InvalidParams(why.to_string())),
        };
        if let Some(same) = self
            .model_fetch
            .downloads
            .iter()
            .find(|d| d.url == checked.url && d.state.is_pending())
        {
            return Ok(download_json(same));
        }
        let awaiting = self
            .model_fetch
            .downloads
            .iter()
            .filter(|d| d.state == DownloadState::AwaitingApproval)
            .count();
        if awaiting >= MAX_AWAITING {
            return Err(EngineError::InvalidParams(format!(
                "{MAX_AWAITING} downloads already wait for the user; wait for their answer first"
            )));
        }
        self.forget_old_downloads();
        let id = self.model_fetch.next_id;
        self.model_fetch.next_id = id.saturating_add(1);
        let download = ModelDownload {
            id,
            url: checked.url,
            host: checked.host,
            reason,
            listed,
            state: DownloadState::AwaitingApproval,
            summary: None,
        };
        let out = download_json(&download);
        self.model_fetch.downloads.push(download);
        Ok(out)
    }

    fn forget_old_downloads(&mut self) {
        while self.model_fetch.downloads.len() >= MAX_REMEMBERED {
            let Some(oldest_done) = self
                .model_fetch
                .downloads
                .iter()
                .position(|d| !d.state.is_pending())
            else {
                return;
            };
            let gone = self.model_fetch.downloads.remove(oldest_done);
            self.model_fetch.contents.remove(&gone.id);
        }
    }

    fn cmd_model_fetch_list(&self) -> Value {
        let items: Vec<Value> = self
            .model_fetch
            .downloads
            .iter()
            .map(download_json)
            .collect();
        json!({ "downloads": items })
    }

    fn cmd_model_fetch_status(&self, params: &Value) -> Result<Value, EngineError> {
        let id = download_id(params)?;
        self.model_fetch
            .downloads
            .iter()
            .find(|d| d.id == id)
            .map(download_json)
            .ok_or_else(|| EngineError::InvalidParams(format!("no download with id {id}")))
    }

    fn cmd_model_fetch_approve(&mut self, params: &Value) -> Result<Value, EngineError> {
        let id = download_id(params)?;
        let add_source = crate::parse_bool_param(params, "add_source", false)?;
        let download = self
            .model_fetch
            .downloads
            .iter()
            .find(|d| d.id == id)
            .ok_or_else(|| EngineError::InvalidParams(format!("no download with id {id}")))?;
        if download.state != DownloadState::AwaitingApproval {
            return Err(EngineError::InvalidParams(format!(
                "download {id} is {}, not waiting for approval",
                download.state.as_str()
            )));
        }
        let listed = self
            .model_fetch
            .sources
            .iter()
            .any(|s| check_model_url(&download.url, std::slice::from_ref(s)).is_ok());
        if !listed {
            if !add_source {
                return Err(EngineError::InvalidParams(format!(
                    "`{}` is not a model source; approve with `add_source` to add it",
                    download.host
                )));
            }
            if self.model_fetch.sources.len() >= MAX_MODEL_SOURCES {
                return Err(EngineError::InvalidParams(format!(
                    "at most {MAX_MODEL_SOURCES} sources are allowed"
                )));
            }
            let source = ModelSource::parse(&download.host).map_err(EngineError::InvalidParams)?;
            self.model_fetch.sources.push(source);
        }
        let Some(download) = self.download_mut(id) else {
            return Err(EngineError::InvalidParams(format!(
                "no download with id {id}"
            )));
        };
        download.state = DownloadState::Approved;
        let out = download_json(download);
        self.request_host(HostRequest::ModelFetch { id });
        Ok(out)
    }

    fn cmd_model_fetch_reject(&mut self, params: &Value) -> Result<Value, EngineError> {
        let id = download_id(params)?;
        let download = self
            .download_mut(id)
            .ok_or_else(|| EngineError::InvalidParams(format!("no download with id {id}")))?;
        if !matches!(
            download.state,
            DownloadState::AwaitingApproval | DownloadState::Approved
        ) {
            return Err(EngineError::InvalidParams(format!(
                "download {id} is {}, so it cannot be refused",
                download.state.as_str()
            )));
        }
        download.state = DownloadState::Rejected;
        Ok(download_json(download))
    }

    fn cmd_model_sources_list(&self) -> Value {
        json!({
            "sources": self.model_fetch.sources.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "defaults": default_model_source_entries(),
        })
    }

    fn cmd_model_sources_set(&mut self, params: &Value) -> Result<Value, EngineError> {
        let entries = params
            .get("sources")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                EngineError::InvalidParams("missing array parameter `sources`".into())
            })?;
        let strings: Vec<&str> = entries
            .iter()
            .map(|v| {
                v.as_str().ok_or_else(|| {
                    EngineError::InvalidParams("every source must be a string".into())
                })
            })
            .collect::<Result<_, _>>()?;
        self.model_fetch.sources =
            parse_model_sources(&strings).map_err(EngineError::InvalidParams)?;
        Ok(self.cmd_model_sources_list())
    }
}

fn download_id(params: &Value) -> Result<u64, EngineError> {
    params
        .get("id")
        .and_then(Value::as_u64)
        .filter(|id| *id > 0)
        .ok_or_else(|| EngineError::InvalidParams("missing positive integer `id`".into()))
}

/// The host part of an address, for checking an unlisted site's address on
/// its own. Returns an empty string when there is none, which no check passes.
fn url_host_for_listing(url: &str) -> String {
    let rest = url.trim();
    let rest = rest
        .get(..8)
        .filter(|head| head.eq_ignore_ascii_case("https://"))
        .and_then(|_| rest.get(8..))
        .unwrap_or_default();
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = rest.get(..end).unwrap_or_default();
    let host = authority.strip_suffix(":443").unwrap_or(authority);
    host.to_ascii_lowercase()
}

/// What agents and the card see of a download: never the file's text.
fn download_json(d: &ModelDownload) -> Value {
    let mut out = json!({
        "id": d.id,
        "url": d.url,
        "host": d.host,
        "reason": d.reason,
        "listed": d.listed,
        "status": d.state.as_str(),
    });
    match &d.state {
        DownloadState::Done(file) => {
            out["file_name"] = json!(file.file_name);
            out["final_url"] = json!(file.final_url);
            out["kind"] = json!(file.kind.as_str());
            out["bytes"] = json!(file.bytes);
            out["sha256"] = json!(file.sha256);
        }
        DownloadState::Failed(error) => out["error"] = json!(error),
        _ => {}
    }
    if let Some(summary) = &d.summary {
        out["summary"] = summary.clone();
    }
    out
}
