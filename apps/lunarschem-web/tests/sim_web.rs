// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_web::sim_web` through the public API.

use lunarschem_ui_egui::{
    LunarSchemUi, SimDelivery, SimRunStatus, WebBridgeHealth, WebSimBackendMode,
};
use lunarschem_web::file_io::WebPickedFile;
use lunarschem_web::library_web::WebLibraryHost;
use lunarschem_web::sim_web::{
    BridgeHealthInfo, WebSimAction, WebSimEvent, WebSimHost, parse_bridge_model_answer,
    validate_sim_bridge_url,
};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

fn sample_tran_raw() -> Vec<u8> {
    b"Title: rc\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(out)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t2.5\n"
        .to_vec()
}

#[test]
fn validates_sim_bridge_urls_safely() -> Result<(), String> {
    assert_eq!(
        validate_sim_bridge_url(" http://127.0.0.1:17410/ ")?,
        "http://127.0.0.1:17410"
    );
    assert_eq!(
        validate_sim_bridge_url("http://localhost:8080")?,
        "http://localhost:8080"
    );
    assert_eq!(
        validate_sim_bridge_url("http://[::1]:17410")?,
        "http://[::1]:17410"
    );
    assert_eq!(
        validate_sim_bridge_url("https://sim.example.org")?,
        "https://sim.example.org"
    );

    assert!(validate_sim_bridge_url("").is_err());
    assert!(validate_sim_bridge_url("http://evil.example.com:17410").is_err());
    assert!(validate_sim_bridge_url("http://127.0.0.1:17410/v1/sim").is_err());
    assert!(validate_sim_bridge_url("ftp://127.0.0.1").is_err());
    Ok(())
}

#[test]
fn wasm_worker_dispatch_includes_memfs_models_and_delivers_results() -> Result<(), String> {
    let recorded: Arc<Mutex<Vec<WebSimAction>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded_cb = Arc::clone(&recorded);
    let mut host = WebSimHost::with_dispatcher(move |action, channel| {
        if let Ok(mut guard) = recorded_cb.lock() {
            guard.push(action.clone());
        }
        if let WebSimAction::RunWasmWorker(req) = action {
            channel.push_event(WebSimEvent::RunFinished {
                run_id: req.run_id,
                tab_id: req.tab_id,
                outcome: Ok(SimDelivery {
                    raw_bytes: sample_tran_raw(),
                    log: "ngspice-47 done".to_owned(),
                    simulator_version: Some("ngspice-47".to_owned()),
                    duration_ms: Some(12),
                    digital_vcd: None,
                }),
            });
        }
    });

    let mut ui = LunarSchemUi::new();
    ui.enable_web_sim();
    let mut lib = WebLibraryHost::new();
    lib.ingest_library_files(
        &mut ui,
        "my_pdk".to_owned(),
        vec![
            WebPickedFile::from_bytes("nfet.sym", b"v {}\n".to_vec(), None),
            WebPickedFile::from_bytes(
                "models/nfet.lib",
                b".model nfet nmos level=1\n".to_vec(),
                None,
            ),
        ],
    )?;

    ui.trigger_run_sim();
    let reqs = ui.drain_platform_requests();
    let lunarschem_ui_egui::PlatformRequest::RunSimulation {
        run_id,
        tab_id,
        deck,
        timeout_ms,
        spiceinit,
        spiceinit_wasm,
        ..
    } = reqs.into_iter().next().ok_or("missing RunSimulation")?
    else {
        return Err("expected RunSimulation".to_owned());
    };
    host.dispatch_run(
        &mut ui,
        &lib,
        run_id,
        tab_id,
        deck,
        timeout_ms,
        spiceinit,
        spiceinit_wasm,
    );
    assert!(host.has_active_run());
    assert_eq!(host.pump_events(&mut ui), 1);
    assert!(!host.has_active_run());
    assert!(ui.session.sim_dataset().is_some());

    let actions = recorded.lock().map_err(|e| e.to_string())?;
    assert_eq!(actions.len(), 1);
    let WebSimAction::RunWasmWorker(req) = &actions[0] else {
        return Err("expected RunWasmWorker".to_owned());
    };
    assert_eq!(
        req.model_files,
        vec![(
            "my_pdk/models/nfet.lib".to_owned(),
            ".model nfet nmos level=1\n".to_owned()
        )]
    );
    drop(actions);

    // What the deck includes goes into it, and the files then stay behind.
    host.dispatch_run(
        &mut ui,
        &lib,
        run_id + 1,
        tab_id,
        "* t\n.include \"models/nfet.lib\"\nm1 d g 0 0 nfet\n.end\n".to_owned(),
        timeout_ms,
        None,
        None,
    );
    let actions = recorded.lock().map_err(|e| e.to_string())?;
    let Some(WebSimAction::RunWasmWorker(req)) = actions.last() else {
        return Err("expected RunWasmWorker".to_owned());
    };
    assert!(
        req.deck.contains(".model nfet nmos level=1"),
        "{}",
        req.deck
    );
    assert!(req.model_files.is_empty());
    Ok(())
}

