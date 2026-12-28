// SPDX-License-Identifier: GPL-3.0-or-later
//! Native desktop BYOA assistant runtime: non-blocking HTTP worker (`ureq`),
//! OS keychain secret storage (`keyring`), and frame-safe response pumping
//! (M6 Phase 4, ADR 0007).
//!
//! Neither `ureq` nor `keyring` is touched unless `show_ai_features` is enabled
//! and `LunarSchemUi` explicitly emits a `PlatformRequest::Assistant*` intent.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::Duration;

use lunarschem_assistant::acp::{AcpEvent, FormReply};
use lunarschem_assistant::local::LocalDetection;
use lunarschem_assistant::{
    AssistantError, ChatTransport, HttpRequest, HttpResponse, SecretStore, SecretString,
};
use lunarschem_engine::LongRun;
use lunarschem_ui_egui::LunarSchemUi;

use crate::hosts::agent_host::AgentProcess;
use crate::hosts::long_runs::LongRuns;

/// OS keychain service identifier under which LunarSchem stores BYOA API keys.
pub(crate) const KEYRING_SERVICE_NAME: &str = "org.lunareda.lunarschem.assistant";
/// Hard cap (4 MiB) on a single LLM HTTP response body to prevent OOM on hostile replies.
pub(crate) const MAX_ASSISTANT_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;
const HTTP_CONNECT_TIMEOUT_SECS: u64 = 15;
/// An answer comes in one piece, which takes a reasoning model or one on a laptop minutes. The
/// user can stop waiting at any time.
const HTTP_GLOBAL_TIMEOUT_SECS: u64 = 600;
/// The chat waits for one request; the others are ones the user stopped, which end by themselves.
const MAX_IN_FLIGHT_HTTP: usize = 16;
const REPLY_CHANNEL_BOUND: usize = 16;
const MAX_SLOT_NAME_LEN: usize = 128;

/// OS-keychain-backed [`SecretStore`] using `keyring` (MIT/Apache-2.0).
///
/// Zero-sized and completely lazy: constructing `KeyringSecretStore` performs no
/// OS keychain calls until `get_secret`, `set_secret`, or `delete_secret` is invoked.
#[derive(Debug, Default)]
pub(crate) struct KeyringSecretStore;

impl KeyringSecretStore {
    fn entry(slot: &str) -> Result<keyring::Entry, AssistantError> {
        let trimmed = slot.trim();
        if trimmed.is_empty() || trimmed.len() > MAX_SLOT_NAME_LEN {
            return Err(AssistantError::SecretStore(
                "secret slot name must be 1..=128 non-blank characters".into(),
            ));
        }
        keyring::Entry::new(KEYRING_SERVICE_NAME, trimmed).map_err(|e| {
            AssistantError::SecretStore(format!("keychain entry error for `{trimmed}`: {e}"))
        })
    }
}

impl SecretStore for KeyringSecretStore {
    fn get_secret(&self, slot: &str) -> Result<Option<SecretString>, AssistantError> {
        let entry = Self::entry(slot)?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(SecretString::new(secret))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(AssistantError::SecretStore(format!(
                "keychain lookup failed for `{slot}`: {err}"
            ))),
        }
    }

    fn set_secret(&mut self, slot: &str, value: &SecretString) -> Result<(), AssistantError> {
        if value.is_blank() {
            return Err(AssistantError::SecretStore(
                "API key must not be empty".into(),
            ));
        }
        let entry = Self::entry(slot)?;
        entry.set_password(value.expose()).map_err(|err| {
            AssistantError::SecretStore(format!("keychain save failed for `{slot}`: {err}"))
        })
    }

    fn delete_secret(&mut self, slot: &str) -> Result<(), AssistantError> {
        let entry = Self::entry(slot)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(AssistantError::SecretStore(format!(
                "keychain delete failed for `{slot}`: {err}"
            ))),
        }
    }
}

