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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use ferroschem_sim::{OpenVafCompiler, OpenVafConfig};

    use super::*;

    #[cfg(unix)]
    fn write_mock_openvaf(dir: &Path) -> Result<PathBuf, std::io::Error> {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("mock_opv.sh");
        fs::write(
            &path,
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"OpenVAF 23.5.0\"; exit 0; fi\nout=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then shift; out=\"$1\"; fi; shift; done\nprintf \"OSDI\" > \"$out\"\n",
        )?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        Ok(path)
    }

    #[cfg(unix)]
    #[test]
    fn handles_veriloga_compile_payloads_without_loopback_sockets()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("ferroschem-bridge-va-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let mock = write_mock_openvaf(&dir)?;
        let compiler = OpenVafCompiler::with_config(OpenVafConfig {
            binary: mock,
            cache_dir: dir.join("cache"),
            timeout_ms: 5_000,
            allowed_source_dirs: None,
        });

        let (bad_status, _, _) = handle_veriloga_compile_request(&compiler, br#"{"filename":"x"}"#);
        assert_eq!(bad_status, 400);

        let ok_body = json!({
            "source": "module va_d(a, c); inout a, c; analog I(a, c) <+ V(a, c); endmodule",
            "filename": "va_d.va"
        });
        let ok_bytes = serde_json::to_vec(&ok_body)?;
        let (ok_status, _, resp) = handle_veriloga_compile_request(&compiler, &ok_bytes);
        assert_eq!(ok_status, 200);
        assert_eq!(resp["module"]["name"], json!("va_d"));
        assert_eq!(resp["cache_hit"], json!(false));
        assert!(
            resp["generated_fsym"]
                .as_str()
                .is_some_and(|s| s.contains("va_d"))
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
