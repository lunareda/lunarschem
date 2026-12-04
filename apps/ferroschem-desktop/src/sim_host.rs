// SPDX-License-Identifier: GPL-3.0-or-later
//! Non-blocking background simulation worker host for `apps/ferroschem-desktop`.
//!
//! Spawns `SimBackend::run` on a dedicated OS thread, wakes `egui::Context` on
//! completion, and drops cancelled or stale runs cleanly before delivering
//! results to [`FerroSchemUi::deliver_sim_result`].

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use ferroschem_sim::{NativeNgspiceBackend, SimBackend, SimRequest};
use ferroschem_ui_egui::{FerroSchemUi, SimDelivery};

struct SimWorkerEvent {
    run_id: u64,
    tab_id: u64,
    outcome: Result<SimDelivery, String>,
}

/// Asynchronous desktop simulation runner backed by [`SimBackend`].
pub(crate) struct DesktopSimHost {
    backend: Arc<dyn SimBackend + Send + Sync>,
    tx: mpsc::Sender<SimWorkerEvent>,
    rx: mpsc::Receiver<SimWorkerEvent>,
    cancelled_runs: Arc<Mutex<BTreeSet<u64>>>,
    wake: Arc<Mutex<Box<dyn Fn() + Send + Sync>>>,
}

impl DesktopSimHost {
    /// Construct a host backed by [`NativeNgspiceBackend::default()`].
    #[must_use]
    pub(crate) fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self::with_backend(Arc::new(NativeNgspiceBackend::default()), wake)
    }

    /// Construct a host with an explicit [`SimBackend`] (useful for deterministic tests).
    #[must_use]
    pub(crate) fn with_backend(
        backend: Arc<dyn SimBackend + Send + Sync>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            backend,
            tx,
            rx,
            cancelled_runs: Arc::new(Mutex::new(BTreeSet::new())),
            wake: Arc::new(Mutex::new(Box::new(wake))),
        }
    }

    /// Install the UI repaint callback once `eframe` creates the `egui::Context`.
    pub(crate) fn set_wake(&self, wake: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut guard) = self.wake.lock() {
            *guard = Box::new(wake);
        }
    }

    /// Spawn a background worker thread executing `req` for `(run_id, tab_id)`.
    pub(crate) fn dispatch_run(&self, run_id: u64, tab_id: u64, req: SimRequest) {
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let wake = Arc::clone(&self.wake);
        thread::spawn(move || {
            let outcome = backend
                .run(&req)
                .map(|out| SimDelivery {
                    raw_bytes: out.raw_bytes,
                    log: out.log,
                    simulator_version: out.simulator_version,
                    duration_ms: Some(out.duration_ms),
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(SimWorkerEvent {
                run_id,
                tab_id,
                outcome,
            });
            if let Ok(cb) = wake.lock() {
                cb();
            }
        });
    }

    /// Mark `run_id` cancelled so any late worker output is discarded on arrival.
    pub(crate) fn cancel(&self, run_id: u64) {
        if let Ok(mut guard) = self.cancelled_runs.lock() {
            guard.insert(run_id);
        }
    }

    /// Deliver all completed worker events into `ui`, returning how many were applied.
    pub(crate) fn pump(&mut self, ui: &mut FerroSchemUi) -> usize {
        let mut count = 0usize;
        while let Ok(ev) = self.rx.try_recv() {
            let is_cancelled = self
                .cancelled_runs
                .lock()
                .is_ok_and(|mut g| g.remove(&ev.run_id));
            if is_cancelled {
                continue;
            }
            ui.deliver_sim_result(ev.run_id, ev.tab_id, ev.outcome);
            count = count.saturating_add(1);
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use ferroschem_sim::{SimError, SimOutput};

    use super::*;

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
}
