// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for `lunarschem-web`'s `window.lunarschem` command bridge,
//! `WebHosts` request routing, storage/export/ingest hooks, and snapshot fields.

use std::sync::{Arc, Mutex};

use lunarschem_ui_egui::{CheckPage, LunarSchemUi, SimDelivery, Verdict, WebSimBackendMode};
use lunarschem_web::bridge::{
    SharedBridge, WebHosts, apply_bridge_command, handle_web_platform_requests,
    parse_dispatch_inputs, snapshot_ui,
};
use lunarschem_web::file_io::{
    MAX_OPEN_BATCH_FILES, WebFileAction, WebFileEvent, WebFileIoHost, WebPickedFile,
};
use lunarschem_web::sim_web::{BridgeHealthInfo, WebSimAction, WebSimEvent, WebSimHost};
use lunarschem_web::storage::{MemoryStorageBackend, WebStorageHost};
use serde_json::{Value, json};

const CUSTOM_SYM: &str = "\
v {xschem version=3.4.8 file_version=1.2}
G {}
K {type=resistor
format=\"@name @pinlist @value\"
template=\"name=R1 value=1k\"}
V {}
S {}
E {}
L 4 0 -20 0 20 {}
B 5 -2.5 -22.5 2.5 -17.5 {name=P dir=inout}
B 5 -2.5 17.5 2.5 22.5 {name=M dir=inout}
";

const CUSTOM_SCH: &str = "\
v {xschem version=3.4.8 file_version=1.2}
G {}
K {}
V {}
S {}
E {}
N 0 -60 0 -20 {lab=VIN}
N 0 20 0 60 {lab=GND}
C {custom_r.sym} 0 0 0 0 {name=R1 value=3.3k}
";

#[test]
fn bridge_commands_switch_samples_themes_palettes_panels_and_export_state() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();

    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "load_sample",
        &json!({ "id": "divider_lsch" }),
    )?;
    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_theme",
        &json!({ "theme": "lunar_light" }),
    )?;
    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_palette",
        &json!({ "palette": "paper" }),
    )?;
    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_typography",
        &json!({
            "ui_font": "ibm_plex_sans",
            "code_font": "hack",
            "ui_size": 14.0,
            "code_size": 15.0
        }),
    )?;
    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_panels",
        &json!({ "browser_collapsed": true, "inspector_collapsed": true }),
    )?;
    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "toggle_grid",
        &json!({ "show": false }),
    )?;

    let snap = snapshot_ui(&ui, &hosts, true);
    assert_eq!(snap.document_name.as_deref(), Some("divider.lsch"));
    assert_eq!(snap.theme, "lunar_light");
    assert_eq!(snap.palette, "paper");
    assert_eq!(snap.ui_font, "ibm_plex_sans");
    assert_eq!(snap.code_font, "hack");
    assert!((snap.ui_font_size - 14.0).abs() < 1e-4);
    assert!((snap.code_font_size - 15.0).abs() < 1e-4);
    assert!(snap.browser_collapsed);
    assert!(snap.inspector_collapsed);
    assert!(!snap.show_grid);
    assert!(snap.online);

    let err = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "zoom",
        &json!({ "factor": -1.0 }),
    );
    assert!(err.is_err());
    Ok(())
}

#[test]
fn shared_bridge_queues_and_drains_commands_without_panicking() {
    let bridge = SharedBridge::new();
    bridge.enqueue("fit".to_owned(), json!({}));
    bridge.enqueue("set_theme".to_owned(), json!({ "theme": "gruvbox" }));

    let drained = bridge.drain_commands();
    assert_eq!(drained.len(), 2);
    assert!(bridge.drain_commands().is_empty());

    let ui = LunarSchemUi::new();
    let hosts = WebHosts::new();
    bridge.publish_snapshot(snapshot_ui(&ui, &hosts, false));
    let snap = bridge.latest_snapshot();
    assert!(snap.as_ref().is_some_and(|s| !s.online));

    bridge.publish_result(json!({ "ok": true, "command": "net.list", "result": { "nets": [] } }));
    let res = bridge.last_result();
    assert_eq!(
        res.as_ref()
            .and_then(|v| v.get("command"))
            .and_then(Value::as_str),
        Some("net.list")
    );
}

#[test]
fn web_platform_handler_opens_netlist_preview_and_drains_file_intents() {
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();

    ui.request_export_netlist(lunarschem_ui_egui::NetlistExportFormat::Spice);
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert!(ui.pending_platform_requests().is_empty());
    assert_eq!(hosts.file.pump_events(&mut ui), 1);
    assert!(ui.panels.netlist.open);
    assert!(
        ui.netlist_preview
            .text
            .as_deref()
            .is_some_and(|s| s.contains("R1"))
    );

    ui.request_open_file();
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert!(ui.pending_platform_requests().is_empty());
    assert_eq!(hosts.file.pump_events(&mut ui), 1);
    assert!(ui.last_error().is_some());
}

#[test]
fn bridge_assistant_commands_gate_features_and_never_expose_api_key() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();
    assert!(!snapshot_ui(&ui, &hosts, true).show_ai_features);
    assert!(
        apply_bridge_command(
            &mut ui,
            &mut hosts,
            true,
            "set_assistant_panel",
            &json!({ "open": true }),
        )
        .is_err()
    );

    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_ai_features",
        &json!({ "enabled": true }),
    )?;
    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_assistant_panel",
        &json!({ "open": true }),
    )?;
    let configured = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "configure_assistant",
        &json!({
            "provider": "anthropic",
            "endpoint_url": "https://api.anthropic.com/v1/messages",
            "model": "claude-sonnet",
            "api_key": "sk-ant-never-leak-to-bridge",
            "review_before_apply": true,
        }),
    )?;
    assert!(!configured.to_string().contains("sk-ant-never-leak"));

    let snap = snapshot_ui(&ui, &hosts, true);
    assert!(snap.show_ai_features);
    assert!(snap.assistant_panel_open);
    assert!(snap.assistant_has_key);
    assert!(snap.ai_review_before_apply);

    let sent = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "assistant_send",
        &json!({ "prompt": "List nets" }),
    )?;
    assert_eq!(sent.get("busy").and_then(Value::as_bool), Some(true));
    assert!(snapshot_ui(&ui, &hosts, true).assistant_busy);

    apply_bridge_command(&mut ui, &mut hosts, true, "assistant_stop", &json!({}))?;
    assert!(!snapshot_ui(&ui, &hosts, true).assistant_busy);

    apply_bridge_command(&mut ui, &mut hosts, true, "assistant_clear", &json!({}))?;
    assert_eq!(snapshot_ui(&ui, &hosts, true).assistant_message_count, 0);
    Ok(())
}

