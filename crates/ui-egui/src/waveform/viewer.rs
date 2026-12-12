// SPDX-License-Identifier: GPL-3.0-or-later
//! Content of the FerroWave Waveforms panel, with auto-sized cursor HUD, collapsible `Signals | Stats`
//! drawer, DC `.op` table, theme/export menus, and `.raw` / SVG / PNG export.

use egui::{Align, Layout, RichText, Vec2};
use ferroschem_waveform::{
    ScaleMode, WaveformDataset, render_multi_plot_png, render_multi_plot_svg,
};

use crate::app::FerroSchemUi;
use crate::app::tabs::suggested_netlist_name;
use crate::app::types::{NetlistExportFormat, ShellLayoutSnapshot};
use crate::components::menu::menu_button;
use crate::components::panel::{PanelFrame, PanelView, SlotRoom, slots_fit_header};
use crate::style::icons::{IconId, icon_label_button};
use crate::style::theme::UiTheme;
use crate::waveform::dialog::{AxisEditDialog, show_axis_edit_dialog};
use crate::waveform::drawer::{show_compact_cursor_hud, show_side_drawer};
use crate::waveform::op_table::show_op_table_view;
use crate::waveform::paint::{build_active_plot_spec, paint_waveform_canvas};
use crate::waveform::state::WaveformThemeChoice;

const EXPORT_WIDTH: u32 = 1280;
const EXPORT_HEIGHT: u32 = 720;

pub(crate) const VIEW: PanelView<FerroSchemUi> = PanelView {
    document: FerroSchemUi::active_document_title,
    caption,
    header_lead,
    header_actions: |_, _, _| {},
    body,
};

fn caption(ui_state: &FerroSchemUi) -> String {
    if ui_state.session.is_sim_stale() {
        return "Stale".to_owned();
    }
    ui_state
        .session
        .sim_dataset()
        .and_then(|ds| ds.plots.get(ui_state.waveform_ui.active_plot_idx))
        .map_or_else(|| "No data".to_owned(), |p| p.plot_name.clone())
}

/// Room the header needs before it can take this panel's slots.
const SLOT_ROOM: SlotRoom = SlotRoom {
    ems: 26.0,
    points: 30.0,
};

fn header_lead(ui_state: &mut FerroSchemUi, ui: &mut egui::Ui, frame: &mut PanelFrame<'_>) {
    if slots_fit_header(ui, frame.width, SLOT_ROOM) {
        show_stale_and_plot_select(ui_state, ui, frame);
    }
}

fn body(ui_state: &mut FerroSchemUi, ui: &mut egui::Ui, frame: &mut PanelFrame<'_>) {
    if !slots_fit_header(ui, frame.width, SLOT_ROOM) {
        ui.horizontal_wrapped(|ui| show_stale_and_plot_select(ui_state, ui, frame));
    }
    show_waveform_contents(ui_state, ui, frame.theme, frame.layout);
}

fn show_stale_and_plot_select(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    frame: &mut PanelFrame<'_>,
) {
    let theme = frame.theme;
    if ui_state.session.is_sim_stale() {
        ui.label(RichText::new("Stale").small().color(theme.warning))
            .on_hover_text("Schematic edited since last simulation run");
    }
    let Some(ds) = ui_state.session.sim_dataset() else {
        return;
    };
    if ds.plots.len() <= 1 {
        return;
    }
    let cur_idx = ui_state
        .waveform_ui
        .active_plot_idx
        .min(ds.plots.len().saturating_sub(1));
    let cur_label = ds
        .plots
        .get(cur_idx)
        .map_or("Plot", |p| p.plot_name.as_str());
    egui::ComboBox::from_id_salt("waveform_plot_select")
        .width((frame.width * 0.24).clamp(64.0, 140.0))
        .selected_text(cur_label)
        .show_ui(ui, |ui| {
            for (idx, plot) in ds.plots.iter().enumerate() {
                let label = format!("{} ({} pts)", plot.display_label(idx), plot.point_count());
                if ui
                    .selectable_value(&mut ui_state.waveform_ui.active_plot_idx, idx, label)
                    .clicked()
                {
                    ui_state.waveform_ui.panes.clear();
                    ui_state.waveform_ui.seed_default_traces(plot);
                    let compat = ds.compatible_plot_indices(idx);
                    if compat.len() > 1
                        && compat
                            .iter()
                            .filter_map(|&i| ds.plots.get(i))
                            .any(|p| p.corner.is_some())
                    {
                        ui_state.waveform_ui.overlay_plot_indices = compat;
                    } else {
                        ui_state.waveform_ui.overlay_plot_indices.clear();
                    }
                    ui_state.waveform_ui.x_range = None;
                    ui_state.waveform_ui.zoom_history.clear();
                    ui_state.waveform_ui.reset_cursors_to_plot(plot);
                }
            }
        });
    frame.layout.register("waveform.plot_select");
}

