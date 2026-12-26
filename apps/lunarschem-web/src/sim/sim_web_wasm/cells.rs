// SPDX-License-Identifier: GPL-3.0-or-later
//! `fetch` to the Local Bridge's `/v1/layout/cells` for the layout editor.

use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use super::{format_js_error, layout};
use crate::sim_web::{WebSimChannel, WebSimEvent};

#[wasm_bindgen(inline_js = r#"
export async function js_bridge_cells(bridgeUrl, token, requestJson) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 60000);
  try {
    const resp = await fetch(bridgeUrl + "/v1/layout/cells", {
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
        msg = "This sim-bridge is too old for library cells. Update lunarschem-cli on its computer and start it again";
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
    const why = err && err.name === "AbortError"
      ? "no answer for a minute"
      : (err && err.message ? err.message : String(err));
    return { ok: false, error: "The connection to sim-bridge failed: " + why };
  } finally {
    clearTimeout(timer);
  }
}
"#)]
extern "C" {
    fn js_bridge_cells(bridge_url: String, token: String, request_json: String) -> js_sys::Promise;
}

pub(super) fn spawn_bridge_cells(
    id: u64,
    request_json: String,
    bridge_url: String,
    token: String,
    channel: WebSimChannel,
) {
    let promise = js_bridge_cells(bridge_url, token, request_json);
    spawn_local(async move {
        let answer = match JsFuture::from(promise).await {
            Ok(val) => layout::decode(&val, "library cells"),
            Err(err) => Err(format_js_error(err)),
        };
        channel.push_event(WebSimEvent::CellsRead { id, answer });
    });
}
