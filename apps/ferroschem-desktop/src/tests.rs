// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `the app`.

use super::*;
use serde_json::Value;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn parses_cli_args_for_file_libs_and_home() -> Result<(), String> {
    let args = vec![
        "rc.sch".to_owned(),
        "--lib".to_owned(),
        "libs/basic".to_owned(),
        "--home".to_owned(),
    ];
    let parsed = parse_cli_args(&args)?;
    assert_eq!(parsed.file, Some(PathBuf::from("rc.sch")));
    assert_eq!(parsed.lib_dirs, vec![PathBuf::from("libs/basic")]);
    assert!(parsed.start_home);
    assert!(!parsed.show_help);

    let err = parse_cli_args(&["--bogus".to_owned()]);
    assert!(err.is_err());
    Ok(())
}

#[test]
fn loads_schematic_and_autoloads_sibling_symbol_from_disk() -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = env::temp_dir().join(format!("ferroschem_desktop_test_{nanos}"));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let sym_path = dir.join("res.sym");
    fs::write(
        &sym_path,
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=resistor}\nV {}\nS {}\nE {}\nL 4 0 -10 0 10 {}\n",
    )
    .map_err(|e| e.to_string())?;

    let sch_path = dir.join("top.sch");
    fs::write(
        &sch_path,
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nV {}\nS {}\nE {}\nC {res.sym} 0 0 0 0 {name=R1}\n",
    )
    .map_err(|e| e.to_string())?;

    let mut ui = FerroSchemUi::new();
    let res = load_file_into_ui(&mut ui, &sch_path, &[], false);
    let _ = fs::remove_dir_all(&dir);
    res?;

    assert_eq!(ui.session.document_name.as_deref(), Some("top.sch"));
    assert!(ui.source_path.is_some());
    assert_eq!(ui.view, AppView::Workspace);
    assert!(!ui.current_scene().items.is_empty());
    Ok(())
}

#[test]
fn control_client_drives_live_desktop_app_session_via_pump()
-> Result<(), Box<dyn std::error::Error>> {
    use std::thread;
    use std::time::Instant;

    use ferroschem_mcp::ControlClient;
    use serde_json::json;

    let args = parse_cli_args(&["--no-control".to_owned()])?;
    assert!(!args.enable_control);

    let mut app = DesktopApp::from_cli(&args);
    app.ui.new_schematic();
    let ctx = egui::Context::default();
    app.start_control_server(ctx.clone(), None);
    let server = app
        .control_server
        .as_ref()
        .ok_or("missing control server")?;
    let client = ControlClient::new(server.addr().to_string(), server.token());

    let worker = thread::spawn(move || -> Result<(Value, Value), String> {
        let add = client.execute(
            "sch.wire.add",
            &json!({ "a": [0, 0], "b": [40, 0], "lab": "VIN" }),
        )?;
        let count = client.execute("sch.wire.count", &Value::Null)?;
        Ok((add, count))
    });

    let deadline = Instant::now() + Duration::from_secs(10);
    while !worker.is_finished() && Instant::now() < deadline {
        app.pump_control_requests(&ctx);
        thread::sleep(Duration::from_millis(1));
    }
    app.pump_control_requests(&ctx);
    if !worker.is_finished() {
        return Err("timed out waiting for desktop control client worker".into());
    }

    let (_add, count) = worker.join().map_err(|_| "client thread panicked")??;
    assert_eq!(count, json!(1));
    Ok(())
}

#[test]
fn on_exit_cleans_up_control_session_discovery_file() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_cli_args(&[])?;
    let mut app = DesktopApp::from_cli(&args);
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let disc_path = std::env::temp_dir().join(format!(
        "ferroschem_desktop_exit_{}_{nonce}.json",
        std::process::id()
    ));
    let _ = fs::remove_file(&disc_path);

    let ctx = egui::Context::default();
    app.start_control_server(ctx, Some(disc_path.clone()));
    assert!(disc_path.exists(), "discovery file should exist on start");

    eframe::App::on_exit(&mut app, None);
    assert!(
        !disc_path.exists(),
        "discovery file should be removed on clean exit"
    );
    Ok(())
}

#[test]
fn fresh_desktop_starts_on_home_with_blank_tab_and_honors_blank_canvas_pref()
-> Result<(), Box<dyn std::error::Error>> {
    use ferroschem_ui_egui::StartupView;

    let args = parse_cli_args(&["--no-control".to_owned()])?;
    let fresh = DesktopApp::from_cli(&args);
    assert_eq!(fresh.ui.view, AppView::Home);
    assert!(fresh.ui.is_active_blank());
    assert!(fresh.ui.recent_docs.is_empty());

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = env::temp_dir().join(format!("ferroschem_desktop_startup_{nonce}"));
    fs::create_dir_all(&dir)?;
    let prefs_path = dir.join("prefs.json");
    let mut prefs = DesktopPreferences::default();
    prefs.startup_layout.view = StartupView::BlankCanvas;
    prefs.save_to_path(&prefs_path)?;

    let configured = DesktopApp::from_cli_with_prefs(&args, Some(prefs_path));
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(configured.ui.view, AppView::Workspace);
    assert!(configured.ui.is_active_blank());
    Ok(())
}
