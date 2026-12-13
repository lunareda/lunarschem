// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `hosts::sim_host`.

use super::*;
use ferroschem_sim::{SimError, SimOutput};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug)]
struct MockAsyncBackend {
    raw: Vec<u8>,
    fail: bool,
}

impl SimBackend for MockAsyncBackend {
    fn name(&self) -> &'static str {
        "mock-async"
    }

    fn run(&self, _req: &SimRequest) -> Result<SimOutput, SimError> {
        if self.fail {
            return Err(SimError::ExecutionFailed("bad netlist".to_owned()));
        }
        Ok(SimOutput {
            raw_bytes: self.raw.clone(),
            log: "mock run ok".to_owned(),
            exit_code: 0,
            duration_ms: 4,
            simulator_version: Some("mock 1.0".to_owned()),
        })
    }
}

fn sample_tran_raw() -> Vec<u8> {
    b"Title: rc\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 3\nVariables:\n\t0\ttime\ttime\n\t1\tv(out)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t0.5\n2\t2.0e-3\n\t0.9\n"
        .to_vec()
}

#[test]
fn dispatches_and_pumps_success_error_and_cancelled_runs() {
    let woken = Arc::new(AtomicBool::new(false));
    let woken_cb = Arc::clone(&woken);
    let mut host = DesktopSimHost::with_backend(
        Arc::new(MockAsyncBackend {
            raw: sample_tran_raw(),
            fail: false,
        }),
        move || {
            woken_cb.store(true, Ordering::SeqCst);
        },
    );

    let mut ui = FerroSchemUi::new();
    ui.trigger_run_sim();
    let reqs = ui.drain_platform_requests();
    assert_eq!(reqs.len(), 1);
    if let ferroschem_ui_egui::PlatformRequest::RunSimulation {
        run_id,
        tab_id,
        deck,
        timeout_ms,
        working_dir,
        spiceinit,
        ..
    } = &reqs[0]
    {
        host.dispatch_run(
            *run_id,
            *tab_id,
            SimRequest {
                deck: deck.clone(),
                timeout_ms: *timeout_ms,
                working_dir: working_dir.clone(),
                extra_files: Vec::new(),
                spiceinit: spiceinit.clone(),
            },
        );
    }

    let deadline = Instant::now() + Duration::from_secs(3);
    while !woken.load(Ordering::SeqCst) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(host.pump(&mut ui), 1);
    assert!(ui.session.sim_dataset().is_some());

    // Cancelled run must be dropped silently on pump.
    ui.trigger_run_sim();
    let reqs2 = ui.drain_platform_requests();
    if let ferroschem_ui_egui::PlatformRequest::RunSimulation {
        run_id,
        tab_id,
        deck,
        timeout_ms,
        working_dir,
        spiceinit,
        ..
    } = &reqs2[0]
    {
        host.cancel(*run_id);
        ui.cancel_running_sim();
        host.dispatch_run(
            *run_id,
            *tab_id,
            SimRequest {
                deck: deck.clone(),
                timeout_ms: *timeout_ms,
                working_dir: working_dir.clone(),
                extra_files: Vec::new(),
                spiceinit: spiceinit.clone(),
            },
        );
    }
    thread::sleep(Duration::from_millis(25));
    assert_eq!(host.pump(&mut ui), 0);
    let _ = ui.drain_platform_requests();

    // Failing run updates SimRunStatus::Failed cleanly.
    let woken_err = Arc::new(AtomicBool::new(false));
    let woken_err_cb = Arc::clone(&woken_err);
    let mut fail_host = DesktopSimHost::with_backend(
        Arc::new(MockAsyncBackend {
            raw: Vec::new(),
            fail: true,
        }),
        move || {
            woken_err_cb.store(true, Ordering::SeqCst);
        },
    );
    ui.trigger_run_sim();
    let reqs3 = ui.drain_platform_requests();
    if let ferroschem_ui_egui::PlatformRequest::RunSimulation {
        run_id,
        tab_id,
        deck,
        timeout_ms,
        working_dir,
        spiceinit,
        ..
    } = &reqs3[0]
    {
        fail_host.dispatch_run(
            *run_id,
            *tab_id,
            SimRequest {
                deck: deck.clone(),
                timeout_ms: *timeout_ms,
                working_dir: working_dir.clone(),
                extra_files: Vec::new(),
                spiceinit: spiceinit.clone(),
            },
        );
    }
    let deadline2 = Instant::now() + Duration::from_secs(3);
    while !woken_err.load(Ordering::SeqCst) && Instant::now() < deadline2 {
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(fail_host.pump(&mut ui), 1);
    assert!(matches!(
        ui.sim_ui.status,
        ferroschem_ui_egui::SimRunStatus::Failed { .. }
    ));
}
