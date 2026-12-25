// SPDX-License-Identifier: GPL-3.0-or-later
//! Run or Stop and the last run's state in the top bar, so a simulation can
//! be started, watched and stopped with the toolbar hidden or a panel tab
//! in front. Both act through the same `sim.run` and `sim.setup` tools as
//! the toolbar, so they are never out of step with it.

use egui::{RichText, Ui};

use crate::app::types::SimRunStatus;
use crate::app::{FerroSchemUi, ShellLayoutSnapshot};
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::panel::PanelId;
use crate::layout_checks::state::{CheckPage, CheckStatus, Verdict};
use crate::shell::run_target::RunTarget;
use crate::shell::tool_actions::{enabled, run};
use crate::shell::tools::tool;
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;

/// Width left of Run from which the analysis is shown there too.
const ROOM_FOR_TABS: f32 = 260.0;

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
    let target = ui_state.run_target();
    let ctx = ui.ctx().clone();

    // An upright phone has no room to say that a run is done; its plot has opened.
    let done = matches!(ui_state.sim_ui.status, SimRunStatus::Completed { .. });
    let status = match target {
        RunTarget::Simulation if !(upright_phone && done) => {
            status_text(&ui_state.sim_ui.status, theme, compact)
        }
        RunTarget::LayoutCheck if !compact => check_text(ui_state, theme),
        _ => None,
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
            if target == RunTarget::LayoutCheck {
                ui_state.open_panel(PanelId::LayoutChecks);
            } else {
                run(ui_state, &ctx, setup_tool);
            }
        }
        layout.register_rect("top.sim.status", chip.rect);
    }

    let running = ui_state.run_target_running();
    let state = enabled(ui_state, run_tool);
    let (icon, name) = if running {
        (IconId::Stop, "Stop".to_owned())
    } else {
        let what = match target {
            RunTarget::Simulation => "Run simulation".to_owned(),
            RunTarget::Testbench => "Run the testbench".to_owned(),
            RunTarget::LayoutCheck => format!("Run {}", ui_state.layout_checks.page.label()),
            RunTarget::Nothing(_) => "Run".to_owned(),
        };
        (IconId::Play, run_tool.tooltip(&what))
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
    super::top_circuit::show(ui_state, ui, theme, layout, compact);

    // The tabs need the room more: the setup can also be reached from the Simulate menu.
    if !compact && target.simulates() && ui.available_width() > ROOM_FOR_TABS {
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

/// The same for the check of the layout in front.
fn check_text(ui_state: &FerroSchemUi, theme: &UiTheme) -> Option<(String, egui::Color32, String)> {
    let checks = &ui_state.layout_checks;
    let page = checks.page;
    let name = page.label();
    let tip = "Click for the results".to_owned();
    match &checks.status {
        CheckStatus::Running { page, what, .. } => {
            let text = format!("{} of {what}", page.label());
            return Some((text, theme.accent, tip));
        }
        CheckStatus::Failed {
            page: failed,
            failure,
        } if *failed == page => {
            let why = format!("{}\n{tip}", failure.message());
            return Some((format!("{name} failed"), theme.danger, why));
        }
        _ => {}
    }
    let (text, color) = match (page, checks.verdict(page)?) {
        (_, Verdict::Incomplete) => (format!("{name} not complete"), theme.warning),
        (CheckPage::Drc, Verdict::Pass) => ("DRC clean".to_owned(), theme.success),
        (CheckPage::Lvs, Verdict::Pass) => ("LVS match".to_owned(), theme.success),
        (CheckPage::Extraction, _) => ("Extracted".to_owned(), theme.success),
        (CheckPage::Drc, Verdict::Fail) => {
            let count = checks.drc.as_ref().map_or(0, |r| r.violations);
            (format!("DRC: {count} violations"), theme.danger)
        }
        (CheckPage::Lvs, Verdict::Fail) => ("LVS mismatch".to_owned(), theme.danger),
    };
    Some((text, color, tip))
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