#[test]
fn bridge_m7_storage_ingest_recent_and_export_hooks_round_trip() -> Result<(), String> {
    let actions: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let actions_clone = Arc::clone(&actions);

    let backend = MemoryStorageBackend::new();
    let file_host = WebFileIoHost::with_dispatcher(move |action, channel| {
        if let Ok(mut log) = actions_clone.lock() {
            let tag = match &action {
                WebFileAction::OpenDialog => "open",
                WebFileAction::SaveHandle { .. } => "save_handle",
                WebFileAction::DownloadSave { .. } => "download_save",
                WebFileAction::SaveAsDialog { .. } => "save_as",
                WebFileAction::ExportNetlist { .. } => "export_netlist",
                WebFileAction::OpenRawDialog { .. } => "open_raw",
                WebFileAction::OpenScriptDialog => "open_script",
                WebFileAction::OpenHdlDialog => "open_hdl",
                WebFileAction::OpenLayoutDialog => "open_layout",
                WebFileAction::OpenCellFileDialog { .. } => "open_cell_file",
                WebFileAction::OpenWaveformsDialog => "open_waveforms",
                WebFileAction::OpenModelDialog => "open_model",
                WebFileAction::DownloadBytes { .. } => "download_bytes",
                WebFileAction::OpenFolderFile { .. } => "open_folder_file",
            };
            log.push(tag.to_owned());
        }
        match action {
            WebFileAction::SaveAsDialog {
                tab_id, save_id, ..
            } => {
                channel.push_event(WebFileEvent::Saved {
                    tab_id,
                    save_id,
                    saved_name: "saved_amp.sch".to_owned(),
                    handle_id: Some(9),
                });
            }
            WebFileAction::ExportNetlist {
                format,
                suggested_name,
                ..
            } => {
                channel.push_event(WebFileEvent::ExportedNetlist {
                    format,
                    saved_name: suggested_name,
                });
            }
            _ => {}
        }
    });

    let mut hosts = WebHosts {
        file: file_host,
        storage: WebStorageHost::with_backend(Box::new(backend)),
        ..WebHosts::new()
    };
    let mut ui = LunarSchemUi::new();
    hosts.storage.request_bootstrap(&ui);
    let _ = hosts
        .storage
        .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

    // 1. Ingest a schematic + companion symbol batch, then flush to storage.
    let ingested = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "ingest_files",
        &json!({
            "source": "drag_drop",
            "files": [
                { "name": "amp.sch", "text": CUSTOM_SCH },
                { "name": "custom_r.sym", "text": CUSTOM_SYM },
            ]
        }),
    )?;
    assert_eq!(
        ingested.get("cached_symbol_count").and_then(Value::as_u64),
        Some(1)
    );
    assert_eq!(
        ingested.get("document_name").and_then(Value::as_str),
        Some("amp.sch")
    );
    assert_eq!(
        ingested.get("persistence_status").and_then(Value::as_str),
        Some("saved_local")
    );

    let flushed = apply_bridge_command(&mut ui, &mut hosts, false, "storage_flush", &json!({}))?;
    assert_eq!(
        flushed.get("persistence_status").and_then(Value::as_str),
        Some("offline_saved")
    );
    assert_eq!(flushed.get("online").and_then(Value::as_bool), Some(false));

    // 2. Export SPICE & VHDL verifies preview payload and download dispatch.
    let exported = apply_bridge_command(&mut ui, &mut hosts, true, "export_spice", &json!({}))?;
    assert!(
        exported
            .get("spice")
            .and_then(Value::as_str)
            .is_some_and(|s| s.contains("R1 VIN GND 3.3k"))
    );
    let exported_vhdl = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "export_netlist",
        &json!({ "format": "vhdl" }),
    )?;
    assert_eq!(
        exported_vhdl.get("format").and_then(Value::as_str),
        Some("vhdl")
    );
    assert!(
        exported_vhdl
            .get("content")
            .and_then(Value::as_str)
            .is_some_and(|s| s.contains("entity amp is"))
    );

    // 3. Save As binds handle -> subsequent Save uses handle in-place.
    apply_bridge_command(&mut ui, &mut hosts, true, "save_file_as", &json!({}))?;
    assert!(!snapshot_ui(&ui, &hosts, true).dirty);
    apply_bridge_command(&mut ui, &mut hosts, true, "save_file", &json!({}))?;

    // 4. Import PDK library bundle, open component picker, search & place PDK device.
    let imported = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "import_library_bundle",
        &json!({
            "name": "sky130A",
            "files": [
                {
                    "name": "sky130_fd_pr/nfet_01v8.sym",
                    "text": "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=nmos\nformat=\"@name @pinlist sky130_fd_pr__nfet_01v8 L=@L W=@W\"\ntemplate=\"name=M1 L=0.15 W=1\"}\nV {}\nS {}\nE {}\nB 5 -2.5 -2.5 2.5 2.5 {name=D dir=inout}\n"
                }
            ]
        }),
    )?;
    assert_eq!(imported["summary"]["symbol_count"], json!(1));
    assert_eq!(imported["snapshot"]["imported_library_count"], json!(1));

    let picker_snap = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "open_component_picker",
        &json!({}),
    )?;
    assert_eq!(picker_snap["component_picker_open"], json!(true));

    let found = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "execute",
        &json!({ "command": "lib.search", "params": { "query": "nfet_01v8" } }),
    )?;
    assert_eq!(found["items"][0]["id"], json!("sky130_fd_pr/nfet_01v8.sym"));

    let placed = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "execute",
        &json!({
            "command": "sch.instance.place",
            "params": { "symbol": "sky130_fd_pr/nfet_01v8.sym", "pos": [40.0, 40.0] }
        }),
    )?;
    assert_eq!(placed["name"], json!("M1"));

    // 4. Close the ingested tab, switch to Home, and re-open via `open_recent`.
    assert!(ui.close_tab(1));
    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_view",
        &json!({ "view": "home" }),
    )?;
    let reopened = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "open_recent",
        &json!({ "id": "amp.sch" }),
    )?;
    assert_eq!(
        reopened.get("view").and_then(Value::as_str),
        Some("workspace")
    );
    assert_eq!(
        reopened.get("document_name").and_then(Value::as_str),
        Some("amp.sch")
    );

    let log = actions.lock().map_err(|e| e.to_string())?;
    assert_eq!(
        log.as_slice(),
        ["export_netlist", "export_netlist", "save_as", "save_handle"]
    );

    // 5. Reject oversize batch input cleanly without panicking.
    let too_many: Vec<Value> = (0..=MAX_OPEN_BATCH_FILES)
        .map(|i| json!({ "name": format!("f{i}.sch"), "text": "v {}\n" }))
        .collect();
    assert!(
        apply_bridge_command(
            &mut ui,
            &mut hosts,
            true,
            "ingest_files",
            &json!({ "files": too_many }),
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn web_platform_handles_raw_import_export_and_web_sim_backends() -> Result<(), String> {
    let actions: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let actions_log = Arc::clone(&actions);
    let sim_log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sim_log_cb = Arc::clone(&sim_log);
    let sample_raw = b"Title: web\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(out)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t1.5\n".to_vec();
    let raw_for_file = sample_raw.clone();
    let raw_for_sim = sample_raw;

    let mut ui = LunarSchemUi::new();
    ui.enable_web_sim();
    let mut hosts = WebHosts {
        served: None,
        file: WebFileIoHost::with_dispatcher(move |action, channel| {
            if let Ok(mut guard) = actions_log.lock() {
                match &action {
                    WebFileAction::OpenRawDialog { tab_id, append } => {
                        guard.push("open_raw".to_owned());
                        channel.push_event(WebFileEvent::RawImported {
                            tab_id: *tab_id,
                            file_name: "web.raw".to_owned(),
                            bytes: raw_for_file.clone(),
                            append: *append,
                        });
                    }
                    WebFileAction::DownloadBytes { filename, .. } => {
                        guard.push(format!("download:{filename}"));
                        channel.push_event(WebFileEvent::ExportedBytes {
                            saved_name: filename.clone(),
                        });
                    }
                    _ => {}
                }
            }
        }),
        sim: WebSimHost::with_dispatcher(move |action, channel| {
            if let Ok(mut guard) = sim_log_cb.lock() {
                match action {
                    WebSimAction::RunWasmWorker(req) => {
                        guard.push(format!("wasm:models={}", req.model_files.len()));
                        channel.push_event(WebSimEvent::RunFinished {
                            run_id: req.run_id,
                            tab_id: req.tab_id,
                            outcome: Ok(SimDelivery {
                                raw_bytes: raw_for_sim.clone(),
                                log: "ngspice-47 wasm ok".to_owned(),
                                simulator_version: Some("ngspice-47".to_owned()),
                                duration_ms: Some(9),
                                digital_vcd: None,
                            }),
                        });
                    }
                    WebSimAction::CheckBridgeHealth { bridge_url, .. } => {
                        guard.push(format!("health:{bridge_url}"));
                        channel.push_event(WebSimEvent::BridgeHealth(Ok(BridgeHealthInfo {
                            version: "ngspice-47".to_owned(),
                            openvaf_version: None,
                            pdk_vars: Default::default(),
                            layout: None,
                        })));
                    }
                    WebSimAction::RunBridge {
                        request,
                        bridge_url,
                        ..
                    } => {
                        guard.push(format!(
                            "bridge:{bridge_url}:models={}",
                            request.model_files.len()
                        ));
                        channel.push_event(WebSimEvent::RunFinished {
                            run_id: request.run_id,
                            tab_id: request.tab_id,
                            outcome: Ok(SimDelivery {
                                raw_bytes: raw_for_sim.clone(),
                                log: "bridge ok".to_owned(),
                                simulator_version: Some("ngspice-47".to_owned()),
                                duration_ms: Some(4),
                                digital_vcd: None,
                            }),
                        });
                    }
                    WebSimAction::CancelRun { run_id } => {
                        guard.push(format!("cancel:{run_id}"));
                    }
                    WebSimAction::RunBridgeHdl { run_id, lint, .. } => {
                        guard.push(format!("hdl:{run_id}:lint={lint}"));
                    }
                    WebSimAction::ReadCells { id, .. } => {
                        guard.push(format!("cells:{id}"));
                    }
                    WebSimAction::FetchModel { id, .. } => {
                        guard.push(format!("model-fetch:{id}"));
                    }
                    WebSimAction::RunBridgeLayout { run_id, .. }
                    | WebSimAction::CancelLayout { run_id } => {
                        guard.push(format!("layout:{run_id}"));
                    }
                }
            }
        }),
        storage: WebStorageHost::new(),
        assistant: lunarschem_web::assistant_web::WebAssistantHost::new(),
        library: lunarschem_web::library_web::WebLibraryHost::new(),
        runtime_probe: Default::default(),
    };

    // 1. Import a library symbol + model file and run In-Browser ngspice-wasm via `run_sim`.
    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "import_library_bundle",
        &json!({
            "name": "lab_pdk",
            "files": [
                { "name": "diode.sym", "text": CUSTOM_SYM },
                { "name": "models/diode.lib", "text": ".model D1 D\n" }
            ]
        }),
    )?;
    let wasm_snap = apply_bridge_command(&mut ui, &mut hosts, true, "run_sim", &json!({}))?;
    assert_eq!(wasm_snap["sim_has_results"], json!(true));
    assert_eq!(wasm_snap["sim_backend_mode"], json!("in_browser_wasm"));
    assert_eq!(wasm_snap["sim_save_currents"], json!(true));
    assert_eq!(wasm_snap["sim_show_op_badges"], json!(true));
    assert_eq!(wasm_snap["waveform_theme"], json!("match_app"));
    assert!(
        wasm_snap["sim_status"]
            .as_str()
            .is_some_and(|s| s.starts_with("completed:"))
    );

    let probe_snap = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_tool",
        &json!({ "tool": "probe" }),
    )?;
    assert_eq!(probe_snap["active_tool"], json!("probe"));
    let drawer_snap = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_sim_drawer",
        &json!({ "open": true }),
    )?;
    assert_eq!(drawer_snap["sim_drawer_open"], json!(true));
    let wf_snap = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_waveform_mode",
        &json!({ "mode": "full_page" }),
    )?;
    assert_eq!(wf_snap["waveform_mode"], json!("full_page"));
    assert!(wf_snap["waveform_pane_count"].as_u64().unwrap_or(0) >= 1);

    // Verify `cancel_sim` clears active run and dispatches `CancelRun`.
    ui.trigger_run_sim();
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert!(hosts.sim.has_active_run());
    let cancel_snap = apply_bridge_command(&mut ui, &mut hosts, true, "cancel_sim", &json!({}))?;
    assert_eq!(cancel_snap["sim_running"], json!(false));
    assert!(!hosts.sim.has_active_run());

    // 2. Switch to Local Bridge with token -> snapshot exposes `sim_bridge_has_token` but NEVER the token.
    let secret_tok = "bridge-token-never-in-snapshot";
    let bridge_cfg_snap = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_sim_backend",
        &json!({
            "mode": "local_bridge",
            "bridge_url": "http://127.0.0.1:17410/",
            "bridge_token": secret_tok,
        }),
    )?;
    assert_eq!(bridge_cfg_snap["sim_backend_mode"], json!("local_bridge"));
    assert_eq!(bridge_cfg_snap["sim_bridge_has_token"], json!(true));
    assert!(!bridge_cfg_snap.to_string().contains(secret_tok));

    let health_snap =
        apply_bridge_command(&mut ui, &mut hosts, true, "test_sim_bridge", &json!({}))?;
    assert_eq!(
        health_snap["sim_bridge_health"],
        json!("connected:ngspice-47")
    );

    let bridge_run_snap = apply_bridge_command(&mut ui, &mut hosts, true, "run_sim", &json!({}))?;
    assert_eq!(bridge_run_snap["sim_has_results"], json!(true));

    // 3. RawOnly mode blocks simulation cleanly; Import .raw + Export .raw still work.
    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_sim_backend",
        &json!({ "mode": "raw_only" }),
    )?;
    let raw_only_snap = apply_bridge_command(&mut ui, &mut hosts, true, "run_sim", &json!({}))?;
    assert!(
        raw_only_snap["toast_error"]
            .as_str()
            .is_some_and(|m| m.contains("Import Only"))
    );

    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_waveform_mode",
        &json!({ "mode": "off" }),
    )?;
    ui.request_import_raw();
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert_eq!(hosts.file.pump_events(&mut ui), 1);
    assert!(ui.session.sim_dataset().is_some());
    // A tab was preferred above, so the results open the document's tab.
    assert_eq!(snapshot_ui(&ui, &hosts, true).waveform_mode, "full_page");

    ui.request_export_raw();
    handle_web_platform_requests(&mut ui, &mut hosts);
    let logged = actions.lock().map(|g| g.clone()).unwrap_or_default();
    assert_eq!(logged.len(), 2);
    assert_eq!(logged[0], "open_raw");
    assert!(logged[1].starts_with("download:"));

    let sim_events = sim_log.lock().map(|g| g.clone()).unwrap_or_default();
    assert_eq!(sim_events.len(), 5);
    assert_eq!(sim_events[0], "wasm:models=1");
    assert_eq!(sim_events[1], "wasm:models=1");
    assert!(sim_events[2].starts_with("cancel:"));
    assert_eq!(sim_events[3], "health:http://127.0.0.1:17410");
    assert_eq!(sim_events[4], "bridge:http://127.0.0.1:17410:models=1");

    // 4. Desktop-only Python execution is cleanly rejected on Web, directing users to Lua.
    let py_run_id = ui.request_run_python_script(Some("gen.py".to_owned()), 5_000);
    assert!(py_run_id > 0);
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert!(matches!(
        &ui.python_runner.status,
        lunarschem_ui_egui::PythonRunStatus::Failed { message } if message.contains("Lua")
    ));
    Ok(())
}

