// SPDX-License-Identifier: GPL-3.0-or-later
//! Downloads model files the user allowed on their approval cards (engine
//! `library/fetch.rs`, ADR 0031), on a worker thread, with `ureq` as the
//! HTTP client. The checks and the quarantine are the engine's
//! (`library/fetch/native.rs`).

use std::io::Read;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use lunarschem_engine::library::fetch::{
    FetchedModel, Fetcher, ModelDownloadJob, Reply, download_model, quarantine_dir,
};
use lunarschem_ui_egui::LunarSchemUi;

type Wake = Arc<Mutex<Box<dyn Fn() + Send + Sync>>>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(120);

/// A [`Fetcher`] over `ureq`, with redirects left to the engine's checks.
pub(crate) struct UreqFetcher {
    agent: ureq::Agent,
}

impl UreqFetcher {
    pub(crate) fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .tls_config(lunarschem_https::tls_config())
            .http_status_as_error(false)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(Some(TOTAL_TIMEOUT))
            .max_redirects(0)
            .user_agent("LunarSchem model download")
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

/// The desktop's model downloads under way.
pub(crate) struct DesktopModelFetchHost {
    tx: mpsc::Sender<(u64, Result<FetchedModel, String>)>,
    rx: mpsc::Receiver<(u64, Result<FetchedModel, String>)>,
    wake: Wake,
}

impl DesktopModelFetchHost {
    #[must_use]
    pub(crate) fn new(wake: Wake) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx, wake }
    }

    /// Start `job` on a worker thread.
    pub(crate) fn dispatch(&self, job: ModelDownloadJob) {
        let tx = self.tx.clone();
        let wake = Arc::clone(&self.wake);
        thread::spawn(move || {
            let result = match quarantine_dir() {
                Some(dir) => download_model(&job, &UreqFetcher::new(), &dir),
                None => Err("no folder for downloads was found on this computer".to_owned()),
            };
            let _ = tx.send((job.id, result));
            if let Ok(cb) = wake.lock() {
                cb();
            }
        });
    }

    /// Hand finished downloads to `ui`, returning how many there were.
    pub(crate) fn pump(&self, ui: &mut LunarSchemUi) -> usize {
        let mut count = 0usize;
        while let Ok((id, result)) = self.rx.try_recv() {
            ui.deliver_model_download(id, result);
            count = count.saturating_add(1);
        }
        count
    }
}
