// SPDX-License-Identifier: GPL-3.0-or-later
#[cfg(unix)]
use serde_json::Value;
use serde_json::json;

#[cfg(unix)]
use ferroschem_engine::EngineError;
use ferroschem_engine::Session;

const VA_RES: &str = r#"
module va_res(p, m);
  inout p, m;
  electrical p, m;
  parameter real r = 2k;
  analog I(p, m) <+ V(p, m) / r;
endmodule
"#;

#[test]
fn veriloga_inspect_generates_osdi_fsym_and_netlists_device_and_model_card()
-> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    let inspected = s.execute(
        "sim.veriloga.inspect",
        &json!({ "source": VA_RES, "osdi_path": "/cache/va_res.osdi" }),
    )?;
    assert_eq!(inspected["module"]["name"], json!("va_res"));
    let fsym_text = inspected["generated_fsym"]
        .as_str()
        .ok_or("missing generated_fsym")?;

    s.execute(
        "lib.register_symbol",
        &json!({ "name": "osdi/va_res.fsym", "text": fsym_text }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({
            "symbol": "osdi/va_res.fsym",
            "pos": [100.0, 0.0],
            "props": { "name": "N1", "model": "my_va_res", "r": "4k" }
        }),
    )?;
    // Connect p=(-50,0)->(50,0) and m=(50,0)->(150,0).
    s.execute(
        "sch.wire.add",
        &json!({ "a": [10.0, 0.0], "b": [50.0, 0.0], "lab": "IN" }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [150.0, 0.0], "b": [190.0, 0.0], "lab": "0" }),
    )?;

    let netlist = s.execute("netlist.spice", &json!({ "top_name": "va_top" }))?;
    let spice = netlist["spice"].as_str().ok_or("missing spice")?;
    assert!(
        spice.contains("N1 IN 0 my_va_res"),
        "unexpected spice:\n{spice}"
    );
    assert!(
        spice.contains(".model my_va_res va_res r=4k"),
        "unexpected spice:\n{spice}"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn compile_commands_stage_osdi_and_codemodel_and_script_blocks_them()
-> Result<(), Box<dyn std::error::Error>> {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("ferroschem-eng-cm-{}", std::process::id()));
    fs::create_dir_all(&dir)?;

    let mock_opv = dir.join("mock_opv.sh");
    fs::write(
        &mock_opv,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"OpenVAF 23.5\"; exit 0; fi\nout=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then shift; out=\"$1\"; fi; shift; done\nprintf \"OSDI\" > \"$out\"\n",
    )?;
    fs::set_permissions(&mock_opv, fs::Permissions::from_mode(0o755))?;

    let mock_cc = dir.join("mock_cc.sh");
    fs::write(
        &mock_cc,
        "#!/bin/sh\nout=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then shift; out=\"$1\"; fi; shift; done\nprintf \"CM\" > \"$out\"\n",
    )?;
    fs::set_permissions(&mock_cc, fs::Permissions::from_mode(0o755))?;

    let cm_src_dir = dir.join("csrc");
    fs::create_dir_all(&cm_src_dir)?;
    let cm_src = cm_src_dir.join("gain.c");
    fs::write(&cm_src, "void gain(void) {}\n")?;

    let mut s = Session::new();
    let va_res = s.execute(
        "sim.veriloga.compile",
        &json!({
            "source": VA_RES,
            "openvaf_bin": mock_opv.to_string_lossy(),
            "cache_dir": dir.join("osdi_cache").to_string_lossy(),
            "register_symbol": true,
        }),
    )?;
    assert_eq!(va_res["registered_symbol"], json!("osdi/va_res.fsym"));

    let cm_res = s.execute(
        "sim.xspice.compile",
        &json!({
            "path": cm_src.to_string_lossy(),
            "name": "my_cm",
            "allowed_dirs": [cm_src_dir.to_string_lossy()],
            "compiler": mock_cc.to_string_lossy(),
            "cache_dir": dir.join("cm_cache").to_string_lossy(),
        }),
    )?;
    assert_eq!(cm_res["name"], json!("my_cm"));

    let prepared = s.execute("sim.prepare", &Value::Null)?;
    let init = prepared["spiceinit"].as_str().unwrap_or("");
    assert!(
        init.lines().any(|l| l.starts_with("osdi ")),
        "missing osdi:\n{init}"
    );
    assert!(init.contains("codemodel "), "missing codemodel:\n{init}");
    assert_eq!(prepared["osdi_libs"].as_array().map(Vec::len), Some(1));
    assert_eq!(prepared["codemodels"].as_array().map(Vec::len), Some(1));

    // A saved design opened later: the library its symbol names was not compiled here (it is
    // outside the app's own cache), so it is refused with the reason instead of being loaded.
    let mut later = Session::new();
    let symbol = va_res["generated_fsym"].as_str().unwrap_or_default();
    later
        .library
        .insert_symbol("va_res.fsym", ferroschem_format::parse_symbol(symbol)?);
    let unused = later.execute(
        "sim.prepare",
        &json!({ "deck": "* t\nR1 a 0 1\n.op\n.end\n" }),
    )?;
    assert!(unused["osdi_libs"].as_array().is_none_or(Vec::is_empty));
    let deck = "* t\nN1 a 0 m\n.model m va_res r=1\n.op\n.end\n";
    let refused = later.execute("sim.prepare", &json!({ "deck": deck }));
    assert!(refused.is_err_and(|e| e.to_string().contains("not compiled on this computer")));

    let script_blocked = s.execute(
        "script.eval",
        &json!({
            "lang": "lua",
            "code": "return pcall(ferroschem.exec, 'sim.xspice.compile', {})"
        }),
    )?;
    assert_eq!(script_blocked["result"], json!(false));

    let batch_blocked = s.execute(
        "edit.batch",
        &json!({
            "label": "bad",
            "commands": [{ "id": "sim.veriloga.compile", "params": {} }]
        }),
    );
    assert!(matches!(batch_blocked, Err(EngineError::InvalidParams(_))));

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
