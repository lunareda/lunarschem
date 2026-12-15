// SPDX-License-Identifier: GPL-3.0-or-later
//! Browser BYOA assistant host: `wasm32` `fetch` transport bridge, ephemeral
//! in-memory secret storage, and frame-safe response channel (M6 Phase 4, ADR 0007).
//!
//! API keys stay strictly in ephemeral browser tab memory ([`MemorySecretStore`])
//! and are never written to `localStorage`, cookies, or schematic files.

use std::sync::{Arc, Mutex};

use ferroschem_assistant::local::LocalDetection;
use ferroschem_assistant::{
    HttpRequest, HttpResponse, MemorySecretStore, SecretStore, SecretString,
};
use ferroschem_ui_egui::FerroSchemUi;

/// Hard cap (4 MiB) on a single browser `fetch` LLM response body.
pub const MAX_WEB_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MAX_PENDING_REPLIES: usize = 16;

/// Validate that an assistant endpoint URL uses `http://` or `https://` with a non-empty host.
pub fn validate_web_http_url(url: &str) -> Result<&str, String> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| "endpoint URL must start with http:// or https://".to_owned())?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return Err("endpoint URL is missing a host".to_owned());
    }
    Ok(trimmed)
}

/// One completed asynchronous HTTP response delivered back to `WebApp::update`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebAssistantReply {
    pub request_id: u64,
    pub result: Result<HttpResponse, String>,
}

#[derive(Debug, Default)]
struct ChannelInner {
    replies: Vec<WebAssistantReply>,
    detections: Vec<(u64, Result<LocalDetection, String>)>,
    egui_ctx: Option<egui::Context>,
}

/// Shared reply queue waking `egui::Context` when browser `fetch` promises settle.
#[derive(Debug, Clone, Default)]
pub struct WebAssistantChannel {
    inner: Arc<Mutex<ChannelInner>>,
}

impl WebAssistantChannel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_context(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.egui_ctx = Some(ctx);
        }
    }

    pub fn push_reply(&self, request_id: u64, result: Result<HttpResponse, String>) {
        if let Ok(mut guard) = self.inner.lock() {
            if guard.replies.len() >= MAX_PENDING_REPLIES {
                guard.replies.remove(0);
            }
            guard.replies.push(WebAssistantReply { request_id, result });
            if let Some(ctx) = guard.egui_ctx.as_ref() {
                ctx.request_repaint();
            }
        }
    }

    /// Queue the result of a look-up for local tools and wake the frame loop.
    pub fn push_detection(&self, request_id: u64, result: Result<LocalDetection, String>) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.detections.truncate(MAX_PENDING_REPLIES - 1);
            guard.detections.push((request_id, result));
            if let Some(ctx) = guard.egui_ctx.as_ref() {
                ctx.request_repaint();
            }
        }
    }

    #[must_use]
    fn drain_detections(&self) -> Vec<(u64, Result<LocalDetection, String>)> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        std::mem::take(&mut guard.detections)
    }

    #[must_use]
    pub fn drain_replies(&self) -> Vec<WebAssistantReply> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        std::mem::take(&mut guard.replies)
    }
}

type CustomHttpDispatcher = Box<dyn Fn(u64, HttpRequest, WebAssistantChannel)>;

/// Host state managing ephemeral session secrets and non-blocking `fetch` replies in `ferroschem-web`.
pub struct WebAssistantHost {
    secrets: MemorySecretStore,
    channel: WebAssistantChannel,
    custom_dispatcher: Option<CustomHttpDispatcher>,
}

impl Default for WebAssistantHost {
    fn default() -> Self {
        Self::new()
    }
}

impl WebAssistantHost {
    #[must_use]
    pub fn new() -> Self {
        Self {
            secrets: MemorySecretStore::new(),
            channel: WebAssistantChannel::new(),
            custom_dispatcher: None,
        }
    }

    /// Construct a host with an injected async HTTP dispatcher (used in host-side unit tests).
    #[must_use]
    pub fn with_dispatcher(
        dispatcher: impl Fn(u64, HttpRequest, WebAssistantChannel) + 'static,
    ) -> Self {
        Self {
            secrets: MemorySecretStore::new(),
            channel: WebAssistantChannel::new(),
            custom_dispatcher: Some(Box::new(dispatcher)),
        }
    }

    #[must_use]
    pub fn channel(&self) -> WebAssistantChannel {
        self.channel.clone()
    }

    pub fn set_context(&self, ctx: egui::Context) {
        self.channel.set_context(ctx);
    }

