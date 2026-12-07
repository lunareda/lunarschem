// SPDX-License-Identifier: GPL-3.0-or-later
//! Native desktop BYOA assistant runtime: non-blocking HTTP worker (`ureq`),
//! OS keychain secret storage (`keyring`), and frame-safe response pumping
//! (M6 Phase 4, ADR 0007).
//!
//! Neither `ureq` nor `keyring` is touched unless `show_ai_features` is enabled
//! and `FerroSchemUi` explicitly emits a `PlatformRequest::Assistant*` intent.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::Duration;

use ferroschem_assistant::{
    AssistantError, ChatTransport, HttpRequest, HttpResponse, SecretStore, SecretString,
};
use ferroschem_ui_egui::FerroSchemUi;

/// OS keychain service identifier under which FerroSchem stores BYOA API keys.
pub(crate) const KEYRING_SERVICE_NAME: &str = "org.ferroeda.ferroschem.assistant";
/// Hard cap (4 MiB) on a single LLM HTTP response body to prevent OOM on hostile replies.
pub(crate) const MAX_ASSISTANT_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;
const HTTP_CONNECT_TIMEOUT_SECS: u64 = 15;
const HTTP_GLOBAL_TIMEOUT_SECS: u64 = 60;
const MAX_IN_FLIGHT_HTTP: usize = 4;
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

impl UreqTransport {
    pub(crate) fn new() -> Self {
        Self::with_max_response_bytes(MAX_ASSISTANT_RESPONSE_BYTES)
    }

    pub(crate) fn with_max_response_bytes(max_response_bytes: u64) -> Self {
        let config = ureq::Agent::config_builder()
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
            .map_err(|e| AssistantError::Transport(format!("HTTP request failed: {e}")))?;

        let status = response.status().as_u16();
        let mut body_bytes = Vec::new();
        response
            .into_body()
            .into_reader()
            .take(self.max_response_bytes.saturating_add(1))
            .read_to_end(&mut body_bytes)
            .map_err(|e| AssistantError::Transport(format!("failed reading HTTP body: {e}")))?;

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
    in_flight: Arc<AtomicUsize>,
    wake: Arc<dyn Fn() + Send + Sync>,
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
        Self {
            secrets,
            reply_tx,
            reply_rx,
            in_flight: Arc::new(AtomicUsize::new(0)),
            wake: Arc::new(wake),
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
            .name("ferroschem-ai-http".into())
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

    /// Deliver all completed HTTP replies into `ui` without blocking the frame loop.
    pub(crate) fn pump_responses(&self, ui: &mut FerroSchemUi) -> usize {
        let mut handled = 0_usize;
        for _ in 0..REPLY_CHANNEL_BOUND {
            let Ok(reply) = self.reply_rx.try_recv() else {
                break;
            };
            handled += 1;
            ui.handle_assistant_http_response(reply.request_id, reply.result);
        }
        handled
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

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    use ferroschem_assistant::{MemorySecretStore, ProviderKind};
    use ferroschem_ui_egui::PlatformRequest;
    use serde_json::{Value, json};

    use super::*;
    use crate::platform_io::{FileDialogProvider, process_platform_requests};
    use crate::python_host::DesktopPythonHost;
    use crate::sim_host::DesktopSimHost;

    struct NoopDialogs;

    impl FileDialogProvider for NoopDialogs {
        fn pick_open_file(&self) -> Option<std::path::PathBuf> {
            None
        }

        fn pick_library_folder(&self) -> Option<std::path::PathBuf> {
            None
        }

        fn pick_save_file(
            &self,
            _suggested_name: &str,
            _is_symbol: bool,
        ) -> Option<std::path::PathBuf> {
            None
        }

        fn pick_export_netlist(
            &self,
            _format: ferroschem_ui_egui::NetlistExportFormat,
            _suggested_name: &str,
        ) -> Option<std::path::PathBuf> {
            None
        }

        fn pick_open_raw(&self) -> Option<std::path::PathBuf> {
            None
        }

        fn pick_save_raw(&self, _suggested_name: &str) -> Option<std::path::PathBuf> {
            None
        }

        fn pick_save_plot(&self, _suggested_name: &str, _mime: &str) -> Option<std::path::PathBuf> {
            None
        }

        fn pick_open_python_script(&self) -> Option<std::path::PathBuf> {
            None
        }

        fn pick_open_script_file(&self) -> Option<std::path::PathBuf> {
            None
        }
    }

    struct CapturedRequest {
        headers_lower: Vec<(String, String)>,
        body: String,
    }

    type MockServerHandle = thread::JoinHandle<Result<Vec<CapturedRequest>, String>>;

    /// Minimal loopback HTTP/1.1 mock server handling a fixed list of `(status, json_body)` replies.
    fn spawn_mock_http_server(
        responses: Vec<(u16, String)>,
    ) -> Result<(String, MockServerHandle), String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let url = format!("http://{addr}/v1/chat/completions");

        let handle = thread::spawn(move || -> Result<Vec<CapturedRequest>, String> {
            let mut captured = Vec::with_capacity(responses.len());
            for (status, resp_body) in responses {
                let (mut stream, _) = listener.accept().map_err(|e| e.to_string())?;
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .map_err(|e| e.to_string())?;

                let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
                let mut request_line = String::new();
                reader
                    .read_line(&mut request_line)
                    .map_err(|e| e.to_string())?;

                let mut headers_lower = Vec::new();
                let mut content_len = 0_usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).map_err(|e| e.to_string())?;
                    let trimmed = line.trim_end_matches(['\r', '\n']);
                    if trimmed.is_empty() {
                        break;
                    }
                    if let Some((name, val)) = trimmed.split_once(':') {
                        let lower_name = name.trim().to_ascii_lowercase();
                        let trimmed_val = val.trim().to_owned();
                        if lower_name == "content-length" {
                            content_len = trimmed_val.parse::<usize>().unwrap_or(0);
                        }
                        headers_lower.push((lower_name, trimmed_val));
                    }
                }

                let mut body_buf = vec![0_u8; content_len];
                reader
                    .read_exact(&mut body_buf)
                    .map_err(|e| e.to_string())?;
                let body = String::from_utf8(body_buf).map_err(|e| e.to_string())?;
                captured.push(CapturedRequest {
                    headers_lower,
                    body,
                });

                let reason = match status {
                    200 => "OK",
                    401 => "Unauthorized",
                    _ => "Error",
                };
                let raw = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                stream
                    .write_all(raw.as_bytes())
                    .map_err(|e| e.to_string())?;
                stream.flush().map_err(|e| e.to_string())?;
            }
            Ok(captured)
        });

        Ok((url, handle))
    }