fn show_waveform_contents(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    if let Some(dataset) = ui_state.session.sim_dataset().cloned() {
        let rev = ui_state.session.revision();
        ui_state.waveform_ui.reconcile_dataset(&dataset, rev);
        show_waveform_toolbar(ui_state, ui, theme, layout, Some(&dataset));
        ui.separator();

        let plot_count = dataset.plots.len();
        let idx = ui_state
            .waveform_ui
            .active_plot_idx
            .min(plot_count.saturating_sub(1));
        if let Some(plot) = dataset.plots.get(idx) {
            show_corner_overlay_strip(ui_state, ui, theme, layout, &dataset, idx, plot);
            if plot.point_count() <= 1 && !ui_state.waveform_ui.op_show_as_plot {
                show_op_table_view(ui_state, ui, theme, layout, plot);
            } else {
                if plot.point_count() <= 1 && ui_state.waveform_ui.op_show_as_plot {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("DC Operating Point (Reference Lines)")
                                .small()
                                .color(theme.text_muted),
                        );
                        if ui.small_button("Table View").clicked() {
                            ui_state.waveform_ui.op_show_as_plot = false;
                        }
                    });
                }
                show_plot_body(ui_state, ui, theme, layout, &dataset);
            }
            show_axis_edit_dialog(ui_state, ui, theme, layout, plot);
        }
    } else {
        show_waveform_toolbar(ui_state, ui, theme, layout, None);
        ui.separator();
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(16.0);
                ui.label(crate::style::typography::section_heading(
                    "No simulation waveforms loaded",
                    theme,
                ));
                ui.label(
                    RichText::new(
                        "Run ngspice on this schematic [F5] or import an existing SPICE .raw file.",
                    )
                    .small()
                    .color(theme.text_muted),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if icon_label_button(ui, IconId::Play, "Run Sim [F5]", false, theme.accent)
                        .clicked()
                    {
                        ui_state.trigger_run_sim();
                    }
                    layout.register("waveform.empty.run");
                    if icon_label_button(
                        ui,
                        IconId::Upload,
                        "Import .raw...",
                        false,
                        theme.text_primary,
                    )
                    .clicked()
                    {
                        ui_state.request_import_raw();
                    }
                    layout.register("waveform.empty.import");
                });
            });
        });
    }
}

