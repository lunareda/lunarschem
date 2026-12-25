// SPDX-License-Identifier: GPL-3.0-or-later
//! "Simulate Before and After": run the open testbench as drawn and with the extracted wires, and
//! overlay the two runs in the waveform viewer as `schematic` and `layout`.
//!
//! The same as Run with Both (`sim/circuit.rs`), for the layout of the panel.

use serde_json::json;

use crate::SimRunStatus;
use crate::app::FerroSchemUi;
use crate::layout_checks::state::CheckPage;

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
        let Some(pex) = &self.layout_checks.pex else {
            self.report_error("Extract the layout's wires first.".to_owned());
            return;
        };
        // The extraction just made is used again, unless it ran beside another schematic.
        let params = json!({
            "circuit": "both",
            "cells": [pex.cell],
            "layouts": { pex.cell.clone(): pex.layout },
            "resistance": pex.resistance,
        });
        let checks = self.layout_checks.params(CheckPage::Extraction);
        let mut params = params.as_object().cloned().unwrap_or_default();
        for key in ["pdk", "pdk_root", "timeout_s"] {
            if let Some(value) = checks.get(key) {
                params.insert(key.to_owned(), value.clone());
            }
        }
        self.start_with_layouts(params);
    }
}
