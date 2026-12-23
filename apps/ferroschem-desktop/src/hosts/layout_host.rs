// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs the Layout Checks panel's DRC, LVS and extraction on worker threads, and reads library cells for
//! the layout editor there.
//!
//! Each run gets its own stop flag, handed to the tool host, so Stop ends Magic, KLayout or
//! Netgen at once; the answer of a stopped run is dropped when it arrives.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use ferrolayout_verify::Tool;
use ferroschem_engine::{find_layout_tool, native_tool_host};
use ferroschem_ui_egui::{CellAnswer, CellRead, FerroSchemUi, LayoutTool, VerifyDone, VerifyRun};

type Wake = Arc<Mutex<Box<dyn Fn() + Send + Sync>>>;

struct CheckEvent {
    run_id: u64,
    tab_id: u64,
    done: VerifyDone,
}

/// Cells that were read for a layout tab.
type CellEvent = (u64, CellAnswer);

/// The layout checks under way.
pub(crate) struct DesktopLayoutHost {
    tx: mpsc::Sender<CheckEvent>,
    rx: mpsc::Receiver<CheckEvent>,
    cells: (mpsc::Sender<CellEvent>, mpsc::Receiver<CellEvent>),
    stops: Arc<Mutex<BTreeMap<u64, Arc<AtomicBool>>>>,
    wake: Wake,
}

impl DesktopLayoutHost {
    #[must_use]
    pub(crate) fn new(wake: Wake) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            cells: mpsc::channel(),
            stops: Arc::new(Mutex::new(BTreeMap::new())),
            wake,
        }
    }

    /// Start `run` on a worker thread, with programs it can stop.
    pub(crate) fn dispatch(&self, run_id: u64, tab_id: u64, mut run: VerifyRun) {
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut stops) = self.stops.lock() {
            stops.insert(run_id, Arc::clone(&stop));
        }
        run.set_tool_host(Arc::new(native_tool_host().stoppable(stop)));
        let tx = self.tx.clone();
        let wake = Arc::clone(&self.wake);
        thread::spawn(move || {
            let done = run.run();
            let _ = tx.send(CheckEvent {
                run_id,
                tab_id,
                done,
            });
            if let Ok(cb) = wake.lock() {
                cb();
            }
        });
    }

    /// Read cells for the Cell tool of layout `tab_id` on a worker thread.
    pub(crate) fn read_cells(&self, tab_id: u64, read: CellRead) {
        let tx = self.cells.0.clone();
        let wake = Arc::clone(&self.wake);
        thread::spawn(move || {
            if let Some(answer) = read.answer() {
                let _ = tx.send((tab_id, answer));
            }
            if let Ok(cb) = wake.lock() {
                cb();
            }
        });
    }

    /// Stop `run_id`: its program is killed and its answer dropped.
    pub(crate) fn cancel(&self, run_id: u64) {
        if let Ok(stops) = self.stops.lock()
            && let Some(stop) = stops.get(&run_id)
        {
            stop.store(true, Ordering::SeqCst);
        }
    }

    /// Hand finished checks and cells to `ui`, returning how many there were.
    pub(crate) fn pump(&self, ui: &mut FerroSchemUi) -> usize {
        let mut count = 0usize;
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
            ui.deliver_layout_check(event.run_id, event.tab_id, event.done);
            count = count.saturating_add(1);
        }
        while let Ok((tab_id, answer)) = self.cells.1.try_recv() {
            ui.deliver_cells(tab_id, answer);
            count = count.saturating_add(1);
        }
        count
    }
}

/// Where Magic, KLayout and Netgen are on this computer, for the panel to name what is missing.
#[must_use]
pub(crate) fn layout_tools_found() -> Vec<(LayoutTool, Option<String>)> {
    [
        (LayoutTool::Magic, Tool::Magic),
        (LayoutTool::Klayout, Tool::Klayout),
        (LayoutTool::Netgen, Tool::Netgen),
    ]
    .into_iter()
    .map(|(panel, tool)| (panel, find_layout_tool(tool)))
    .collect()
}
