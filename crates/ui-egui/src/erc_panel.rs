// SPDX-License-Identifier: GPL-3.0-or-later
//! Floating ERC Diagnostics panel (`Inspect` -> `Run ERC`) and canvas marker overlay.

use egui::{Align2, Color32, CornerRadius, Pos2, RichText, ScrollArea, Stroke, Vec2};
use ferroschem_engine::{ErcIssue, ErcReport, ErcSeverity};
use ferroschem_render::Camera2d;
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::canvas_paint::to_pos2;
use crate::theme::UiTheme;
use crate::types::ShellLayoutSnapshot;

/// UI state for the floating Electrical Rule Check panel.
#[derive(Debug, Clone)]
pub struct ErcPanelState {
    pub open: bool,
    pub hierarchy: bool,
    pub check_grid: bool,
    pub strict_drivers: bool,
    pub show_errors: bool,
    pub show_warnings: bool,
    pub show_info: bool,
    pub show_canvas_markers: bool,
    pub report: Option<ErcReport>,
    pub report_doc_revision: Option<u64>,
    pub last_error: Option<String>,
}

impl Default for ErcPanelState {
    fn default() -> Self {
        Self {
            open: false,
            hierarchy: true,
            check_grid: false,
            strict_drivers: false,
            show_errors: true,
            show_warnings: true,
            show_info: true,
            show_canvas_markers: true,
            report: None,
            report_doc_revision: None,
            last_error: None,
        }
    }
}

impl ErcPanelState {
    /// True when a report exists and the underlying schematic was edited since it ran.
    #[must_use]
    pub fn is_stale(&self, current_doc_rev: u64) -> bool {
        self.report.is_some() && self.report_doc_revision != Some(current_doc_rev)
    }

    /// Total `(errors, warnings)` from the latest report, if any.
    #[must_use]
    pub fn counts(&self) -> Option<(usize, usize)> {
        self.report
            .as_ref()
            .map(|r| (r.error_count, r.warning_count))
    }
}

impl FerroSchemUi {
    /// Execute `erc.run` with the active [`ErcPanelState`] options and open the ERC panel.
    pub fn run_erc(&mut self) {
        self.erc_panel.open = true;
        let params = json!({
            "hierarchy": self.erc_panel.hierarchy,
            "check_grid": self.erc_panel.check_grid,
            "grid_spacing": self.session.grid_spacing,
            "strict_drivers": self.erc_panel.strict_drivers,
        });
        match self.session.execute("erc.run", &params) {
            Ok(val) => {
                if let Ok(report) = serde_json::from_value::<ErcReport>(val) {
                    self.erc_panel.report = Some(report);
                    self.erc_panel.report_doc_revision = Some(self.session.document_revision());
                    self.erc_panel.last_error = None;
                } else {
                    self.erc_panel.last_error = Some("failed to decode ERC report".to_owned());
                }
            }
            Err(err) => {
                self.erc_panel.last_error = Some(err.to_string());
                self.last_command_error = Some(err.to_string());
            }
        }
    }
}

fn severity_color(sev: ErcSeverity) -> Color32 {
    match sev {
        ErcSeverity::Error => Color32::from_rgb(0xf8, 0x71, 0x71),
        ErcSeverity::Warning => Color32::from_rgb(0xfb, 0xbf, 0x24),
        ErcSeverity::Info => Color32::from_rgb(0x60, 0xa5, 0xfa),
    }
}

fn severity_tag(sev: ErcSeverity) -> &'static str {
    match sev {
        ErcSeverity::Error => "ERR",
        ErcSeverity::Warning => "WARN",
        ErcSeverity::Info => "INFO",
    }
}

/// Paint compact severity marker triangles at ERC issue positions on the active sheet.
pub(crate) fn paint_erc_markers(
    painter: &egui::Painter,
    camera: &Camera2d,
    erc: &ErcPanelState,
    active_hier_path: &str,
) {
    if !erc.show_canvas_markers {
        return;
    }
    let Some(report) = &erc.report else {
        return;
    };
    for issue in &report.issues {
        let visible = match issue.severity {
            ErcSeverity::Error => erc.show_errors,
            ErcSeverity::Warning => erc.show_warnings,
            ErcSeverity::Info => erc.show_info,
        };
        if !visible {
            continue;
        }
        let issue_path = if issue.hier_path.is_empty() {
            String::new()
        } else {
            format!("{}.", issue.hier_path.join("."))
        };
        if issue_path != active_hier_path {
            continue;
        }
        let Some(pt) = issue.pos else {
            continue;
        };
        let sp = to_pos2(camera.world_to_screen(pt));
        let col = severity_color(issue.severity);
        let tip = Pos2::new(sp.x, sp.y - 10.0);
        let left = Pos2::new(sp.x - 6.0, sp.y + 1.0);
        let right = Pos2::new(sp.x + 6.0, sp.y + 1.0);
        painter.add(egui::Shape::convex_polygon(
            vec![tip, right, left],
            col.linear_multiply(0.35),
            Stroke::new(1.5_f32, col),
        ));
    }
}

