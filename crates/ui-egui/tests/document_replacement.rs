// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless tests: a simulation belongs to the document it was started on.

mod dock_support;

use dock_support::{Harness, RAW};
use ferroschem_ui_egui::{PanelId, PlatformRequest, SimDelivery, SimRunStatus};
use serde_json::json;

const OTHER: &str = "v {xschem version=3.4.8}\nN 0 0 100 0 {lab=b}\n";

#[derive(Debug, Clone, Copy)]
enum Replace {
    Command,
    Ui,
}

const WAYS: [Replace; 2] = [Replace::Command, Replace::Ui];

fn replace(h: &mut Harness, way: Replace) -> Result<(), String> {
    match way {
        Replace::Command => h
            .app
            .session
            .execute("doc.load", &json!({ "name": "b.sch", "text": OTHER }))
            .map(|_| ())
            .map_err(|e| e.to_string()),
        Replace::Ui => h.app.load_document_text("b.sch", OTHER),
    }
}

/// The `(run_id, tab_id)` of the one run just dispatched.
fn dispatched(h: &mut Harness) -> Result<(u64, u64), String> {
    let runs: Vec<(u64, u64)> = h
        .app
        .drain_platform_requests()
        .into_iter()
        .filter_map(|r| match r {
            PlatformRequest::RunSimulation { run_id, tab_id, .. } => Some((run_id, tab_id)),
            _ => None,
        })
        .collect();
    match runs.as_slice() {
        [one] => Ok(*one),
        other => Err(format!("dispatched {other:?}")),
    }
}

fn cancelled(h: &mut Harness, run: u64) -> bool {
    h.app
        .drain_platform_requests()
        .iter()
        .any(|r| matches!(r, PlatformRequest::CancelSimulation { run_id } if *run_id == run))
}

fn good() -> Result<SimDelivery, String> {
    Ok(SimDelivery {
        raw_bytes: RAW.to_vec(),
        log: "old log".to_owned(),
        simulator_version: None,
        duration_ms: Some(1),
    })
}

fn assert_untouched(h: &Harness, case: &str) {
    assert!(h.app.session.sim_dataset().is_none(), "{case}: results");
    assert!(h.app.session.sim_last_log().is_none(), "{case}: log");
    assert_eq!(h.app.sim_ui.status, SimRunStatus::Idle, "{case}");
    assert!(h.app.last_command_error.is_none(), "{case}: error");
}

#[test]
fn a_run_in_flight_never_lands_in_the_replacement() -> Result<(), String> {
    for way in WAYS {
        for outcome in [good(), Err("old failure".to_owned())] {
            for frames in [0, 3] {
                let case = format!("{way:?} {frames} frames, ok={}", outcome.is_ok());
                let mut h = Harness::new();
                h.app.trigger_run_sim();
                let (run, tab) = dispatched(&mut h)?;
                replace(&mut h, way)?;
                h.idle(frames);
                h.app.deliver_sim_result(run, tab, outcome.clone());
                h.idle(3);
                assert_untouched(&h, &case);
                assert!(cancelled(&mut h, run), "{case}: not cancelled");

                h.app.trigger_run_sim();
                assert!(dispatched(&mut h)?.0 > run, "{case}: run id reused");
            }
        }
    }
    Ok(())
}

#[test]
fn a_run_of_a_background_document_never_lands_in_its_replacement() -> Result<(), String> {
    for way in WAYS {
        let mut h = Harness::new();
        h.app.trigger_run_sim();
        let (run, tab) = dispatched(&mut h)?;
        replace(&mut h, way)?;
        h.app.open_new_tab();
        h.idle(2);
        h.app.deliver_sim_result(run, tab, good());
        assert!(h.app.switch_tab(0));
        h.idle(3);
        assert_untouched(&h, &format!("{way:?}"));
    }
    Ok(())
}

#[test]
fn the_remaining_corners_are_dropped_with_the_document() -> Result<(), String> {
    for way in WAYS {
        let mut h = Harness::new();
        h.app.sim_ui.corners = ferroschem_sim::default_pvt_corners();
        h.app.trigger_run_corners();
        let (run, tab) = dispatched(&mut h)?;
        replace(&mut h, way)?;
        h.app.deliver_sim_result(run, tab, good());
        h.idle(3);
        assert_untouched(&h, &format!("{way:?}"));
        assert!(dispatched(&mut h).is_err(), "{way:?}: next corner started");
    }
    Ok(())
}

#[test]
fn replacing_the_document_by_command_resets_the_waveforms() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    assert!(!h.app.waveform_ui.panes.iter().all(|p| p.traces.is_empty()));
    replace(&mut h, Replace::Command)?;
    h.idle(3);
    assert!(h.app.waveform_ui.panes.iter().all(|p| p.traces.is_empty()));
    Ok(())
}

#[test]
fn a_background_result_is_announced_once_on_arrival_at_its_tab() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.trigger_run_sim();
    let (run, tab) = dispatched(&mut h)?;
    h.app.open_new_tab();
    h.idle(2);
    h.app.deliver_sim_result(run, tab, good());
    // Not on this document, however long it stays in front.
    h.idle(200);
    assert!(h.app.waveform_ui.probe_toast.is_none());
    let states = |h: &Harness| PanelId::ALL.map(|id| *h.app.panels.get(id));
    let panels = states(&h);

    assert!(h.app.switch_tab(0));
    h.idle(3);
    let notice = h.app.waveform_ui.probe_toast.clone().ok_or("no notice")?;
    assert!(notice.0.contains("results are ready"), "{notice:?}");
    assert_eq!(states(&h), panels);

    h.idle(200);
    assert!(h.app.switch_tab(1));
    assert!(h.app.switch_tab(0));
    h.idle(3);
    assert!(h.app.waveform_ui.probe_toast.is_none());
    Ok(())
}