/// Validate that an assistant endpoint URL uses `http://` or `https://` with a non-empty host.
pub(crate) fn validate_http_url(url: &str) -> Result<&str, AssistantError> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| {
            AssistantError::Transport("endpoint URL must start with http:// or https://".into())
        })?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return Err(AssistantError::Transport(
            "endpoint URL is missing a host".into(),
        ));
    }
    Ok(trimmed)
}

/// Synchronous native HTTP transport backed by `ureq` v3 (`rustls` + bounded body reads).
pub(crate) struct UreqTransport {
    agent: ureq::Agent,
    max_response_bytes: u64,
}

/// Why a request failed, in plain words where the library's own are cryptic.
fn transport_error(what: &str, error: &ureq::Error) -> AssistantError {
    AssistantError::Transport(match error {
        ureq::Error::Timeout(ureq::Timeout::Global) => format!(
            "the model did not answer within {} minutes",
            HTTP_GLOBAL_TIMEOUT_SECS / 60
        ),
        ureq::Error::Timeout(_) => "the model's server did not answer".to_owned(),
        other => format!("{what}: {other}"),
    })
}

impl UreqTransport {
    pub(crate) fn new() -> Self {
        Self::with_max_response_bytes(MAX_ASSISTANT_RESPONSE_BYTES)
    }

    pub(crate) fn with_max_response_bytes(max_response_bytes: u64) -> Self {
        let config = ureq::Agent::config_builder()
            .tls_config(lunarschem_https::tls_config())
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(HTTP_CONNECT_TIMEOUT_SECS)))
            .timeout_global(Some(Duration::from_secs(HTTP_GLOBAL_TIMEOUT_SECS)))
            .build();
        Self {
            agent: config.into(),
            max_response_bytes,
        }
    }
}

impl ChatTransport for UreqTransport {
    fn send(&mut self, request: HttpRequest) -> Result<HttpResponse, AssistantError> {
        let url = validate_http_url(&request.url)?;
        let mut req = self.agent.post(url);
        for header in &request.headers {
            req = req.header(&header.name, &header.value);
        }

        let response = req
            .send(request.body.as_str())
            .map_err(|e| transport_error("HTTP request failed", &e))?;

        let status = response.status().as_u16();
        let mut body_bytes = Vec::new();
        response
            .into_body()
            .into_reader()
            .take(self.max_response_bytes.saturating_add(1))
            .read_to_end(&mut body_bytes)
            .map_err(|e| transport_error("failed reading HTTP body", &ureq::Error::from(e)))?;

        if (body_bytes.len() as u64) > self.max_response_bytes {
            return Err(AssistantError::Transport(format!(
                "HTTP response body exceeded {} byte limit",
                self.max_response_bytes
            )));
        }

        let body = String::from_utf8(body_bytes).map_err(|e| {
            AssistantError::Transport(format!("HTTP response body is not valid UTF-8: {e}"))
        })?;
        Ok(HttpResponse { status, body })
    }
}

struct AssistantHttpReply {
    request_id: u64,
    result: Result<HttpResponse, String>,
}

struct LocalDetectionReply {
    request_id: u64,
    result: Result<LocalDetection, String>,
}

/// RAII guard ensuring `in_flight` decrements even if a worker exits early.
struct InFlightGuard(Arc<AtomicUsize>);

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Non-blocking desktop runtime for BYOA assistant HTTP workers and OS keychain secrets.
pub(crate) struct DesktopAssistantHost {
    secrets: Box<dyn SecretStore>,
    reply_tx: SyncSender<AssistantHttpReply>,
    reply_rx: Receiver<AssistantHttpReply>,
    detect_tx: SyncSender<LocalDetectionReply>,
    detect_rx: Receiver<LocalDetectionReply>,
    in_flight: Arc<AtomicUsize>,
    /// Programs that the assistant started, by the id of their request.
    runs: LongRuns<()>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// The coding assistant the user started, if any; at most one at a time.
    agent: Option<AgentProcess>,
}

