// SPDX-License-Identifier: GPL-3.0-or-later
//! "Simulate Before and After": run the open testbench as drawn and with the extracted wires, and
//! overlay the two runs in the waveform viewer as `schematic` and `layout`.
//!
//! The extraction already ran (Extraction page); `verify.pex.decks` gives the two decks and the
//! simulator runs them one after the other, the way corners run, so the app keeps drawing.

use std::collections::VecDeque;
use std::path::Path;

use serde_json::{Value, json};

use crate::SimRunStatus;
use crate::app::FerroSchemUi;
use crate::sim::corners::PendingCornerRun;

impl FerroSchemUi {
    /// Start the two runs of the last extraction's testbench. Errors go to the error bar.
    pub fn simulate_extraction(&mut self) {
        self.sync_document_generation();
        if self.session.document.as_schematic().is_none() {
            self.report_error(
                "Open the testbench schematic that uses the extracted cell first.".to_owned(),
            );
            return;
        }
        if matches!(self.sim_ui.status, SimRunStatus::Running { .. }) {
            self.report_error("A simulation is already running.".to_owned());
            return;
        }
        if let Err(err) = self.apply_sim_config_drafts() {
            self.report_error(err);
            return;
        }
        // The extraction may have run beside another schematic.
        if let Some(report) = &self.layout_checks.pex_report {
            self.session.use_extraction(report.clone());
        }
        let decks = match self.session.execute("verify.pex.decks", &json!({})) {
            Ok(decks) => decks,
            Err(err) => {
                self.report_error(format!("Cannot simulate the extraction: {err}"));
                return;
            }
        };
        let working_dir = self
            .source_path
            .as_deref()
            .and_then(|p| Path::new(p).parent())
            .map(|d| d.to_string_lossy().into_owned())
            .filter(|d| !d.is_empty());
        let mut queue: VecDeque<PendingCornerRun> = runs(&decks)
            .map(|run| PendingCornerRun {
                working_dir: working_dir.clone(),
                ..run
            })
            .collect();
        let total = queue.len();
        let Some(first) = queue.pop_front() else {
            self.report_error("Cannot simulate the extraction: no runs were prepared.".to_owned());
            return;
        };
        self.sim_ui.corner_queue = queue;
        self.clear_error();
        if let Some(mut tab) = self.sim_tab(self.active_tab_id) {
            tab.dispatch_corner(first, false, 1, total);
        }
        if self.auto_fit_on_sim {
            self.pending_fit = true;
            self.refit_on_viewport_change = true;
        }
    }
}

/// The runs of a `verify.pex.decks` result, labelled `schematic` and `layout`.
fn runs(decks: &Value) -> impl Iterator<Item = PendingCornerRun> + '_ {
    let text = |run: &Value, key: &str| run.get(key).and_then(Value::as_str).map(str::to_owned);
    decks
        .get("runs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(move |run| {
            Some(PendingCornerRun {
                corner: text(run, "run")?,
                deck: text(run, "deck")?,
                timeout_ms: run
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(ferroschem_sim::DEFAULT_TIMEOUT_MS),
                working_dir: None,
                spiceinit: text(run, "spiceinit"),
                spiceinit_wasm: text(run, "spiceinit_wasm"),
                cosim: None,
            })
        })
}