    /// Dispatch one outgoing HTTP POST request via browser `fetch` (on `wasm32`) or an injected test dispatcher.
    pub fn dispatch_http(&self, request_id: u64, request: HttpRequest) {
        if let Err(err) = validate_web_http_url(&request.url) {
            self.channel.push_reply(request_id, Err(err));
            return;
        }
        if let Some(dispatcher) = self.custom_dispatcher.as_ref() {
            dispatcher(request_id, request, self.channel.clone());
            return;
        }
        #[cfg(target_arch = "wasm32")]
        {
            wasm_fetch::spawn_fetch_request(request_id, request, self.channel.clone());
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = request;
            self.channel.push_reply(
                request_id,
                Err("browser fetch transport is only available on wasm32 targets".to_owned()),
            );
        }
    }

    /// Look for local model runners with one `fetch` per runner to `127.0.0.1`.
    /// Only called on the user's press of Detect, since the browser may ask
    /// them for permission to reach this computer. Programs cannot be looked
    /// for from a web page, so coding assistants are never found here.
    pub fn detect_local(&self, request_id: u64) {
        #[cfg(target_arch = "wasm32")]
        {
            wasm_fetch::spawn_local_detection(
                request_id,
                self.channel.clone(),
                self.saved_runner_keys(),
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.channel.push_detection(
                request_id,
                Err("looking for local tools needs the browser".to_owned()),
            );
        }
    }

    /// Keys saved this session for runners that ask for one, by runner id.
    /// Only each runner's own slot is read, so no online key reaches a runner.
    #[cfg(target_arch = "wasm32")]
    fn saved_runner_keys(&self) -> std::collections::BTreeMap<String, SecretString> {
        let Ok(catalog) = ferroschem_assistant::local::LocalCatalog::builtin() else {
            return std::collections::BTreeMap::new();
        };
        catalog
            .runners
            .iter()
            .filter_map(|runner| {
                let slot = format!(
                    "{}{}",
                    ferroschem_assistant::providers::RUNNER_KEY_SLOT_PREFIX,
                    runner.id
                );
                let key = self.secrets.get_secret(&slot).ok().flatten()?;
                (!key.is_blank()).then(|| (runner.id.clone(), key))
            })
            .collect()
    }

    /// Deliver all completed `fetch` replies into `ui` without blocking the frame loop.
    pub fn pump_responses(&self, ui: &mut FerroSchemUi) -> usize {
        let replies = self.channel.drain_replies();
        let mut count = replies.len();
        for reply in replies {
            ui.handle_assistant_http_response(reply.request_id, reply.result);
        }
        for (request_id, result) in self.channel.drain_detections() {
            count += 1;
            ui.handle_local_detection(request_id, result);
        }
        count
    }

    pub fn load_secret(&self, slot: &str) -> Result<Option<SecretString>, String> {
        self.secrets.get_secret(slot).map_err(|e| e.to_string())
    }

    pub fn save_secret(&mut self, slot: &str, secret: &SecretString) -> Result<(), String> {
        self.secrets
            .set_secret(slot, secret)
            .map_err(|e| e.to_string())
    }

    pub fn delete_secret(&mut self, slot: &str) -> Result<(), String> {
        self.secrets.delete_secret(slot).map_err(|e| e.to_string())
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_fetch {
    use std::collections::BTreeMap;

    use ferroschem_assistant::local::{
        ANY_OS, DETAILS_PROBE_SUFFIX, FoundPaths, LOOPBACK_HOST, LocalCatalog, ProbeAnswer,
    };
    use ferroschem_assistant::{HttpRequest, HttpResponse, SecretString};
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::{JsFuture, spawn_local};

    use super::{MAX_WEB_RESPONSE_BYTES, WebAssistantChannel};

    /// Longest wait for one runner; a runner on this computer answers far sooner.
    const PROBE_TIMEOUT_MS: u32 = 1500;
    /// Model lists are small; a bigger answer is not a runner's.
    const MAX_PROBE_BODY_BYTES: usize = 1024 * 1024;

    pub(super) fn spawn_local_detection(
        request_id: u64,
        channel: WebAssistantChannel,
        keys: BTreeMap<String, SecretString>,
    ) {
        spawn_local(async move {
            let result = match LocalCatalog::builtin() {
                Ok(catalog) => {
                    let mut answers = BTreeMap::new();
                    for probe in catalog.runner_probes(ANY_OS) {
                        let mut answer = probe_runner(&probe.url, None).await;
                        let runner = probe
                            .runner_id
                            .strip_suffix(DETAILS_PROBE_SUFFIX)
                            .unwrap_or(&probe.runner_id);
                        // A runner that asks for a key is asked again with the one saved for it.
                        if let (
                            ProbeAnswer::Answered {
                                status: 401 | 403, ..
                            },
                            Some(key),
                        ) = (&answer, keys.get(runner))
                        {
                            answer = probe_runner(&probe.url, Some(key)).await;
                        }
                        answers.insert(probe.runner_id, answer);
                    }
                    Ok(catalog.assemble(ANY_OS, &answers, &FoundPaths::new()))
                }
                Err(err) => Err(err.to_string()),
            };
            channel.push_detection(request_id, result);
        });
    }

    async fn probe_runner(url: &str, key: Option<&SecretString>) -> ProbeAnswer {
        if !url.starts_with(&format!("http://{LOOPBACK_HOST}:")) {
            return ProbeAnswer::NoAnswer;
        }
        let Some(window) = web_sys::window() else {
            return ProbeAnswer::NoAnswer;
        };
        let opts = web_sys::RequestInit::new();
        opts.set_method("GET");
        opts.set_mode(web_sys::RequestMode::Cors);
        opts.set_redirect(web_sys::RequestRedirect::Error);
        // Older browsers lack `AbortSignal.timeout`; there the probe simply has no time limit.
        let has_timeout =
            js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("AbortSignal"))
                .and_then(|ctor| js_sys::Reflect::has(&ctor, &JsValue::from_str("timeout")))
                .unwrap_or(false);
        if has_timeout {
            opts.set_signal(Some(&web_sys::AbortSignal::timeout_with_u32(
                PROBE_TIMEOUT_MS,
            )));
        }
        if let Some(key) = key {
            let Ok(headers) = web_sys::Headers::new() else {
                return ProbeAnswer::NoAnswer;
            };
            let value = format!("Bearer {}", key.expose().trim());
            if headers.set("Authorization", &value).is_err() {
                return ProbeAnswer::NoAnswer;
            }
            opts.set_headers(&headers);
        }
        let Ok(request) = web_sys::Request::new_with_str_and_init(url, &opts) else {
            return ProbeAnswer::NoAnswer;
        };
        let Ok(value) = JsFuture::from(window.fetch_with_request(&request)).await else {
            return ProbeAnswer::NoAnswer;
        };
        let Ok(response) = value.dyn_into::<web_sys::Response>() else {
            return ProbeAnswer::NoAnswer;
        };
        let status = response.status();
        let body = match response.text() {
            Ok(promise) => JsFuture::from(promise)
                .await
                .ok()
                .and_then(|v| v.as_string())
                .filter(|text| text.len() <= MAX_PROBE_BODY_BYTES)
                .unwrap_or_default(),
            Err(_) => String::new(),
        };
        ProbeAnswer::Answered { status, body }
    }

    pub(super) fn spawn_fetch_request(
        request_id: u64,
        request: HttpRequest,
        channel: WebAssistantChannel,
    ) {
        spawn_local(async move {
            let result = perform_fetch(request).await;
            channel.push_reply(request_id, result);
        });
    }

    async fn perform_fetch(request: HttpRequest) -> Result<HttpResponse, String> {
        let window = web_sys::window().ok_or_else(|| "missing browser Window".to_owned())?;

        let opts = web_sys::RequestInit::new();
        opts.set_method("POST");
        opts.set_mode(web_sys::RequestMode::Cors);
        opts.set_body(&JsValue::from_str(&request.body));

        let headers = web_sys::Headers::new()
            .map_err(|e| format!("failed to allocate Headers: {}", js_err_to_string(&e)))?;
        for header in &request.headers {
            headers.append(&header.name, &header.value).map_err(|e| {
                format!(
                    "failed to set header `{}`: {}",
                    header.name,
                    js_err_to_string(&e)
                )
            })?;
        }
        opts.set_headers(&headers);

        let web_req = web_sys::Request::new_with_str_and_init(&request.url, &opts)
            .map_err(|e| format!("invalid fetch Request: {}", js_err_to_string(&e)))?;

        let resp_val = JsFuture::from(window.fetch_with_request(&web_req))
            .await
            .map_err(|e| format!("browser fetch failed: {}", js_err_to_string(&e)))?;
        let resp: web_sys::Response = resp_val
            .dyn_into()
            .map_err(|_| "browser fetch did not return a Response".to_owned())?;

        let status = resp.status();
        let text_promise = resp
            .text()
            .map_err(|e| format!("failed reading Response body: {}", js_err_to_string(&e)))?;
        let text_val = JsFuture::from(text_promise)
            .await
            .map_err(|e| format!("failed awaiting Response text: {}", js_err_to_string(&e)))?;
        let body = text_val
            .as_string()
            .ok_or_else(|| "Response text was not a JS string".to_owned())?;

        if body.len() > MAX_WEB_RESPONSE_BYTES {
            return Err(format!(
                "HTTP response body exceeded {MAX_WEB_RESPONSE_BYTES} byte limit"
            ));
        }
        Ok(HttpResponse { status, body })
    }

    fn js_err_to_string(err: &JsValue) -> String {
        if let Some(text) = err.as_string() {
            return text;
        }
        if let Some(js_err) = err.dyn_ref::<js_sys::Error>() {
            return js_err.message().into();
        }
        js_sys::JSON::stringify(err)
            .ok()
            .and_then(|s| s.as_string())
            .unwrap_or_else(|| "unknown JS error".to_owned())
    }
}
