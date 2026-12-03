// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for `ferroschem-web`'s `window.ferroschem` command bridge,
//! `WebHosts` request routing, storage/export/ingest hooks, and snapshot fields.

use std::sync::{Arc, Mutex};

use ferroschem_ui_egui::FerroSchemUi;
use ferroschem_web::bridge::{
    SharedBridge, WebHosts, apply_bridge_command, handle_web_platform_requests, snapshot_ui,
};
use ferroschem_web::file_io::{MAX_OPEN_BATCH_FILES, WebFileAction, WebFileEvent, WebFileIoHost};
use ferroschem_web::storage::{MemoryStorageBackend, WebStorageHost};
use serde_json::{Value, json};

const CUSTOM_SYM: &str = "\
v {xschem version=3.4.5 file_version=1.2}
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
v {xschem version=3.4.5 file_version=1.2}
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
    let mut ui = FerroSchemUi::new();
    let mut hosts = WebHosts::new();

    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "load_sample",
        &json!({ "id": "divider_fsch" }),
    )?;
    apply_bridge_command(
        &mut ui,
        &mut hosts,
        true,
        "set_theme",
        &json!({ "theme": "ferro_light" }),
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
    assert_eq!(snap.document_name.as_deref(), Some("divider.fsch"));
    assert_eq!(snap.theme, "ferro_light");
    assert_eq!(snap.palette, "paper");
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

    let ui = FerroSchemUi::new();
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
fn web_platform_handler_opens_spice_preview_and_drains_file_intents() {
    let mut ui = FerroSchemUi::new();
    let mut hosts = WebHosts::new();

    ui.request_export_spice();
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert!(ui.pending_platform_requests().is_empty());
    assert_eq!(hosts.file.pump_events(&mut ui), 1);
    assert!(ui.show_spice_preview);
    assert!(
        ui.spice_preview
            .as_deref()
            .is_some_and(|s| s.contains("R1"))
    );

    ui.request_open_file();
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert!(ui.pending_platform_requests().is_empty());
    assert_eq!(hosts.file.pump_events(&mut ui), 1);
    assert!(ui.last_command_error.is_some());
}

#[test]
fn bridge_assistant_commands_gate_features_and_never_expose_api_key() -> Result<(), String> {
    let mut ui = FerroSchemUi::new();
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
                WebFileAction::ExportSpice { .. } => "export_spice",
                WebFileAction::OpenRawDialog => "open_raw",
                WebFileAction::DownloadBytes { .. } => "download_bytes",
            };
            log.push(tag.to_owned());
        }
        match action {
            WebFileAction::SaveAsDialog { tab_id, .. } => {
                channel.push_event(WebFileEvent::Saved {
                    tab_id,
                    saved_name: "saved_amp.sch".to_owned(),
                    handle_id: Some(9),
                });
            }
            WebFileAction::ExportSpice { suggested_name, .. } => {
                channel.push_event(WebFileEvent::ExportedSpice {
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
    let mut ui = FerroSchemUi::new();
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

    // 2. Export SPICE verifies both preview payload and download dispatch.
    let exported = apply_bridge_command(&mut ui, &mut hosts, true, "export_spice", &json!({}))?;
    assert!(
        exported
            .get("spice")
            .and_then(Value::as_str)
            .is_some_and(|s| s.contains("R1 VIN GND 3.3k"))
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
    assert_eq!(log.as_slice(), ["export_spice", "save_as", "save_handle"]);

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
fn web_platform_handles_raw_import_export_and_phase5_sim_notice() {
    let actions: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let actions_log = Arc::clone(&actions);
    let mut ui = FerroSchemUi::new();
    let mut hosts = WebHosts {
        file: WebFileIoHost::with_dispatcher(move |action, channel| {
            if let Ok(mut guard) = actions_log.lock() {
                match &action {
                    WebFileAction::OpenRawDialog => {
                        guard.push("open_raw".to_owned());
                        let raw = b"Title: web\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(out)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t1.5\n".to_vec();
                        channel.push_event(WebFileEvent::RawImported {
                            file_name: "web.raw".to_owned(),
                            bytes: raw,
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
        storage: WebStorageHost::new(),
        assistant: ferroschem_web::assistant_web::WebAssistantHost::new(),
        library: ferroschem_web::library_web::WebLibraryHost::new(),
    };

    // Triggering RunSimulation on web surfaces a friendly Phase 5 notice rather than stalling.
    ui.trigger_run_sim();
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert!(
        ui.last_command_error
            .as_deref()
            .is_some_and(|e| e.contains("Phase 5"))
    );

    // Import .raw + pump_events loads waveforms and opens DockedBottom viewer.
    ui.request_import_raw();
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert_eq!(hosts.file.pump_events(&mut ui), 1);
    assert!(ui.session.sim_dataset().is_some());
    assert_eq!(
        snapshot_ui(&ui, &hosts, true).waveform_mode,
        "docked_bottom"
    );

    // Export .raw dispatches binary Blob download.
    ui.request_export_raw();
    handle_web_platform_requests(&mut ui, &mut hosts);
    let logged = actions.lock().map(|g| g.clone()).unwrap_or_default();
    assert_eq!(logged.len(), 2);
    assert_eq!(logged[0], "open_raw");
    assert!(logged[1].starts_with("download:"));
}
