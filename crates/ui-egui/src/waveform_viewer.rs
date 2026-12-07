// SPDX-License-Identifier: GPL-3.0-or-later
//! Reusable interactive FerroWave Waveform Viewer (`SplitRight`, `SplitBottom`,
//! `Floating`, and `FullPage`) with auto-sized cursor HUD, collapsible `Signals | Stats`
//! drawer, DC `.op` table, theme/export menus, and `.raw` / SVG / PNG export.

use egui::{Align, Frame, Id, Layout, Margin, Order, Rect, RichText, Stroke, Vec2};
use ferroschem_waveform::{
    ScaleMode, WaveformDataset, render_multi_plot_png, render_multi_plot_svg,
};

use crate::app::FerroSchemUi;
use crate::icons::{IconId, icon_button, icon_label_button, icon_toggle_button};
use crate::tabs::suggested_netlist_name;
use crate::theme::UiTheme;
use crate::types::{NetlistExportFormat, ShellLayoutSnapshot, WaveformViewMode};
use crate::waveform_dialog::{AxisEditDialog, show_axis_edit_dialog};
use crate::waveform_drawer::{show_compact_cursor_hud, show_side_drawer};
use crate::waveform_op_table::show_op_table_view;
use crate::waveform_paint::{build_active_plot_spec, paint_waveform_canvas};
use crate::waveform_state::WaveformThemeChoice;

const DEFAULT_SPLIT_RIGHT_WIDTH: f32 = 500.0;
const MIN_SPLIT_RIGHT_WIDTH: f32 = 280.0;
const DEFAULT_SPLIT_BOTTOM_HEIGHT: f32 = 280.0;
const MIN_SPLIT_BOTTOM_HEIGHT: f32 = 180.0;
const EXPORT_WIDTH: u32 = 1280;
const EXPORT_HEIGHT: u32 = 720;

/// Render the docked waveform drawer (`SplitRight` via `SidePanel::right` or `SplitBottom` via `TopBottomPanel::bottom`).
///
/// Panel sizes are owned strictly by `egui`'s internal resize state (never overwritten from
/// `resp.response.rect`) so dragging the resize handle never snaps back.
pub fn show_waveform_docked(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let screen = ctx.screen_rect();
    match ui_state.waveform_ui.mode {
        WaveformViewMode::SplitRight => {
            let max_w = (screen.width() * 0.78).max(320.0);
            let resp = egui::SidePanel::right("waveform_split_right_panel")
                .resizable(true)
                .default_width(DEFAULT_SPLIT_RIGHT_WIDTH.min(max_w))
                .width_range(MIN_SPLIT_RIGHT_WIDTH..=max_w)
                .frame(
                    Frame::new()
                        .fill(theme.surface_base)
                        .stroke(Stroke::new(1.0_f32, theme.border_subtle))
                        .inner_margin(Margin::same(8)),
                )
                .show(ctx, |ui| {
                    show_waveform_contents(ui_state, ui, theme, layout);
                });
            layout.waveform_rect = Some(resp.response.rect);
        }
        WaveformViewMode::SplitBottom => {
            let max_h = (screen.height() * 0.75).max(220.0);
            let resp = egui::TopBottomPanel::bottom("waveform_split_bottom_panel")
                .resizable(true)
                .default_height(DEFAULT_SPLIT_BOTTOM_HEIGHT.min(max_h))
                .height_range(MIN_SPLIT_BOTTOM_HEIGHT..=max_h)
                .frame(
                    Frame::new()
                        .fill(theme.surface_base)
                        .stroke(Stroke::new(1.0_f32, theme.border_subtle))
                        .inner_margin(Margin::same(8)),
                )
                .show(ctx, |ui| {
                    show_waveform_contents(ui_state, ui, theme, layout);
                });
            layout.waveform_rect = Some(resp.response.rect);
        }
        WaveformViewMode::Closed | WaveformViewMode::Floating | WaveformViewMode::FullPage => {}
    }
}

