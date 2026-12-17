// SPDX-License-Identifier: GPL-3.0-or-later
//! Content of the ERC Diagnostics panel (`Inspect` -> `Run ERC`) and canvas marker overlay.

use egui::{Color32, CornerRadius, Pos2, RichText, ScrollArea, Stroke, Ui, Vec2};
use ferroschem_engine::{EntryId, ErcIssue, ErcReport, ErcSeverity, Session};
use ferroschem_render::Camera2d;
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::canvas::paint::to_pos2;
use crate::components::panel::{PanelFrame, PanelId, PanelView, SlotRoom, slots_fit_header};
use crate::style::theme::UiTheme;

/// Content of the Electrical Rule Check panel.
#[derive(Debug, Clone)]
pub struct ErcPanelState {
    pub hierarchy: bool,
    pub check_grid: bool,
    pub strict_drivers: bool,
    pub show_errors: bool,
    pub show_warnings: bool,
    pub show_info: bool,
    pub show_canvas_markers: bool,
    pub report: Option<ErcReport>,
    pub report_doc_revision: Option<u64>,
    pub report_entry_id: Option<(u64, String, EntryId)>,
    pub last_error: Option<String>,
}

impl Default for ErcPanelState {
    fn default() -> Self {
        Self {
            hierarchy: true,
            check_grid: false,
            strict_drivers: false,
            show_errors: true,
            show_warnings: true,
            show_info: true,
            show_canvas_markers: true,
            report: None,
            report_doc_revision: None,
            report_entry_id: None,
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

    /// True when a report exists and the session is not on the exact checked snapshot.
    #[must_use]
    pub fn is_stale_for_session(&self, session: &Session) -> bool {
        if self.report.is_none() {
            return false;
        }
        if self.report_doc_revision == Some(session.document_revision()) {
            return false;
        }
        if let Some((doc_gen, path, entry_id)) = &self.report_entry_id
            && *doc_gen == session.document_generation()
            && *path == session.hier_path()
            && session.history().current_id() == Some(*entry_id)
        {
            return false;
        }
        true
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
        // A pinned panel is already showing the report.
        if self.loan.is_none() || self.canvas_window.is_some() {
            self.open_panel(PanelId::Erc);
        }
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
                    self.erc_panel.report_entry_id =
                        self.session.history().current_id().map(|id| {
                            (
                                self.session.document_generation(),
                                self.session.hier_path(),
                                id,
                            )
                        });
                    self.erc_panel.last_error = None;
                } else {
                    self.erc_panel.last_error = Some("failed to decode ERC report".to_owned());
                }
            }
            Err(err) => {
                self.erc_panel.last_error = Some(err.to_string());
                self.report_error(err.to_string());
            }
        }
    }
}

fn severity_color(sev: ErcSeverity, theme: &UiTheme) -> Color32 {
    match sev {
        ErcSeverity::Error => theme.danger,
        ErcSeverity::Warning => theme.warning,
        ErcSeverity::Info => theme.info,
    }
}

/// Marker colours on the schematic canvas, independent of the chrome theme.
fn canvas_marker_color(sev: ErcSeverity) -> Color32 {
    match sev {
        ErcSeverity::Error => Color32::from_rgb(0xf8, 0x71, 0x71), // ui-components: allow: canvas marker
        ErcSeverity::Warning => Color32::from_rgb(0xfb, 0xbf, 0x24), // ui-components: allow: canvas marker
        ErcSeverity::Info => Color32::from_rgb(0x60, 0xa5, 0xfa), // ui-components: allow: canvas marker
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
        let col = canvas_marker_color(issue.severity);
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

pub(crate) const VIEW: PanelView<FerroSchemUi> = PanelView {
    document: FerroSchemUi::active_document_title,
    caption,
    header_lead,
    header_actions,
    body,
};

fn caption(ui_state: &FerroSchemUi) -> String {
    if ui_state.erc_panel.is_stale_for_session(&ui_state.session) {
        return "Stale".to_owned();
    }
    ui_state.erc_panel.counts().map_or_else(
        || "Not run".to_owned(),
        |(errors, warnings)| format!("{errors} err, {warnings} warn"),
    )
}

/// Room the header needs before it can take this panel's slots.
const SLOT_ROOM: SlotRoom = SlotRoom {
    ems: 24.0,
    points: 70.0,
};

fn header_lead(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    if slots_fit_header(ui, frame.width, SLOT_ROOM) {
        stale_badge(ui_state, ui, frame.theme);
    }
}

fn header_actions(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    if slots_fit_header(ui, frame.width, SLOT_ROOM) {
        rerun_button(ui_state, ui, frame);
    }
}

fn stale_badge(ui_state: &FerroSchemUi, ui: &mut Ui, theme: &UiTheme) {
    if ui_state.erc_panel.is_stale_for_session(&ui_state.session) {
        ui.label(RichText::new("Stale").color(theme.warning));
    }
}

fn rerun_button(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let resp = ui.button("Re-run ERC");
    frame.layout.register_rect("erc.rerun", resp.rect);
    if resp.clicked() {
        ui_state.run_erc();
    }
}

fn body(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    ui.horizontal_wrapped(|ui| {
        if !slots_fit_header(ui, frame.width, SLOT_ROOM) {
            rerun_button(ui_state, ui, frame);
            stale_badge(ui_state, ui, theme);
        }
        ui.checkbox(&mut ui_state.erc_panel.hierarchy, "Hierarchy");
        ui.checkbox(&mut ui_state.erc_panel.check_grid, "Grid");
        ui.checkbox(&mut ui_state.erc_panel.show_canvas_markers, "Markers");
    });

    if let Some(err) = &ui_state.erc_panel.last_error {
        ui.label(RichText::new(err).color(theme.danger));
    }

    let Some(report) = ui_state.erc_panel.report.clone() else {
        ui.label(
            RichText::new("Click Re-run ERC to check connectivity, drivers, and ports.")
                .small()
                .color(theme.text_muted),
        );
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.toggle_value(
            &mut ui_state.erc_panel.show_errors,
            RichText::new(format!("Errors ({})", report.error_count))
                .color(severity_color(ErcSeverity::Error, theme)),
        );
        ui.toggle_value(
            &mut ui_state.erc_panel.show_warnings,
            RichText::new(format!("Warnings ({})", report.warning_count))
                .color(severity_color(ErcSeverity::Warning, theme)),
        );
        ui.toggle_value(
            &mut ui_state.erc_panel.show_info,
            RichText::new(format!("Info ({})", report.info_count))
                .color(severity_color(ErcSeverity::Info, theme)),
        );
        ui.label(
            RichText::new(format!("{} sheet(s)", report.sheets_checked))
                .small()
                .color(theme.text_muted),
        );
    });
    ui.separator();

    if report.issues.is_empty() {
        ui.label(RichText::new("No ERC issues found.").color(theme.success));
        return;
    }
    let mut jump_issue: Option<ErcIssue> = None;
    ScrollArea::vertical()
        .id_salt("erc_issues_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (idx, issue) in report.issues.iter().enumerate() {
                let visible = match issue.severity {
                    ErcSeverity::Error => ui_state.erc_panel.show_errors,
                    ErcSeverity::Warning => ui_state.erc_panel.show_warnings,
                    ErcSeverity::Info => ui_state.erc_panel.show_info,
                };
                if !visible {
                    continue;
                }
                let col = severity_color(issue.severity, theme);
                let row = ui
                    .horizontal_wrapped(|ui| {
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
                frame
                    .layout
                    .register_rect(format!("erc.issue.{idx}"), row.rect);
            }
        });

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