#[test]
fn local_bridge_requires_token_runs_health_and_redacts_debug() -> Result<(), String> {
    let recorded: Arc<Mutex<Vec<WebSimAction>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded_cb = Arc::clone(&recorded);
    let mut host = WebSimHost::with_dispatcher(move |action, channel| {
        if let Ok(mut guard) = recorded_cb.lock() {
            guard.push(action.clone());
        }
        match action {
            WebSimAction::CheckBridgeHealth { .. } => {
                let mut pdk_vars = BTreeMap::new();
                pdk_vars.insert(
                    "SKYWATER_MODELS".to_owned(),
                    "/pdk/sky130A/libs.tech/ngspice".to_owned(),
                );
                channel.push_event(WebSimEvent::BridgeHealth(Ok(BridgeHealthInfo {
                    version: "ngspice-47".to_owned(),
                    openvaf_version: None,
                    pdk_vars,
                    layout: None,
                })));
            }
            WebSimAction::RunBridge { request, .. } => {
                channel.push_event(WebSimEvent::RunFinished {
                    run_id: request.run_id,
                    tab_id: request.tab_id,
                    outcome: Ok(SimDelivery {
                        raw_bytes: sample_tran_raw(),
                        log: "bridge ok".to_owned(),
                        simulator_version: Some("ngspice-47".to_owned()),
                        duration_ms: Some(5),
                        digital_vcd: None,
                    }),
                });
            }
            _ => {}
        }
    });

    let mut ui = LunarSchemUi::new();
    ui.enable_web_sim();
    let lib = WebLibraryHost::new();

    if let Some(cfg) = ui.web_sim.as_mut() {
        cfg.mode = WebSimBackendMode::LocalBridge;
    }
    // Missing token fails gracefully without dispatching.
    ui.trigger_run_sim();
    let _ = ui.drain_platform_requests();
    host.dispatch_run(
        &mut ui,
        &lib,
        1,
        1,
        "* d\n.end\n".to_owned(),
        5_000,
        None,
        None,
    );
    assert!(matches!(ui.sim_ui.status, SimRunStatus::Failed { .. }));

    // With token + health check:
    if let Some(cfg) = ui.web_sim.as_mut() {
        cfg.bridge_token = "tok-secret-value".to_owned();
    }
    host.dispatch_health_check(
        "http://127.0.0.1:17410".to_owned(),
        "tok-secret-value".to_owned(),
    );
    assert_eq!(host.pump_events(&mut ui), 1);
    assert_eq!(
        ui.web_sim.as_ref().map(|c| &c.bridge_health),
        Some(&WebBridgeHealth::Connected {
            version: "ngspice-47".to_owned()
        })
    );
    assert_eq!(
        ui.session
            .project_config()
            .pdk
            .vars
            .get("SKYWATER_MODELS")
            .map(String::as_str),
        Some("/pdk/sky130A/libs.tech/ngspice")
    );

    ui.trigger_run_sim();
    let _ = ui.drain_platform_requests();
    let run_id = ui.sim_ui.active_run_id.ok_or("missing active_run_id")?;
    host.dispatch_run(
        &mut ui,
        &lib,
        run_id,
        1,
        "* d\n.end\n".to_owned(),
        5_000,
        None,
        None,
    );
    assert_eq!(host.pump_events(&mut ui), 1);
    assert!(matches!(ui.sim_ui.status, SimRunStatus::Completed { .. }));

    let actions = recorded.lock().map_err(|e| e.to_string())?;
    let dbg = format!("{:?}", actions);
    assert!(!dbg.contains("tok-secret-value"));
    assert!(dbg.contains("[REDACTED]"));
    Ok(())
}

