// SPDX-License-Identifier: GPL-3.0-or-later
//! `wasm32` browser Web Worker (`./sim/ngspice_worker.js`) and `sim-bridge`
//! `fetch` transport bindings for [`crate::sim_web`].

use std::collections::BTreeMap;

use js_sys::{Reflect, Uint8Array};
use lunarschem_engine::base64;
use lunarschem_ui_egui::SimDelivery;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

mod cells;
mod hdl;
mod layout;
mod models;

use crate::sim_web::{
    BridgeHealthInfo, BridgeLayoutTools, MAX_WEB_RAW_BYTES, WebSimAction, WebSimChannel,
    WebSimEvent, WebSimRunRequest,
};

#[wasm_bindgen(inline_js = r#"
const activeWasmRuns = new Map();
const activeFetchControllers = new Map();

export function js_run_wasm_sim(runId, deck, timeoutMs, modelFilesJson, spiceinitText) {
  return new Promise((resolve) => {
    let modelFiles = [];
    try {
      modelFiles = JSON.parse(modelFilesJson || "[]");
    } catch (_err) {
      modelFiles = [];
    }

    let worker;
    try {
      worker = new Worker("./sim/ngspice_worker.js");
    } catch (err) {
      resolve({
        ok: false,
        error: "Failed to start ngspice Web Worker: " + (err && err.message ? err.message : String(err)),
        log: "",
      });
      return;
    }

    let settled = false;
    const finish = (payload) => {
      if (settled) return;
      settled = true;
      const entry = activeWasmRuns.get(runId);
      if (entry) {
        clearTimeout(entry.timer);
        activeWasmRuns.delete(runId);
      }
      try {
        worker.terminate();
      } catch (_err) {
        // Ignore termination errors.
      }
      resolve(payload);
    };

    const clampedMs = Math.max(500, Math.min(Number(timeoutMs) || 300000, 3600000));
    const timer = setTimeout(() => {
      finish({
        ok: false,
        error: "ngspice-wasm simulation timed out after " + clampedMs + " ms",
        log: "",
      });
    }, clampedMs);

    activeWasmRuns.set(runId, { worker, timer, finish });

    worker.onmessage = (ev) => {
      const data = ev.data || {};
      if (data.ok) {
        finish({
          ok: true,
          rawBytes: data.rawBytes,
          log: typeof data.log === "string" ? data.log : "",
          durationMs: typeof data.durationMs === "number" ? data.durationMs : 0,
          simulatorVersion: typeof data.simulatorVersion === "string" ? data.simulatorVersion : "ngspice-wasm",
        });
      } else {
        finish({
          ok: false,
          error: typeof data.error === "string" ? data.error : "ngspice-wasm simulation failed",
          log: typeof data.log === "string" ? data.log : "",
        });
      }
    };

    worker.onerror = (ev) => {
      const msg = ev && ev.message ? ev.message : "ngspice Web Worker crashed or failed to load";
      finish({ ok: false, error: msg, log: "" });
    };

    worker.postMessage({
      type: "run",
      runId,
      deck,
      modelFiles,
      spiceinit: spiceinitText || "",
    });
  });
}

export function js_cancel_sim(runId) {
  const wasmRun = activeWasmRuns.get(runId);
  if (wasmRun) {
    wasmRun.finish({ ok: false, error: "Simulation cancelled", log: "" });
  }
  const controller = activeFetchControllers.get(runId);
  if (controller) {
    activeFetchControllers.delete(runId);
    try {
      controller.abort();
    } catch (_err) {
      // Ignore abort errors.
    }
  }
}