#[test]
fn web_script_console_bridge_and_lua_file_picker_round_trip() -> Result<(), String> {
    let file_host = WebFileIoHost::with_dispatcher(|action, channel| {
        if let WebFileAction::OpenScriptDialog = action {
            channel.push_event(WebFileEvent::ScriptOpened {
                file: WebPickedFile::from_bytes(
                    "add_wire.lua",
                    b"lunarschem.add_wire({0, 0}, {40, 0}, { lab = \"WEB_LUA\" })\nreturn 99\n"
                        .to_vec(),
                    None,
                ),
            });
        }
    });
    let mut hosts = WebHosts {
        file: file_host,
        ..WebHosts::new()
    };
    let mut ui = LunarSchemUi::new();
    ui.new_schematic();

    // 1. Bridge commands toggle console, collapse, and evaluate Lua/Tcl scripts.
    let snap = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_script_console",
        &json!({ "open": true, "collapsed": false, "lang": "lua" }),
    )?;
    assert_eq!(snap["script_console_open"], true);
    assert_eq!(snap["script_console_lang"], "lua");

    let eval_snap = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "eval_script",
        &json!({ "lang": "tcl", "code": "puts {from web}; expr {3 * 7}" }),
    )?;
    assert_eq!(eval_snap["script_console_lang"], "tcl");
    assert_eq!(eval_snap["script_console_log_count"], 1);

    // 2. Requesting OpenScriptFileDialog via WebFileIoHost loads & executes `.lua`.
    ui.request_open_script_file();
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert_eq!(hosts.file.pump_events(&mut ui), 1);
    assert_eq!(ui.script_console.lang.as_str(), "lua");
    assert_eq!(ui.script_console.log.len(), 2);
    assert_eq!(
        ui.session
            .document
            .as_schematic()
            .map_or(0, |s| s.wires.len()),
        1
    );
    Ok(())
}