#[test]
fn cancel_drops_late_worker_results_and_raw_only_fails_cleanly() {
    let mut host = WebSimHost::with_dispatcher(|action, channel| {
        if let WebSimAction::RunWasmWorker(req) = action {
            channel.push_event(WebSimEvent::RunFinished {
                run_id: req.run_id,
                tab_id: req.tab_id,
                outcome: Ok(SimDelivery {
                    raw_bytes: sample_tran_raw(),
                    log: "late".to_owned(),
                    simulator_version: None,
                    duration_ms: None,
                    digital_vcd: None,
                }),
            });
        }
    });
    let mut ui = LunarSchemUi::new();
    ui.enable_web_sim();
    let lib = WebLibraryHost::new();

    host.dispatch_run(
        &mut ui,
        &lib,
        99,
        1,
        "* d\n.end\n".to_owned(),
        1_000,
        None,
        None,
    );
    host.dispatch_cancel(99);
    assert!(!host.has_active_run());
    assert_eq!(host.pump_events(&mut ui), 0);
    assert!(ui.session.sim_dataset().is_none());

    if let Some(cfg) = ui.web_sim.as_mut() {
        cfg.mode = WebSimBackendMode::RawOnly;
    }
    ui.trigger_run_sim();
    let _ = ui.drain_platform_requests();
    if let Some(rid) = ui.sim_ui.active_run_id {
        host.dispatch_run(
            &mut ui,
            &lib,
            rid,
            1,
            "* d\n.end\n".to_owned(),
            1_000,
            None,
            None,
        );
    }
    assert!(matches!(ui.sim_ui.status, SimRunStatus::Failed { .. }));
}

/// A model file brought in by the Local Bridge is checked again in the page:
/// a file that does not match its hash, or is not a model file, is refused.
#[test]
fn bridge_model_downloads_are_checked_again_in_the_page() -> Result<(), String> {
    let text = b".model D1 D(IS=1e-14)\n";
    let answer = |bytes: &[u8], sha: &str| {
        serde_json::json!({
            "final_url": "https://ngspice.sourceforge.io/models/d1.lib",
            "file_name": "d1.lib",
            "path": "quarantine/d1.lib",
            "sha256": sha,
            "content_base64": lunarschem_engine::base64::encode(bytes),
        })
        .to_string()
    };
    let sha = lunarschem_core::sha256_hex(text);
    let (model, bytes) = parse_bridge_model_answer(&answer(text, &sha))?;
    assert_eq!(
        (model.file_name.as_str(), bytes.as_slice()),
        ("d1.lib", &text[..])
    );

    assert!(parse_bridge_model_answer(&answer(b".model D2 D\n", &sha)).is_err());
    let page = b"<!doctype html><html></html>";
    assert!(parse_bridge_model_answer(&answer(page, &lunarschem_core::sha256_hex(page))).is_err());
    Ok(())
}
