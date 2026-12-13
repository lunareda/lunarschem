// SPDX-License-Identifier: GPL-3.0-or-later
//! The Start page's one-line tool summary, e.g. "8 of 9 tools ready · OpenVAF missing",
//! which expands to the tool rows in place.

use egui::{CursorIcon, RichText, Sense};

use crate::app::FerroSchemUi;
use crate::app::types::{HomeSection, HostRuntimeKind, ShellLayoutSnapshot, ToolProbeStatus};
use crate::components::button::UiButton;
use crate::home::status::{derive_ai_status, render_tool_row};
use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;

/// The tools the summary counts, with the names the rows show.
fn tools(ui_state: &FerroSchemUi) -> Vec<(&'static str, ToolProbeStatus)> {
    let env = &ui_state.env_status;
    let desktop = env.runtime == HostRuntimeKind::Desktop;
    let mut list = vec![
        (
            if desktop {
                "ngspice"
            } else {
                "Simulation engine"
            },
            env.ngspice.clone(),
        ),
        ("OpenVAF", env.openvaf.clone()),
        ("XSPICE compiler", env.xspice_cc.clone()),
        ("Lua", env.lua_sandbox.clone()),
        ("Tcl", env.tcl_runtime.clone()),
        ("Python", env.python_runtime.clone()),
        (
            if desktop {
                "Control channel"
            } else {
                "Automation bridge"
            },
            env.control_channel.clone(),
        ),
        ("Storage", env.storage_sync.clone()),
    ];
    if ui_state.show_ai_features {
        list.push(("AI assistant", derive_ai_status(ui_state)));
    }
    list
}

const fn is_ready(status: &ToolProbeStatus) -> bool {
    matches!(
        status,
        ToolProbeStatus::Ready { .. } | ToolProbeStatus::Available { .. }
    )
}

/// "8 of 9 tools ready · OpenVAF missing"; problems listed by name, at most three.
fn summary(list: &[(&'static str, ToolProbeStatus)], probing: bool) -> String {
    if probing {
        return "Checking tools...".to_owned();
    }
    let ready = list.iter().filter(|(_, s)| is_ready(s)).count();
    let missing: Vec<&str> = list
        .iter()
        .filter(|(_, s)| {
            matches!(
                s,
                ToolProbeStatus::Unavailable { .. } | ToolProbeStatus::Error { .. }
            )
        })
        .map(|(name, _)| *name)
        .collect();
    let mut text = format!("{ready} of {} tools ready", list.len());
    if !missing.is_empty() {
        let shown: Vec<&str> = missing.iter().take(3).copied().collect();
        text.push_str(" · ");
        text.push_str(&shown.join(", "));
        if missing.len() > shown.len() {
            text.push_str(&format!(" and {} more", missing.len() - shown.len()));
        }
        text.push_str(" missing");
    }
    text
}

/// The status line card: a chevron folds the tool rows in and out; "Environment"
/// opens the page with every card.
pub(crate) fn show_status_line(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    avail_w: f32,
) {
    let list = tools(ui_state);
    let text = summary(&list, ui_state.env_status.probing);
    let error = list
        .iter()
        .any(|(_, s)| matches!(s, ToolProbeStatus::Error { .. }));
    let warn = list
        .iter()
        .any(|(_, s)| matches!(s, ToolProbeStatus::Unavailable { .. }));
    let dot = if error {
        theme.danger
    } else if warn {
        theme.warning
    } else {
        theme.success
    };
    let expanded = ui_state.home_ui.status_expanded;
    let width = (avail_w - 22.0).max(160.0);
    let card = theme.card_frame().show(ui, |ui| {
        ui.set_width(width);
        ui.horizontal(|ui| {
            let (rect, row) =
                ui.allocate_exact_size(egui::vec2((width - 150.0).max(80.0), 22.0), Sense::click());
            let chevron = if expanded {
                IconId::ChevronDown
            } else {
                IconId::ChevronRight
            };
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(rect.left() + 8.0, rect.center().y),
                egui::Vec2::splat(14.0),
            );
            paint_icon(ui.painter(), icon_rect, chevron, theme.text_muted);
            ui.painter()
                .circle_filled(egui::pos2(rect.left() + 24.0, rect.center().y), 4.0, dot);
            // Cut to the row with an ellipsis, so a long list of missing tools
            // never runs under the Environment button on a narrow screen.
            let mut job = egui::text::LayoutJob::simple_singleline(
                text.clone(),
                egui::TextStyle::Body.resolve(ui.style()),
                theme.text_primary,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 34.0).max(0.0));
            let galley = ui.painter().layout_job(job);
            let pos = egui::pos2(rect.left() + 34.0, rect.center().y - galley.size().y * 0.5);
            ui.painter().galley(pos, galley, theme.text_primary);
            let row = row
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(&text);
            if row.clicked() {
                ui_state.home_ui.status_expanded = !expanded;
            }
            layout.register_rect("home.status.line", row.rect);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let open = UiButton::new()
                    .label("Environment")
                    .icon(IconId::Sliders)
                    .show(ui, theme);
                if open.clicked() {
                    ui_state.home_section = HomeSection::Environment;
                }
                layout.register_rect("home.status.environment", open.rect);
            });
        });
        if expanded {
            ui.add_space(6.0);
            for (name, status) in &list {
                render_tool_row(ui, name, status, theme);
                ui.add_space(2.0);
            }
            if let Some(checked) = ui_state.env_status.last_checked_label.as_deref() {
                ui.label(
                    RichText::new(format!("Last checked {checked}"))
                        .small()
                        .color(theme.text_muted),
                );
            }
        }
    });
    layout.register_rect("home.status", card.response.rect);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_counts_ready_tools_and_names_the_missing_ones() {
        let ready = ToolProbeStatus::Ready {
            detail: String::new(),
        };
        let gone = ToolProbeStatus::Unavailable {
            detail: String::new(),
        };
        let list = vec![
            ("ngspice", ready.clone()),
            ("OpenVAF", gone.clone()),
            ("Lua", ready),
        ];
        assert_eq!(
            summary(&list, false),
            "2 of 3 tools ready · OpenVAF missing"
        );
        assert_eq!(summary(&list, true), "Checking tools...");
    }
}
