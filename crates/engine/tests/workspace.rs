// SPDX-License-Identifier: GPL-3.0-or-later
//! Opening a workspace through `workspace.*`: settings layered from a parent, the shared
//! file and the local file, tool paths held back until the workspace is trusted, and the
//! problems `workspace.check` reports.

use lunarschem_engine::Session;
use lunarschem_toolpaths::{Source, Tool};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The tool lookup is shared by the whole process, so these tests take turns.
static TOOL_LOOKUP: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn take_turn() -> std::sync::MutexGuard<'static, ()> {
    TOOL_LOOKUP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn files() -> Value {
    json!({
        "/ws/lunarschem.toml": "[workspace]\nschema = 1\nmembers = [\"amp\"]\n\n[pdk]\nname = \"sky130A\"\ncorner = \"tt\"\n\n[corners.tt]\nlib = \"tt\"\ntemperature = 27\n\n[tools]\nngspice = \"/opt/ws/bin/ngspice\"\n",
        "/ws/amp/lunarschem.yaml": "project:\n  name: amp\nsim:\n  extra_options: [\"reltol=1e-4\"]\ntestbenches:\n  gain:\n    file: tb/gain.sch\n    analysis: \"ac dec 10 1 1e9\"\n    corners: [tt]\n",
        "/ws/amp/lunarschem.local.toml": "[tools]\nngspice = \"bin/ngspice\"\n",
    })
}

#[test]
fn member_workspace_layers_parent_shared_and_local_settings() -> TestResult {
    let _turn = take_turn();
    let mut s = Session::new();
    let info = s.execute(
        "workspace.load",
        &json!({ "root": "/ws/amp", "files": files() }),
    )?;
    assert_eq!(info["name"], "amp");
    assert_eq!(info["parent_root"], "/ws");
    assert_eq!(info["format"], "yaml");
    assert_eq!(info["testbenches"], json!(["gain"]));
    assert_eq!(info["needs_trust"], true);

    let cfg = s.execute("project.config.get", &Value::Null)?;
    assert_eq!(cfg["config"]["pdk"]["name"], "sky130A");
    assert_eq!(cfg["config"]["pdk"]["corner"], "tt");

    let settings = s.execute("workspace.settings", &Value::Null)?;
    let layer_of = |key: &str| {
        settings["settings"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["key"] == key))
            .map(|r| r["layer"].clone())
    };
    assert_eq!(layer_of("pdk.name"), Some(json!("parent workspace")));
    assert_eq!(layer_of("project.name"), Some(json!("workspace file")));
    assert_eq!(layer_of("tools.ngspice"), Some(json!("local file")));

    // Model includes are looked for in the member's folder and the parent's; the
    // outermost folder is the project that an include outside of gets a warning.
    assert_eq!(s.workspace_folders(), ["/ws/amp", "/ws"]);
    assert_eq!(s.project_folder().as_deref(), Some("/ws"));

    // `[digital]` paths start from the folder whose file lists them.
    assert_eq!(s.digital_folder().as_deref(), Some("/ws/amp"));
    let shared = json!({
        "/ws/lunarschem.toml": "[workspace]\nmembers = [\"amp\"]\n[digital]\nsources = [\"rtl/*.v\"]\n",
        "/ws/amp/lunarschem.toml": "[project]\nname = \"amp\"\n",
    });
    s.execute(
        "workspace.load",
        &json!({ "root": "/ws/amp", "files": shared }),
    )?;
    assert_eq!(s.digital_folder().as_deref(), Some("/ws"));
    Ok(())
}

#[test]
fn tool_paths_apply_only_once_trusted_and_closing_removes_them() -> TestResult {
    let _turn = take_turn();
    let mut s = Session::new();
    s.execute(
        "workspace.load",
        &json!({ "root": "/ws/amp", "files": files() }),
    )?;
    let before = lunarschem_toolpaths::resolve(Tool::Ngspice);
    assert!(before.is_none_or(|r| !matches!(r.source, Source::Workspace | Source::Local)));

    let info = s.execute("workspace.trust_tools", &json!({ "trusted": true }))?;
    assert_eq!(info["needs_trust"], false);
    let local = lunarschem_toolpaths::resolve(Tool::Ngspice);
    assert_eq!(local.as_ref().map(|r| r.source), Some(Source::Local));
    // Relative paths in the local file are read from the workspace folder.
    assert_eq!(
        local.map(|r| r.path),
        Some(std::path::PathBuf::from("/ws/amp/bin/ngspice"))
    );

    let status = s.execute("tools.status", &Value::Null)?;
    let ngspice = status["tools"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["tool"] == "ngspice").cloned());
    assert_eq!(
        ngspice.map(|r| r["source"].clone()),
        Some(json!("local workspace file"))
    );

    s.execute("workspace.close", &Value::Null)?;
    let after = lunarschem_toolpaths::resolve(Tool::Ngspice);
    assert!(after.is_none_or(|r| !matches!(r.source, Source::Workspace | Source::Local)));
    Ok(())
}