impl DesktopAssistantHost {
    /// Production host backed by [`KeyringSecretStore`] (lazy; no OS calls until requested).
    pub(crate) fn new_with_keychain(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self::with_secret_store(Box::new(KeyringSecretStore), wake)
    }

    /// Host with an injected [`SecretStore`] (used by tests to avoid touching the OS keychain).
    pub(crate) fn with_secret_store(
        secrets: Box<dyn SecretStore>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (reply_tx, reply_rx) = mpsc::sync_channel(REPLY_CHANNEL_BOUND);
        let (detect_tx, detect_rx) = mpsc::sync_channel(REPLY_CHANNEL_BOUND);
        Self {
            secrets,
            reply_tx,
            reply_rx,
            detect_tx,
            detect_rx,
            in_flight: Arc::new(AtomicUsize::new(0)),
            runs: LongRuns::default(),
            wake: Arc::new(wake),
            agent: None,
        }
    }

    /// Install the `egui::Context::request_repaint` wake hook once the native window initializes.
    pub(crate) fn set_wake(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.wake = Arc::new(wake);
    }

    /// Spawn a bounded background HTTP worker thread for one [`HttpRequest`].
    pub(crate) fn dispatch_http(
        &self,
        request_id: u64,
        request: HttpRequest,
    ) -> Result<(), String> {
        let mut current = self.in_flight.load(Ordering::Acquire);
        loop {
            if current >= MAX_IN_FLIGHT_HTTP {
                return Err(format!(
                    "too many concurrent assistant requests (limit {MAX_IN_FLIGHT_HTTP})"
                ));
            }
            match self.in_flight.compare_exchange(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(actual) => current = actual,
            }
        }

        let guard = InFlightGuard(Arc::clone(&self.in_flight));
        let tx = self.reply_tx.clone();
        let wake = Arc::clone(&self.wake);

        let spawn = thread::Builder::new()
            .name("lunarschem-ai-http".into())
            .spawn(move || {
                let _guard = guard;
                let mut transport = UreqTransport::new();
                let result = transport.send(request).map_err(|e| e.to_string());
                let _ = tx.send(AssistantHttpReply { request_id, result });
                wake();
            });

        if let Err(err) = spawn {
            return Err(format!("failed to spawn assistant HTTP worker: {err}"));
        }
        Ok(())
    }

    /// Run a program that the assistant started; what comes of it arrives through
    /// [`Self::pump_responses`].
    pub(crate) fn start_run(&mut self, request_id: u64, run: LongRun) {
        let wake = Arc::clone(&self.wake);
        self.runs.start(request_id, (), run, move || wake());
    }

    /// End the programs of a turn that was stopped.
    pub(crate) fn stop_runs(&self) {
        self.runs.stop_all();
    }

    /// Look for local AI tools on a background thread; the result arrives through
    /// [`Self::pump_responses`]. The UI allows one look-up at a time.
    pub(crate) fn detect_local(&self, request_id: u64) -> Result<(), String> {
        let tx = self.detect_tx.clone();
        let wake = Arc::clone(&self.wake);
        let keys = self.saved_runner_keys();
        thread::Builder::new()
            .name("lunarschem-ai-detect".into())
            .spawn(move || {
                let result = crate::hosts::local_tools_host::detect_local_tools(&keys);
                let _ = tx.send(LocalDetectionReply { request_id, result });
                wake();
            })
            .map(|_| ())
            .map_err(|err| format!("failed to start the look-up for local tools: {err}"))
    }

    /// Keys the user saved in LunarSchem for runners that ask for one. Only
    /// each runner's own slot is read, so no online key reaches a runner.
    fn saved_runner_keys(&self) -> crate::hosts::local_tools_host::RunnerKeys {
        let Ok(catalog) = lunarschem_assistant::local::LocalCatalog::builtin() else {
            return Default::default();
        };
        catalog
            .runners
            .iter()
            .filter_map(|runner| {
                let slot = format!(
                    "{}{}",
                    lunarschem_assistant::providers::RUNNER_KEY_SLOT_PREFIX,
                    runner.id
                );
                let key = self.secrets.get_secret(&slot).ok().flatten()?;
                (!key.is_blank()).then(|| (runner.id.clone(), key))
            })
            .collect()
    }