#[test]
fn bridge_supports_symbol_editor_make_symbol_and_edit_symbol() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();

    // 1. Create blank symbol & switch drawing tools via bridge.
    let new_sym = apply_bridge_command(&mut ui, &mut hosts, true, "new_symbol", &json!({}))?;
    assert_eq!(new_sym["document_kind"], "symbol");
    assert_eq!(new_sym["document_name"], "Untitled.lsym");

    let pin_tool = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_tool",
        &json!({ "tool": "draw_pin" }),
    )?;
    assert_eq!(pin_tool["active_tool"], "draw_pin");

    // 2. Load a schematic with ports and run Make Symbol (`power_tb`), opening a symbol tab.
    let block_sch = "\
v {xschem version=3.4.8 file_version=1.2}
G {}
K {}
V {}
S {}
E {}
C {ipin.sym} 0 -40 0 0 {name=p1 lab=VDD}
C {ipin.sym} 0 0 0 0 {name=p2 lab=IN}
C {opin.sym} 0 40 0 0 {name=p3 lab=OUT}
";
    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "load_document",
        &json!({ "name": "amp_block.sch", "text": block_sch }),
    )?;
    let made = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "make_symbol",
        &json!({ "pin_layout": "power_tb" }),
    )?;
    assert_eq!(made["document_kind"], "symbol");
    assert_eq!(made["document_name"], "amp_block.sym");
    assert_eq!(made["pin_count"], 3);

    // 3. Edit a symbol referenced by name via `edit_symbol`.
    let edited = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "edit_symbol",
        &json!({ "symbol": "res.sym" }),
    )?;
    assert_eq!(edited["document_kind"], "symbol");
    assert_eq!(edited["document_name"], "res.sym");
    assert_eq!(edited["pin_count"], 2);
    Ok(())
}

#[test]
fn bridge_supports_phase4_clipboard_rubberband_highlight_find_and_erc() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();

    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_rubberband",
        &json!({ "mode": "straight" }),
    )?;
    assert_eq!(snapshot_ui(&ui, &hosts, true).rubberband_mode, "straight");

    ui.select_all();
    let copied = apply_bridge_command(&mut ui, &mut hosts, true, "copy", &json!({}))?;
    assert_eq!(copied["clipboard_present"], json!(true));

    let pasted = apply_bridge_command(&mut ui, &mut hosts, true, "paste", &json!({}))?;
    assert_eq!(pasted["active_tool"], json!("paste"));

    ui.set_tool(lunarschem_ui_egui::ActiveTool::Select);
    let hl = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "highlight_net",
        &json!({ "net": "VOUT" }),
    )?;
    assert_eq!(hl["highlighted_nets"], json!(["VOUT"]));

    let cleared = apply_bridge_command(&mut ui, &mut hosts, true, "clear_highlights", &json!({}))?;
    assert_eq!(cleared["highlighted_nets"], json!([]));

    let found = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "find",
        &json!({ "query": "R1", "hierarchy": false }),
    )?;
    assert!(!found["matches"].as_array().is_none_or(Vec::is_empty));

    let erc = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "erc_run",
        &json!({ "hierarchy": true }),
    )?;
    assert!(erc["report"]["sheets_checked"].as_u64().unwrap_or(0) >= 1);
    assert!(erc["snapshot"]["erc_error_count"].is_number());
    Ok(())
}

#[test]
fn bridge_snapshot_populates_canvas_stats_after_frame() {
    let ctx = egui::Context::default();
    let mut ui = LunarSchemUi::new();
    let hosts = WebHosts::new();

    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_max(
            egui::Pos2::ZERO,
            egui::Pos2::new(1280.0, 800.0),
        )),
        ..egui::RawInput::default()
    };
    let _ = ctx.run(input, |ctx| {
        ui.ui(ctx);
    });

    let snap = snapshot_ui(&ui, &hosts, true);
    assert!(snap.canvas_stats.total_items > 0);
    assert!(snap.canvas_stats.drawn_items > 0);
    assert_eq!(
        snap.canvas_stats.total_items,
        snap.canvas_stats.culled_items
            + snap.canvas_stats.drawn_items
            + snap.canvas_stats.lod_skipped
    );
}

