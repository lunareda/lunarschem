// SPDX-License-Identifier: GPL-3.0-or-later
//! Model downloads in the browser (ADR 0031). A page cannot fetch from other
//! sites, so a download the user allowed on its card goes to the Local Bridge
//! (`POST /v1/models/fetch` on `ferroschem-cli sim-bridge`), which applies the
//! same checks as the desktop app and sends the file back. Without a bridge
//! the user downloads the file in the browser and drops it in.

use ferroschem_core::sha256_hex;
use ferroschem_engine::base64;
use ferroschem_engine::library::fetch::{
    DownloadKind, DownloadedModel, ModelDownloadJob, sniff_download,
};
use ferroschem_ui_egui::{FerroSchemUi, MODEL_DOWNLOAD_NEEDS_DESKTOP};
use serde_json::{Value, json};

use super::{WebSimAction, WebSimHost};

/// Most bytes of downloaded model files kept in the page at once.
const MAX_KEPT_MODEL_BYTES: usize = 64 * 1024 * 1024;

impl WebSimHost {
    /// Route [`ferroschem_ui_egui::PlatformRequest::ModelFetch`] to the Local
    /// Bridge, or answer at once that the file has to be dropped in.
    pub fn dispatch_model_fetch(&mut self, ui: &mut FerroSchemUi, job: &ModelDownloadJob) {
        match self.bridge_ready(ui) {
            Ok((bridge_url, token)) => {
                let sources: Vec<String> = job.sources.iter().map(ToString::to_string).collect();
                self.emit_action(WebSimAction::FetchModel {
                    id: job.id,
                    request_json: json!({ "url": job.url, "sources": sources }).to_string(),
                    bridge_url,
                    token,
                });
            }
            Err(_) => ui.deliver_model_download(
                job.id,
                Err(format!(
                    "{MODEL_DOWNLOAD_NEEDS_DESKTOP}, or start the Local Bridge \
                     (`ferroschem-cli sim-bridge`) and choose it in the simulation settings"
                )),
            ),
        }
    }

    /// A file a bridge download brought in, by its SHA-256.
    #[must_use]
    pub fn downloaded_model_bytes(&self, sha256: &str) -> Option<&[u8]> {
        self.model_files.get(sha256).map(Vec::as_slice)
    }

    /// Keep a downloaded file in the page, dropping the oldest ones past the limit.
    pub(super) fn keep_model_file(&mut self, sha256: String, bytes: Vec<u8>) {
        self.model_files.insert(sha256, bytes);
        while self.model_files.values().map(Vec::len).sum::<usize>() > MAX_KEPT_MODEL_BYTES {
            let Some(first) = self.model_files.keys().next().cloned() else {
                break;
            };
            self.model_files.remove(&first);
        }
    }
}

/// Read the bridge's answer and check it again here: the file must match its
/// hash and be a text model file or a zip archive within its size limit.
///
/// # Errors
/// The answer is not the bridge's, or the file fails a check.
pub fn parse_bridge_model_answer(body: &str) -> Result<(DownloadedModel, Vec<u8>), String> {
    let json: Value =
        serde_json::from_str(body).map_err(|e| format!("invalid sim-bridge answer: {e}"))?;
    let text = |key: &str| {
        json.get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("the sim-bridge answer has no `{key}`"))
    };
    let encoded = text("content_base64")?;
    if encoded.len() > MAX_KEPT_MODEL_BYTES.saturating_mul(4) / 3 + 16 {
        return Err("the downloaded file is too large".to_owned());
    }
    let bytes = base64::decode(&encoded).map_err(|e| format!("invalid sim-bridge file: {e}"))?;
    let sha256 = sha256_hex(&bytes);
    if sha256 != text("sha256")? {
        return Err("the downloaded file does not match its hash".to_owned());
    }
    let kind = sniff_download(&bytes);
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if !matches!(kind, DownloadKind::Text | DownloadKind::Zip)
        || kind.size_limit().is_none_or(|limit| size > limit)
    {
        return Err("the downloaded file is not a model file within the size limit".to_owned());
    }
    let model = DownloadedModel {
        final_url: text("final_url")?,
        file_name: text("file_name")?,
        path: text("path")?,
        kind,
        bytes: size,
        sha256,
    };
    Ok((model, bytes))
}
