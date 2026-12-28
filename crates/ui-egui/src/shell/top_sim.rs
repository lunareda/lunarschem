// SPDX-License-Identifier: GPL-3.0-or-later
//! Run or Stop and the last run's state in the top bar, so a simulation can
//! be started, watched and stopped with the toolbar hidden or a panel tab
//! in front. Both act through the same `sim.run` and `sim.setup` tools as
//! the toolbar, so they are never out of step with it.

use egui::{CornerRadius, Frame, RichText, Stroke, Ui};

use crate::app::types::SimRunStatus;
use crate::app::{LunarSchemUi, ShellLayoutSnapshot};
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::panel::PanelId;
use crate::layout_checks::state::{CheckPage, CheckStatus, Verdict};
use crate::shell::run_menu;
use crate::shell::run_target::RunTarget;
use crate::shell::tool_actions::{enabled, run};
use crate::shell::tools::tool;
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;

/// Draw in a right-to-left row: Run first, so that it stays in its place when the state comes and goes.
pub(crate) fn show_top_sim(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    compact: bool,
) {
    show_button(ui_state, ui, theme, layout, compact);
    show_state(ui_state, ui, theme, layout, compact);
}

/// How the run goes, or what went wrong with the last one.
fn show_state(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    compact: bool,
) {
    // A run that went well shows its result, and stands in the menu at Run.
    let status = last_run(ui_state, theme, compact).filter(|(_, color, _)| *color != theme.success);
    if let Some((text, color, tip)) = status {
        let chip = ui
            .add(
                egui::Label::new(RichText::new(text).small().color(color))
                    .sense(egui::Sense::click()),
            )
            .on_hover_text(tip)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if chip.clicked() {
            if ui_state.run_target() == RunTarget::LayoutCheck {
                ui_state.open_panel(PanelId::LayoutChecks);
            } else {
                ui_state.open_panel(PanelId::SimSetup);
            }
        }
        layout.register_rect("top.sim.status", chip.rect);
    }
}

/// Run or Stop.
fn show_button(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    compact: bool,
) {
    let Some(run_tool) = tool("sim.run") else {
        return;
    };
    let target = ui_state.run_target();
    let ctx = ui.ctx().clone();

    let running = ui_state.run_target_running();
    let state = enabled(ui_state, run_tool);
    let (icon, name) = if running {
        (IconId::Stop, "Stop".to_owned())
    } else {
        let what = match target {
            RunTarget::Simulation => {
                let (analysis, _, _) = analysis_text(ui_state, theme);
                format!("Run simulation: {analysis}")
            }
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
    if running {
        ui_state.run_sheet_open = false;
        if !compact {
            button = button.label("Stop");
        }
        let response = button
            .variant(ButtonVariant::Danger)
            .selected(true)
            .show(ui, theme);
        layout.register_rect("top.sim", response.rect);
        if response.clicked() {
            run(ui_state, &ctx, run_tool);
        }
        return;
    }
    let label = run_menu::choice_label(ui_state, target);
    if !compact {
        button = button.label(label);
    }
    let response = if run_menu::has_menu(target) {
        // Run and the arrow of its menu are one button to the eye.
        Frame::new()
            .fill(theme.surface_card)
            .stroke(Stroke::new(1.0_f32, theme.border_subtle))
            .corner_radius(CornerRadius::same(5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    // The bar goes from right to left.
                    run_menu::show(ui_state, ui, theme, layout, compact);
                    button.paint(ui, theme.accent)
                })
                .inner
            })
            .inner
    } else {
        ui_state.run_sheet_open = false;
        button.paint(ui, theme.accent)
    };
    if response.clicked() {
        run(ui_state, &ctx, run_tool);
    }
    layout.register_rect("top.sim", response.rect);
}

/// Text, colour and tooltip of the last run of what is in front, or of the one under way.
pub(super) fn last_run(
    ui_state: &LunarSchemUi,
    theme: &UiTheme,
    compact: bool,
) -> Option<(String, egui::Color32, String)> {
    match ui_state.run_target() {
        RunTarget::Simulation => status_text(&ui_state.sim_ui.status, theme, compact),
        RunTarget::LayoutCheck => check_text(ui_state, theme, compact),
        RunTarget::Testbench | RunTarget::Nothing(_) => None,
    }
}

/// The analysis that Run does, its colour, and where it comes from.
pub(super) fn analysis_text(
    ui_state: &LunarSchemUi,
    theme: &UiTheme,
) -> (String, egui::Color32, &'static str) {
    let mode = ui_state.sim_ui.mode;
    if mode != lunarschem_sim::AnalysisMode::Auto {
        let label = crate::sim::panel::analysis_mode_label(mode);
        return (
            format!("Override: {label}"),
            theme.warning,
            "Set in Simulation Setup, in place of what the schematic says",
        );
    }
    let resolver = ui_state.session.resolver();
    let document = &ui_state.session.document;
    match crate::sim::analysis::detect_schematic_analysis(document, &resolver) {
        Some(directive) => {
            let mut text: String = directive.primary_line.chars().take(32).collect();
            if directive.primary_line.chars().count() > 32 {
                text.push_str("...");
            }
            (text, theme.text_primary, "From the schematic")
        }
        None => (
            ".op (Auto)".to_owned(),
            theme.text_muted,
            "The schematic names no analysis",
        ),
    }
}

/// The state of the check of the layout in front.
fn check_text(
    ui_state: &LunarSchemUi,
    theme: &UiTheme,
    compact: bool,
) -> Option<(String, egui::Color32, String)> {
    let checks = &ui_state.layout_checks;
    let page = checks.page;
    let name = page.label();
    let tip = "Click for the results".to_owned();
    match &checks.status {
        CheckStatus::Running { page, what, .. } => {
            let text = if compact {
                "Running".to_owned()
            } else {
                format!("{} of {what}", page.label())
            };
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
                // A step with a verb of its own, such as "Extracting ldo", says enough.
                let verb = if short.starts_with("Extracting") {
                    ""
                } else {
                    "Running "
                };
                format!("{verb}{short}{more}")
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
        SimRunStatus::Stopped { summary } => Some((
            "Stopped".to_owned(),
            theme.warning,
            format!("{summary}\n{open}"),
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