#[test]
fn parse_dispatch_inputs_rejects_non_string_or_empty_cmd_and_bad_json() {
    assert_eq!(
        parse_dispatch_inputs(None, Some("{}")),
        Err("invalid command: expected non-empty string".to_owned())
    );
    assert_eq!(
        parse_dispatch_inputs(Some("   "), Some("{}")),
        Err("invalid command: expected non-empty string".to_owned())
    );
    assert_eq!(
        parse_dispatch_inputs(Some("fit"), None),
        Ok(("fit".to_owned(), Value::Null))
    );
    assert_eq!(
        parse_dispatch_inputs(Some(" fit "), Some("")),
        Ok(("fit".to_owned(), Value::Null))
    );
    assert_eq!(
        parse_dispatch_inputs(Some("set_view"), Some("{\"view\":\"home\"}")),
        Ok(("set_view".to_owned(), json!({ "view": "home" })))
    );
    let res = parse_dispatch_inputs(Some("set_view"), Some("{bad json"));
    assert!(
        matches!(&res, Err(err) if err.contains("invalid params JSON")),
        "malformed JSON must return Err, got: {res:?}"
    );
}

#[test]
fn bridge_controls_multi_corner_waveform_overlays_and_active_plot() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();

    for (corner, scale) in [("tt", 1.0_f64), ("ff", 1.2), ("ss", 0.8)] {
        let asc = format!(
            "Title: corner_test\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(out)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t{scale}\n"
        );
        let _ = apply_bridge_command(
            &mut ui,
            &mut hosts,
            true,
            "execute",
            &json!({
                "command": "sim.load_raw",
                "params": {
                    "raw_ascii": asc,
                    "append": corner != "tt",
                    "corner": corner,
                }
            }),
        )?;
    }

    let snap_all = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_waveform_overlays",
        &json!({ "all": true }),
    )?;
    assert_eq!(snap_all["waveform_overlay_count"], json!(3));
    assert_eq!(snap_all["waveform_overlay_plots"], json!([0, 1, 2]));

    let snap_plot1 = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_waveform_plot",
        &json!({ "index": 1 }),
    )?;
    assert_eq!(snap_plot1["waveform_active_plot"], json!(1));
    assert_eq!(snap_plot1["waveform_overlay_count"], json!(3));

    // Also render one frame so UI state syncs cleanly.
    let _ = ctx.run(egui::RawInput::default(), |ctx| ui.ui(ctx));
    Ok(())
}

#[test]
fn bridge_registers_subcircuit_schematics_and_reports_pending_close_tab() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();

    let reg = apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "register_schematic",
        &json!({
            "name": "sub_block.sch",
            "text": "v {xschem version=3.4.8 file_version=1.2}\nC {devices/res.sym} 0 0 0 0 {name=R1 value=1k m=1}\n"
        }),
    )?;
    assert_eq!(reg["registered"], json!("sub_block.sch"));
    assert!(ui.session.library.contains_schematic("sub_block.sch"));

    ui.commit_wire(
        lunarschem_core::Point::new(0.0, 0.0),
        lunarschem_core::Point::new(40.0, 0.0),
        lunarschem_ui_egui::WireElbowMode::HorizontalFirst,
    );
    assert!(!ui.request_close_tab(0));
    let snap = snapshot_ui(&ui, &hosts, true);
    assert_eq!(snap.pending_close_tab, snap.document_name);
    Ok(())
}

#[test]
fn set_panel_drives_every_panel_and_the_snapshot_reports_it() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();
    let mut send = |ui: &mut LunarSchemUi, cmd: &str, params: Value| {
        apply_bridge_command(ui, &mut hosts, true, cmd, &params)
    };
    send(&mut ui, "set_ai_features", json!({ "enabled": true }))?;

    let slugs = [
        "script_console",
        "netlist",
        "waveforms",
        "erc",
        "find",
        "sim_setup",
        "assistant",
    ];
    for panel in slugs {
        let state = send(
            &mut ui,
            "set_panel",
            json!({ "panel": panel, "open": true, "placement": "bottom" }),
        )?;
        let entry = &state["panels"][panel];
        assert_eq!(entry["open"], true, "{panel}");
        assert_eq!(entry["shown"], true, "{panel}");
        assert_eq!(entry["placement"], "bottom", "{panel}");

        let state = send(
            &mut ui,
            "set_panel",
            json!({ "panel": panel, "placement": "float", "collapsed": true }),
        )?;
        assert_eq!(state["panels"][panel]["collapsed"], true, "{panel}");

        let state = send(
            &mut ui,
            "set_panel",
            json!({ "panel": panel, "open": false }),
        )?;
        assert_eq!(state["panels"][panel]["open"], false, "{panel}");
        assert_eq!(state["panels"][panel]["shown"], false, "{panel}");
    }
    Ok(())
}

#[test]
fn set_panel_rejects_bad_requests_without_changing_anything() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();
    let before = snapshot_ui(&ui, &hosts, true).panels;
    for (params, message) in [
        (json!({}), "missing string `panel`"),
        (json!({ "panel": "nope" }), "unknown panel"),
        (
            json!({ "panel": "erc", "placement": "top", "open": true }),
            "unknown placement",
        ),
        (
            json!({ "panel": "find", "placement": "tab", "open": true }),
            "cannot be placed",
        ),
        (
            json!({ "panel": "erc", "open": true, "collapsed": 1 }),
            "must be a boolean",
        ),
        (
            json!({ "panel": "erc", "placement": "window", "open": true }),
            "not supported",
        ),
        (
            json!({ "panel": "assistant", "open": true }),
            "AI features are off",
        ),
        (
            json!({ "panel": "sim_setup", "placement": 1, "open": true }),
            "must be a string",
        ),
        // A valid placement is not applied when another parameter is invalid.
        (
            json!({ "panel": "sim_setup", "placement": "left", "open": "yes" }),
            "must be a boolean",
        ),
    ] {
        match apply_bridge_command(&mut ui, &mut hosts, true, "set_panel", &params) {
            Err(err) => assert!(err.contains(message), "{params}: {err}"),
            Ok(_) => return Err(format!("{params} was accepted")),
        }
    }
    assert_eq!(snapshot_ui(&ui, &hosts, true).panels, before);
    Ok(())
}

