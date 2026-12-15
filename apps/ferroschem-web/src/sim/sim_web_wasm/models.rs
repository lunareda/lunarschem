// SPDX-License-Identifier: GPL-3.0-or-later
//! `fetch` to the Local Bridge's `/v1/models/fetch` for an allowed model download.

use js_sys::Reflect;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use super::{format_js_error, get_string};
use crate::sim_web::{WebSimChannel, WebSimEvent, parse_bridge_model_answer};

#[wasm_bindgen(inline_js = r#"
export async function js_bridge_model_fetch(bridgeUrl, token, requestJson) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 150000);
  try {
    const resp = await fetch(bridgeUrl + "/v1/models/fetch", {
      method: "POST",
      mode: "cors",
      headers: {
        "Content-Type": "application/json",
        "Authorization": "Bearer " + token,
      },
      body: requestJson,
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
      ? "the model download timed out"
      : (err && err.message ? err.message : String(err));
    return { ok: false, error: msg };
  } finally {
    clearTimeout(timer);
  }
}
"#)]
extern "C" {
    fn js_bridge_model_fetch(
        bridge_url: String,
        token: String,
        request_json: String,
    ) -> js_sys::Promise;
}

pub(super) fn spawn_bridge_model_fetch(
    id: u64,
    request_json: String,
    bridge_url: String,
    token: String,
    channel: WebSimChannel,
) {
    let promise = js_bridge_model_fetch(bridge_url, token, request_json);
    spawn_local(async move {
        let outcome = match JsFuture::from(promise).await {
            Ok(val) => decode(&val),
            Err(err) => Err(format_js_error(err)),
        };
        channel.push_event(WebSimEvent::ModelFetched { id, outcome });
    });
}

fn decode(
    val: &JsValue,
) -> Result<(ferroschem_engine::library::fetch::DownloadedModel, Vec<u8>), String> {
    let ok = Reflect::get(val, &JsValue::from_str("ok"))
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !ok {
        return Err(
            get_string(val, "error").unwrap_or_else(|| "the model download failed".to_owned())
        );
    }
    parse_bridge_model_answer(&get_string(val, "body").unwrap_or_default())
}