fn show_waveform_toolbar(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    dataset: Option<&WaveformDataset>,
) {
    // Plot actions wrap left to right.
    ui.horizontal_wrapped(|ui| {
        if icon_label_button(ui, IconId::Maximize, "Fit", false, theme.text_primary).clicked() {
            ui_state.waveform_ui.reset_all_zoom();
        }
        layout.register("waveform.fit");

        let can_undo_zoom = !ui_state.waveform_ui.zoom_history.is_empty();
        if ui
            .add_enabled(can_undo_zoom, egui::Button::new("Undo Zoom"))
            .clicked()
        {
            ui_state.waveform_ui.undo_zoom();
        }
        layout.register("waveform.undo_zoom");

        let cur_log = match ui_state.waveform_ui.x_scale_override {
            Some(ScaleMode::Log10) => true,
            Some(ScaleMode::Linear) => false,
            None => dataset
                .and_then(|ds| ds.plots.get(ui_state.waveform_ui.active_plot_idx))
                .is_some_and(|p| p.default_x_scale == ScaleMode::Log10),
        };
        let log_x = ui.selectable_label(cur_log, "Log X");
        if log_x.clicked() {
            ui_state.waveform_ui.x_scale_override = Some(if cur_log {
                ScaleMode::Linear
            } else {
                ScaleMode::Log10
            });
            ui_state.waveform_ui.x_range = None;
        }
        layout.register_rect("waveform.log_x", log_x.rect);

        menu_button(ui, "Grid", |ui| {
            if ui
                .selectable_label(ui_state.waveform_ui.show_grid, "Major Grid")
                .clicked()
            {
                ui_state.waveform_ui.show_grid = !ui_state.waveform_ui.show_grid;
            }
            if ui
                .selectable_label(ui_state.waveform_ui.show_minor_grid, "Minor Grid")
                .clicked()
            {
                ui_state.waveform_ui.show_minor_grid = !ui_state.waveform_ui.show_minor_grid;
            }
            if ui
                .selectable_label(ui_state.waveform_ui.show_legend, "Legend")
                .clicked()
            {
                ui_state.waveform_ui.show_legend = !ui_state.waveform_ui.show_legend;
            }
        });
        layout.register("waveform.grid");

        if ui
            .selectable_label(ui_state.waveform_ui.cursors_enabled, "Cursors")
            .clicked()
        {
            ui_state.waveform_ui.cursors_enabled = !ui_state.waveform_ui.cursors_enabled;
            if ui_state.waveform_ui.cursors_enabled
                && let Some(ds) = dataset
                && let Some(plot) = ds.plots.get(ui_state.waveform_ui.active_plot_idx)
            {
                ui_state.waveform_ui.reset_cursors_to_plot(plot);
            }
        }
        layout.register("waveform.cursors");

        if ui
            .selectable_label(ui_state.waveform_ui.show_sidebar, "Panel")
            .on_hover_text("Toggle Signals & Measurements side drawer")
            .clicked()
        {
            ui_state.waveform_ui.show_sidebar = !ui_state.waveform_ui.show_sidebar;
            ui_state.waveform_ui.sidebar_user_overridden = true;
        }
        layout.register("waveform.sidebar");

        if dataset.is_some() {
            let add_expr = ui.button("+ Expr");
            if add_expr.clicked() {
                let target = ui_state.waveform_ui.target_pane_index();
                ui_state.waveform_ui.axis_dialog = Some(AxisEditDialog::for_add_expr(target));
            }
            layout.register_rect("waveform.add_expr", add_expr.rect);
        }

        let add_pane = ui
            .add_enabled(dataset.is_some(), egui::Button::new("+ Pane"))
            .on_hover_text("Add an empty plot pane");
        if add_pane.clicked() {
            ui_state.waveform_ui.add_empty_pane();
        }
        layout.register_rect("waveform.add_pane", add_pane.rect);

        menu_button(ui, "Theme", |ui| {
            for choice in WaveformThemeChoice::all() {
                if ui
                    .selectable_label(ui_state.waveform_ui.theme_choice == choice, choice.label())
                    .clicked()
                {
                    ui_state.waveform_ui.theme_choice = choice;
                    ui.close_menu();
                }
            }
        });
        layout.register("waveform.theme");

        if dataset.is_some() {
            let ov_resp = icon_label_button(
                ui,
                IconId::Upload,
                "Overlay .raw...",
                false,
                theme.text_primary,
            )
            .on_hover_text("Append an external .raw file as a corner overlay");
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
            });
            layout.register("waveform.export");
        }
    });
}

fn show_corner_overlay_strip(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    dataset: &WaveformDataset,
    active_idx: usize,
    active_plot: &ferroschem_waveform::Plot,
) {
    let compatible = dataset.compatible_plot_indices(active_idx);
    if compatible.len() <= 1 && !active_plot.downsampled {
        return;
    }

    ui.horizontal_wrapped(|ui| {
        if compatible.len() > 1 {
            ui.label(RichText::new("Corners:").color(theme.text_muted));
            let active_overlays = ui_state.waveform_ui.effective_overlay_plots(dataset);
            for &p_idx in &compatible {
                let Some(src_plot) = dataset.plots.get(p_idx) else {
                    continue;
                };
                let selected = active_overlays.contains(&p_idx);
                let chip_resp = ui.selectable_label(selected, src_plot.display_label(p_idx));
                if chip_resp.clicked() {
                    ui_state.waveform_ui.toggle_overlay_plot(p_idx);
                }
                layout.register_rect(format!("waveform.corner.{p_idx}"), chip_resp.rect);
            }
            if active_overlays.len() > 1 {
                let cbc_resp = ui
                    .selectable_label(ui_state.waveform_ui.color_by_corner, "Color by corner")
                    .on_hover_text("Assign distinct palette colors to each corner");
                if cbc_resp.clicked() {
                    ui_state.waveform_ui.color_by_corner = !ui_state.waveform_ui.color_by_corner;
                }
                layout.register_rect("waveform.color_by_corner", cbc_resp.rect);
            }
        }

        if active_plot.downsampled {
            let source_pts = active_plot
                .source_points
                .unwrap_or_else(|| active_plot.point_count());
            let badge_resp = ui.label(
                RichText::new(format!(
                    "Downsampled ({} -> {} pts)",
                    source_pts,
                    active_plot.point_count()
                ))
                .small()
                .color(theme.accent),
            )
            .on_hover_text(
                "Large .raw waveform loaded via streaming min-max envelope decimation preserving spikes and extrema.",
            );
            layout.register_rect("waveform.downsampled_badge", badge_resp.rect);
        }
    });
    ui.separator();
}

