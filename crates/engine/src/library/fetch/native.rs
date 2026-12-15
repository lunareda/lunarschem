// SPDX-License-Identifier: GPL-3.0-or-later
//! The download itself, for hosts with a network and a disk (the desktop app
//! and the simulation bridge). Each host supplies its own HTTP client as a
//! [`Fetcher`]; the checks and the quarantine are the same for all of them.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use ferroschem_core::sha256_hex;

use super::policy::{
    DownloadKind, MAX_MODEL_ARCHIVE_BYTES, MAX_MODEL_REDIRECTS, check_model_url,
    download_file_name, resolve_redirect, sniff_download,
};
use super::{DownloadedModel, FetchedModel, ModelDownloadJob};

/// What one request returned.
pub enum Reply {
    /// A 3xx answer and its `Location`.
    Redirect(String),
    /// Any other answer. `bytes` holds at most the read limit plus one byte.
    Body { status: u16, bytes: Vec<u8> },
}

/// One `GET`, with redirects left to the caller. Tests use a made-up one.
pub trait Fetcher {
    /// Request `url`, reading at most `limit + 1` bytes of the answer.
    fn get(&self, url: &str, limit: u64) -> Result<Reply, String>;
}

/// Fetch `job` with `fetcher`, check the answer, and save it under `quarantine`.
///
/// # Errors
/// A sentence for the user and the agent saying why nothing was saved.
pub fn download_model(
    job: &ModelDownloadJob,
    fetcher: &dyn Fetcher,
    quarantine: &Path,
) -> Result<FetchedModel, String> {
    let mut url = job.url.clone();
    for _ in 0..=MAX_MODEL_REDIRECTS {
        let checked = check_model_url(&url, &job.sources).map_err(|why| {
            if url == job.url {
                why.to_string()
            } else {
                format!("the site sent the download on to {url}, and {why}")
            }
        })?;
        match fetcher.get(&checked.url, MAX_MODEL_ARCHIVE_BYTES)? {
            Reply::Redirect(location) => {
                url = resolve_redirect(&checked, &location).ok_or_else(|| {
                    "the site sent the download to an address that cannot be used".to_owned()
                })?;
            }
            Reply::Body { status, bytes } => {
                if status != 200 {
                    return Err(format!("the site answered {status} instead of the file"));
                }
                let saved = save(&checked.url, &checked.path, &bytes, quarantine)?;
                return Ok((saved, bytes));
            }
        }
    }
    Err(format!(
        "the site redirected the download more than {MAX_MODEL_REDIRECTS} times"
    ))
}

fn save(
    final_url: &str,
    path: &str,
    bytes: &[u8],
    quarantine: &Path,
) -> Result<DownloadedModel, String> {
    if bytes.is_empty() {
        return Err("the site sent an empty file".to_owned());
    }
    let kind = sniff_download(bytes);
    let limit = kind.size_limit().ok_or_else(|| match kind {
        DownloadKind::WebPage => "the site sent a web page instead of the file (often a sign-in \
                                  or terms page); download it in a browser and drop it in"
            .to_owned(),
        _ => "the file is not a text model file or a zip archive".to_owned(),
    })?;
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if size > limit {
        return Err(format!(
            "the file is larger than the {} MB allowed for a {} download",
            limit / (1024 * 1024),
            kind.as_str()
        ));
    }
    let sha256 = sha256_hex(bytes);
    let file_name = download_file_name(path, kind);
    let dir = quarantine.join(&sha256);
    fs::create_dir_all(&dir).map_err(|e| format!("cannot make the quarantine folder: {e}"))?;
    let target = dir.join(&file_name);
    // The folder is new and named by the file's hash, so nothing is replaced.
    fs::write(&target, bytes).map_err(|e| format!("cannot save the file: {e}"))?;
    Ok(DownloadedModel {
        final_url: final_url.to_owned(),
        file_name,
        path: target.display().to_string(),
        kind,
        bytes: size,
        sha256,
    })
}

/// Where downloads wait until they are checked: the app's data folder, then
/// `ferroschem/models/quarantine`.
#[must_use]
pub fn quarantine_dir() -> Option<PathBuf> {
    let var = |name| {
        env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(target_os = "windows") {
        var("LOCALAPPDATA").or_else(|| var("APPDATA"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library").join("Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local").join("share")))
    }?;
    Some(base.join("ferroschem").join("models").join("quarantine"))
}

#[cfg(test)]
mod tests;
