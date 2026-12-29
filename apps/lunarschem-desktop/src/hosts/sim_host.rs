// SPDX-License-Identifier: GPL-3.0-or-later
//! Non-blocking background simulation worker host for `apps/lunarschem-desktop`.
//!
//! Spawns `SimBackend::run` on a dedicated OS thread, wakes `egui::Context` on
//! completion, ends the simulator of a stopped run and drops its answer before delivering
//! results to [`LunarSchemUi::deliver_sim_result`].

use super::command_line::CommandLineHost;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use lunarschem_hdl::native::native_backends;
use lunarschem_mcp::control_server::ControlRequest;
use lunarschem_sim::{LivePreview, NativeNgspiceBackend, SimBackend, SimRequest, parse_raw_bytes};
use lunarschem_ui_egui::{CosimPlan, LiveResults, LunarSchemUi, SimDelivery, build_cosim_deck};

use super::hdl_host::DesktopHdlHost;
use super::layout_flow_host::LayoutFlowHost;
use super::layout_host::DesktopLayoutHost;
use super::long_runs::LongRuns;
use super::model_fetch_host::DesktopModelFetchHost;
use super::pdk_pack_host::DesktopPdkPackHost;
use super::stops::Stops;

struct SimWorkerEvent {
    run_id: u64,
    tab_id: u64,
    news: News,
}

enum News {
    SoFar(LiveResults),
    /// All that a run had computed when it was stopped or reached its time limit.
    Stopped(LiveResults),
    Done(Result<SimDelivery, String>),
}

