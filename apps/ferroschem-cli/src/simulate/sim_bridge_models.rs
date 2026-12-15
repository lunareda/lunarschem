// SPDX-License-Identifier: GPL-3.0-or-later
//! `POST /v1/models/fetch` on `ferroschem-cli sim-bridge`: downloads a model
//! file the user allowed on its card in the web app, which cannot fetch from
//! other sites itself (ADR 0031).
//!
//! The request carries the address and the user's list of model sources. The
//! engine's checks apply here exactly as in the desktop app: https only, the
//! site and every redirect on the list, text or zip only, within the size
//! limits. The file is kept in this machine's quarantine folder and also sent
//! back, so the page can check it without reaching the disk.

use std::io::Read;
use std::time::Duration;

use ferroschem_engine::base64;
use ferroschem_engine::library::fetch::{
    Fetcher, ModelDownloadJob, Reply, download_model, parse_model_sources, quarantine_dir,
};
use serde_json::{Value, json};

/// A [`Fetcher`] over `ureq`, with redirects left to the engine's checks.
pub(crate) struct UreqFetcher {
    agent: ureq::Agent,
}

impl UreqFetcher {
    pub(crate) fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(120)))
            .max_redirects(0)
            .user_agent("FerroSchem model download")
            .build()
            .into();
        Self { agent }
    }
}

impl Fetcher for UreqFetcher {
    fn get(&self, url: &str, limit: u64) -> Result<Reply, String> {
        let response = self
            .agent
            .get(url)
            .call()
            .map_err(|e| format!("the site could not be reached: {e}"))?;
        let status = response.status().as_u16();
        if (300..400).contains(&status) {
            let location = response
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| format!("the site answered {status} without saying where to"))?;
            return Ok(Reply::Redirect(location.to_owned()));
        }
        let mut bytes = Vec::new();
        response
            .into_body()
            .into_reader()
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|e| format!("the download broke off: {e}"))?;
        Ok(Reply::Body { status, bytes })
    }
}

/// Answer one request body (`{ "url": string, "sources": [string] }`) with an
/// HTTP status, reason and JSON body.
pub(crate) fn handle_model_fetch_request(
    raw_body: &[u8],
    fetcher: &dyn Fetcher,
) -> (u16, &'static str, Value) {
    let bad = |msg: String| (400, "Bad Request", json!({ "error": msg }));
    let body: Value = match serde_json::from_slice(raw_body) {
        Ok(v) => v,
        Err(e) => return bad(format!("invalid JSON request body: {e}")),
    };
    let Some(url) = body.get("url").and_then(Value::as_str) else {
        return bad("missing string field `url`".to_owned());
    };
    let entries: Vec<&str> = body
        .get("sources")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let sources = match parse_model_sources(&entries) {
        Ok(sources) => sources,
        Err(e) => return bad(e),
    };
    let Some(dir) = quarantine_dir() else {
        return (
            503,
            "Service Unavailable",
            json!({ "error": "no folder for downloads was found on this computer" }),
        );
    };
    let job = ModelDownloadJob {
        id: 0,
        url: url.to_owned(),
        sources,
    };
    match download_model(&job, fetcher, &dir) {
        Ok(saved) => match std::fs::read(&saved.path) {
            Ok(bytes) => (
                200,
                "OK",
                json!({
                    "final_url": saved.final_url,
                    "file_name": saved.file_name,
                    "path": saved.path,
                    "kind": saved.kind.as_str(),
                    "bytes": saved.bytes,
                    "sha256": saved.sha256,
                    "content_base64": base64::encode(&bytes),
                }),
            ),
            Err(e) => (
                500,
                "Internal Server Error",
                json!({ "error": format!("cannot read the saved file: {e}") }),
            ),
        },
        Err(error) => (422, "Unprocessable Entity", json!({ "error": error })),
    }
}

#[cfg(test)]
mod tests;
