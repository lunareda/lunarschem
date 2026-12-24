// SPDX-License-Identifier: GPL-3.0-or-later
//! Helper for `POST /v1/veriloga/compile` on `ferroschem-cli sim-bridge`.

use ferroschem_sim::{OpenVafCompiler, SimError, generate_osdi_fsym};
use serde_json::{Value, json};

/// Compile an in-memory Verilog-A JSON request (`{ "source": string, "filename"?: string }`)
/// via `compiler`, returning HTTP status code, reason phrase, and JSON response body.
pub(crate) fn handle_veriloga_compile_request(
    compiler: &OpenVafCompiler,
    raw_body: &[u8],
) -> (u16, &'static str, Value) {
    let body_json: Value = match serde_json::from_slice(raw_body) {
        Ok(v) => v,
        Err(e) => {
            return (
                400,
                "Bad Request",
                json!({ "error": format!("invalid JSON request body: {e}") }),
            );
        }
    };

    let Some(source) = body_json.get("source").and_then(Value::as_str) else {
        return (
            400,
            "Bad Request",
            json!({ "error": "missing string field `source`" }),
        );
    };

    let filename = match body_json.get("filename") {
        None | Some(Value::Null) => "model.va",
        Some(v) => match v.as_str() {
            Some(s) if !s.trim().is_empty() => s.trim(),
            _ => {
                return (
                    400,
                    "Bad Request",
                    json!({ "error": "field `filename` must be a non-empty string" }),
                );
            }
        },
    };

    match compiler.compile_source(source, filename) {
        Ok(compiled) => {
            let osdi_path = compiled.osdi_path.to_string_lossy().into_owned();
            let generated_fsym = generate_osdi_fsym(&compiled.module, Some(&osdi_path));
            (
                200,
                "OK",
                json!({
                    "module": compiled.module,
                    "osdi_path": osdi_path,
                    "cache_key": compiled.cache_key,
                    "cache_hit": compiled.cache_hit,
                    "openvaf_version": compiled.openvaf_version,
                    "compiler_log": compiled.compiler_log,
                    "generated_fsym": generated_fsym,
                }),
            )
        }
        Err(SimError::UnsafeDeck(msg) | SimError::InvalidConfig(msg)) => {
            (400, "Bad Request", json!({ "error": msg }))
        }
        Err(SimError::LimitExceeded(msg)) => (413, "Payload Too Large", json!({ "error": msg })),
        Err(SimError::Timeout { timeout_ms }) => (
            504,
            "Gateway Timeout",
            json!({ "error": format!("OpenVAF timed out after {timeout_ms} ms") }),
        ),
        Err(SimError::BackendUnavailable(msg)) => {
            (503, "Service Unavailable", json!({ "error": msg }))
        }
        Err(err) => (
            422,
            "Unprocessable Entity",
            json!({ "error": err.to_string() }),
        ),
    }
}

// The tests stand in for the compiler with a shell script.
#[cfg(all(test, unix))]
mod tests;
