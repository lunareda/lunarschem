// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL in the browser go to the Local Bridge: checks, digital runs and the
//! blocks of a mixed run.

use std::sync::{Arc, Mutex};

use lunarschem_engine::base64;
use lunarschem_hdl::{CosimJob, HdlFile, HdlLanguage, HdlOutput, HdlRequest, Simulator};
use lunarschem_ui_egui::{
    CosimPlan, DigitalRunStatus, LunarSchemUi, SimRunStatus, WebSimBackendMode,
};
use lunarschem_web::library_web::WebLibraryHost;
use lunarschem_web::sim_web::{
    BLOCKS_NEED_BRIDGE, RunIds, WebSimAction, WebSimEvent, WebSimHost, parse_bridge_hdl_output,
};

type Log = Arc<Mutex<Vec<WebSimAction>>>;

/// A host that records each action and answers HDL requests with a clean output.
fn recording_host() -> (WebSimHost, Log) {
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let log_cb = Arc::clone(&log);
    let host = WebSimHost::with_dispatcher(move |action, channel| {
        if let WebSimAction::RunBridgeHdl {
            run_id,
            tab_id,
            lint,
            ..
        } = &action
        {
            channel.push_event(WebSimEvent::HdlFinished {
                run_id: *run_id,
                tab_id: *tab_id,
                lint: *lint,
                outcome: Ok(HdlOutput {
                    ok: true,
                    duration_ms: 3,
                    ..HdlOutput::default()
                }),
            });
        }
        if let Ok(mut guard) = log_cb.lock() {
            guard.push(action);
        }
    });
    (host, log)
}

fn bridge_ui(token: &str) -> LunarSchemUi {
    let mut ui = LunarSchemUi::new();
    ui.enable_web_sim();
    if let Some(cfg) = ui.web_sim.as_mut() {
        cfg.mode = WebSimBackendMode::LocalBridge;
        cfg.bridge_token = token.to_owned();
    }
    ui
}

fn counter_plan() -> Box<CosimPlan> {
    let mut request = HdlRequest::new(Simulator::Icarus);
    request.files.push(HdlFile {
        path: "counter.v".into(),
        text: "module counter(input clk); endmodule\n".into(),
    });
    request.sources.push("counter.v".into());
    Box::new(CosimPlan {
        jobs: vec![CosimJob {
            module: "counter".into(),
            language: HdlLanguage::Verilog,
            request,
            simulator_set: false,
        }],
        digital_nodes: vec!["clk_d".into()],
    })
}

#[test]
fn blocks_go_to_the_bridge_and_the_browser_ngspice_refuses_them() -> Result<(), String> {
    let (mut host, log) = recording_host();
    let lib = WebLibraryHost::new();
    let ids = RunIds {
        run_id: 7,
        tab_id: 1,
    };
    let deck = "* mixed\n.end\n".to_owned();

    let mut ui = LunarSchemUi::new();
    ui.enable_web_sim();
    ui.trigger_run_sim();
    let _ = ui.drain_platform_requests();
    let run_id = ui.sim_ui.active_run_id.ok_or("no run started")?;
    host.dispatch_run_with_blocks(
        &mut ui,
        &lib,
        RunIds { run_id, tab_id: 1 },
        deck.clone(),
        1000,
        (None, None),
        Some(counter_plan()),
    );
    assert!(log.lock().map_err(|e| e.to_string())?.is_empty());
    assert!(
        matches!(&ui.sim_ui.status, SimRunStatus::Failed { message } if message == BLOCKS_NEED_BRIDGE),
        "{:?}",
        ui.sim_ui.status
    );

    let mut ui = bridge_ui("tok");
    host.dispatch_run_with_blocks(
        &mut ui,
        &lib,
        ids,
        deck,
        1000,
        (None, None),
        Some(counter_plan()),
    );
    let actions = log.lock().map_err(|e| e.to_string())?;
    let Some(WebSimAction::RunBridge { request, .. }) = actions.first() else {
        return Err(format!("expected a bridge run, got {actions:?}"));
    };
    let cosim = request.cosim_json.as_deref().unwrap_or("");
    assert!(
        cosim.contains("\"module\":\"counter\"") && cosim.contains("clk_d"),
        "{cosim}"
    );
    Ok(())
}

