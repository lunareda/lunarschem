// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs the Digital panel's checks and simulations on worker threads.
//!
//! Each run gets its own stop flag, so Stop ends that simulator's process
//! group at once; the answer of a stopped run is dropped when it arrives.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use ferroschem_hdl::native::native_backends;
use ferroschem_hdl::{HdlBackend, HdlOutput, HdlRequest, backend_for};
use ferroschem_ui_egui::FerroSchemUi;

type Wake = Arc<Mutex<Box<dyn Fn() + Send + Sync>>>;

struct HdlEvent {
    run_id: u64,
    tab_id: u64,
    lint: bool,
    outcome: Result<HdlOutput, String>,
}

/// The desktop's digital simulators and the runs under way.
pub(crate) struct DesktopHdlHost {
    backends: Vec<Arc<dyn HdlBackend>>,
    tx: mpsc::Sender<HdlEvent>,
    rx: mpsc::Receiver<HdlEvent>,
    stops: Arc<Mutex<BTreeMap<u64, Arc<AtomicBool>>>>,
    wake: Wake,
    watch: super::hdl_watch::HdlFileWatch,
}

impl DesktopHdlHost {
    /// Icarus Verilog, Verilator and GHDL as found on `PATH` or named by their `*_BIN`
    /// variables.
    #[must_use]
    pub(crate) fn new(wake: Wake) -> Self {
        Self::with_backends(native_backends(), wake)
    }

    #[must_use]
    pub(crate) fn with_backends(backends: Vec<Arc<dyn HdlBackend>>, wake: Wake) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            backends,
            tx,
            rx,
            stops: Arc::new(Mutex::new(BTreeMap::new())),
            wake,
            watch: super::hdl_watch::HdlFileWatch::default(),
        }
    }

    /// Start a check (`lint`) or run on a worker thread.
    pub(crate) fn dispatch(&self, run_id: u64, tab_id: u64, lint: bool, request: HdlRequest) {
        let backend = backend_for(&self.backends, request.simulator);
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut stops) = self.stops.lock() {
            stops.insert(run_id, Arc::clone(&stop));
        }
        let tx = self.tx.clone();
        let wake = Arc::clone(&self.wake);
        thread::spawn(move || {
            let outcome = match backend {
                Some(backend) if lint => backend.lint(&request, &stop),
                Some(backend) => backend.run(&request, &stop),
                None => Err(ferroschem_hdl::HdlError::Invalid(format!(
                    "{} is not set up in this app",
                    request.simulator.id()
                ))),
            }
            .map_err(|e| e.to_string());
            let _ = tx.send(HdlEvent {
                run_id,
                tab_id,
                lint,
                outcome,
            });
            if let Ok(cb) = wake.lock() {
                cb();
            }
        });
    }

    /// Stop `run_id`: its simulator is killed and its answer dropped.
    pub(crate) fn cancel(&self, run_id: u64) {
        if let Ok(stops) = self.stops.lock()
            && let Some(stop) = stops.get(&run_id)
        {
            stop.store(true, Ordering::SeqCst);
        }
    }

    /// Hand finished runs to `ui`, returning how many there were.
    pub(crate) fn pump(&self, ui: &mut FerroSchemUi) -> usize {
        let mut count = self.watch.poll(ui);
        while let Ok(event) = self.rx.try_recv() {
            let stopped = self
                .stops
                .lock()
                .ok()
                .and_then(|mut stops| stops.remove(&event.run_id))
                .is_some_and(|stop| stop.load(Ordering::SeqCst));
            if stopped {
                continue;
            }
            ui.deliver_hdl_result(event.run_id, event.tab_id, event.lint, event.outcome);
            count = count.saturating_add(1);
        }
        count
    }
}

#[cfg(test)]
mod tests;