fn show_plot_body(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    dataset: &WaveformDataset,
) {
    if ui_state.waveform_ui.cursors_enabled {
        show_compact_cursor_hud(&ui_state.waveform_ui, ui, theme, dataset);
        ui.separator();
    }

    let avail = ui.available_rect_before_wrap();
    let body_w = avail.width().max(160.0);
    let body_h = avail.height().max(110.0);

    if ui_state.waveform_ui.show_sidebar && body_w < 580.0 {
        let drawer_h = (body_h * 0.36).clamp(96.0, 172.0);
        let plot_h = (body_h - drawer_h - 8.0).max(120.0);
        ui.allocate_ui_with_layout(
            Vec2::new(body_w, body_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(body_w, plot_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        let plot_theme = ui_state
                            .waveform_ui
                            .theme_choice
                            .resolve(ui_state.theme_id, ui_state.palette_preset);
                        let canvas_out = paint_waveform_canvas(
                            ui,
                            dataset,
                            &mut ui_state.waveform_ui,
                            plot_theme,
                            theme,
                        );
                        layout.register_rect("waveform.plot", canvas_out.canvas_rect);
                    },
                );
                ui.separator();
                show_side_drawer(ui_state, ui, theme, layout, dataset, body_w, drawer_h);
            },
        );
    } else {
        ui.allocate_ui_with_layout(
            Vec2::new(body_w, body_h),
            Layout::left_to_right(Align::Min),
            |ui| {
                if ui_state.waveform_ui.show_sidebar {
                    let drawer_w = (body_w * 0.28).clamp(150.0, 196.0);
                    show_side_drawer(ui_state, ui, theme, layout, dataset, drawer_w, body_h);
                    ui.separator();
                }

                let plot_theme = ui_state
                    .waveform_ui
                    .theme_choice
                    .resolve(ui_state.theme_id, ui_state.palette_preset);
                let canvas_out = paint_waveform_canvas(
                    ui,
                    dataset,
                    &mut ui_state.waveform_ui,
                    plot_theme,
                    theme,
                );
                layout.register_rect("waveform.plot", canvas_out.canvas_rect);
            },
        );
    }
}

fn export_active_plot_svg(ui_state: &mut FerroSchemUi) {
    let Some(dataset) = ui_state.session.sim_dataset() else {
        return;
    };
    let active_idx = ui_state
        .waveform_ui
        .active_plot_idx
        .min(dataset.plots.len().saturating_sub(1));
    if dataset.plots.get(active_idx).is_none() {
        return;
    }
    let plot_theme = ui_state
        .waveform_ui
        .theme_choice
        .resolve(ui_state.theme_id, ui_state.palette_preset);
    let Some(spec) = build_active_plot_spec(
        dataset,
        &ui_state.waveform_ui,
        EXPORT_WIDTH,
        EXPORT_HEIGHT,
        plot_theme,
    ) else {
        ui_state.last_command_error = Some("No traces selected to export.".to_owned());
        return;
    };
    match render_multi_plot_svg(dataset, active_idx, &spec) {
        Ok(svg) => {
            let base = suggested_netlist_name(
                ui_state.session.document_name.as_deref(),
                NetlistExportFormat::Spice,
            );
            let stem = base.strip_suffix(".cir").unwrap_or(&base);
            ui_state.queue_export_plot_image(
                format!("{stem}.svg"),
                "image/svg+xml",
                svg.into_bytes(),
            );
        }
        Err(err) => {
            ui_state.last_command_error = Some(format!("Failed to export SVG: {err}"));
        }
    }
}

fn export_active_plot_png(ui_state: &mut FerroSchemUi) {
    let Some(dataset) = ui_state.session.sim_dataset() else {
        return;
    };
    let active_idx = ui_state
        .waveform_ui
        .active_plot_idx
        .min(dataset.plots.len().saturating_sub(1));
    if dataset.plots.get(active_idx).is_none() {
        return;
    }
    let plot_theme = ui_state
        .waveform_ui
        .theme_choice
        .resolve(ui_state.theme_id, ui_state.palette_preset);
    let Some(spec) = build_active_plot_spec(
        dataset,
        &ui_state.waveform_ui,
        EXPORT_WIDTH,
        EXPORT_HEIGHT,
        plot_theme,
    ) else {
        ui_state.last_command_error = Some("No traces selected to export.".to_owned());
        return;
    };
    match render_multi_plot_png(dataset, active_idx, &spec) {
        Ok(png) => {
            let base = suggested_netlist_name(
                ui_state.session.document_name.as_deref(),
                NetlistExportFormat::Spice,
            );
            let stem = base.strip_suffix(".cir").unwrap_or(&base);
            ui_state.queue_export_plot_image(format!("{stem}.png"), "image/png", png);
        }
        Err(err) => {
            ui_state.last_command_error = Some(format!("Failed to export PNG: {err}"));
        }
    }
}