#[test]
fn pinned_panels_are_driven_over_the_bridge() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();
    let mut send =
        |cmd: &str, params: Value| apply_bridge_command(&mut ui, &mut hosts, true, cmd, &params);

    let state = send("pin_panel", json!({ "panel": "netlist" }))?;
    let entry = state["pinned_panels"][0].clone();
    assert_eq!(entry["panel"], "netlist");
    assert_eq!(entry["collapsed"], false);
    assert_eq!(entry["document"], state["document_name"]);
    let key = entry["key"].clone();

    for (cmd, params, message) in [
        ("pin_panel", json!({}), "missing string `panel`"),
        ("pin_panel", json!({ "panel": "nope" }), "unknown panel"),
        ("pin_panel", json!({ "panel": "find" }), "cannot be pinned"),
        ("set_pinned_panel", json!({}), "`key`"),
        (
            "set_pinned_panel",
            json!({ "key": 999, "open": false }),
            "no pinned panel",
        ),
        (
            "set_pinned_panel",
            json!({ "key": key, "collapsed": true, "open": 1 }),
            "must be a boolean",
        ),
    ] {
        match send(cmd, params.clone()) {
            Err(err) => assert!(err.contains(message), "{params}: {err}"),
            Ok(_) => return Err(format!("{cmd} {params} was accepted")),
        }
    }
    let state = send("state", Value::Null)?;
    assert_eq!(state["pinned_panels"].as_array().map(Vec::len), Some(1));
    assert_eq!(state["pinned_panels"][0]["collapsed"], false);

    let state = send("set_pinned_panel", json!({ "key": key, "collapsed": true }))?;
    assert_eq!(state["pinned_panels"][0]["collapsed"], true);
    let state = send("set_pinned_panel", json!({ "key": key, "open": false }))?;
    assert_eq!(state["pinned_panels"], json!([]));
    Ok(())
}

#[test]
fn an_imported_raw_file_goes_to_the_tab_that_asked() -> Result<(), String> {
    let raw: &[u8] = b"Title: web\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(out)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t1.5\n";
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();
    let asked = ui.active_tab_id();
    ui.open_new_tab();

    let imported = |tab_id| WebFileEvent::RawImported {
        tab_id,
        file_name: "web.raw".to_owned(),
        bytes: raw.to_vec(),
        append: false,
    };
    hosts.file.channel().push_event(imported(asked));
    hosts.file.pump_events(&mut ui);
    assert!(ui.session.sim_dataset().is_none());
    assert!(ui.switch_tab(0));
    assert!(ui.session.sim_dataset().is_some());

    // A result for a closed tab is dropped.
    assert!(ui.close_tab(0));
    hosts.file.channel().push_event(imported(asked));
    hosts.file.pump_events(&mut ui);
    assert!(ui.session.sim_dataset().is_none());
    assert!(ui.last_error().is_none());
    Ok(())
}

#[test]
fn the_bridge_opens_vcd_and_fst_files_like_the_open_dialog() -> Result<(), String> {
    const VCD: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/engine/tests/fixtures/digital/counter.vcd"
    ));
    const FST: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/engine/tests/fixtures/digital/counter.fst"
    ));
    let b64 = lunarschem_engine::base64::encode;
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();
    let mut send = |ui: &mut LunarSchemUi, params: Value| {
        apply_bridge_command(ui, &mut hosts, true, "import_waveforms", &params)
    };

    send(
        &mut ui,
        json!({ "name": "counter.vcd", "bytes_base64": b64(VCD) }),
    )?;
    assert_eq!(ui.last_error(), None);
    let lanes: Vec<String> = ui
        .waveform_ui
        .panes
        .iter()
        .flat_map(|p| p.traces.iter().map(|t| t.expr.clone()))
        .collect();
    assert!(lanes.iter().any(|e| e == "tb.clk"), "{lanes:?}");
    assert!(lanes.iter().any(|e| e == "tb.ramp"), "{lanes:?}");

    send(
        &mut ui,
        json!({ "name": "counter.fst", "bytes_base64": b64(FST), "append": true }),
    )?;
    assert_eq!(ui.last_error(), None);
    assert_eq!(ui.session.sim_dataset().map_or(0, |d| d.plots.len()), 2);

    // Bad input is refused before anything loads.
    assert!(send(&mut ui, json!({ "name": "x.vcd", "bytes_base64": "@@@" })).is_err());
    assert!(send(&mut ui, json!({ "bytes_base64": b64(VCD) })).is_err());
    assert_eq!(ui.session.sim_dataset().map_or(0, |d| d.plots.len()), 2);
    Ok(())
}

#[test]
fn a_panel_tab_belongs_to_its_document_over_the_bridge() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();
    let mut send = |ui: &mut LunarSchemUi, cmd: &str, params: Value| {
        apply_bridge_command(ui, &mut hosts, true, cmd, &params)
    };
    let tab = json!({ "panel": "netlist", "placement": "tab", "open": true });
    let state = send(&mut ui, "set_panel", tab)?;
    assert_eq!(state["panels"]["netlist"]["open"], true);
    assert_eq!(state["panels"]["netlist"]["shown"], true);
    assert_eq!(state["panels"]["netlist"]["placement"], "tab");
    assert_eq!(state["pinned_panels"][0]["role"], "tab");
    send(&mut ui, "pin_panel", json!({ "panel": "netlist" }))?;

    // Another document has none, though a tab is preferred.
    ui.open_new_tab();
    let state = send(&mut ui, "state", Value::Null)?;
    assert_eq!(state["panels"]["netlist"]["open"], false);
    assert_eq!(state["panels"]["netlist"]["placement"], "tab");
    let roles: Vec<&str> = state["pinned_panels"]
        .as_array()
        .ok_or("no list")?
        .iter()
        .filter_map(|p| p["role"].as_str())
        .collect();
    assert_eq!(roles, ["tab", "copy"]);

    // Closing through the bridge leaves the other document's tab.
    let state = send(
        &mut ui,
        "set_panel",
        json!({ "panel": "netlist", "open": false }),
    )?;
    assert_eq!(state["pinned_panels"].as_array().map(Vec::len), Some(2));
    Ok(())
}

#[test]
fn hostile_browser_and_inspector_requests_change_nothing() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();
    let mut send = |ui: &mut LunarSchemUi, command: &str, params: Value| {
        apply_bridge_command(ui, &mut hosts, true, command, &params)
    };
    let before = snapshot_ui(&ui, &WebHosts::new(), true).panels;
    let long = "b".repeat(10_000);
    for name in ["browser", "inspector"] {
        let raws = [
            json!("Left"),
            json!("dock_left"),
            json!("left "),
            json!(""),
            json!(1),
            json!(true),
            json!(["left"]),
            json!("bottom"),
            json!("tab"),
            json!("window"),
        ];
        for raw in raws {
            let params = json!({ "panel": name, "placement": raw, "open": true });
            assert!(send(&mut ui, "set_panel", params).is_err(), "{name} {raw}");
        }
        for params in [
            json!({ "panel": name, "placement": "left", "open": false }),
            json!({ "panel": name, "placement": "left", "collapsed": "yes" }),
            json!({ "panel": name, "open": "no" }),
            json!({ "panel": name.to_uppercase(), "placement": "left" }),
            json!({ "panel": format!("{name}\u{0}"), "placement": "left" }),
            json!({ "panel": long.clone(), "placement": "left" }),
            json!({ "placement": "left" }),
        ] {
            assert!(
                send(&mut ui, "set_panel", params.clone()).is_err(),
                "{params}"
            );
        }
        assert!(send(&mut ui, "pin_panel", json!({ "panel": name })).is_err());
    }
    assert!(send(&mut ui, "pin_panel", json!({ "panel": 3 })).is_err());
    // `set_panels` takes booleans only; other values are not applied.
    let _ = send(
        &mut ui,
        "set_panels",
        json!({ "browser_collapsed": "yes", "inspector_collapsed": 1 }),
    );
    let after = snapshot_ui(&ui, &WebHosts::new(), true).panels;
    assert_eq!(after, before);
    for name in ["browser", "inspector"] {
        let panel = after.get(name).ok_or("missing panel")?;
        assert_eq!(
            (panel.placement.as_str(), panel.open),
            ("float", true),
            "{name}"
        );
    }
    Ok(())
}

