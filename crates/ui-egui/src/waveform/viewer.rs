// SPDX-License-Identifier: GPL-3.0-or-later
//! Content of the LunarWave Waveforms panel, with auto-sized cursor HUD, collapsible `Signals | Stats`
//! drawer, DC `.op` table, theme/export menus, and `.raw` / SVG / PNG export.

use crate::app::host_keys::with_keys;
use crate::sim::panel::LiveResults;
use egui::{Align, Layout, RichText, Vec2};
use lunarschem_engine::Circuit;
use lunarwave::{MAX_PLOT_CHIPS, WaveformDataset, render_multi_plot_png, render_multi_plot_svg};

use crate::app::LunarSchemUi;
use crate::app::tabs::suggested_netlist_name;
use crate::app::types::{NetlistExportFormat, ShellLayoutSnapshot, SimRunStatus};
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::overlay::Overlay;
use crate::components::panel::{PanelFrame, PanelView, SlotRoom, slots_fit_header};
use crate::components::status::{Tone, badge};
use crate::style::icons::{IconId, icon_label_button};
use crate::style::theme::UiTheme;
use crate::waveform::dialog::show_axis_edit_dialog;
use crate::waveform::drawer::{show_compact_cursor_hud, show_side_drawer};
use crate::waveform::menus::shortcuts_help::show_shortcuts_help_contents;
use crate::waveform::op_table::show_op_table_view;
use crate::waveform::paint::overview::show_overview_strip;
use crate::waveform::paint::{build_active_plot_spec, paint_waveform_canvas};
use crate::waveform::phone::{WaveformPhone, show_phone_bar, show_phone_sheets};
use crate::waveform::state::saved_view::sync_saved_view;
use crate::waveform::toolbar::show_waveform_toolbar;

const EXPORT_WIDTH: u32 = 1280;
const EXPORT_HEIGHT: u32 = 720;

pub(crate) const VIEW: PanelView<LunarSchemUi> = PanelView {
    document: LunarSchemUi::active_document_title,
    caption,
    header_lead,
    header_actions: |_, _, _| {},
    body,
};

fn caption(ui_state: &LunarSchemUi) -> String {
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

fn header_lead(ui_state: &mut LunarSchemUi, ui: &mut egui::Ui, frame: &mut PanelFrame<'_>) {
    if slots_fit_header(ui, frame.width, SLOT_ROOM) {
        show_stale_and_plot_select(ui_state, ui, frame);
    }
}

fn body(ui_state: &mut LunarSchemUi, ui: &mut egui::Ui, frame: &mut PanelFrame<'_>) {
    if !slots_fit_header(ui, frame.width, SLOT_ROOM) {
        ui.horizontal_wrapped(|ui| show_stale_and_plot_select(ui_state, ui, frame));
    }
    // In a tab of its own, as a run of a testbench leaves it.
    if ui_state.active_file_tab().is_some()
        && let Some(rect) = ui_state.wave_sources(ui)
    {
        frame.layout.register_rect("waveform.sources", rect);
    }
    show_waveform_contents(ui_state, ui, frame.theme, frame.layout);
}

fn show_stale_and_plot_select(
    ui_state: &mut LunarSchemUi,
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
    // The plots on offer are the finished ones, which a preview does not show.
    if ui_state.sim_ui.preview.is_some() || ds.plots.len() <= 1 {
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
                    ui_state.waveform_ui.clear_history();
                    ui_state.waveform_ui.reset_cursors_to_plot(plot);
                }
            }
        });
    frame.layout.register("waveform.plot_select");
}

