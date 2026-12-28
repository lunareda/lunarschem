// SPDX-License-Identifier: GPL-3.0-or-later
//! What Run does now: it follows what is in front. A schematic is simulated, a Verilog or VHDL source runs
//! its testbench, and a layout is checked. The top bar, the toolbar and F5 all ask here.

use crate::app::LunarSchemUi;
use crate::app::types::{AppView, SimRunStatus};
use crate::components::panel::PanelId;
use crate::components::toast::Severity;

/// What Run acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunTarget {
    /// The open schematic.
    Simulation,
    /// The testbench of the open sources.
    Testbench,
    /// The layout in front, with the check chosen beside Run.
    LayoutCheck,
    /// Nothing in front can be run, and why.
    Nothing(&'static str),
}

impl RunTarget {
    /// Whether `sim.run` is a simulation of the schematic.
    #[must_use]
    pub fn simulates(self) -> bool {
        self == Self::Simulation
    }
}

impl LunarSchemUi {
    /// What Run does for what is in front.
    #[must_use]
    pub fn run_target(&self) -> RunTarget {
        if self.view != AppView::Workspace {
            return RunTarget::Nothing("Open a schematic, a testbench or a layout first");
        }
        if self.digital_tab_active() {
            return RunTarget::Testbench;
        }
        if let Some(tab) = self.active_file_tab() {
            return if tab.layout().is_some() {
                RunTarget::LayoutCheck
            } else {
                RunTarget::Nothing("Waveforms have nothing to run: show their schematic")
            };
        }
        if matches!(
            self.active_panel_tab(),
            Some(PanelId::Layout | PanelId::LayoutChecks)
        ) {
            return RunTarget::LayoutCheck;
        }
        match self.session.document.as_schematic() {
            None => RunTarget::Nothing("A symbol has nothing to run: open a schematic"),
            Some(sheet) if sheet.instances.is_empty() && self.source_path.is_none() => {
                RunTarget::Nothing("The schematic is empty: place parts or open a schematic")
            }
            Some(_) => RunTarget::Simulation,
        }
    }

    /// Whether what Run starts is under way.
    #[must_use]
    pub fn run_target_running(&self) -> bool {
        match self.run_target() {
            RunTarget::Testbench => self.digital.is_running(),
            RunTarget::LayoutCheck => self.layout_checks.is_running(),
            RunTarget::Simulation | RunTarget::Nothing(_) => {
                matches!(self.sim_ui.status, SimRunStatus::Running { .. })
            }
        }
    }

    /// `Err(reason)` while Run can do nothing. A run under way can always be stopped.
    pub(crate) fn run_target_ready(&self) -> Result<(), &'static str> {
        if self.run_target_running() {
            return Ok(());
        }
        match self.run_target() {
            RunTarget::Simulation => Ok(()),
            RunTarget::Testbench if !self.digital.runs_available => {
                Err(crate::digital::actions::RUNS_NEED_HOST)
            }
            RunTarget::Testbench if self.digital.has_sources() || self.hdl_includes_schematic() => {
                Ok(())
            }
            RunTarget::Testbench => Err("Open a testbench first"),
            RunTarget::LayoutCheck if !self.layout_checks.runs_available => {
                Err("Layout checks need the Local Bridge (Preferences > Simulation)")
            }
            RunTarget::LayoutCheck => Ok(()),
            RunTarget::Nothing(reason) => Err(reason),
        }
    }

    /// Run what is in front, or stop it.
    pub fn run_or_stop(&mut self) {
        if self.run_target_ready().is_err() {
            return;
        }
        let running = self.run_target_running();
        match self.run_target() {
            RunTarget::Testbench if running => self.stop_hdl(),
            RunTarget::Testbench => self.run_testbench_in_front(),
            RunTarget::LayoutCheck if running => self.stop_layout_check(),
            RunTarget::LayoutCheck => {
                let page = self.layout_checks.page;
                self.run_layout_check(page);
            }
            RunTarget::Simulation | RunTarget::Nothing(_) if running => self.cancel_running_sim(),
            RunTarget::Simulation => self.trigger_run_sim_interactive(),
            RunTarget::Nothing(_) => {}
        }
    }

    /// F5: run what is in front. A run under way goes on, but a simulation starts anew.
    pub(crate) fn press_run_key(&mut self) {
        if self.run_target().simulates() {
            self.trigger_run_sim_interactive();
        } else if let Err(reason) = self.run_target_ready() {
            // The button says it in its tooltip.
            self.toasts.push(Severity::Info, reason);
        } else if !self.run_target_running() {
            self.run_or_stop();
        }
    }
}
