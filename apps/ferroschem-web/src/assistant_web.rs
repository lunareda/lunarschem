// SPDX-License-Identifier: GPL-3.0-or-later
//! Browser BYOA assistant host: `wasm32` `fetch` transport bridge, ephemeral
//! in-memory secret storage, and frame-safe response channel (M6 Phase 4, ADR 0007).
//!
//! API keys stay strictly in ephemeral browser tab memory ([`MemorySecretStore`])
//! and are never written to `localStorage`, cookies, or schematic files.

use std::sync::{Arc, Mutex};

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

    /// Deliver all completed `fetch` replies into `ui` without blocking the frame loop.
    pub fn pump_responses(&self, ui: &mut FerroSchemUi) -> usize {
        let replies = self.channel.drain_replies();
        let count = replies.len();
        for reply in replies {
            ui.handle_assistant_http_response(reply.request_id, reply.result);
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
    use ferroschem_assistant::{HttpRequest, HttpResponse};
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::{JsFuture, spawn_local};

    use super::{MAX_WEB_RESPONSE_BYTES, WebAssistantChannel};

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

#[cfg(test)]
mod tests {
    use ferroschem_assistant::{HttpResponse, ProviderKind};
    use serde_json::{Value, json};

    use super::*;
    use crate::bridge::{WebHosts, handle_web_platform_requests};

    #[test]
    fn validates_web_http_urls() {
        assert!(validate_web_http_url("https://api.example.com/v1/chat/completions").is_ok());
        assert!(validate_web_http_url("http://127.0.0.1:11434/v1/chat/completions").is_ok());
        assert!(validate_web_http_url("javascript:alert(1)").is_err());
        assert!(validate_web_http_url("https://").is_err());
    }

    #[test]
    fn web_assistant_host_handles_ephemeral_secrets_and_async_tool_round_trip() -> Result<(), String>
    {
        let host = WebAssistantHost::with_dispatcher(|request_id, req, channel| {
            let reply_body = if req.body.contains("\"role\":\"tool\"") {
                json!({
                    "choices": [{
                        "message": {
                            "role": "assistant",
                            "content": "Wire staged for review."
                        }
                    }]
                })
                .to_string()
            } else {
                json!({
                    "choices": [{
                        "message": {
                            "role": "assistant",
                            "content": "",
                            "tool_calls": [{
                                "id": "call_web_1",
                                "type": "function",
                                "function": {
                                    "name": "sch_wire_add",
                                    "arguments": "{\"a\":[0,0],\"b\":[40,0],\"lab\":\"WEB_NET\"}"
                                }
                            }]
                        }
                    }]
                })
                .to_string()
            };
            channel.push_reply(
                request_id,
                Ok(HttpResponse {
                    status: 200,
                    body: reply_body,
                }),
            );
        });

        let mut hosts = WebHosts {
            assistant: host,
            ..WebHosts::new()
        };

        let mut ui = FerroSchemUi::new();
        ui.new_schematic();
        ui.set_show_ai_features(true);
        ui.assistant.session.config.provider = ProviderKind::OpenAiCompatible;
        ui.assistant.session.config.endpoint_url =
            "https://example.test/v1/chat/completions".to_owned();
        ui.assistant.session.config.model = "web-model".to_owned();

        // Save key in ephemeral web host store & verify reload on a second UI state.
        ui.save_assistant_api_key(SecretString::new("sk-web-ephemeral"));
        handle_web_platform_requests(&mut ui, &mut hosts);

        let mut reloaded_ui = FerroSchemUi::new();
        reloaded_ui.set_show_ai_features(true);
        reloaded_ui.toggle_assistant_panel();
        handle_web_platform_requests(&mut reloaded_ui, &mut hosts);
        assert!(reloaded_ui.assistant.has_api_key());

        // Send prompt -> round 1 (tool call) -> round 2 (final summary) -> staged proposal.
        ui.assistant.prompt_draft = "Add wire WEB_NET".to_owned();
        let _ = ui.send_assistant_prompt()?;
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert_eq!(hosts.assistant.pump_responses(&mut ui), 1);
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert_eq!(hosts.assistant.pump_responses(&mut ui), 1);

        assert!(!ui.assistant.is_busy());
        assert_eq!(ui.assistant.last_error, None);
        assert_eq!(ui.session.proposals().len(), 1);
        assert_eq!(
            ui.session
                .execute("sch.wire.count", &Value::Null)
                .map_err(|e| e.to_string())?,
            json!(0)
        );
        Ok(())
    }
}
