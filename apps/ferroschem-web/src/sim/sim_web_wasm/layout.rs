// SPDX-License-Identifier: GPL-3.0-or-later
//! `fetch` to the Local Bridge's `/v1/verify/run` for the Layout Checks panel.

use js_sys::Reflect;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use super::{format_js_error, get_string};
use crate::sim_web::{MAX_WEB_RAW_BYTES, WebSimChannel, WebSimEvent};

// The bridge ends a check at its own time limit, so there is no timer here.
#[wasm_bindgen(inline_js = r#"
const activeChecks = new Map();

export async function js_bridge_layout(runId, bridgeUrl, token, requestJson) {
  const controller = new AbortController();
  activeChecks.set(runId, controller);
  try {
    const resp = await fetch(bridgeUrl + "/v1/verify/run", {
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
      if (resp.status === 404) {
        msg = "This sim-bridge is too old for layout checks. Update ferroschem-cli on its computer and start it again";
      } else if (resp.status === 401) {
        msg = "sim-bridge did not accept the token. Copy the token it printed at its start into Preferences > Simulation";
      } else {
        try {
          const json = JSON.parse(text);
          if (json && typeof json.error === "string") {
            msg = json.error;
          }
        } catch (_err) {}
      }
      return { ok: false, error: msg };
    }
    return { ok: true, body: text };
  } catch (err) {
    const why = err && err.message ? err.message : String(err);
    return { ok: false, error: "The connection to sim-bridge failed: " + why };
  } finally {
    activeChecks.delete(runId);
  }
}

export function js_cancel_layout(runId) {
  const controller = activeChecks.get(runId);
  if (controller) {
    controller.abort();
  }
}
"#)]
extern "C" {
    fn js_bridge_layout(
        run_id: f64,
        bridge_url: String,
        token: String,
        request_json: String,
    ) -> js_sys::Promise;
    fn js_cancel_layout(run_id: f64);
}

pub(super) fn cancel(run_id: u64) {
    js_cancel_layout(run_id as f64);
}

pub(super) fn spawn_bridge_layout(
    run_id: u64,
    request_json: String,
    bridge_url: String,
    token: String,
    channel: WebSimChannel,
) {
    let promise = js_bridge_layout(run_id as f64, bridge_url, token, request_json);
    spawn_local(async move {
        let answer = match JsFuture::from(promise).await {
            Ok(val) => decode(&val),
            Err(err) => Err(format_js_error(err)),
        };
        channel.push_event(WebSimEvent::LayoutFinished { run_id, answer });
    });
}

fn decode(val: &JsValue) -> Result<String, String> {
    let ok = Reflect::get(val, &JsValue::from_str("ok"))
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !ok {
        return Err(
            get_string(val, "error").unwrap_or_else(|| "sim-bridge check failed".to_owned())
        );
    }
    let body = get_string(val, "body").unwrap_or_default();
    if body.len() > MAX_WEB_RAW_BYTES {
        return Err("the report of the check is larger than 64 MB".to_owned());
    }
    Ok(body)
}