    #[test]
    fn ureq_transport_rejects_non_http_schemes_and_oversized_bodies() -> Result<(), String> {
        let mut transport = UreqTransport::with_max_response_bytes(32);
        let bad = transport.send(HttpRequest {
            url: "file:///etc/passwd".into(),
            headers: Vec::new(),
            body: "{}".into(),
        });
        assert!(bad.is_err());

        let (url, server) = spawn_mock_http_server(vec![(200, "x".repeat(64))])?;
        let oversized = transport.send(HttpRequest {
            url,
            headers: Vec::new(),
            body: "{}".into(),
        });
        let _ = server.join();
        assert!(oversized.is_err());
        Ok(())
    }

    #[test]
    fn desktop_assistant_e2e_http_tool_loop_stages_approves_and_undoes_in_one_step()
    -> Result<(), String> {
        let tool_round_body = json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [{
                        "id": "call_add_wire_1",
                        "type": "function",
                        "function": {
                            "name": "sch_wire_add",
                            "arguments": "{\"a\":[0,0],\"b\":[60,0],\"lab\":\"VOUT\"}"
                        }
                    }]
                }
            }]
        })
        .to_string();

        let final_reply_body = json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "Proposed adding wire VOUT for your review."
                }
            }]
        })
        .to_string();

        let (url, server) =
            spawn_mock_http_server(vec![(200, tool_round_body), (200, final_reply_body)])?;

        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_clone = Arc::clone(&wakes);
        let mut host = DesktopAssistantHost::with_secret_store(
            Box::new(MemorySecretStore::new()),
            move || {
                wakes_clone.fetch_add(1, Ordering::AcqRel);
            },
        );

        let mut ui = FerroSchemUi::new();
        ui.new_schematic();
        assert!(!ui.show_ai_features);
        assert!(ui.pending_platform_requests().is_empty());

        // Enable AI features, configure BYOA loopback endpoint, and save API key through host store.
        ui.set_show_ai_features(true);
        ui.assistant.session.config.provider = ProviderKind::OpenAiCompatible;
        ui.assistant.session.config.endpoint_url = url;
        ui.assistant.session.config.model = "local-test-model".to_owned();
        ui.save_assistant_api_key(SecretString::new("sk-e2e-test-key"));
        assert!(matches!(
            ui.pending_platform_requests(),
            [PlatformRequest::AssistantSecretSave { .. }]
        ));
        let mut lib_dirs = Vec::new();
        let sim_host = DesktopSimHost::new(|| {});
        let python_host = DesktopPythonHost::new(|| {});
        assert_eq!(
            process_platform_requests(
                &mut ui,
                &mut lib_dirs,
                &NoopDialogs,
                &mut host,
                &sim_host,
                &python_host,
                None,
            ),
            None
        );

        // Verify secret persists in host SecretStore across a fresh UI session (simulating restart).
        let mut fresh_ui = FerroSchemUi::new();
        fresh_ui.set_show_ai_features(true);
        fresh_ui.toggle_assistant_panel(); // emits AssistantSecretLoad
        assert!(matches!(
            fresh_ui.pending_platform_requests(),
            [PlatformRequest::AssistantSecretLoad { .. }]
        ));
        assert_eq!(
            process_platform_requests(
                &mut fresh_ui,
                &mut lib_dirs,
                &NoopDialogs,
                &mut host,
                &sim_host,
                &python_host,
                None,
            ),
            None
        );
        assert!(fresh_ui.assistant.has_api_key());

        // Send user prompt -> spawns real background ureq HTTP worker -> 2 rounds -> staged proposal.
        ui.assistant.prompt_draft = "Add a wire named VOUT from (0,0) to (60,0).".to_owned();
        let _req_id = ui.send_assistant_prompt()?;
        assert_eq!(
            process_platform_requests(
                &mut ui,
                &mut lib_dirs,
                &NoopDialogs,
                &mut host,
                &sim_host,
                &python_host,
                None,
            ),
            None
        );

        let deadline = Instant::now() + Duration::from_secs(10);
        while ui.assistant.is_busy() && Instant::now() < deadline {
            if host.pump_responses(&mut ui) > 0 {
                assert_eq!(
                    process_platform_requests(
                        &mut ui,
                        &mut lib_dirs,
                        &NoopDialogs,
                        &mut host,
                        &sim_host,
                        &python_host,
                        None,
                    ),
                    None
                );
            }
            thread::sleep(Duration::from_millis(2));
        }

        assert!(
            !ui.assistant.is_busy(),
            "assistant turn timed out; error={:?}",
            ui.assistant.last_error
        );
        assert_eq!(ui.assistant.last_error, None);
        assert!(wakes.load(Ordering::Acquire) >= 2);

        // Verify HTTP requests received by the loopback server.
        let captured = server
            .join()
            .map_err(|_| "mock HTTP server thread panicked".to_owned())??;
        assert_eq!(captured.len(), 2);
        let auth_ok = captured[0]
            .headers_lower
            .iter()
            .any(|(k, v)| k == "authorization" && v == "Bearer sk-e2e-test-key");
        assert!(auth_ok, "expected Bearer token header on round 1");
        let round2_json: Value =
            serde_json::from_str(&captured[1].body).map_err(|e| e.to_string())?;
        assert!(
            round2_json.to_string().contains("\"staged\":true")
                || round2_json.to_string().contains("\\\"staged\\\":true"),
            "round 2 should include staged tool result: {}",
            captured[1].body
        );

        // Review-before-apply is true: schematic must still have 0 wires until explicitly approved!
        let wire_count_before = ui
            .session
            .execute("sch.wire.count", &Value::Null)
            .map_err(|e| e.to_string())?;
        assert_eq!(wire_count_before, json!(0));
        assert_eq!(ui.session.proposals().len(), 1);
        let proposal_id = ui.session.proposals()[0].id;
        assert_eq!(ui.session.proposals()[0].diff.added_wires.len(), 1);

        // Approve -> applies wire as 1 grouped undo step; single edit.undo reverts cleanly to 0 wires.
        ui.approve_proposal(proposal_id, false)?;
        assert!(ui.session.proposals().is_empty());
        let wire_count_after = ui
            .session
            .execute("sch.wire.count", &Value::Null)
            .map_err(|e| e.to_string())?;
        assert_eq!(wire_count_after, json!(1));

        ui.session
            .execute("edit.undo", &Value::Null)
            .map_err(|e| e.to_string())?;
        let wire_count_undone = ui
            .session
            .execute("sch.wire.count", &Value::Null)
            .map_err(|e| e.to_string())?;
        assert_eq!(wire_count_undone, json!(0));
        Ok(())
    }

    #[test]
    fn desktop_assistant_surfaces_non_2xx_http_errors_without_leaking_key() -> Result<(), String> {
        let (url, server) = spawn_mock_http_server(vec![(
            401,
            r#"{"error":{"message":"invalid api key"}}"#.to_owned(),
        )])?;
        let mut host =
            DesktopAssistantHost::with_secret_store(Box::new(MemorySecretStore::new()), || {});

        let mut ui = FerroSchemUi::new();
        ui.set_show_ai_features(true);
        ui.assistant.session.config.endpoint_url = url;
        ui.assistant.session.config.model = "local-model".to_owned();
        ui.save_assistant_api_key(SecretString::new("sk-top-secret-never-log"));
        let mut lib_dirs = Vec::new();
        let sim_host = DesktopSimHost::new(|| {});
        let python_host = DesktopPythonHost::new(|| {});
        assert_eq!(
            process_platform_requests(
                &mut ui,
                &mut lib_dirs,
                &NoopDialogs,
                &mut host,
                &sim_host,
                &python_host,
                None,
            ),
            None
        );

        ui.assistant.prompt_draft = "List nets".to_owned();
        let _ = ui.send_assistant_prompt()?;
        assert_eq!(
            process_platform_requests(
                &mut ui,
                &mut lib_dirs,
                &NoopDialogs,
                &mut host,
                &sim_host,
                &python_host,
                None,
            ),
            None
        );

        let deadline = Instant::now() + Duration::from_secs(5);
        while ui.assistant.is_busy() && Instant::now() < deadline {
            let _ = host.pump_responses(&mut ui);
            thread::sleep(Duration::from_millis(2));
        }

        let _ = server.join();
        assert!(!ui.assistant.is_busy());
        let err = ui.assistant.last_error.as_deref().unwrap_or("");
        assert!(err.contains("401"), "expected HTTP 401 error, got `{err}`");
        assert!(!err.contains("sk-top-secret-never-log"));
        Ok(())
    }
}
