// SPDX-License-Identifier: GPL-3.0-or-later
//! The Layout part of the Digital panel: from the sources to a finished layout.

use egui::{RichText, TextEdit, Ui};
use lunarschem_hdl::{LayoutReport, LayoutStep};

use crate::app::LunarSchemUi;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::panel::PanelFrame;
use crate::components::section::Section;
use crate::components::select::Select;
use crate::components::text_access::AcceptSetValue;
use crate::digital::layout_flow::LayoutFlowStatus;
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;

pub(super) fn show(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    // Without a module there is nothing to make, and a browser cannot start the tools.
    let design = ui_state.digital.modules.iter().any(|m| !m.testbench);
    if !design || ui_state.web_sim.is_some() {
        return;
    }
    ui_state.recall_layout_report();
    let mut open = ui_state.digital.layout.open;
    let theme = *frame.theme;
    let shown = Section::new("Layout", &mut open).show(
        ui,
        &theme,
        |_| {},
        |ui| {
            if ui_state.digital.layout.tools.is_none() {
                ui_state.find_layout_flow_tools();
            }
            settings(ui_state, ui, frame);
            run_row(ui_state, ui, frame);
            results(ui_state, ui, frame);
        },
    );
    frame
        .layout
        .register_rect("digital.layout", shown.header.rect);
    ui_state.digital.layout.open = open;
}

fn settings(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    let modules = ui_state.digital.modules.iter().filter(|m| !m.testbench);
    let mut tops: Vec<(Option<String>, String)> = vec![(None, "Top module (found)".to_owned())];
    tops.extend(modules.map(|m| (Some(m.name.clone()), m.name.clone())));
    let project = ui_state.session.project_config();
    let own_pdk = project.pdk.name.clone();
    let own = project.digital.layout.clone();
    let found = ui_state.digital.layout.tools.clone().unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        let label = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).color(theme.text_muted));
        };
        label(ui, "Module");
        let flow = &mut ui_state.digital.layout;
        let top = Select::new("digital.layout.top", &mut flow.top)
            .options(tops)
            .show(ui);
        frame
            .layout
            .register_rect("digital.layout.top", top.response.rect);

        label(ui, "PDK");
        let pdk = &mut ui_state.layout_checks.pdk;
        let mut names = found.pdks;
        if !pdk.is_empty() && !names.contains(pdk) {
            names.push(pdk.clone());
        }
        let usual = own_pdk.map_or_else(|| "Choose".to_owned(), |name| format!("{name} (project)"));
        let mut options = vec![(String::new(), usual)];
        options.extend(names.into_iter().map(|name| (name.clone(), name)));
        let picked = Select::new("digital.layout.pdk", pdk)
            .options(options)
            .show(ui);
        frame
            .layout
            .register_rect("digital.layout.pdk", picked.response.rect);

        let flow = &mut ui_state.digital.layout;
        for (id, name, value, hint, width) in [
            (
                "digital.layout.clock",
                "Clock",
                &mut flow.clock_port,
                own.clock_port.as_deref().unwrap_or("found"),
                90.0,
            ),
            (
                "digital.layout.period",
                "Period (ns)",
                &mut flow.clock_period,
                own.clock_period_ns.as_deref().unwrap_or("20"),
                60.0,
            ),
            (
                "digital.layout.utilization",
                "Utilization (%)",
                &mut flow.utilization,
                own.utilization.as_deref().unwrap_or("45"),
                50.0,
            ),
        ] {
            label(ui, name);
            let field = TextEdit::singleline(value).hint_text(hint);
            let field = ui
                .add(field.desired_width(width))
                .accept_set_value(ui, value);
            frame.layout.register_rect(id, field.rect);
        }
    });
}

