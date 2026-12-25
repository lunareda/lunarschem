// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn cors_allowlist_blocks_wildcard_and_evil_origins() {
    let extra = vec!["https://preview.ferromicro.org".to_owned()];
    assert!(is_allowed_origin("http://localhost:8080", &extra));
    assert!(is_allowed_origin("http://localhost", &extra));
    assert!(is_allowed_origin("http://127.0.0.1:5173", &extra));
    assert!(is_allowed_origin("https://schem.ferromicro.org", &extra));
    assert!(is_allowed_origin("https://preview.ferromicro.org", &extra));

    assert!(!is_allowed_origin("*", &extra));
    assert!(!is_allowed_origin("null", &extra));
    assert!(!is_allowed_origin("https://evil.example.com", &extra));
    assert!(!is_allowed_origin("http://localhost.evil.com", &extra));
    assert!(!is_allowed_origin("http://127.0.0.1:99999", &extra));
}

#[test]
fn parses_sim_bridge_cli_flags() -> Result<(), String> {
    let cfg = parse_sim_bridge_args(&[
        "--port".into(),
        "0".into(),
        "--token".into(),
        "abc123".into(),
        "--allow-origin".into(),
        "https://custom.local".into(),
        "--timeout".into(),
        "15".into(),
        "--openvaf".into(),
        "/opt/openvaf/bin/openvaf".into(),
        "--osdi-cache".into(),
        "/tmp/osdi-cache".into(),
        "--json".into(),
    ])?;
    assert_eq!(cfg.port, 0);
    assert_eq!(cfg.token, "abc123");
    assert_eq!(cfg.timeout_ms, 15_000);
    assert_eq!(
        cfg.openvaf_bin.as_deref(),
        Some(std::path::Path::new("/opt/openvaf/bin/openvaf"))
    );
    assert_eq!(
        cfg.osdi_cache_dir.as_deref(),
        Some(std::path::Path::new("/tmp/osdi-cache"))
    );
    assert!(cfg.json_startup);
    assert_eq!(cfg.allowed_origins, vec!["https://custom.local".to_owned()]);
    assert!(parse_sim_bridge_args(&["--token".into(), "".into()]).is_err());
    Ok(())
}

#[test]
fn derives_pdk_vars_and_model_dirs_from_sandbox_includes() -> Result<(), String> {
    let tmp = std::env::temp_dir().join(format!(
        "ferroschem-sim-bridge-pdk-test-{}",
        std::process::id()
    ));
    let ngspice_dir = tmp.join("sky130A").join("libs.tech").join("ngspice");
    let xschem_dir = tmp.join("sky130A").join("libs.tech").join("xschem");
    std::fs::create_dir_all(&ngspice_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&xschem_dir).map_err(|e| e.to_string())?;

    let (vars, model_dirs) = derive_pdk_env_from_sandbox_dirs(&[xschem_dir]);
    assert_eq!(
        vars.get("SKYWATER_MODELS").map(String::as_str),
        Some(ngspice_dir.to_string_lossy().as_ref())
    );
    assert_eq!(model_dirs, vec![ngspice_dir.to_string_lossy().into_owned()]);

    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}
