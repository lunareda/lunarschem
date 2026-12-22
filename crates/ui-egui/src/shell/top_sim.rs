// SPDX-License-Identifier: GPL-3.0-or-later
//! Run or Stop and the last run's state in the top bar, so a simulation can
//! be started, watched and stopped with the toolbar hidden or a panel tab
//! in front. Both act through the same `sim.run` and `sim.setup` tools as
//! the toolbar, so they are never out of step with it.

use egui::{RichText, Ui};

use crate::app::types::SimRunStatus;
use crate::app::{FerroSchemUi, ShellLayoutSnapshot};
use crate::components::button::{ButtonVariant, UiButton};
use crate::shell::tool_actions::{enabled, run};
use crate::shell::tools::tool;
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;

/// Draw in a right-to-left row: the status first, so it sits right of the button.
pub(crate) fn show_top_sim(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    compact: bool,
    upright_phone: bool,
) {
    let (Some(run_tool), Some(setup_tool)) = (tool("sim.run"), tool("sim.setup")) else {
        return;
    };
    let digital = ui_state.digital_tab_active();
    if !digital && !run_tool.applies(ui_state.session.document.as_schematic().is_some()) {
        return;
    }
    let ctx = ui.ctx().clone();

    // An upright phone has no room to say that a run is done; its plot has opened.
    let done = matches!(ui_state.sim_ui.status, SimRunStatus::Completed { .. });
    let status = if digital || (upright_phone && done) {
        None
    } else {
        status_text(&ui_state.sim_ui.status, theme, compact)
    };
    if let Some((text, color, tip)) = status {
        let chip = ui
            .add(
                egui::Label::new(RichText::new(text).small().color(color))
                    .sense(egui::Sense::click()),
            )
            .on_hover_text(tip)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if chip.clicked() {
            run(ui_state, &ctx, setup_tool);
        }
        layout.register_rect("top.sim.status", chip.rect);
    }

    let running = if digital {
        ui_state.digital.is_running()
    } else {
        matches!(ui_state.sim_ui.status, SimRunStatus::Running { .. })
    };
    let state = enabled(ui_state, run_tool);
    let (icon, name) = if running {
        (IconId::Stop, "Stop".to_owned())
    } else if digital {
        (IconId::Play, run_tool.tooltip("Run the testbench"))
    } else {
        (IconId::Play, run_tool.tooltip("Run simulation"))
    };
    let tip = match state {
        Ok(()) => name,
        Err(reason) => format!("{name}: {reason}"),
    };
    let mut button = UiButton::new()
        .icon(icon)
        .enabled(state.is_ok())
        .tooltip(&tip);
    if !compact {
        button = button.label(if running { "Stop" } else { "Run" });
    }
    let response = if running {
        button
            .variant(ButtonVariant::Danger)
            .selected(true)
            .show(ui, theme)
    } else {
        button.paint(ui, theme.accent)
    };
    if response.clicked() {
        run(ui_state, &ctx, run_tool);
    }
    layout.register_rect("top.sim", response.rect);

    if !compact && !digital {
        let resolver = ui_state.session.resolver();
        let mode = ui_state.sim_ui.mode;
        let detected =
            crate::sim::analysis::detect_schematic_analysis(&ui_state.session.document, &resolver);
        let (pill_text, pill_color, pill_tip) = if mode != ferroschem_sim::AnalysisMode::Auto {
            let label = format!("Override: {}", crate::sim::panel::analysis_mode_label(mode));
            (
                label,
                theme.warning,
                "Temporary Quick-Sim override active (ignoring schematic directive). Click to edit Simulation Command [S]".to_owned(),
            )
        } else if let Some(dir) = detected {
            let short: String = dir.primary_line.chars().take(24).collect();
            let shown = if dir.primary_line.chars().count() > 24 {
                format!("{short}...")
            } else {
                short
            };
            (
                shown,
                theme.text_muted,
                format!(
                    "Active schematic analysis: {}\nClick to edit [S]",
                    dir.primary_line
                ),
            )
        } else {
            (
                ".op (Auto)".to_owned(),
                theme.text_muted,
                "No SPICE directive on schematic (defaults to .op). Click to add Simulation Command [S]".to_owned(),
            )
        };
        let pill = ui
            .add(
                egui::Button::new(RichText::new(pill_text).small().color(pill_color))
                    .frame(true)
                    .min_size(egui::vec2(0.0, 22.0)),
            )
            .on_hover_text(pill_tip)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if pill.clicked() {
            ui_state.open_directive_dialog(None);
        }
        layout.register_rect("top.sim.analysis", pill.rect);
    }
}

/// Short text, colour and tooltip for the last run, or nothing before any run.
pub(super) fn status_text(
    status: &SimRunStatus,
    theme: &UiTheme,
    compact: bool,
) -> Option<(String, egui::Color32, String)> {
    let open = "Click for setup and log";
    match status {
        SimRunStatus::Idle => None,
        SimRunStatus::Running { summary, .. } => {
            let text = if compact || summary.is_empty() {
                "Running".to_owned()
            } else {
                // The analysis, or "Corner 2/5 (tt)" during a corner run.
                let short: String = summary.chars().take(28).collect();
                let more = if summary.chars().count() > 28 {
                    "..."
                } else {
                    ""
                };
                format!("Running {short}{more}")
            };
            Some((text, theme.accent, format!("{summary}\n{open}")))
        }
        SimRunStatus::Completed {
            summary,
            duration_ms,
        } => {
            let text = match (duration_ms, compact) {
                (Some(ms), false) => format!("Done in {}", format_duration(*ms)),
                _ => "Done".to_owned(),
            };
            Some((text, theme.success, format!("{summary}\n{open}")))
        }
        SimRunStatus::Failed { message } => Some((
            "Failed".to_owned(),
            theme.danger,
            format!("{message}\n{open}"),
        )),
    }
}

fn format_duration(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms as f64 / 1000.0)
    }
}