fn show_waveform_contents(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let panel_rect = ui.available_rect_before_wrap();
    if ui.input(|i| i.pointer.any_pressed())
        && !crate::app::escape::popup_drawn(ui.ctx())
        && let Some(pos) = ui.input(|i| i.pointer.press_origin())
    {
        ui_state.waveform_focused = panel_rect.contains(pos);
    }
    // The main window's size decides, so a small pinned window on a desktop keeps the mouse layout.
    let phone = ui_state.panels.phone();
    if ui_state.waveform_ui.phone.on && !phone {
        ui_state.waveform_ui.phone = WaveformPhone::default();
    }
    ui_state.waveform_ui.phone.on = phone;
    let preview = ui_state.sim_ui.preview.clone();
    let shown = preview
        .as_ref()
        .map(|p| std::sync::Arc::clone(&p.dataset))
        .or_else(|| ui_state.session.sim_dataset_shared());
    if let Some(dataset) = shown {
        let rev = ui_state.session.revision();
        ui_state.waveform_ui.extras.live = preview.is_some() || ui_state.session.sim_live();
        if let Some(preview) = &preview {
            show_preview_strip(ui_state, ui, theme, preview);
        } else if let Some(note) = ui_state.stopped_note() {
            let shown = ui.label(RichText::new(note).small().color(theme.warning));
            layout.register_rect("waveform.stopped", shown.rect);
        }
        ui_state.waveform_ui.reconcile_dataset(&dataset, rev);
        let active = dataset.plots.get(ui_state.waveform_ui.active_plot_idx);
        sync_saved_view(
            &mut ui_state.waveform_views,
            ui_state.source_path.as_deref(),
            &mut ui_state.waveform_ui,
            active,
        );
        if ui_state.waveform_ui.phone.on {
            show_phone_bar(ui_state, ui, theme, layout);
        } else {
            show_waveform_toolbar(ui_state, ui, theme, layout, Some(&dataset));
        }
        ui.separator();

        let plot_count = dataset.plots.len();
        let idx = ui_state
            .waveform_ui
            .active_plot_idx
            .min(plot_count.saturating_sub(1));
        if let Some(plot) = dataset.plots.get(idx) {
            show_circuit(ui_state, ui, theme, layout);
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
            show_shortcuts_overlay(ui_state, ui, theme);
            if ui_state.waveform_ui.phone.on {
                show_phone_sheets(ui_state, ui, theme, layout, &dataset, plot);
            }
        }
    } else {
        if !ui_state.waveform_ui.phone.on {
            show_waveform_toolbar(ui_state, ui, theme, layout, None);
            ui.separator();
        }
        let running = matches!(ui_state.sim_ui.status, SimRunStatus::Running { .. });
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(16.0);
                if running {
                    ui.label(crate::style::typography::section_heading(
                        "Simulation running...",
                        theme,
                    ));
                    ui.label(
                        RichText::new("The waveforms show here when the run finishes.")
                            .small()
                            .color(theme.text_muted),
                    );
                    ui.add_space(8.0);
                    if icon_label_button(ui, IconId::Stop, "Stop", false, theme.danger).clicked() {
                        ui_state.cancel_running_sim();
                    }
                    layout.register("waveform.empty.stop");
                    return;
                }
                ui.label(crate::style::typography::section_heading(
                    "No simulation waveforms loaded",
                    theme,
                ));
                ui.label(
                    RichText::new(format!(
                        "{} or import an existing SPICE .raw file.",
                        with_keys("Run ngspice on this schematic", "F5")
                    ))
                    .small()
                    .color(theme.text_muted),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if icon_label_button(
                        ui,
                        IconId::Play,
                        &with_keys("Run Sim", "F5"),
                        false,
                        theme.accent,
                    )
                    .clicked()
                    {
                        ui_state.trigger_run_sim();
                    }
                    layout.register("waveform.empty.run");
                    if icon_label_button(
                        ui,
                        IconId::Upload,
                        "Import waveforms...",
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

/// Says that the run is still going and what of it is drawn, with a way to stop it.
fn show_preview_strip(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    preview: &LiveResults,
) {
    ui.horizontal(|ui| {
        ui.spinner();
        let points = preview.points;
        let text = if preview.every > 1 {
            format!(
                "Running: {points} points so far, one in {} drawn until it finishes",
                preview.every
            )
        } else {
            format!("Running: {points} points so far")
        };
        ui.label(RichText::new(text).small().color(theme.text_muted));
        if icon_label_button(ui, IconId::Stop, "Stop", false, theme.danger).clicked() {
            ui_state.cancel_running_sim();
        }
    });
}

/// The layouts that the results were made with, and whether one changed since.
fn show_circuit(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let used = ui_state.simulated_layouts();
    if used.is_empty() {
        return;
    }
    let changed = ui_state.sim_ui.found_layouts.changed.join(", ");
    let simulated = ui_state.session.simulated_circuit().layouts.iter();
    let lost: Vec<String> = simulated.flat_map(|l| l.lost_nets.clone()).collect();
    let shown = ui.horizontal_wrapped(|ui| {
        for text in used {
            badge(ui, &text, Tone::Info, theme);
        }
        if !lost.is_empty() {
            let nets = lost.join(", ");
            let note = format!("Left out: .nodeset, .ic or .meas of {nets}");
            ui.label(RichText::new(note).small().color(theme.warning))
                .on_hover_text(
                    "The layout has no net of this name. Without its starting value, the circuit can \
                     settle in another state than the schematic.",
                );
        }
        if !changed.is_empty() {
            let note = format!("The layout of {changed} changed since this run");
            ui.label(RichText::new(note).small().color(theme.warning));
            let again = ui.small_button("Run again");
            if again.clicked() {
                ui_state.trigger_run_sim();
            }
            layout.register_rect("waveform.circuit.again", again.rect);
        }
    });
    layout.register_rect("waveform.circuit", shown.response.rect);
}

fn show_corner_overlay_strip(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    dataset: &WaveformDataset,
    active_idx: usize,
    active_plot: &lunarwave::Plot,
) {
    let compatible = dataset.compatible_plot_indices(active_idx);
    if compatible.len() <= 1 && !active_plot.downsampled {
        return;
    }

    ui.horizontal_wrapped(|ui| {
        if compatible.len() > 1 {
            let both = ui_state.session.simulated_circuit().circuit == Circuit::Both;
            let title = if both { "Circuits:" } else { "Corners:" };
            ui.label(RichText::new(title).color(theme.text_muted));
            let active_overlays = ui_state.waveform_ui.effective_overlay_plots(dataset);
            for (at, &p_idx) in compatible.iter().enumerate() {
                let selected = active_overlays.contains(&p_idx);
                if at >= MAX_PLOT_CHIPS && !selected {
                    continue;
                }
                let Some(src_plot) = dataset.plots.get(p_idx) else {
                    continue;
                };
                let chip_resp = ui.selectable_label(selected, src_plot.display_label(p_idx));
                if chip_resp.clicked() {
                    ui_state.waveform_ui.toggle_overlay_plot(p_idx);
                }
                layout.register_rect(format!("waveform.corner.{p_idx}"), chip_resp.rect);
            }
            if compatible.len() > MAX_PLOT_CHIPS {
                let more = compatible.len() - MAX_PLOT_CHIPS;
                let note = format!("+ {more} more in the plot list");
                ui.label(RichText::new(note).color(theme.text_muted));
            }
            if active_overlays.len() > 1 {
                // Which one the colours tell apart; the other is told apart by dash style
                // (issue #19: a lone "Color by corner" toggle did not say which was in use).
                ui.label(RichText::new("Color by").small().color(theme.text_muted));
                let by_corner = ui_state.waveform_ui.color_by_corner;
                let resp = crate::components::segmented::Segmented::new(Some(by_corner))
                    .option(false, "Signal")
                    .option(true, "Corner")
                    .show(ui, theme);
                if let Some(picked) = resp.picked {
                    ui_state.waveform_ui.color_by_corner = picked;
                }
                for (value, option) in &resp.options {
                    let id = if *value {
                        "waveform.color_by_corner"
                    } else {
                        "waveform.color_by_signal"
                    };
                    layout.register_rect(id, option.rect);
                    option.clone().on_hover_text(if *value {
                        "Each corner has its own colour; signals differ by dash style"
                    } else {
                        "Each signal has its own colour; corners differ by dash style"
                    });
                }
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
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    dataset: &WaveformDataset,
) {
    if ui_state.waveform_ui.cursors_enabled {
        show_compact_cursor_hud(&mut ui_state.waveform_ui, ui, theme, dataset);
        ui.separator();
    }

    if ui_state.waveform_ui.analysis.show_overview {
        show_overview_strip(
            &mut ui_state.waveform_ui,
            ui,
            &super::wave_chrome(theme),
            layout,
            dataset,
        );
    }

    let avail = ui.available_rect_before_wrap();
    let body_w = avail.width().max(160.0);
    let body_h = avail.height().max(110.0);
    // A phone opens the drawer's tabs as sheets instead.
    let sidebar = ui_state.waveform_ui.show_sidebar && !ui_state.waveform_ui.phone.on;

    if sidebar && body_w < 580.0 {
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
                        let plot_theme =
                            ui_state
                                .waveform_ui
                                .theme_choice
                                .resolve(super::plot_theme_for(
                                    ui_state.theme_id,
                                    ui_state.palette_preset,
                                ));
                        let canvas_out = paint_waveform_canvas(
                            ui,
                            dataset,
                            &mut ui_state.waveform_ui,
                            plot_theme,
                            &super::wave_chrome(theme),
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
                if sidebar {
                    let drawer_w = (body_w * 0.28).clamp(150.0, 196.0);
                    show_side_drawer(ui_state, ui, theme, layout, dataset, drawer_w, body_h);
                    ui.separator();
                }

                let plot_theme = ui_state
                    .waveform_ui
                    .theme_choice
                    .resolve(super::plot_theme_for(
                        ui_state.theme_id,
                        ui_state.palette_preset,
                    ));
                let canvas_out = paint_waveform_canvas(
                    ui,
                    dataset,
                    &mut ui_state.waveform_ui,
                    plot_theme,
                    &super::wave_chrome(theme),
                );
                layout.register_rect("waveform.plot", canvas_out.canvas_rect);
            },
        );
    }
}

/// The viewer with all its panes, as an export shows them, even where a phone shows one.
fn every_pane(
    wf: &crate::waveform::state::WaveformUiState,
) -> std::borrow::Cow<'_, crate::waveform::state::WaveformUiState> {
    // A phone shows one pane, with the axis labels inside; a file gets the
    // whole view with the labels outside.
    if !wf.phone.on {
        return std::borrow::Cow::Borrowed(wf);
    }
    let mut all = wf.clone();
    all.phone.on = false;
    std::borrow::Cow::Owned(all)
}

pub(crate) fn export_active_plot_svg(ui_state: &mut LunarSchemUi) {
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
        .resolve(super::plot_theme_for(
            ui_state.theme_id,
            ui_state.palette_preset,
        ));
    let Some(mut spec) = build_active_plot_spec(
        dataset,
        &every_pane(&ui_state.waveform_ui),
        EXPORT_WIDTH,
        EXPORT_HEIGHT,
        plot_theme,
    ) else {
        ui_state.report_error("No traces selected to export.".to_owned());
        return;
    };
    drop_reference_traces(&mut spec, dataset.plots.len());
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
            ui_state.report_error(format!("Failed to export SVG: {err}"));
        }
    }
}

pub(crate) fn export_active_plot_png(ui_state: &mut LunarSchemUi) {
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
        .resolve(super::plot_theme_for(
            ui_state.theme_id,
            ui_state.palette_preset,
        ));
    let Some(mut spec) = build_active_plot_spec(
        dataset,
        &every_pane(&ui_state.waveform_ui),
        EXPORT_WIDTH,
        EXPORT_HEIGHT,
        plot_theme,
    ) else {
        ui_state.report_error("No traces selected to export.".to_owned());
        return;
    };
    drop_reference_traces(&mut spec, dataset.plots.len());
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
            ui_state.report_error(format!("Failed to export PNG: {err}"));
        }
    }
}

/// The previous-run reference lives outside the dataset, so exports leave it out.
fn drop_reference_traces(spec: &mut lunarwave::PlotSpec, plot_count: usize) {
    for pane in &mut spec.panes {
        pane.traces
            .retain(|t| t.plot_index.is_none_or(|idx| idx < plot_count));
    }
}

fn show_shortcuts_overlay(ui_state: &mut LunarSchemUi, ui: &egui::Ui, theme: &UiTheme) {
    if !ui_state.waveform_ui.extras.show_shortcuts_help {
        return;
    }
    let ctx = ui.ctx();
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 32.0).clamp(240.0, 520.0);
    let max_h = (screen.height() - 140.0).max(160.0);
    let chrome = super::wave_chrome(theme);
    let shown = Overlay::centred(egui::Id::new("waveform_shortcuts_help"), screen)
        .backdrop(true)
        .show(ctx, theme, |ui| {
            ui.set_max_width(max_w);
            egui::ScrollArea::vertical()
                .id_salt("waveform_shortcuts_scroll")
                .max_height(max_h)
                .show(ui, |ui| {
                    show_shortcuts_help_contents(ui, &chrome);
                });
            ui.add_space(8.0);
            UiButton::new()
                .label("Close")
                .variant(ButtonVariant::Primary)
                .show(ui, theme)
                .clicked()
        });
    if shown.inner || shown.clicked_outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui_state.waveform_ui.extras.show_shortcuts_help = false;
    }
}