/// Asynchronous desktop simulation runner backed by [`SimBackend`].
pub(crate) struct DesktopSimHost {
    backend: Arc<dyn SimBackend + Send + Sync>,
    tx: mpsc::Sender<SimWorkerEvent>,
    rx: mpsc::Receiver<SimWorkerEvent>,
    stops: Stops,
    /// For each run under way, whether its results stay when it is stopped.
    keeps: Mutex<BTreeMap<u64, Arc<AtomicBool>>>,
    /// Runs that clients of the control channel wait for, each with its document's tab.
    pub(crate) outside: LongRuns<(u64, ControlRequest)>,
    wake: Arc<Mutex<Box<dyn Fn() + Send + Sync>>>,
    /// The Digital panel's checks and runs, woken the same way.
    pub(crate) hdl: DesktopHdlHost,
    pub(crate) layout_flow: LayoutFlowHost,
    /// The Layout Checks panel's DRC, LVS and extraction runs.
    pub(crate) layout: DesktopLayoutHost,
    /// Model downloads the user allowed on their cards.
    pub(crate) models: DesktopModelFetchHost,
    /// Opt-in lazy-loaded PDK pack downloads and cache management.
    pub(crate) pdk_packs: DesktopPdkPackHost,
    pub(crate) command_line: CommandLineHost,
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
        let wake: Arc<Mutex<Box<dyn Fn() + Send + Sync>>> = Arc::new(Mutex::new(Box::new(wake)));
        Self {
            backend,
            tx,
            rx,
            stops: Stops::default(),
            keeps: Mutex::default(),
            outside: LongRuns::default(),
            hdl: DesktopHdlHost::new(Arc::clone(&wake)),
            layout_flow: LayoutFlowHost::new(Arc::clone(&wake)),
            layout: DesktopLayoutHost::new(Arc::clone(&wake)),
            models: DesktopModelFetchHost::new(Arc::clone(&wake)),
            pdk_packs: DesktopPdkPackHost::new(Arc::clone(&wake)),
            command_line: CommandLineHost::default(),
            wake,
        }
    }

    /// Install the UI repaint callback once `eframe` creates the `egui::Context`.
    pub(crate) fn set_wake(&self, wake: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut guard) = self.wake.lock() {
            *guard = Box::new(wake);
        }
    }

    /// Spawn a background worker thread executing `req` for `(run_id, tab_id)`.
    #[cfg(test)]
    pub(crate) fn dispatch_run(&self, run_id: u64, tab_id: u64, req: SimRequest) {
        self.dispatch_mixed_run(run_id, tab_id, req, None);
    }

    /// Like [`Self::dispatch_run`], building the deck's Verilog and VHDL blocks first.
    pub(crate) fn dispatch_mixed_run(
        &self,
        run_id: u64,
        tab_id: u64,
        mut req: SimRequest,
        plan: Option<Box<CosimPlan>>,
    ) {
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let wake = Arc::clone(&self.wake);
        let stop = self.stops.start(run_id);
        let keep = self.keep_flag(run_id);
        thread::spawn(move || {
            let built = match plan {
                Some(plan) => build_blocks(&mut req, &plan, &stop),
                None => Ok(String::new()),
            };
            let outcome = built.and_then(|build_log| {
                // Read here, off the interface thread.
                let mut watch = |partial: LivePreview| {
                    let Ok(dataset) = parse_raw_bytes(&partial.raw) else {
                        return;
                    };
                    let so_far = LiveResults {
                        dataset: Arc::new(dataset),
                        points: partial.points,
                        every: partial.every,
                    };
                    let _ = tx.send(SimWorkerEvent {
                        run_id,
                        tab_id,
                        news: if partial.last {
                            News::Stopped(so_far)
                        } else {
                            News::SoFar(so_far)
                        },
                    });
                    if let Ok(cb) = wake.lock() {
                        cb();
                    }
                };
                backend
                    .run_watched(&req, &stop, &keep, &mut watch)
                    .map(|out| SimDelivery {
                        raw_bytes: out.raw_bytes,
                        log: if build_log.is_empty() {
                            out.log
                        } else {
                            format!("{build_log}\n{}", out.log)
                        },
                        simulator_version: out.simulator_version,
                        duration_ms: Some(out.duration_ms),
                        digital_vcd: out.digital_vcd,
                    })
                    .map_err(|e| e.to_string())
            });
            let _ = tx.send(SimWorkerEvent {
                run_id,
                tab_id,
                news: News::Done(outcome),
            });
            if let Ok(cb) = wake.lock() {
                cb();
            }
        });
    }

    fn keep_flag(&self, run_id: u64) -> Arc<AtomicBool> {
        self.keeps.lock().map_or_else(
            |_| Arc::default(),
            |mut keeps| Arc::clone(keeps.entry(run_id).or_default()),
        )
    }

    /// Stop `run_id`: its simulator is killed and its answer dropped. With `keep`, everything it had
    /// computed is delivered first.
    pub(crate) fn cancel(&self, run_id: u64, keep: bool) {
        if keep {
            self.keep_flag(run_id).store(true, Ordering::SeqCst);
        }
        if !self.outside.stop(run_id) {
            self.stops.stop(run_id);
        }
    }

    /// Deliver all completed worker events into `ui`, returning how many were applied.
    pub(crate) fn pump(&mut self, ui: &mut LunarSchemUi) -> usize {
        let mut count = 0usize;
        while let Ok(ev) = self.rx.try_recv() {
            let outcome = match ev.news {
                News::SoFar(results) => {
                    ui.deliver_sim_preview(ev.run_id, ev.tab_id, results);
                    continue;
                }
                News::Stopped(results) => {
                    ui.deliver_stopped_results(ev.run_id, ev.tab_id, results);
                    continue;
                }
                News::Done(outcome) => outcome,
            };
            if let Ok(mut keeps) = self.keeps.lock() {
                keeps.remove(&ev.run_id);
            }
            if self.stops.finish(ev.run_id) {
                continue;
            }
            ui.deliver_sim_result(ev.run_id, ev.tab_id, outcome);
            count = count.saturating_add(1);
        }
        count
            .saturating_add(self.hdl.pump(ui))
            .saturating_add(self.layout_flow.pump(ui))
            .saturating_add(self.layout.pump(ui))
            .saturating_add(self.models.pump(ui))
    }
}

/// Build each block of `plan` with the installed digital simulators, put the libraries
/// into `req`'s deck and allow only those. Returns a line per block for the run log.
fn build_blocks(
    req: &mut SimRequest,
    plan: &CosimPlan,
    stop: &AtomicBool,
) -> Result<String, String> {
    let (deck, run, libraries) = build_cosim_deck(
        &native_backends(),
        &req.deck,
        &plan.jobs,
        &plan.digital_nodes,
        stop,
    )
    .map_err(|e| e.to_string())?;
    req.deck = deck;
    req.cosim = run;
    Ok(libraries
        .iter()
        .map(|lib| format!("{}\n", lib.built_line()))
        .collect())
}

#[cfg(test)]
mod tests;