// ---- Save, then close: web answers (slice 2b2) ----------------------------

/// A host whose browser answers every Save As with `answer`.
fn save_as_host(answer: impl Fn(u64, u64) -> WebFileEvent + 'static) -> WebHosts {
    let file_host = WebFileIoHost::with_dispatcher(move |action, channel| {
        if let WebFileAction::SaveAsDialog {
            tab_id, save_id, ..
        } = action
        {
            channel.push_event(answer(tab_id, save_id));
        }
    });
    WebHosts {
        file: file_host,
        ..WebHosts::new()
    }
}

/// An untitled tab with a wire, and the shown tab's Save As sent to the host.
fn untitled_save_as(hosts: &mut WebHosts) -> Result<(LunarSchemUi, u64), String> {
    let mut ui = LunarSchemUi::new();
    ui.open_new_tab();
    ui.session
        .execute("sch.wire.add", &json!({ "a": [0, 0], "b": [40, 0] }))
        .map_err(|e| e.to_string())?;
    let tab = ui.active_tab_id();
    ui.request_save_as();
    handle_web_platform_requests(&mut ui, hosts);
    Ok((ui, tab))
}

#[test]
fn a_download_answer_for_a_tab_closed_meanwhile_is_ignored() -> Result<(), String> {
    // A download (no handle) and a written file (a handle) for a closed tab.
    for handle_id in [None, Some(7)] {
        let mut hosts = save_as_host(move |tab_id, save_id| WebFileEvent::Saved {
            tab_id,
            save_id,
            saved_name: "gone.lsch".to_owned(),
            handle_id,
        });
        let (mut ui, tab) = untitled_save_as(&mut hosts)?;
        assert!(ui.close_tab(1));
        assert_eq!(hosts.file.pump_events(&mut ui), 1);
        assert_eq!(ui.tab_count(), 1);
        assert_ne!(ui.active_tab_id(), tab);
        assert!(ui.tab_summaries().iter().all(|t| t.id != tab));
        assert!(!hosts.file.has_file_handle(tab), "{handle_id:?}: bound");
        assert_eq!(ui.toasts.texts().count(), 0, "no notice for a closed tab");
        assert_eq!(ui.last_error(), None);
    }
    Ok(())
}

#[test]
fn a_download_of_the_asked_tab_keeps_it_open_and_clean() -> Result<(), String> {
    let mut hosts = save_as_host(|tab_id, save_id| WebFileEvent::Saved {
        tab_id,
        save_id,
        saved_name: "kept.lsch".to_owned(),
        handle_id: None,
    });
    let (mut ui, tab) = untitled_save_as(&mut hosts)?;
    // The question is open and a bridge save answers it through the browser.
    assert!(!ui.request_close_tab(1));
    apply_bridge_command(&mut ui, &mut hosts, true, "save_file", &json!({}))?;
    assert_eq!(ui.tab_count(), 2);
    assert!(ui.tab_summaries().iter().any(|t| t.id == tab && !t.dirty));
    assert_eq!(ui.last_error(), None);
    Ok(())
}

/// A one-cell GDSII stream holding one box on layer 68/20, built record by record.
fn tiny_gds() -> Vec<u8> {
    fn record(kind: u8, data: &[u8]) -> Vec<u8> {
        let len = u16::try_from(data.len() + 4).unwrap_or(u16::MAX);
        [len.to_be_bytes().as_slice(), &[kind, 0], data].concat()
    }
    let i16s = |v: &[i16]| v.iter().flat_map(|n| n.to_be_bytes()).collect::<Vec<u8>>();
    let xy: Vec<u8> = [0, 0, 100, 0, 100, 200, 0, 200, 0, 0]
        .iter()
        .flat_map(|n: &i32| n.to_be_bytes())
        .collect();
    // 0.001 user units and 1e-9 m per database unit.
    let units = [
        0x3e, 0x41, 0x89, 0x37, 0x4b, 0xc6, 0xa7, 0xf0, 0x39, 0x44, 0xb8, 0x2f, 0xa0, 0x9b, 0x5a,
        0x54,
    ];
    [
        record(0x00, &i16s(&[600])),
        record(0x02, b"LIB\0"),
        record(0x03, &units),
        record(0x05, &[0; 24]),
        record(0x06, b"top\0"),
        record(0x08, &[]),
        record(0x0d, &i16s(&[68])),
        record(0x0e, &i16s(&[20])),
        record(0x10, &xy),
        record(0x11, &[]),
        record(0x07, &[]),
        record(0x04, &[]),
    ]
    .concat()
}

/// The browser cannot hand a test a file through the open dialog, so the bridge opens a layout
/// the same way, and refuses a file the Layout panel cannot read.
#[test]
fn the_bridge_opens_a_layout_like_the_open_dialog() -> Result<(), String> {
    let b64 = lunarschem_engine::base64::encode;
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();
    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "open_layout",
        &json!({ "name": "inv.gds", "bytes_base64": b64(&tiny_gds()) }),
    )?;
    assert_eq!(ui.last_error(), None);
    let loaded = ui.session.loaded_layout().ok_or("no layout loaded")?;
    assert_eq!(loaded.layout().cells.len(), 1);

    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "open_layout",
        &json!({ "name": "inv.mag", "bytes_base64": b64(b"magic\n") }),
    )?;
    assert!(
        ui.last_error().is_some(),
        "a .mag file needs the desktop app"
    );
    Ok(())
}

/// Saving a layout downloads it, and leaving the page with one that is in no file asks first.
#[test]
fn a_changed_layout_is_downloaded_and_guards_the_page() -> Result<(), String> {
    let saved = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&saved);
    let mut hosts = WebHosts {
        file: WebFileIoHost::with_dispatcher(move |action, _| {
            if let (
                WebFileAction::DownloadBytes {
                    filename, bytes, ..
                },
                Ok(mut log),
            ) = (action, log.lock())
            {
                log.push((filename, bytes));
            }
        }),
        ..WebHosts::new()
    };
    let mut ui = LunarSchemUi::new();
    let b64 = lunarschem_engine::base64::encode(&tiny_gds());
    let params = json!({ "name": "inv.gds", "bytes_base64": b64 });
    apply_bridge_command(&mut ui, &mut hosts, true, "open_layout", &params)?;
    let asks = |ui: &LunarSchemUi, hosts: &WebHosts| {
        lunarschem_web::pwa::should_warn_before_unload(ui, &hosts.storage)
    };
    assert!(!asks(&ui, &hosts));
    let rect = json!({ "layer": "68/20", "rect": [0, 0, 1, 2] });
    let drawn = ui.session.execute("layout.shape.add", &rect);
    drawn.map_err(|e| e.to_string())?;
    let _ = egui::Context::default().run(egui::RawInput::default(), |ctx| ui.ui(ctx));
    assert!(asks(&ui, &hosts));

    ui.request_save();
    handle_web_platform_requests(&mut ui, &mut hosts);
    let files = saved.lock().map_err(|e| e.to_string())?.clone();
    let [(name, bytes)] = files.as_slice() else {
        return Err(format!("{} downloads", files.len()));
    };
    assert_eq!(name, "inv.gds");
    let b64 = lunarschem_engine::base64::encode(bytes);
    let params = json!({ "name": "again.gds", "data_base64": b64 });
    let mut session = lunarschem_engine::Session::new();
    let read = session.execute("layout.load", &params);
    read.map_err(|e| e.to_string())?;
    let shapes = |l: &lunarschem_engine::LoadedLayout| l.layout().cells[0].shapes.len();
    assert_eq!(session.loaded_layout().map(shapes), Some(2));
    assert!(!asks(&ui, &hosts), "it was handed over");
    assert_eq!(ui.file_tabs().len(), 1, "the tab stays");
    Ok(())
}

