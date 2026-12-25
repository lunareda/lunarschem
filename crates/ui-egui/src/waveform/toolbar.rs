// SPDX-License-Identifier: GPL-3.0-or-later
//! The waveform viewer's icon toolbar: view, cursors, analysis tools and output, in groups.

use egui::Color32;
use ferrosignal::{ScaleMode, WaveformDataset};

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::button::UiButton;
use crate::components::menu::menu_button;
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;
use crate::waveform::analysis::CursorSnap;
use crate::waveform::analysis::export_csv::{copy_visible_traces_csv, has_visible_traces_csv};
use crate::waveform::dialog::AxisEditDialog;
use crate::waveform::interact::keys::{CURSORS_KEY, FIT_KEY, NUDGE_KEYS, REDO_KEY, UNDO_KEY};
use crate::waveform::state::{WaveformSideTab, WaveformThemeChoice};
use crate::waveform::viewer::{export_active_plot_png, export_active_plot_svg};

fn tool(
    ui: &mut egui::Ui,
    icon: IconId,
    tooltip: &str,
    selected: bool,
    enabled: bool,
    color: Color32,
) -> egui::Response {
    UiButton::new()
        .icon(icon)
        .tooltip(tooltip)
        .selected(selected)
        .enabled(enabled)
        .paint(ui, color)
}