/// Render the floating draggable waveform viewer (`egui::Window` at `Order::Foreground`
/// above Browser and Inspector panels).
pub fn show_waveform_floating(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if ui_state.waveform_ui.mode != WaveformViewMode::Floating {
        return;
    }
    let default_w = (canvas_rect.width() * 0.70).clamp(440.0, 960.0);
    let default_h = (canvas_rect.height() * 0.56).clamp(280.0, 600.0);
    let mut open = true;
    let win = egui::Window::new("FerroWave — Waveform Viewer")
        .id(Id::new("waveform_floating_window"))
        .order(Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size(Vec2::new(default_w, default_h))
        .min_size(Vec2::new(380.0, 240.0))
        .default_pos(egui::Pos2::new(
            canvas_rect.center().x - default_w * 0.5,
            canvas_rect.bottom() - default_h - 16.0,
        ))
        .frame(theme.card_frame())
        .show(ctx, |ui| {
            show_waveform_contents(ui_state, ui, theme, layout);
        });
    if !open {
        ui_state.set_waveform_mode(WaveformViewMode::Closed);
    }
    if let Some(inner) = win {
        layout.waveform_rect = Some(inner.response.rect);
    }
}

/// Render the full-page waveform viewer replacing the schematic canvas below the Top App Bar.
pub fn show_waveform_full_page(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let resp = egui::CentralPanel::default()
        .frame(
            Frame::new()
                .fill(theme.surface_base)
                .inner_margin(Margin::same(10)),
        )
        .show(ctx, |ui| {
            show_waveform_contents(ui_state, ui, theme, layout);
        });
    layout.waveform_rect = Some(resp.response.rect);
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
            show_axis_edit_dialog(ui_state, ui.ctx(), theme, plot);
        }
    } else {
        show_waveform_toolbar(ui_state, ui, theme, layout, None);
        ui.separator();
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(16.0);
                ui.label(
                    RichText::new("No simulation waveforms loaded")
                        .strong()
                        .color(theme.text_primary),
                );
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
    let stale = ui_state.session.is_sim_stale();
    let avail_w = ui.available_width();
    let has_multi_plot = dataset.is_some_and(|ds| ds.plots.len() > 1);
    let compact_modes = avail_w
        < if has_multi_plot || stale {
            560.0
        } else {
            440.0
        };

    // Row 1: Title + optional stale/plot selector on left, layout switcher on right.
    ui.horizontal(|ui| {
        ui.label(RichText::new("FerroWave").strong().color(theme.accent));
        if stale {
            ui.label(RichText::new("Stale").small().color(theme.danger))
                .on_hover_text("Schematic edited since last simulation run");
        }

        if let Some(ds) = dataset
            && ds.plots.len() > 1
        {
            ui.separator();
            let cur_idx = ui_state
                .waveform_ui
                .active_plot_idx
                .min(ds.plots.len().saturating_sub(1));
            let cur_label = ds
                .plots
                .get(cur_idx)
                .map_or("Plot", |p| p.plot_name.as_str());
            egui::ComboBox::from_id_salt("waveform_plot_select")
                .width((avail_w * 0.24).clamp(64.0, 140.0))
                .selected_text(cur_label)
                .show_ui(ui, |ui| {
                    for (idx, plot) in ds.plots.iter().enumerate() {
                        let label =
                            format!("{} ({} pts)", plot.display_label(idx), plot.point_count());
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
            layout.register("waveform.plot_select");
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(
                ui,
                IconId::Close,
                "Close Waveform Viewer",
                theme.text_muted,
                true,
            )
            .clicked()
            {
                ui_state.set_waveform_mode(WaveformViewMode::Closed);
            }
            layout.register("waveform.close");

            for (mode, label, tooltip, icon, reg_id) in [
                (
                    WaveformViewMode::FullPage,
                    "Tab",
                    "Waveforms Tab (Full Window)",
                    IconId::ExpandFull,
                    "waveform.mode.full",
                ),
                (
                    WaveformViewMode::Floating,
                    "Float",
                    "Floating Window",
                    IconId::WindowFloat,
                    "waveform.mode.floating",
                ),
                (
                    WaveformViewMode::SplitBottom,
                    "Bottom",
                    "Dock Bottom",
                    IconId::DockBottom,
                    "waveform.mode.bottom",
                ),
                (
                    WaveformViewMode::SplitRight,
                    "Right",
                    "Dock Right",
                    IconId::SplitRight,
                    "waveform.mode.right",
                ),
            ] {
                let selected = ui_state.waveform_ui.mode == mode;
                let resp = if compact_modes {
                    icon_toggle_button(ui, icon, tooltip, selected, theme.text_primary)
                } else {
                    icon_label_button(ui, icon, label, selected, theme.text_primary)
                };
                if resp.clicked() {
                    ui_state.set_waveform_mode(mode);
                }
                layout.register(reg_id);
            }
        });
    });

    // Row 2: Plot actions — wraps cleanly left-to-right with zero right-to-left overlap.
    ui.horizontal_wrapped(|ui| {
        if icon_label_button(ui, IconId::Maximize, "Fit", false, theme.text_primary).clicked() {
            ui_state.waveform_ui.reset_all_zoom();
        }
        layout.register("waveform.fit");

        let can_undo_zoom = !ui_state.waveform_ui.zoom_history.is_empty();
        if ui
            .add_enabled(can_undo_zoom, egui::Button::new("Undo Zoom").small())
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
        if ui.selectable_label(cur_log, "Log X").clicked() {
            ui_state.waveform_ui.x_scale_override = Some(if cur_log {
                ScaleMode::Linear
            } else {
                ScaleMode::Log10
            });
            ui_state.waveform_ui.x_range = None;
        }
        layout.register("waveform.log_x");

        ui.menu_button("Grid", |ui| {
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

        if dataset.is_some() && ui.small_button("+ Expr").clicked() {
            let target = ui_state.waveform_ui.target_pane_index();
            ui_state.waveform_ui.axis_dialog = Some(AxisEditDialog::for_add_expr(target));
        }
        layout.register("waveform.add_expr");

        if ui
            .add_enabled(dataset.is_some(), egui::Button::new("+ Pane").small())
            .on_hover_text("Add an empty plot pane")
            .clicked()
        {
            ui_state.waveform_ui.add_empty_pane();
        }
        layout.register("waveform.add_pane");

        ui.menu_button("Theme", |ui| {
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

            ui.menu_button("Export", |ui| {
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
            ui.label(RichText::new("Corners:").small().color(theme.text_muted));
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
