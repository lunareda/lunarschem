// SPDX-License-Identifier: GPL-3.0-or-later
use std::fs;
use std::path::{Path, PathBuf};

use lunarschem_sim::{OpenVafCompiler, OpenVafConfig};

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
    let dir = std::env::temp_dir().join(format!("lunarschem-bridge-va-{}", std::process::id()));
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
        resp["generated_lsym"]
            .as_str()
            .is_some_and(|s| s.contains("va_d"))
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
