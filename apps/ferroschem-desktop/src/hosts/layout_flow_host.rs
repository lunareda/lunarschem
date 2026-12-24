// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes layouts from Verilog on a worker thread, tells how far the run is, and stops it with
//! everything it started.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use ferroschem_hdl::native::{layout_progress, run_layout};
use ferroschem_hdl::{LayoutReport, LayoutRequest};
use ferroschem_ui_egui::FerroSchemUi;

type Wake = Arc<Mutex<Box<dyn Fn() + Send + Sync>>>;

/// How often the steps of the run are looked at.
const POLL: Duration = Duration::from_secs(1);

/// The run under way. There is one at a time.
struct Running {
    id: u64,
    out_dir: String,
    stop: Arc<AtomicBool>,
    looked: Instant,
}

type Answer = (u64, Result<LayoutReport, String>);

pub(crate) struct LayoutFlowHost {
    tx: mpsc::Sender<Answer>,
    rx: mpsc::Receiver<Answer>,
    running: RefCell<Option<Running>>,
    /// The last thread, which a new run waits for: both use the same folder.
    worker: RefCell<Option<thread::JoinHandle<()>>>,
    wake: Wake,
}

impl LayoutFlowHost {
    pub(crate) fn new(wake: Wake) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            running: RefCell::new(None),
            worker: RefCell::new(None),
            wake,
        }
    }

    pub(crate) fn dispatch(&self, id: u64, request: LayoutRequest) {
        self.stop_running();
        let stop = Arc::new(AtomicBool::new(false));
        *self.running.borrow_mut() = Some(Running {
            id,
            out_dir: request.out_dir.clone(),
            stop: Arc::clone(&stop),
            looked: Instant::now(),
        });
        let tx = self.tx.clone();
        let wake = Arc::clone(&self.wake);
        let before = self.worker.borrow_mut().take();
        let worker = thread::spawn(move || {
            if let Some(before) = before {
                let _ = before.join();
            }
            let answer = run_layout(&request, &stop).map_err(|e| e.to_string());
            let _ = tx.send((id, answer));
            if let Ok(wake) = wake.lock() {
                wake();
            }
        });
        *self.worker.borrow_mut() = Some(worker);
    }

    pub(crate) fn cancel(&self, id: u64) {
        if self.running.borrow().as_ref().is_some_and(|r| r.id == id) {
            self.stop_running();
        }
    }

    fn stop_running(&self) {
        if let Some(running) = self.running.borrow_mut().take() {
            running.stop.store(true, Ordering::SeqCst);
        }
    }

    pub(crate) fn pump(&self, ui: &mut FerroSchemUi) -> usize {
        let mut count = 0usize;
        while let Ok((id, answer)) = self.rx.try_recv() {
            let mut running = self.running.borrow_mut();
            if running.as_ref().is_some_and(|r| r.id == id) {
                *running = None;
                ui.deliver_layout_flow(id, answer);
                count = count.saturating_add(1);
            }
        }
        if let Some(running) = self.running.borrow_mut().as_mut()
            && running.looked.elapsed() >= POLL
        {
            running.looked = Instant::now();
            if let Some(step) = layout_progress(&running.out_dir) {
                ui.deliver_layout_flow_step(running.id, step);
            }
        }
        count
    }
}

impl Drop for LayoutFlowHost {
    /// The app closes: the tools, and a container that would go on without it, are stopped.
    fn drop(&mut self) {
        self.stop_running();
        if let Some(worker) = self.worker.borrow_mut().take() {
            let _ = worker.join();
        }
    }
}