fn run_row(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    let (mut make, mut stop) = (false, false);
    let flow = &ui_state.digital.layout;
    let tools = flow.tools.clone().unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        if flow.is_running() {
            let button = UiButton::new()
                .icon(IconId::Stop)
                .label("Stop")
                .variant(ButtonVariant::Danger)
                .show(ui, theme);
            stop = button.clicked();
            frame
                .layout
                .register_rect("digital.layout.stop", button.rect);
        } else {
            let button = UiButton::new()
                .icon(IconId::LayoutGrid)
                .label("Make Layout")
                .variant(ButtonVariant::Primary)
                .tooltip("Synthesize, place, route and check the module with LibreLane")
                .enabled(tools.missing.is_none())
                .show(ui, theme);
            make = button.clicked();
            frame
                .layout
                .register_rect("digital.layout.make", button.rect);
        }
        let (text, color) = match &flow.status {
            LayoutFlowStatus::Running { step: None, .. } if tools.container => (
                "Starting LibreLane's container. The first run downloads it, about 2 GB".to_owned(),
                theme.accent,
            ),
            LayoutFlowStatus::Running { step: None, .. } => {
                ("Starting LibreLane".to_owned(), theme.accent)
            }
            LayoutFlowStatus::Running {
                step: Some(step), ..
            } => (
                format!(
                    "{} (step {} of about {})",
                    step.stage,
                    step.number,
                    LayoutStep::USUAL_STEPS
                ),
                theme.accent,
            ),
            LayoutFlowStatus::Failed(message) => (message.clone(), theme.danger),
            LayoutFlowStatus::Stopped => ("Stopped".to_owned(), theme.text_muted),
            LayoutFlowStatus::Idle | LayoutFlowStatus::Done => match tools.missing {
                Some(missing) => (missing, theme.text_muted),
                None => (String::new(), theme.text_muted),
            },
        };
        let help = ui_state.docs.link_for(&text);
        if !text.is_empty() {
            let status = ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            frame
                .layout
                .register_rect("digital.layout.status", status.rect);
        }
        if let Some(link) = help {
            let link = link.show(ui, theme);
            frame.layout.register_rect("digital.layout.docs", link.rect);
        }
    });
    if ui_state.digital.layout.is_running() {
        // The steps come from a folder, which nobody is woken for.
        let second = std::time::Duration::from_secs(1);
        ui.ctx().request_repaint_after(second);
    }
    if make {
        ui_state.make_layout();
    } else if stop {
        ui_state.stop_layout_flow();
    }
}

/// The numbers of the last layout, in one line each.
fn facts(report: &LayoutReport, theme: &UiTheme) -> Vec<(String, egui::Color32)> {
    let mut lines = Vec::new();
    let (verdict, color) = if report.ok {
        ("Clean, and fast enough for its clock", theme.success)
    } else if let Some(stop) = &report.stop {
        (stop.as_str(), theme.danger)
    } else if !report.files.contains_key("gds") {
        ("No layout was made", theme.danger)
    } else if !report.timing_met() {
        ("The layout is too slow for its clock", theme.danger)
    } else {
        ("The layout has problems", theme.danger)
    };
    lines.push((
        format!("{} on {}: {verdict}", report.top, report.pdk),
        color,
    ));

    let mut size = Vec::new();
    if let Some(cells) = report.cells {
        size.push(format!("{cells} cells"));
    }
    if let Some([width, height]) = report.size_um {
        size.push(format!("{width:.0} x {height:.0} um"));
    }
    if let Some(power) = report.power_w {
        size.push(format!("{:.3} mW", power * 1e3));
    }
    if !size.is_empty() {
        lines.push((size.join(", "), theme.text_primary));
    }
    let mut timing = Vec::new();
    if let Some(slack) = report.setup_slack_ns {
        timing.push(format!("setup slack {slack:.2} ns"));
    }
    if let Some(slack) = report.hold_slack_ns {
        timing.push(format!("hold slack {slack:.2} ns"));
    }
    if let Some(fastest) = report.max_clock_mhz {
        timing.push(format!("up to {fastest:.0} MHz"));
    }
    if !timing.is_empty() {
        let color = if report.timing_met() {
            theme.text_primary
        } else {
            theme.danger
        };
        let line = timing.join(", ");
        let first = line.get(..1).unwrap_or_default().to_uppercase();
        lines.push((first + line.get(1..).unwrap_or_default(), color));
    }
    if report.files.contains_key("gds") {
        let checks: Vec<String> = report
            .checks
            .iter()
            .map(|check| match check.count {
                Some(0) => format!("{} clean", check.name),
                Some(count) => format!("{}: {count}", check.name),
                None => format!("{} not run", check.name),
            })
            .collect();
        let clean = report.checks.iter().all(|check| check.count == Some(0));
        let color = if clean {
            theme.text_primary
        } else {
            theme.danger
        };
        lines.push((checks.join(", "), color));
    }
    lines
}

fn results(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    let flow = &ui_state.digital.layout;
    let Some(report) = flow.report.as_ref().filter(|_| !flow.is_running()) else {
        return;
    };
    for (index, (line, color)) in facts(report, theme).into_iter().enumerate() {
        let row = ui.add(egui::Label::new(RichText::new(line).color(color)).wrap());
        if index == 0 {
            frame
                .layout
                .register_rect("digital.layout.verdict", row.rect);
        }
    }
    for problem in report.problems.iter().take(6) {
        ui.add(egui::Label::new(RichText::new(problem).small().color(theme.danger)).wrap());
    }
    if report.files.contains_key("gds") {
        let open = UiButton::new()
            .icon(IconId::LayoutGrid)
            .label("Open Layout")
            .show(ui, theme);
        frame.layout.register_rect("digital.layout.open", open.rect);
        if open.clicked() {
            ui_state.open_made_layout();
        }
    }
}
