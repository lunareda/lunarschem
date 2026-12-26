// SPDX-License-Identifier: GPL-3.0-or-later
//! `fetch` to the Local Bridge's `/v1/hdl/lint` and `/v1/hdl/run` for the Digital panel.

use js_sys::Reflect;
use lunarschem_hdl::HdlOutput;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use super::{format_js_error, get_string};
use crate::sim_web::{WebSimChannel, WebSimEvent};

#[wasm_bindgen(inline_js = r#"
export async function js_bridge_hdl(runId, bridgeUrl, token, lint, requestJson, timeoutMs) {
  const controller = new AbortController();
  const clampedMs = Math.max(500, Math.min(Number(timeoutMs) || 60000, 1800000));
  const timer = setTimeout(() => controller.abort(), clampedMs + 10000);
  try {
    const resp = await fetch(bridgeUrl + (lint ? "/v1/hdl/lint" : "/v1/hdl/run"), {
      method: "POST",
      mode: "cors",
      headers: {
        "Content-Type": "application/json",
        "Authorization": "Bearer " + token,
      },
      body: "{\"request\":" + requestJson + "}",
      signal: controller.signal,
    });
    const text = await resp.text();
    if (!resp.ok) {
      let msg = "sim-bridge HTTP " + resp.status;
      try {
        const json = JSON.parse(text);
        if (json && typeof json.error === "string") {
          msg = json.error;
        }
      } catch (_err) {}
      return { ok: false, error: msg };
    }
    return { ok: true, body: text };
  } catch (err) {
    const msg = err && err.name === "AbortError"
      ? "Digital run cancelled or timed out"
      : (err && err.message ? err.message : String(err));
    return { ok: false, error: msg };
  } finally {
    clearTimeout(timer);
  }
}
"#)]
extern "C" {
    fn js_bridge_hdl(
        run_id: f64,
        bridge_url: String,
        token: String,
        lint: bool,
        request_json: String,
        timeout_ms: f64,
    ) -> js_sys::Promise;
}

/// One check or run to send.
pub(super) struct HdlCall {
    pub run_id: u64,
    pub tab_id: u64,
    pub lint: bool,
    pub request_json: String,
    pub bridge_url: String,
    pub token: String,
}

pub(super) fn spawn_bridge_hdl(call: HdlCall, channel: WebSimChannel) {
    let timeout_ms = serde_json::from_str::<serde_json::Value>(&call.request_json)
        .ok()
        .and_then(|v| v.get("timeout_ms").and_then(serde_json::Value::as_u64))
        .unwrap_or(0);
    let promise = js_bridge_hdl(
        call.run_id as f64,
        call.bridge_url,
        call.token,
        call.lint,
        call.request_json,
        timeout_ms as f64,
    );
    let HdlCall {
        run_id,
        tab_id,
        lint,
        ..
    } = call;
    spawn_local(async move {
        let outcome = match JsFuture::from(promise).await {
            Ok(val) => decode(&val),
            Err(err) => Err(format_js_error(err)),
        };
        channel.push_event(WebSimEvent::HdlFinished {
            run_id,
            tab_id,
            lint,
            outcome,
        });
    });
}

fn decode(val: &JsValue) -> Result<HdlOutput, String> {
    let ok = Reflect::get(val, &JsValue::from_str("ok"))
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !ok {
        return Err(get_string(val, "error").unwrap_or_else(|| "sim-bridge run failed".to_owned()));
    }
    let body = get_string(val, "body").unwrap_or_default();
    crate::sim_web::parse_bridge_hdl_output(&body)
}