#[test]
fn digital_runs_need_a_ready_bridge_and_come_back_to_the_panel() -> Result<(), String> {
    let (mut host, log) = recording_host();
    let request = HdlRequest::new(Simulator::Icarus);
    let ids = RunIds {
        run_id: 3,
        tab_id: 0,
    };

    // In-browser ngspice: no bridge, so the panel says how to get one.
    let mut ui = LunarSchemUi::new();
    ui.enable_web_sim();
    host.pump_events(&mut ui);
    assert!(!ui.digital.runs_available);
    ui.digital.status = DigitalRunStatus::Running {
        run_id: 3,
        tab_id: 0,
        lint: true,
    };
    host.dispatch_hdl(&mut ui, ids, true, &request);
    assert!(
        matches!(&ui.digital.status, DigitalRunStatus::Failed(m) if m.contains("Local Bridge"))
    );

    // Local Bridge without a token: refused too.
    let mut ui = bridge_ui("");
    ui.digital.status = DigitalRunStatus::Running {
        run_id: 3,
        tab_id: 0,
        lint: true,
    };
    host.dispatch_hdl(&mut ui, ids, true, &request);
    assert!(matches!(&ui.digital.status, DigitalRunStatus::Failed(m) if m.contains("token")));
    assert!(log.lock().map_err(|e| e.to_string())?.is_empty());

    // A ready bridge: the check is sent and its result reaches the panel.
    let mut ui = bridge_ui("tok");
    host.pump_events(&mut ui);
    assert!(ui.digital.runs_available);
    ui.digital.status = DigitalRunStatus::Running {
        run_id: 3,
        tab_id: 0,
        lint: true,
    };
    host.dispatch_hdl(&mut ui, ids, true, &request);
    assert_eq!(host.pump_events(&mut ui), 1);
    assert!(matches!(
        &ui.digital.status,
        DigitalRunStatus::Finished { ok: true, .. }
    ));
    let actions = log.lock().map_err(|e| e.to_string())?;
    let Some(WebSimAction::RunBridgeHdl {
        request_json,
        token,
        ..
    }) = actions.first()
    else {
        return Err(format!("expected an HDL action, got {actions:?}"));
    };
    assert_eq!(token, "tok");
    assert!(
        request_json.contains("\"simulator\":\"icarus\""),
        "{request_json}"
    );
    assert!(
        !format!("{actions:?}").contains("tok\""),
        "the token is redacted"
    );
    Ok(())
}

#[test]
fn a_stopped_run_ignores_the_late_answer() {
    let (mut host, _log) = recording_host();
    let mut ui = bridge_ui("tok");
    ui.digital.status = DigitalRunStatus::Running {
        run_id: 9,
        tab_id: 0,
        lint: false,
    };
    host.dispatch_hdl(
        &mut ui,
        RunIds {
            run_id: 9,
            tab_id: 0,
        },
        false,
        &HdlRequest::new(Simulator::Icarus),
    );
    host.dispatch_cancel(9);
    assert_eq!(host.pump_events(&mut ui), 0);
    assert!(matches!(
        ui.digital.status,
        DigitalRunStatus::Running { .. }
    ));
}

#[test]
fn the_bridge_answer_brings_its_waveform() {
    let body = serde_json::json!({
        "ok": true, "log": "", "diagnostics": [], "exit_code": 0, "duration_ms": 4,
        "simulator_version": "Icarus", "cache_hit": false, "stop": null,
        "dump_format": "vcd", "dump_name": "lunarschem_dump.vcd",
        "dump_base64": base64::encode(b"$enddefinitions $end\n"),
    });
    let out = parse_bridge_hdl_output(&body.to_string());
    assert_eq!(
        out.map(|o| o.dump_bytes),
        Ok(b"$enddefinitions $end\n".to_vec())
    );
    let mut bad = body;
    bad["dump_base64"] = serde_json::json!("!!not base64!!");
    assert!(parse_bridge_hdl_output(&bad.to_string()).is_err());
    assert!(parse_bridge_hdl_output("not json").is_err());
}