    /// Deliver all completed HTTP replies into `ui` without blocking the frame loop.
    pub(crate) fn pump_responses(&mut self, ui: &mut LunarSchemUi) -> usize {
        let mut handled = 0_usize;
        for _ in 0..REPLY_CHANNEL_BOUND {
            let Ok(reply) = self.reply_rx.try_recv() else {
                break;
            };
            handled += 1;
            ui.handle_assistant_http_response(reply.request_id, reply.result);
        }
        while let Some((request_id, (), done)) = self.runs.finished() {
            handled += 1;
            ui.handle_assistant_run(request_id, done);
        }
        while let Ok(reply) = self.detect_rx.try_recv() {
            handled += 1;
            ui.handle_local_detection(reply.request_id, reply.result);
        }
        if let Some(agent) = self.agent.as_mut() {
            let events = agent.pump();
            if !events.is_empty() {
                handled += 1;
                if events.iter().any(|e| matches!(e, AcpEvent::Stopped(_))) {
                    self.agent = None;
                }
                ui.handle_agent_events(events);
            }
        }
        handled
    }

    /// Start coding assistant `assistant_id`, replacing any running one. It
    /// works in `working_dir`, or the home folder when no schematic is open.
    pub(crate) fn start_agent(
        &mut self,
        assistant_id: &str,
        working_dir: Option<&str>,
        control_discovery: Option<&Path>,
    ) -> Result<(), String> {
        self.agent = None;
        let cwd = working_dir
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(home_dir)
            .or_else(|| std::env::current_dir().ok())
            .ok_or_else(|| "no folder to start the assistant in".to_owned())?;
        let agent = AgentProcess::start(
            assistant_id,
            &cwd,
            control_discovery,
            Arc::clone(&self.wake),
        )?;
        self.agent = Some(agent);
        Ok(())
    }

    pub(crate) fn agent_prompt(&mut self, text: &str) -> Result<(), String> {
        self.agent
            .as_mut()
            .ok_or_else(|| "the coding assistant is not running".to_owned())?
            .prompt(text)
    }

    pub(crate) fn agent_set_model(&mut self, model_id: &str) -> Result<(), String> {
        self.agent
            .as_mut()
            .ok_or_else(|| "the coding assistant is not running".to_owned())?
            .set_model(model_id)
    }

    pub(crate) fn agent_cancel(&mut self) {
        if let Some(agent) = self.agent.as_mut() {
            agent.cancel();
        }
    }

    pub(crate) fn agent_permission(&mut self, request_key: &str, option_id: Option<&str>) {
        if let Some(agent) = self.agent.as_mut() {
            agent.answer_permission(request_key, option_id);
        }
    }

    pub(crate) fn agent_form_answer(&mut self, request_key: &str, reply: &FormReply) {
        if let Some(agent) = self.agent.as_mut() {
            agent.answer_form(request_key, reply);
        }
    }

    /// Stop the coding assistant's process, if one runs.
    pub(crate) fn stop_agent(&mut self) {
        self.agent = None;
    }

    pub(crate) fn load_secret(&self, slot: &str) -> Result<Option<SecretString>, String> {
        self.secrets.get_secret(slot).map_err(|e| e.to_string())
    }

    pub(crate) fn save_secret(&mut self, slot: &str, secret: &SecretString) -> Result<(), String> {
        self.secrets
            .set_secret(slot, secret)
            .map_err(|e| e.to_string())
    }

    pub(crate) fn delete_secret(&mut self, slot: &str) -> Result<(), String> {
        self.secrets.delete_secret(slot).map_err(|e| e.to_string())
    }
}

fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
}

#[cfg(test)]
mod tests;