/// Render the floating ERC Diagnostics window.
pub fn show_erc_panel(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: egui::Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.erc_panel.open {
        return;
    }

    let mut open = ui_state.erc_panel.open;
    let mut trigger_run = false;
    let mut jump_issue: Option<ErcIssue> = None;
    let stale = ui_state
        .erc_panel
        .is_stale(ui_state.session.document_revision());

    let win = egui::Window::new("ERC Diagnostics")
        .id(egui::Id::new("erc_panel_window"))
        .open(&mut open)
        .resizable(true)
        .collapsible(true)
        .default_width(390.0)
        .default_height(300.0)
        .anchor(
            Align2::RIGHT_BOTTOM,
            egui::Vec2::new(
                (canvas_rect.right() - 16.0) - ctx.screen_rect().right(),
                (canvas_rect.bottom() - 56.0) - ctx.screen_rect().bottom(),
            ),
        )
        .frame(theme.card_frame());

    let resp = win.show(ctx, |ui| {
        ui.horizontal(|ui| {
            if ui.button("Re-run ERC").clicked() {
                trigger_run = true;
            }
            layout.register("erc.rerun");
            ui.checkbox(&mut ui_state.erc_panel.hierarchy, "Hierarchy");
            ui.checkbox(&mut ui_state.erc_panel.check_grid, "Grid");
            ui.checkbox(&mut ui_state.erc_panel.show_canvas_markers, "Markers");
            if stale {
                ui.label(
                    RichText::new("Stale")
                        .small()
                        .color(Color32::from_rgb(0xfb, 0xbf, 0x24)),
                );
            }
        });

        if let Some(err) = &ui_state.erc_panel.last_error {
            ui.label(RichText::new(err).small().color(theme.danger));
        }

        if let Some(report) = ui_state.erc_panel.report.clone() {
            ui.horizontal(|ui| {
                ui.toggle_value(
                    &mut ui_state.erc_panel.show_errors,
                    RichText::new(format!("Errors ({})", report.error_count))
                        .small()
                        .color(severity_color(ErcSeverity::Error)),
                );
                ui.toggle_value(
                    &mut ui_state.erc_panel.show_warnings,
                    RichText::new(format!("Warnings ({})", report.warning_count))
                        .small()
                        .color(severity_color(ErcSeverity::Warning)),
                );
                ui.toggle_value(
                    &mut ui_state.erc_panel.show_info,
                    RichText::new(format!("Info ({})", report.info_count))
                        .small()
                        .color(severity_color(ErcSeverity::Info)),
                );
                ui.label(
                    RichText::new(format!("{} sheet(s)", report.sheets_checked))
                        .small()
                        .color(theme.text_muted),
                );
            });
            ui.separator();

            if report.issues.is_empty() {
                ui.label(
                    RichText::new("No ERC issues found.")
                        .color(Color32::from_rgb(0x4a, 0xde, 0x80)),
                );
            } else {
                ScrollArea::vertical().max_height(190.0).show(ui, |ui| {
                    for (idx, issue) in report.issues.iter().enumerate() {
                        let visible = match issue.severity {
                            ErcSeverity::Error => ui_state.erc_panel.show_errors,
                            ErcSeverity::Warning => ui_state.erc_panel.show_warnings,
                            ErcSeverity::Info => ui_state.erc_panel.show_info,
                        };
                        if !visible {
                            continue;
                        }
                        let col = severity_color(issue.severity);
                        let row = ui
                            .horizontal(|ui| {
                                egui::Frame::new()
                                    .fill(col.linear_multiply(0.18))
                                    .corner_radius(CornerRadius::same(3))
                                    .inner_margin(Vec2::new(4.0, 1.0))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(severity_tag(issue.severity))
                                                .small()
                                                .strong()
                                                .color(col),
                                        );
                                    });
                                let prefix = if issue.hier_path.is_empty() {
                                    String::new()
                                } else {
                                    format!("[{}] ", issue.hier_path.join("."))
                                };
                                ui.selectable_label(false, format!("{prefix}{}", issue.message))
                            })
                            .inner;
                        if row.clicked() {
                            jump_issue = Some(issue.clone());
                        }
                        layout.register(format!("erc.issue.{idx}"));
                    }
                });
            }
        } else {
            ui.label(
                RichText::new("Click Re-run ERC to check connectivity, drivers, and ports.")
                    .small()
                    .color(theme.text_muted),
            );
        }
    });

    if let Some(inner) = resp {
        layout.register_rect("erc.window", inner.response.rect);
    }

    ui_state.erc_panel.open = open;
    if trigger_run {
        ui_state.run_erc();
    }
    if let Some(issue) = jump_issue {
        let (target_kind, index) = if let Some(ii) = issue.instance_index {
            (Some("instance"), Some(ii))
        } else if let Some(wi) = issue.wire_index {
            (Some("wire"), Some(wi))
        } else {
            (None, None)
        };
        ui_state.navigate_to_sheet_and_target(&issue.hier_path, target_kind, index, issue.pos);
        if let Some(net) = issue.net {
            ui_state.select_net(Some(net));
        }
    }
}