#[test]
fn check_reports_undefined_corner_and_missing_tool_and_load_errors_name_the_line() -> TestResult {
    let _turn = take_turn();
    let mut s = Session::new();
    s.execute(
        "workspace.load",
        &json!({
            "root": "/w",
            "files": { "/w/lunarschem.toml": "[pdk]\ncorner = \"ff\"\n[corners.tt]\nlib = \"tt\"\n[tools]\nspicey = \"/x\"\nngspice = \"/does/not/exist/ngspice\"\n" }
        }),
    )?;
    let check = s.execute("workspace.check", &Value::Null)?;
    assert_eq!(check["ok"], false);
    let text = check["issues"].to_string();
    assert!(text.contains("ff"), "{text}");
    assert!(text.contains("does not exist"), "{text}");
    assert!(text.contains("spicey"), "{text}");

    let bad = s.execute(
        "workspace.load",
        &json!({ "root": "/b", "files": { "/b/lunarschem.toml": "[pdk]\nname = \"x\"\nname = \"y\"\n" } }),
    );
    let message = bad.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(message.contains("/b/lunarschem.toml:3"), "{message}");
    Ok(())
}

#[test]
fn the_workspace_sets_the_integration_method_and_a_session_may_change_it() -> TestResult {
    let _turn = take_turn();
    let mut s = Session::new();
    let load = |text: &str| json!({ "root": "/buck", "files": { "/buck/lunarschem.toml": text } });
    s.execute(
        "workspace.load",
        &load("[workspace]\nschema = 1\n[sim]\nmethod = \"gear\"\ntrtol = 1\n"),
    )?;
    let run = json!({ "deck": "* t\nR1 a 0 1k\n.tran 1n 1u\n.end\n" });
    let deck = |s: &mut Session| -> Result<String, Box<dyn std::error::Error>> {
        Ok(s.execute("sim.prepare", &run)?["deck"]
            .as_str()
            .unwrap_or_default()
            .to_owned())
    };
    let text = deck(&mut s)?;
    assert!(text.contains("method=gear") && text.contains("trtol=1"));

    s.execute("sim.config.set", &json!({ "method": "trap" }))?;
    assert!(deck(&mut s)?.contains("method=trap"));
    s.execute("sim.config.set", &json!({ "method": null }))?;
    assert!(deck(&mut s)?.contains("method=gear"));

    s.execute(
        "workspace.load",
        &load("[workspace]\nschema = 1\n[sim]\nmethod = \"euler\"\n"),
    )?;
    let err = deck(&mut s)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(err.contains("euler"), "{err}");
    Ok(())
}

/// `tools` and a run find a program in the folder that a workspace names, and so does the check.
#[test]
#[cfg(unix)]
fn check_takes_a_folder_with_the_program_inside() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;
    let _turn = take_turn();
    let dir = std::env::temp_dir().join(format!("lunarschem_check_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("bin"))?;
    std::fs::create_dir_all(dir.join("none"))?;
    let program = dir.join("bin/ngspice");
    std::fs::write(&program, "#!/bin/sh\n")?;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
    for (folder, ok) in [("bin", true), ("none", false)] {
        let mut s = Session::new();
        let text = format!("[tools]\nngspice = \"{}\"\n", dir.join(folder).display());
        s.execute(
            "workspace.load",
            &json!({ "root": "/w", "files": { "/w/lunarschem.toml": text } }),
        )?;
        let check = s.execute("workspace.check", &Value::Null)?;
        assert_eq!(check["ok"], ok, "{check}");
        s.execute("workspace.close", &Value::Null)?;
    }
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}