export async function js_bridge_health(bridgeUrl, token) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 5000);
  try {
    const resp = await fetch(bridgeUrl + "/health", {
      method: "GET",
      mode: "cors",
      headers: token ? { "Authorization": "Bearer " + token } : {},
      signal: controller.signal,
    });
    if (resp.status === 401) {
      return { ok: false, error: "Wrong token: paste the one sim-bridge printed" };
    }
    const text = await resp.text();
    let json = {};
    try {
      json = JSON.parse(text);
    } catch (_err) {
      json = {};
    }
    if (!resp.ok) {
      return {
        ok: false,
        error: json.error || ("HTTP " + resp.status),
      };
    }
    if (!token) {
      return { ok: false, error: "sim-bridge answers; paste the token it printed" };
    }
    const baseVersion = json.ngspice_version || json.backend || "connected";
    const openvafVersion = typeof json.openvaf_version === "string" ? json.openvaf_version : "";
    const version = openvafVersion
      ? (baseVersion + " + " + openvafVersion)
      : baseVersion;
    const pdkVarsJson = JSON.stringify(
      json && json.pdk_vars && typeof json.pdk_vars === "object" ? json.pdk_vars : {}
    );
    return {
      ok: true,
      version,
      openvafVersion,
      pdkVarsJson,
      layoutJson: JSON.stringify(json.layout || null),
    };
  } catch (err) {
    const msg = err && err.name === "AbortError"
      ? "Timed out reaching sim-bridge"
      : (err && err.message ? err.message : String(err));
    return { ok: false, error: msg };
  } finally {
    clearTimeout(timer);
  }
}

export async function js_bridge_run_sim(runId, bridgeUrl, token, deck, timeoutMs, modelFilesJson, spiceinitText, cosimJson, workingDir) {
  const controller = new AbortController();
  activeFetchControllers.set(runId, controller);
  const clampedMs = Math.max(500, Math.min(Number(timeoutMs) || 300000, 3600000));
  // The bridge builds the Verilog and VHDL blocks before the simulation starts.
  const buildMs = cosimJson ? 600000 : 0;
  const timer = setTimeout(() => controller.abort(), clampedMs + buildMs + 5000);
  let modelFiles = [];
  try {
    modelFiles = JSON.parse(modelFilesJson || "[]");
  } catch (_err) {
    modelFiles = [];
  }

  try {
    const payload = { deck, timeout_ms: clampedMs, model_files: modelFiles };
    if (spiceinitText && spiceinitText.trim().length > 0) {
      payload.spiceinit = spiceinitText;
    }
    if (cosimJson && cosimJson.length > 0) {
      payload.cosim = JSON.parse(cosimJson);
    }
    if (workingDir) {
      payload.working_dir = workingDir;
    }
    const resp = await fetch(bridgeUrl + "/v1/sim/run", {
      method: "POST",
      mode: "cors",
      headers: {
        "Content-Type": "application/json",
        "Authorization": "Bearer " + token,
      },
      body: JSON.stringify(payload),
      signal: controller.signal,
    });
    const text = await resp.text();
    let json = {};
    try {
      json = JSON.parse(text);
    } catch (_err) {
      json = {};
    }
    if (!resp.ok) {
      return {
        ok: false,
        error: json.error || ("sim-bridge HTTP " + resp.status),
      };
    }
    return {
      ok: true,
      rawBase64: typeof json.raw_base64 === "string" ? json.raw_base64 : "",
      log: typeof json.log === "string" ? json.log : "",
      durationMs: typeof json.duration_ms === "number" ? json.duration_ms : 0,
      simulatorVersion: typeof json.simulator_version === "string" ? json.simulator_version : "sim-bridge",
      digitalVcdBase64: typeof json.digital_vcd_base64 === "string" ? json.digital_vcd_base64 : "",
    };
  } catch (err) {
    const msg = err && err.name === "AbortError"
      ? "Simulation cancelled or timed out"
      : (err && err.message ? err.message : String(err));
    return { ok: false, error: msg };
  } finally {
    clearTimeout(timer);
    activeFetchControllers.delete(runId);
  }
}
"#)]
extern "C" {
    fn js_run_wasm_sim(
        run_id: f64,
        deck: String,
        timeout_ms: f64,
        model_files_json: String,
        spiceinit_text: String,
    ) -> js_sys::Promise;
    fn js_cancel_sim(run_id: f64);
    fn js_bridge_health(bridge_url: String, token: String) -> js_sys::Promise;
    fn js_bridge_run_sim(
        run_id: f64,
        bridge_url: String,
        token: String,
        deck: String,
        timeout_ms: f64,
        model_files_json: String,
        spiceinit_text: String,
        cosim_json: String,
        working_dir: String,
    ) -> js_sys::Promise;
}

