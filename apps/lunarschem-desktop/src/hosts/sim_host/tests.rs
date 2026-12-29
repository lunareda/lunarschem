// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `hosts::sim_host`.

use super::*;
use lunarschem_sim::{SimError, SimOutput};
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
            digital_vcd: None,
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

    let mut ui = LunarSchemUi::new();
    ui.trigger_run_sim();
    let reqs = ui.drain_platform_requests();
    assert_eq!(reqs.len(), 1);
    if let lunarschem_ui_egui::PlatformRequest::RunSimulation {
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
                cosim: Default::default(),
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
    if let lunarschem_ui_egui::PlatformRequest::RunSimulation {
        run_id,
        tab_id,
        deck,
        timeout_ms,
        working_dir,
        spiceinit,
        ..
    } = &reqs2[0]
    {
        host.cancel(*run_id, false);
        ui.cancel_running_sim();
        host.dispatch_run(
            *run_id,
            *tab_id,
            SimRequest {
                deck: deck.clone(),
                timeout_ms: *timeout_ms,
                working_dir: working_dir.clone(),
                extra_files: Vec::new(),
                cosim: Default::default(),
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
    if let lunarschem_ui_egui::PlatformRequest::RunSimulation {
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
                cosim: Default::default(),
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
        lunarschem_ui_egui::SimRunStatus::Failed { .. }
    ));
}

#[test]
fn a_block_left_out_of_the_plan_stops_the_run_with_its_name() {
    let mut req = SimRequest::new(
        "* t\nAU1 [a] [b] null lunar_cosim_counter\n.model lunar_cosim_counter d_cosim simulation=\"lunar-cosim:counter\"\n.end\n",
    );
    let plan = CosimPlan {
        jobs: Vec::new(),
        digital_nodes: vec!["b".to_owned()],
    };
    let err = build_blocks(&mut req, &plan, &AtomicBool::new(false))
        .err()
        .unwrap_or_default();
    assert!(err.contains("`counter` was not built"), "{err}");
    assert!(req.cosim.libraries.is_empty());
}

/// Stop only hid the answer: ngspice went on, up to an hour, also after the app was closed.
#[test]
fn stop_and_closing_the_app_end_ngspice() {
    let ngspice = NativeNgspiceBackend::default();
    if ngspice.probe_version().is_err() {
        eprintln!("skipped: ngspice is not installed");
        return;
    }
    // Runs for most of a minute. A longer one is refused by ngspice where memory is short.
    let long = "* long\nV1 in 0 SIN(0 1 1Meg)\nR1 in out 1k\nC1 out 0 1n\n.tran 1n 50m 0 1n\n.save v(out)\n.end\n";
    let host = DesktopSimHost::with_backend(Arc::new(ngspice), || {});
    host.dispatch_run(1, 1, SimRequest::new(long));
    host.dispatch_run(2, 1, SimRequest::new(long));
    // Each run tells what it has computed long before it ends.
    let early = std::iter::from_fn(|| host.rx.recv_timeout(Duration::from_secs(10)).ok()).find_map(
        |event| match event.news {
            News::SoFar(results) if event.run_id == 1 => Some(results.points),
            _ => None,
        },
    );
    assert!(early.is_some_and(|points| points > 1), "no preview arrived");
    host.cancel(1, false);
    let ended = std::iter::from_fn(|| host.rx.recv_timeout(Duration::from_secs(10)).ok()).find_map(
        |event| match event.news {
            News::Done(outcome) => Some((event.run_id, outcome)),
            _ => None,
        },
    );
    assert!(
        ended.is_some_and(|(run, outcome)| run == 1 && outcome.is_err()),
        "Stop ends the first run and leaves the second"
    );
    let second = host.stops.start(2);
    drop(host);
    assert_eq!(Arc::strong_count(&second), 1, "closing ends the second run");
}

/// Stop kept only the preview, which leaves out most points of a long run, and the time limit kept
/// nothing.
#[test]
fn a_run_that_ends_early_gives_every_point() {
    // The program as it is now: a test of the tool settings changes them for a while.
    let ngspice = NativeNgspiceBackend::with_binary(NativeNgspiceBackend::default().program());
    if ngspice.probe_version().is_err() {
        eprintln!("skipped: ngspice is not installed");
        return;
    }
    let long = "* long\nV1 in 0 SIN(0 1 1Meg)\nR1 in out 1k\nC1 out 0 1n\n.tran 1n 50m 0 1n\n.save v(out)\n.end\n";
    for at_limit in [false, true] {
        let host = DesktopSimHost::with_backend(Arc::new(ngspice.clone()), || {});
        let mut request = SimRequest::new(long);
        if at_limit {
            request.timeout_ms = 2000;
        }
        host.dispatch_run(1, 1, request);
        let mut kept = None;
        let mut ended = None;
        while let Ok(event) = host.rx.recv_timeout(Duration::from_secs(20)) {
            match event.news {
                // Past the size from which a preview leaves points out.
                News::SoFar(so_far) if so_far.every > 1 && !at_limit => host.cancel(1, true),
                News::SoFar(_) => {}
                News::Stopped(all) => kept = Some(all),
                News::Done(outcome) => {
                    ended = outcome.err();
                    break;
                }
            }
        }
        let counts = kept.map(|all| {
            let loaded = all.dataset.plots.first().map(|plot| plot.point_count());
            (all.every, all.points > 1 && loaded == Some(all.points))
        });
        assert_eq!(counts, Some((1, true)), "at_limit={at_limit}: {ended:?}");
        assert!(ended.is_some_and(|why| why.contains("time limit") == at_limit));
    }
}

/// A deck with `.meas` writes its file at the end, so its preview comes from a second ngspice and
/// the measurements stay those of the whole run.
#[test]
fn a_measured_run_previews_and_still_measures_the_whole_run() {
    let ngspice = NativeNgspiceBackend::default();
    if ngspice.probe_version().is_err()
        || thread::available_parallelism().map_or(1, |n| n.get()) < 4
    {
        eprintln!("skipped: needs ngspice and four cores");
        return;
    }
    let deck = "* meas\nV1 in 0 SIN(0 1 1Meg)\nR1 in out 1k\nC1 out 0 1n\n.tran 1n 3m 0 1n\n\
.meas tran late find time when time=2.9m\n.save v(out)\n.end\n";
    let mut previews = 0;
    let out = ngspice.run_watched(
        &SimRequest::new(deck),
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        &mut |_| previews += 1,
    );
    assert!(previews > 0, "no preview arrived");
    let measured = out.map(|o| lunarschem_sim::measure::parse_meas_results(&o.log));
    assert!(
        measured.is_ok_and(|m| m.get("late").copied().flatten().is_some()),
        "a measurement late in the run was lost"
    );
}