pub(crate) fn show_waveform_toolbar(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    dataset: Option<&WaveformDataset>,
) {
    let color = theme.text_primary;
    let active_plot = dataset.and_then(|ds| ds.plots.get(ui_state.waveform_ui.active_plot_idx));
    ui.horizontal_wrapped(|ui| {
        // The side panel toggle comes first so it is easy to find.
        let panel = tool(
            ui,
            IconId::SplitLeft,
            "Side panel: signals, cursors, measurements, spectrum and notes",
            ui_state.waveform_ui.show_sidebar,
            true,
            color,
        );
        if panel.clicked() {
            ui_state.waveform_ui.show_sidebar = !ui_state.waveform_ui.show_sidebar;
            ui_state.waveform_ui.sidebar_user_overridden = true;
        }
        layout.register_rect("waveform.sidebar", panel.rect);
        ui.separator();

        // View
        let fit = tool(
            ui,
            IconId::Maximize,
            &format!("Fit all ({FIT_KEY})"),
            false,
            true,
            color,
        );
        if fit.clicked() {
            ui_state.waveform_ui.reset_all_zoom();
        }
        layout.register_rect("waveform.fit", fit.rect);

        let can_undo = ui_state.waveform_ui.can_undo();
        let undo = tool(
            ui,
            IconId::Undo,
            &format!("Undo ({UNDO_KEY})"),
            false,
            can_undo,
            color,
        );
        if undo.clicked() {
            ui_state.waveform_ui.undo();
        }
        layout.register_rect("waveform.undo_zoom", undo.rect);
        layout.register_rect("waveform.undo", undo.rect);

        let can_redo = ui_state.waveform_ui.can_redo();
        let redo = tool(
            ui,
            IconId::Redo,
            &format!("Redo ({REDO_KEY})"),
            false,
            can_redo,
            color,
        );
        if redo.clicked() {
            ui_state.waveform_ui.redo();
        }
        layout.register_rect("waveform.redo", redo.rect);

        let cur_log = match ui_state.waveform_ui.x_scale_override {
            Some(ScaleMode::Log10) => true,
            Some(ScaleMode::Linear) => false,
            None => active_plot.is_some_and(|p| p.default_x_scale == ScaleMode::Log10),
        };
        let log_x = ui
            .selectable_label(cur_log, "Log X")
            .on_hover_text("Logarithmic X axis");
        if log_x.clicked() {
            ui_state.waveform_ui.push_undo_snapshot();
            ui_state.waveform_ui.x_scale_override = Some(if cur_log {
                ScaleMode::Linear
            } else {
                ScaleMode::Log10
            });
            ui_state.waveform_ui.x_range = None;
        }
        layout.register_rect("waveform.log_x", log_x.rect);

        let wf = &mut ui_state.waveform_ui;
        let view_resp = menu_button(ui, "View", |ui| {
            ui.checkbox(&mut wf.show_grid, "Major grid");
            ui.checkbox(&mut wf.show_minor_grid, "Minor grid");
            ui.checkbox(&mut wf.show_legend, "Legend");
            ui.checkbox(&mut wf.analysis.show_overview, "Overview strip");
            ui.separator();
            if ui.button("Keyboard shortcuts (?)").clicked() {
                wf.extras.show_shortcuts_help = !wf.extras.show_shortcuts_help;
                ui.close_menu();
            }
        });
        layout.register_rect("waveform.grid", view_resp.response.rect);
        ui.separator();

        // Cursors
        let cursors = tool(
            ui,
            IconId::Cursors,
            &format!("Cursors ({CURSORS_KEY}). Move the active one with {NUDGE_KEYS}"),
            ui_state.waveform_ui.cursors_enabled,
            true,
            color,
        );
        if cursors.clicked() {
            let wf = &mut ui_state.waveform_ui;
            wf.push_undo_snapshot();
            wf.cursors_enabled = !wf.cursors_enabled;
            if wf.cursors_enabled
                && let Some(plot) = active_plot
            {
                wf.reset_cursors_to_plot(plot);
            }
        }
        layout.register_rect("waveform.cursors", cursors.rect);
        let zoom_cur = UiButton::new()
            .icon(IconId::Maximize)
            .label("A-B")
            .tooltip("Zoom between cursors A and B (Z)")
            .enabled(ui_state.waveform_ui.cursors_enabled)
            .paint(ui, color);
        if zoom_cur.clicked() {
            ui_state.waveform_ui.zoom_to_cursors();
        }
        layout.register_rect("waveform.zoom_cursors", zoom_cur.rect);
        let snap = ui_state.waveform_ui.analysis.snap;
        menu_button(ui, "Snap", |ui| {
            for mode in CursorSnap::all() {
                if ui.selectable_label(snap == mode, mode.label()).clicked() {
                    ui_state.waveform_ui.analysis.snap = mode;
                    ui.close_menu();
                }
            }
        });
        layout.register("waveform.snap");
        ui.separator();

        // Traces and panes
        if dataset.is_some() {
            let add_expr = UiButton::new()
                .icon(IconId::Plus)
                .label("Expr")
                .tooltip("Add a trace from an expression")
                .paint(ui, color);
            if add_expr.clicked() {
                let target = ui_state.waveform_ui.target_pane_index();
                ui_state.waveform_ui.axis_dialog = Some(AxisEditDialog::for_add_expr(target));
            }
            layout.register_rect("waveform.add_expr", add_expr.rect);
        }
        let add_pane = UiButton::new()
            .icon(IconId::LayoutGrid)
            .label("Pane")
            .tooltip("Add an empty plot pane")
            .enabled(dataset.is_some())
            .paint(ui, color);
        if add_pane.clicked() {
            ui_state.waveform_ui.add_empty_pane();
        }
        layout.register_rect("waveform.add_pane", add_pane.rect);
        ui.separator();

        // Analysis tools open their tab in the side panel.
        for (icon, tab, tip, id) in [
            (
                IconId::Ruler,
                WaveformSideTab::Measure,
                "Measurements",
                "waveform.tool.measure",
            ),
            (
                IconId::Spectrum,
                WaveformSideTab::Spectrum,
                "Spectrum and distortion",
                "waveform.tool.spectrum",
            ),
            (
                IconId::Note,
                WaveformSideTab::Notes,
                "Notes on the plot",
                "waveform.tool.notes",
            ),
        ] {
            let wf = &mut ui_state.waveform_ui;
            let open = wf.show_sidebar && wf.sidebar_tab == tab;
            let resp = tool(ui, icon, tip, open, dataset.is_some(), color);
            if resp.clicked() {
                if open {
                    wf.show_sidebar = false;
                } else {
                    wf.show_sidebar = true;
                    wf.sidebar_tab = tab;
                }
                wf.sidebar_user_overridden = true;
            }
            layout.register_rect(id, resp.rect);
        }
        let keep = ui_state.waveform_ui.analysis.keep_reference;
        let keep_resp = tool(
            ui,
            IconId::Clock,
            "Keep the previous run as a faint reference",
            keep,
            dataset.is_some(),
            color,
        );
        if keep_resp.clicked() {
            ui_state
                .waveform_ui
                .analysis
                .set_keep_reference(!keep, active_plot);
        }
        layout.register_rect("waveform.keep_reference", keep_resp.rect);

        ui.separator();

        // Look and output
        let theme_resp = menu_button(ui, "Theme", |ui| {
            for choice in WaveformThemeChoice::all() {
                if ui
                    .selectable_label(ui_state.waveform_ui.theme_choice == choice, choice.label())
                    .clicked()
                {
                    ui_state.waveform_ui.theme_choice = choice;
                    ui.close_menu();
                }
            }
            ui.separator();
            ui.checkbox(
                &mut ui_state.waveform_ui.auto_line_styles,
                "Distinguish by line style",
            );
            ui.checkbox(&mut ui_state.waveform_ui.thick_traces, "Thick traces");
            ui.checkbox(&mut ui_state.waveform_ui.large_targets, "Large hit targets");
        });
        layout.register_rect("waveform.theme", theme_resp.response.rect);

        if dataset.is_some() {
            let ov_resp = tool(
                ui,
                IconId::Upload,
                "Overlay file... Append a .raw, .vcd or .fst file as a corner overlay",
                false,
                true,
                color,
            );
            if ov_resp.clicked() {
                ui_state.request_overlay_raw();
            }
            layout.register_rect("waveform.overlay_raw", ov_resp.rect);

            menu_button(ui, "Export", |ui| {
                if ui.button("Export SVG...").clicked() {
                    export_active_plot_svg(ui_state);
                    ui.close_menu();
                }
                if ui.button("Export PNG...").clicked() {
                    export_active_plot_png(ui_state);
                    ui.close_menu();
                }
                if ui.button("Export .raw...").clicked() {
                    ui_state.request_export_raw();
                    ui.close_menu();
                }
                let can_copy =
                    dataset.is_some_and(|ds| has_visible_traces_csv(ds, &ui_state.waveform_ui));
                if ui
                    .add_enabled(can_copy, egui::Button::new("Copy visible traces as CSV"))
                    .clicked()
                {
                    if let Some(ds) = dataset {
                        copy_visible_traces_csv(ui, ds, &ui_state.waveform_ui);
                    }
                    ui.close_menu();
                }
            });
            layout.register("waveform.export");
        }
    });
}