/// Dispatch a [`WebSimAction`] asynchronously on `wasm32`.
pub fn dispatch_action(action: WebSimAction, channel: WebSimChannel) {
    match action {
        WebSimAction::RunWasmWorker(req) => spawn_wasm_run(req, channel),
        WebSimAction::RunBridge {
            request,
            bridge_url,
            token,
        } => spawn_bridge_run(request, bridge_url, token, channel),
        WebSimAction::CheckBridgeHealth { bridge_url, token } => {
            spawn_bridge_health(bridge_url, token, channel);
        }
        WebSimAction::CancelRun { run_id } => {
            js_cancel_sim(run_id as f64);
        }
        WebSimAction::RunBridgeLayout {
            run_id,
            request_json,
            bridge_url,
            token,
        } => layout::spawn_bridge_layout(run_id, request_json, bridge_url, token, channel),
        WebSimAction::CancelLayout { run_id } => layout::cancel(run_id),
        WebSimAction::ReadCells {
            id,
            request_json,
            bridge_url,
            token,
        } => cells::spawn_bridge_cells(id, request_json, bridge_url, token, channel),
        WebSimAction::FetchModel {
            id,
            request_json,
            bridge_url,
            token,
        } => models::spawn_bridge_model_fetch(id, request_json, bridge_url, token, channel),
        WebSimAction::RunBridgeHdl {
            run_id,
            tab_id,
            lint,
            request_json,
            bridge_url,
            token,
        } => hdl::spawn_bridge_hdl(
            hdl::HdlCall {
                run_id,
                tab_id,
                lint,
                request_json,
                bridge_url,
                token,
            },
            channel,
        ),
    }
}

fn spawn_wasm_run(req: WebSimRunRequest, channel: WebSimChannel) {
    let model_json = serde_json::to_string(&req.model_files).unwrap_or_else(|_| "[]".to_owned());
    let promise = js_run_wasm_sim(
        req.run_id as f64,
        req.deck,
        req.timeout_ms as f64,
        model_json,
        req.spiceinit.unwrap_or_default(),
    );
    spawn_local(async move {
        let outcome = match JsFuture::from(promise).await {
            Ok(val) => decode_wasm_worker_result(&val),
            Err(err) => Err(format_js_error(err)),
        };
        channel.push_event(WebSimEvent::RunFinished {
            run_id: req.run_id,
            tab_id: req.tab_id,
            outcome,
        });
    });
}

fn spawn_bridge_health(bridge_url: String, token: String, channel: WebSimChannel) {
    let promise = js_bridge_health(bridge_url, token);
    spawn_local(async move {
        let outcome = match JsFuture::from(promise).await {
            Ok(val) => {
                let ok = Reflect::get(&val, &JsValue::from_str("ok"))
                    .ok()
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if ok {
                    let version =
                        get_string(&val, "version").unwrap_or_else(|| "connected".to_owned());
                    let openvaf_version =
                        get_string(&val, "openvafVersion").filter(|s| !s.trim().is_empty());
                    let pdk_vars: BTreeMap<String, String> = get_string(&val, "pdkVarsJson")
                        .and_then(|s| serde_json::from_str(&s).ok())
                        .unwrap_or_default();
                    Ok(BridgeHealthInfo {
                        version,
                        openvaf_version,
                        pdk_vars,
                        layout: get_string(&val, "layoutJson")
                            .and_then(|s| BridgeLayoutTools::parse(&s)),
                    })
                } else {
                    let msg = get_string(&val, "error")
                        .unwrap_or_else(|| "sim-bridge health check failed".to_owned());
                    Err(msg)
                }
            }
            Err(err) => Err(format_js_error(err)),
        };
        channel.push_event(WebSimEvent::BridgeHealth(outcome));
    });
}

fn spawn_bridge_run(
    req: WebSimRunRequest,
    bridge_url: String,
    token: String,
    channel: WebSimChannel,
) {
    let model_json = serde_json::to_string(&req.model_files).unwrap_or_else(|_| "[]".to_owned());
    let promise = js_bridge_run_sim(
        req.run_id as f64,
        bridge_url,
        token,
        req.deck,
        req.timeout_ms as f64,
        model_json,
        req.spiceinit.unwrap_or_default(),
        req.cosim_json.unwrap_or_default(),
        req.working_dir.unwrap_or_default(),
    );
    spawn_local(async move {
        let outcome = match JsFuture::from(promise).await {
            Ok(val) => decode_bridge_run_result(&val),
            Err(err) => Err(format_js_error(err)),
        };
        channel.push_event(WebSimEvent::RunFinished {
            run_id: req.run_id,
            tab_id: req.tab_id,
            outcome,
        });
    });
}