/// Files dropped together each open by what they are, and a layout finds its schematic.
#[test]
fn a_mixed_drop_opens_every_file_in_its_own_tab() {
    let mut ui = LunarSchemUi::new();
    let mut hosts = WebHosts::new();
    let raw = b"Title: t\nDate: d\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\n\
        No. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(a)\tvoltage\nValues:\n\
        0\t0.0\n\t0.0\n1\t1.0e-3\n\t5.0\n";
    let sch = b"(lunarschem_sch (version 1))\n";
    let files = [
        ("inv.gds", tiny_gds()),
        ("nand.gds", tiny_gds()),
        ("ff.raw", raw.to_vec()),
        ("inv.lsch", sch.to_vec()),
        ("nand.lsch", sch.to_vec()),
    ]
    .map(|(name, bytes)| WebPickedFile::from_bytes(name, bytes, None));
    hosts.file.ingest_dropped_files(&mut ui, files.to_vec());
    assert_eq!(ui.last_error(), None);
    let names: Vec<&str> = ui.file_tabs().iter().map(|tab| tab.name()).collect();
    assert_eq!(names, ["inv.gds", "nand.gds", "ff.raw"]);

    let inv = ui.file_tabs().first().map(|tab| tab.id());
    ui.show_file_tab(inv.unwrap_or_default());
    assert_eq!(ui.document_title(ui.active_tab_id()), "inv.lsch");
}

/// A layout check goes to the Local Bridge, and one that was stopped is never answered by the
/// next check's report.
#[test]
fn a_layout_check_goes_to_the_local_bridge() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    ui.enable_web_sim();
    let cfg = ui.web_sim.as_mut().ok_or("no web simulation")?;
    cfg.mode = WebSimBackendMode::LocalBridge;
    cfg.bridge_token = "t".to_owned();
    ui.open_layout_bytes("inv.gds", &tiny_gds(), &[]);
    let mut hosts = WebHosts::new();
    hosts.sim = WebSimHost::with_dispatcher(|action, channel| {
        if let WebSimAction::RunBridgeLayout { run_id, .. } = action {
            let answer = json!({ "pdk": "sky130A", "markers": [], "report": {
                "tool": "magic", "cell": "top", "status": "clean", "violations": 0, "waived": 0,
                "rules": [], "rules_checked": null, "problems": [], "notes": [], "duration_ms": 1,
            } });
            channel.push_event(WebSimEvent::LayoutFinished {
                run_id,
                answer: Ok(answer.to_string()),
            });
        }
    });
    hosts.sim.pump_events(&mut ui);

    ui.run_layout_check(CheckPage::Drc);
    ui.stop_layout_check();
    handle_web_platform_requests(&mut ui, &mut hosts);
    hosts.sim.pump_events(&mut ui);
    assert_eq!(ui.layout_checks.verdict(CheckPage::Drc), None);

    ui.run_layout_check(CheckPage::Drc);
    handle_web_platform_requests(&mut ui, &mut hosts);
    hosts.sim.pump_events(&mut ui);
    assert_eq!(
        ui.layout_checks.verdict(CheckPage::Drc),
        Some(Verdict::Pass),
        "{:?}",
        ui.layout_checks.status
    );
    Ok(())
}

/// The browser asks the Local Bridge for library cells when it is set up, and keeps what it got for the
/// commands. Without a bridge nothing is asked, and a file that the user picked still works.
#[test]
fn library_cells_come_over_the_local_bridge() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    ui.enable_web_sim();
    ui.open_layout_bytes("inv.gds", &tiny_gds(), &[]);
    let mut run = |id: &str, params: Value| ui.session.execute(id, &params);
    run("layout.tech.set", json!({ "pdk": "sky130A" })).map_err(|e| e.to_string())?;
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&asked);
    let mut hosts = WebHosts::new();
    hosts.sim = WebSimHost::with_dispatcher(move |action, channel| {
        if let WebSimAction::ReadCells {
            id, request_json, ..
        } = action
        {
            if let Ok(mut log) = log.lock() {
                log.push(request_json);
            }
            let answer = json!({ "pdk": "sky130A", "problems": [], "files": [
                { "from": "hd", "pdk": "sky130A", "tops": ["inv_1"], "parts": [] },
            ] });
            channel.push_event(WebSimEvent::CellsRead {
                id,
                answer: Ok(answer.to_string()),
            });
        }
    });
    let ctx = egui::Context::default();
    let frames = |ui: &mut LunarSchemUi, hosts: &mut WebHosts| {
        for _ in 0..3 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| ui.ui(ctx));
            handle_web_platform_requests(ui, hosts);
            hosts.sim.pump_events(ui);
        }
    };
    let count = || asked.lock().map_or(0, |a| a.len());
    let find = json!({ "query": "inv" });

    ui.layout_checks.editing = true;
    let view = &mut ui.layout_checks.view;
    view.set_edit_tool(lunarlayout_egui::EditTool::Place);
    frames(&mut ui, &mut hosts);
    assert_eq!(count(), 0, "no bridge is set up");
    assert!(ui.session.execute("layout.library.find", &find).is_err());

    let cfg = ui.web_sim.as_mut().ok_or("no web simulation")?;
    cfg.mode = WebSimBackendMode::LocalBridge;
    cfg.bridge_token = "t".to_owned();
    ui.layout_checks.view.forget_libraries();
    frames(&mut ui, &mut hosts);
    assert_eq!(count(), 1);
    let found = ui.session.execute("layout.library.find", &find);
    let found = found.map_err(|e| e.to_string())?;
    assert_eq!(found["cells"][0]["cell"], "inv_1");

    let tab = ui.file_tabs()[0].id();
    ui.pick_cell_file_bytes(tab, "mine.gds", tiny_gds());
    let params = json!({ "of": "top", "from": "mine.gds", "at": [0, 0] });
    // `top` is the cell that is open, so the engine refuses to put it into itself.
    let why = ui.session.execute("layout.instance.add", &params);
    let why = why.err().map(|e| e.to_string());
    assert!(why.is_some_and(|w| w.contains("close a loop")));
    ui.session
        .execute("layout.cell.add", &json!({ "name": "chip" }))
        .and_then(|_| ui.session.execute("layout.instance.add", &params))
        .map_err(|e| e.to_string())?;
    assert_eq!(count(), 1);
    Ok(())
}