fn decode_wasm_worker_result(val: &JsValue) -> Result<SimDelivery, String> {
    let ok = Reflect::get(val, &JsValue::from_str("ok"))
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !ok {
        let msg =
            get_string(val, "error").unwrap_or_else(|| "ngspice-wasm simulation failed".to_owned());
        return Err(msg);
    }
    let raw_val = Reflect::get(val, &JsValue::from_str("rawBytes"))
        .map_err(|err| format!("missing rawBytes from worker: {}", format_js_error(err)))?;
    let u8_arr = Uint8Array::new(&raw_val);
    let len = u8_arr.length() as usize;
    if len == 0 {
        return Err("ngspice-wasm returned empty raw output".to_owned());
    }
    if len > MAX_WEB_RAW_BYTES {
        return Err("ngspice-wasm raw output exceeds 64 MiB limit".to_owned());
    }
    let raw_bytes = u8_arr.to_vec();
    let log = get_string(val, "log").unwrap_or_default();
    let duration_ms = Reflect::get(val, &JsValue::from_str("durationMs"))
        .ok()
        .and_then(|v| v.as_f64())
        .map(|d| d.max(0.0) as u64);
    let simulator_version = get_string(val, "simulatorVersion");
    Ok(SimDelivery {
        raw_bytes,
        log,
        simulator_version,
        duration_ms,
        digital_vcd: None,
    })
}

fn decode_bridge_run_result(val: &JsValue) -> Result<SimDelivery, String> {
    let ok = Reflect::get(val, &JsValue::from_str("ok"))
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !ok {
        let msg = get_string(val, "error").unwrap_or_else(|| "sim-bridge run failed".to_owned());
        return Err(msg);
    }
    let raw_b64 = get_string(val, "rawBase64")
        .ok_or_else(|| "sim-bridge response missing `raw_base64`".to_owned())?;
    let max_b64_bytes = MAX_WEB_RAW_BYTES.saturating_mul(4) / 3 + 16;
    if raw_b64.len() > max_b64_bytes {
        return Err("sim-bridge raw_base64 payload exceeds 64 MiB limit".to_owned());
    }
    let raw_bytes =
        base64::decode(&raw_b64).map_err(|e| format!("invalid sim-bridge raw_base64: {e}"))?;
    if raw_bytes.len() > MAX_WEB_RAW_BYTES {
        return Err("sim-bridge raw payload exceeds 64 MiB limit".to_owned());
    }
    let log = get_string(val, "log").unwrap_or_default();
    let duration_ms = Reflect::get(val, &JsValue::from_str("durationMs"))
        .ok()
        .and_then(|v| v.as_f64())
        .map(|d| d.max(0.0) as u64);
    let simulator_version = get_string(val, "simulatorVersion");
    let digital_vcd = match get_string(val, "digitalVcdBase64").filter(|s| !s.is_empty()) {
        None => None,
        Some(b64) => Some(decode_capped(&b64, "digital waveform")?),
    };
    Ok(SimDelivery {
        raw_bytes,
        log,
        simulator_version,
        duration_ms,
        digital_vcd,
    })
}

/// Decode a base64 payload from the bridge, refusing one past [`MAX_WEB_RAW_BYTES`].
pub(crate) fn decode_capped(b64: &str, what: &str) -> Result<Vec<u8>, String> {
    if b64.len() > MAX_WEB_RAW_BYTES.saturating_mul(4) / 3 + 16 {
        return Err(format!("sim-bridge {what} exceeds the 64 MiB limit"));
    }
    base64::decode(b64).map_err(|e| format!("invalid sim-bridge {what}: {e}"))
}

pub(crate) fn get_string(val: &JsValue, key: &str) -> Option<String> {
    Reflect::get(val, &JsValue::from_str(key))
        .ok()
        .and_then(|v| v.as_string())
}

pub(crate) fn format_js_error(err: JsValue) -> String {
    err.as_string()
        .or_else(|| {
            Reflect::get(&err, &JsValue::from_str("message"))
                .ok()
                .and_then(|v| v.as_string())
        })
        .unwrap_or_else(|| format!("{err:?}"))
}
