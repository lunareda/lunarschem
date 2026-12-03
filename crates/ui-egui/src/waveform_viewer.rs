// SPDX-License-Identifier: GPL-3.0-or-later
//! Reusable interactive FerroWave Waveform Viewer (`DockedBottom`, `Floating`,
//! and `FullPage`) with multi-pane trace stacking, Bode Mag+Phase, dual A/B
//! cursors, live measurement tables, and `.raw` / SVG / PNG export.

use egui::{Align, Frame, Id, Layout, Margin, Rect, RichText, Stroke, Vec2};
use ferroschem_waveform::{
    Plot, ScaleMode, SignalData, WaveformDataset, analyze_bode, compute_stats, evaluate_cursors,
    format_si, render_plot_png, render_plot_svg,
};

use crate::app::FerroSchemUi;
use crate::icons::{IconId, icon_button, icon_label_button};
use crate::tabs::suggested_spice_name;
use crate::theme::UiTheme;
use crate::types::{ShellLayoutSnapshot, WaveformViewMode};
use crate::waveform_paint::{build_active_plot_spec, paint_waveform_canvas, plot_theme_for};

const DEFAULT_DOCKED_HEIGHT: f32 = 250.0;
const MIN_DOCKED_HEIGHT: f32 = 160.0;
const MAX_DOCKED_HEIGHT: f32 = 540.0;
const EXPORT_WIDTH: u32 = 1280;
const EXPORT_HEIGHT: u32 = 720;

/// One stacked vertical pane inside [`WaveformUiState`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WaveformPaneConfig {
    pub title: Option<String>,
    pub traces: Vec<String>,
}

/// Per-tab interactive waveform viewer state.
#[derive(Debug, Clone)]
pub struct WaveformUiState {
    pub mode: WaveformViewMode,
    pub docked_height: f32,
    pub active_plot_idx: usize,
    pub panes: Vec<WaveformPaneConfig>,
    pub x_range: Option<(f64, f64)>,
    pub x_scale_override: Option<ScaleMode>,
    pub show_grid: bool,
    pub show_legend: bool,
    pub cursors_enabled: bool,
    pub cursor_a: f64,
    pub cursor_b: f64,
    pub dragging_cursor: Option<&'static str>,
    pub box_zoom_start: Option<egui::Pos2>,
    pub show_signal_sidebar: bool,
    pub show_measurements: bool,
    pub signal_filter: String,
    pub dataset_revision: Option<u64>,
}

impl Default for WaveformUiState {
    fn default() -> Self {
        Self {
            mode: WaveformViewMode::Closed,
            docked_height: DEFAULT_DOCKED_HEIGHT,
            active_plot_idx: 0,
            panes: Vec::new(),
            x_range: None,
            x_scale_override: None,
            show_grid: true,
            show_legend: true,
            cursors_enabled: false,
            cursor_a: 0.0,
            cursor_b: 0.0,
            dragging_cursor: None,
            box_zoom_start: None,
            show_signal_sidebar: true,
            show_measurements: true,
            signal_filter: String::new(),
            dataset_revision: None,
        }
    }
}

impl WaveformUiState {
    /// Reconcile panes, active plot index, and default cursors with `dataset`.
    pub fn reconcile_dataset(&mut self, dataset: &WaveformDataset, revision: u64) {
        if dataset.plots.is_empty() {
            self.panes.clear();
            self.active_plot_idx = 0;
            self.dataset_revision = Some(revision);
            return;
        }
        if self.active_plot_idx >= dataset.plots.len() {
            self.active_plot_idx = dataset
                .plots
                .iter()
                .position(|p| p.point_count() > 1)
                .unwrap_or(0);
        }
        let Some(plot) = dataset.plots.get(self.active_plot_idx) else {
            return;
        };

        // Prune trace names that no longer exist in the active plot.
        for pane in &mut self.panes {
            pane.traces
                .retain(|name| plot.signal_by_name(name).is_some());
        }
        self.panes.retain(|p| !p.traces.is_empty());

        if self.dataset_revision != Some(revision) {
            if self.panes.is_empty() {
                self.seed_default_traces(plot);
            }
            self.x_range = None;
            self.reset_cursors_to_plot(plot);
            self.dataset_revision = Some(revision);
        }
    }

    /// Seed up to 3 sensible non-X voltage/first signals from `plot`.
    pub fn seed_default_traces(&mut self, plot: &Plot) {
        let mut selected: Vec<String> = plot
            .signals
            .iter()
            .skip(1)
            .filter(|s| s.name.to_ascii_lowercase().starts_with("v("))
            .take(3)
            .map(|s| s.name.clone())
            .collect();
        if selected.is_empty() {
            selected = plot
                .signals
                .iter()
                .skip(1)
                .take(3)
                .map(|s| s.name.clone())
                .collect();
        }
        self.panes.clear();
        if !selected.is_empty() {
            self.panes.push(WaveformPaneConfig {
                title: None,
                traces: selected,
            });
        }
    }

    /// Position dual A/B cursors at 25% and 75% of `plot`'s X axis.
    pub fn reset_cursors_to_plot(&mut self, plot: &Plot) {
        let Some(xs) = plot.x_values() else {
            return;
        };
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for &x in &xs {
            if x.is_finite() {
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
        if lo.is_finite() && hi.is_finite() && hi > lo {
            let effective_scale = self.x_scale_override.unwrap_or(plot.default_x_scale);
            if effective_scale == ScaleMode::Log10 && lo > 0.0 {
                let l0 = lo.log10();
                let l1 = hi.log10();
                self.cursor_a = 10_f64.powf(l0 + 0.25 * (l1 - l0));
                self.cursor_b = 10_f64.powf(l0 + 0.75 * (l1 - l0));
            } else {
                self.cursor_a = lo + 0.25 * (hi - lo);
                self.cursor_b = lo + 0.75 * (hi - lo);
            }
        }
    }

    /// Toggle `signal_name` in the last pane, or add it into a brand-new pane when `new_pane`.
    pub fn toggle_trace(&mut self, signal_name: &str, new_pane: bool) {
        if new_pane {
            self.panes.push(WaveformPaneConfig {
                title: None,
                traces: vec![signal_name.to_owned()],
            });
            return;
        }
        for pane in &mut self.panes {
            if let Some(pos) = pane
                .traces
                .iter()
                .position(|t| t.eq_ignore_ascii_case(signal_name))
            {
                pane.traces.remove(pos);
                self.panes.retain(|p| !p.traces.is_empty());
                return;
            }
        }
        if let Some(last) = self.panes.last_mut() {
            last.traces.push(signal_name.to_owned());
        } else {
            self.panes.push(WaveformPaneConfig {
                title: None,
                traces: vec![signal_name.to_owned()],
            });
        }
    }

    /// Check whether `signal_name` is currently plotted in any pane.
    #[must_use]
    pub fn contains_trace(&self, signal_name: &str) -> bool {
        self.panes
            .iter()
            .any(|p| p.traces.iter().any(|t| t.eq_ignore_ascii_case(signal_name)))
    }

    /// Add `signal_name` to its own dedicated stacked pane (even if plotted elsewhere).
    pub fn add_pane_for(&mut self, signal_name: &str) {
        self.panes.push(WaveformPaneConfig {
            title: None,
            traces: vec![signal_name.to_owned()],
        });
    }
}

/// Render the docked bottom waveform drawer (`TopBottomPanel::bottom`).
pub fn show_waveform_docked(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    if ui_state.waveform_ui.mode != WaveformViewMode::DockedBottom {
        return;
    }
    let height = ui_state
        .waveform_ui
        .docked_height
        .clamp(MIN_DOCKED_HEIGHT, MAX_DOCKED_HEIGHT);
    let resp = egui::TopBottomPanel::bottom("waveform_docked_panel")
        .resizable(true)
        .default_height(height)
        .min_height(MIN_DOCKED_HEIGHT)
        .max_height(MAX_DOCKED_HEIGHT)
        .frame(
            Frame::new()
                .fill(theme.surface_base)
                .stroke(Stroke::new(1.0_f32, theme.border_subtle))
                .inner_margin(Margin::same(8)),
        )
        .show(ctx, |ui| {
            show_waveform_contents(ui_state, ui, theme, layout);
        });
    ui_state.waveform_ui.docked_height = resp
        .response
        .rect
        .height()
        .clamp(MIN_DOCKED_HEIGHT, MAX_DOCKED_HEIGHT);
    layout.waveform_rect = Some(resp.response.rect);
}

/// Render the floating draggable waveform viewer (`egui::Window`).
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
    let default_w = (canvas_rect.width() * 0.72).clamp(440.0, 960.0);
    let default_h = (canvas_rect.height() * 0.52).clamp(280.0, 560.0);
    let mut open = true;
    let win = egui::Window::new("FerroWave — Waveform Viewer")
        .id(Id::new("waveform_floating_window"))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size(Vec2::new(default_w, default_h))
        .default_pos(egui::Pos2::new(
            canvas_rect.center().x - default_w * 0.5,
            canvas_rect.bottom() - default_h - 16.0,
        ))
        .frame(theme.card_frame())
        .show(ctx, |ui| {
            show_waveform_contents(ui_state, ui, theme, layout);
        });
    if !open {
        ui_state.waveform_ui.mode = WaveformViewMode::Closed;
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
            show_plot_body_and_footer(ui_state, ui, theme, layout, plot);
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
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("FerroWave").strong().color(theme.accent));
        if stale {
            ui.label(
                RichText::new("Stale (schematic edited)")
                    .small()
                    .color(theme.danger),
            );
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
                .selected_text(cur_label)
                .show_ui(ui, |ui| {
                    for (idx, plot) in ds.plots.iter().enumerate() {
                        let label = format!("{} ({} pts)", plot.plot_name, plot.point_count());
                        if ui
                            .selectable_value(&mut ui_state.waveform_ui.active_plot_idx, idx, label)
                            .clicked()
                        {
                            ui_state.waveform_ui.panes.clear();
                            ui_state.waveform_ui.seed_default_traces(plot);
                            ui_state.waveform_ui.x_range = None;
                            ui_state.waveform_ui.reset_cursors_to_plot(plot);
                        }
                    }
                });
            layout.register("waveform.plot_select");
        }

        ui.separator();

        if icon_label_button(ui, IconId::Maximize, "Fit", false, theme.text_primary).clicked() {
            ui_state.waveform_ui.x_range = None;
        }
        layout.register("waveform.fit");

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

        if ui
            .selectable_label(ui_state.waveform_ui.show_grid, "Grid")
            .clicked()
        {
            ui_state.waveform_ui.show_grid = !ui_state.waveform_ui.show_grid;
        }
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
            .selectable_label(ui_state.waveform_ui.show_signal_sidebar, "Signals")
            .clicked()
        {
            ui_state.waveform_ui.show_signal_sidebar = !ui_state.waveform_ui.show_signal_sidebar;
        }
        layout.register("waveform.sidebar");

        if ui
            .selectable_label(ui_state.waveform_ui.show_measurements, "Stats")
            .clicked()
        {
            ui_state.waveform_ui.show_measurements = !ui_state.waveform_ui.show_measurements;
        }
        layout.register("waveform.stats");

        if ui.small_button("+ Pane").clicked()
            && let Some(ds) = dataset
            && let Some(plot) = ds.plots.get(ui_state.waveform_ui.active_plot_idx)
            && let Some(first_sig) = plot.signals.get(1)
        {
            ui_state.waveform_ui.add_pane_for(&first_sig.name);
        }
        layout.register("waveform.add_pane");

        if dataset.is_some() {
            ui.separator();
            if ui.small_button("SVG").clicked() {
                export_active_plot_svg(ui_state);
            }
            layout.register("waveform.export_svg");

            if ui.small_button("PNG").clicked() {
                export_active_plot_png(ui_state);
            }
            layout.register("waveform.export_png");

            if ui.small_button(".raw").clicked() {
                ui_state.request_export_raw();
            }
            layout.register("waveform.export_raw");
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
                ui_state.waveform_ui.mode = WaveformViewMode::Closed;
            }
            layout.register("waveform.close");

            let full_sel = ui_state.waveform_ui.mode == WaveformViewMode::FullPage;
            if icon_label_button(ui, IconId::ExpandFull, "Full", full_sel, theme.text_primary)
                .clicked()
            {
                ui_state.waveform_ui.mode = WaveformViewMode::FullPage;
            }
            layout.register("waveform.mode.full");

            let float_sel = ui_state.waveform_ui.mode == WaveformViewMode::Floating;
            if icon_label_button(
                ui,
                IconId::WindowFloat,
                "Float",
                float_sel,
                theme.text_primary,
            )
            .clicked()
            {
                ui_state.waveform_ui.mode = WaveformViewMode::Floating;
            }
            layout.register("waveform.mode.floating");

            let docked_sel = ui_state.waveform_ui.mode == WaveformViewMode::DockedBottom;
            if icon_label_button(
                ui,
                IconId::DockBottom,
                "Docked",
                docked_sel,
                theme.text_primary,
            )
            .clicked()
            {
                ui_state.waveform_ui.mode = WaveformViewMode::DockedBottom;
            }
            layout.register("waveform.mode.docked");
        });
    });
}

fn show_plot_body_and_footer(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    plot: &Plot,
) {
    let footer_h = if ui_state.waveform_ui.cursors_enabled || ui_state.waveform_ui.show_measurements
    {
        if ui_state.waveform_ui.mode == WaveformViewMode::FullPage {
            132.0
        } else {
            72.0
        }
    } else {
        0.0
    };
    let body_h = (ui.available_height() - footer_h - 10.0).max(96.0);

    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), body_h),
        Layout::left_to_right(Align::Min),
        |ui| {
            if ui_state.waveform_ui.show_signal_sidebar {
                ui.vertical(|ui| {
                    ui.set_width(176.0);
                    ui.set_height(body_h);
                    ui.add(
                        egui::TextEdit::singleline(&mut ui_state.waveform_ui.signal_filter)
                            .hint_text("Filter signals...")
                            .desired_width(168.0),
                    );
                    let query = ui_state
                        .waveform_ui
                        .signal_filter
                        .trim()
                        .to_ascii_lowercase();
                    egui::ScrollArea::vertical()
                        .id_salt("waveform_signal_list")
                        .max_height((body_h - 28.0).max(40.0))
                        .show(ui, |ui| {
                            for sig in plot.signals.iter().skip(1) {
                                if !query.is_empty()
                                    && !sig.name.to_ascii_lowercase().contains(&query)
                                {
                                    continue;
                                }
                                let active = ui_state.waveform_ui.contains_trace(&sig.name);
                                ui.horizontal(|ui| {
                                    if ui.selectable_label(active, &sig.name).clicked() {
                                        let shift = ui.input(|i| i.modifiers.shift);
                                        ui_state.waveform_ui.toggle_trace(&sig.name, shift);
                                    }
                                    if ui
                                        .small_button("+")
                                        .on_hover_text("Add to new stacked pane")
                                        .clicked()
                                    {
                                        ui_state.waveform_ui.add_pane_for(&sig.name);
                                    }
                                });
                                layout.register(format!("waveform.sig.{}", sig.name));
                            }
                        });
                });
                ui.separator();
            }

            let plot_theme = plot_theme_for(ui_state.theme_id, ui_state.palette_preset);
            let _canvas_out =
                paint_waveform_canvas(ui, plot, &mut ui_state.waveform_ui, plot_theme, theme);
        },
    );

    if footer_h > 0.0 {
        ui.separator();
        show_cursor_and_measurement_footer(ui_state, ui, theme, plot);
    }
}

fn show_cursor_and_measurement_footer(
    ui_state: &FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    plot: &Plot,
) {
    let Some(xs) = plot.x_values() else {
        return;
    };
    let x_unit = plot.x_signal().map_or("", |s| s.unit.as_str());

    if ui_state.waveform_ui.cursors_enabled {
        let mut real_traces: Vec<(&str, &str, &[f64])> = Vec::new();
        for pane in &ui_state.waveform_ui.panes {
            for sig_name in &pane.traces {
                if let Some((_, sig)) = plot.signal_by_name(sig_name)
                    && let SignalData::Real(ys) = &sig.data
                {
                    real_traces.push((sig.name.as_str(), sig.unit.as_str(), ys.as_slice()));
                }
            }
        }
        let readout = evaluate_cursors(
            &xs,
            &real_traces,
            ui_state.waveform_ui.cursor_a,
            ui_state.waveform_ui.cursor_b,
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!(
                    "A: {}   B: {}   ΔX: {}",
                    format_si(readout.cursor_a, x_unit, 3),
                    format_si(readout.cursor_b, x_unit, 3),
                    format_si(readout.delta_x, x_unit, 3),
                ))
                .small()
                .monospace()
                .color(theme.text_primary),
            );
            if let Some(inv) = readout.inv_delta_x
                && x_unit.eq_ignore_ascii_case("s")
            {
                ui.label(
                    RichText::new(format!("1/ΔX: {}", format_si(inv, "Hz", 3)))
                        .small()
                        .monospace()
                        .color(theme.accent),
                );
            }
            for tr in readout.traces.iter().take(4) {
                if let (Some(va), Some(vb), Some(dy)) = (tr.value_a, tr.value_b, tr.delta_y) {
                    ui.label(
                        RichText::new(format!(
                            "{} [A={} B={} Δ={}]",
                            tr.name,
                            format_si(va, &tr.unit, 3),
                            format_si(vb, &tr.unit, 3),
                            format_si(dy, &tr.unit, 3),
                        ))
                        .small()
                        .monospace()
                        .color(theme.text_muted),
                    );
                }
            }
        });
    }

    if ui_state.waveform_ui.show_measurements {
        let max_stats_h = if ui_state.waveform_ui.mode == WaveformViewMode::FullPage {
            92.0
        } else {
            46.0
        };
        egui::ScrollArea::vertical()
            .id_salt("waveform_measurements_table")
            .max_height(max_stats_h)
            .show(ui, |ui| {
                for pane in &ui_state.waveform_ui.panes {
                    for sig_name in &pane.traces {
                        let Some((_, sig)) = plot.signal_by_name(sig_name) else {
                            continue;
                        };
                        match &sig.data {
                            SignalData::Real(ys) => {
                                if let Some(stats) =
                                    compute_stats(&xs, ys, ui_state.waveform_ui.x_range)
                                {
                                    ui.label(
                                        RichText::new(format!(
                                            "{}: min={}  max={}  pp={}  mean={}  rms={}",
                                            sig.name,
                                            format_si(stats.min, &sig.unit, 3),
                                            format_si(stats.max, &sig.unit, 3),
                                            format_si(stats.peak_to_peak, &sig.unit, 3),
                                            format_si(stats.mean, &sig.unit, 3),
                                            format_si(stats.rms, &sig.unit, 3),
                                        ))
                                        .small()
                                        .monospace()
                                        .color(theme.text_muted),
                                    );
                                }
                            }
                            SignalData::Complex(cs) => {
                                if let Some(bode) = analyze_bode(&xs, cs) {
                                    let bw = bode
                                        .cutoff_3db_hz
                                        .map_or_else(|| "—".to_owned(), |f| format_si(f, "Hz", 3));
                                    let ug = bode
                                        .unity_gain_hz
                                        .map_or_else(|| "—".to_owned(), |f| format_si(f, "Hz", 3));
                                    let pm = bode
                                        .phase_margin_deg
                                        .map_or_else(|| "—".to_owned(), |p| format!("{p:.1}°"));
                                    ui.label(
                                        RichText::new(format!(
                                            "{}: passband={:.2} dB  -3dB BW={}  UGBW={}  PM={}",
                                            sig.name, bode.passband_gain_db, bw, ug, pm,
                                        ))
                                        .small()
                                        .monospace()
                                        .color(theme.text_muted),
                                    );
                                }
                            }
                            SignalData::Digital(_) => {}
                        }
                    }
                }
            });
    }
}

fn export_active_plot_svg(ui_state: &mut FerroSchemUi) {
    let Some(dataset) = ui_state.session.sim_dataset() else {
        return;
    };
    let Some(plot) = dataset.plots.get(ui_state.waveform_ui.active_plot_idx) else {
        return;
    };
    let plot_theme = plot_theme_for(ui_state.theme_id, ui_state.palette_preset);
    let Some(spec) = build_active_plot_spec(
        plot,
        &ui_state.waveform_ui,
        EXPORT_WIDTH,
        EXPORT_HEIGHT,
        plot_theme,
    ) else {
        ui_state.last_command_error = Some("No traces selected to export.".to_owned());
        return;
    };
    match render_plot_svg(plot, &spec) {
        Ok(svg) => {
            let base = suggested_spice_name(ui_state.session.document_name.as_deref());
            let stem = base.strip_suffix(".cir").unwrap_or(&base);
            ui_state.queue_export_plot_image(
                format!("{stem}_waveform.svg"),
                "image/svg+xml",
                svg.into_bytes(),
            );
        }
        Err(err) => {
            ui_state.last_command_error = Some(format!("SVG export failed: {err}"));
        }
    }
}

fn export_active_plot_png(ui_state: &mut FerroSchemUi) {
    let Some(dataset) = ui_state.session.sim_dataset() else {
        return;
    };
    let Some(plot) = dataset.plots.get(ui_state.waveform_ui.active_plot_idx) else {
        return;
    };
    let plot_theme = plot_theme_for(ui_state.theme_id, ui_state.palette_preset);
    let Some(spec) = build_active_plot_spec(
        plot,
        &ui_state.waveform_ui,
        EXPORT_WIDTH,
        EXPORT_HEIGHT,
        plot_theme,
    ) else {
        ui_state.last_command_error = Some("No traces selected to export.".to_owned());
        return;
    };
    match render_plot_png(plot, &spec) {
        Ok(png) => {
            let base = suggested_spice_name(ui_state.session.document_name.as_deref());
            let stem = base.strip_suffix(".cir").unwrap_or(&base);
            ui_state.queue_export_plot_image(format!("{stem}_waveform.png"), "image/png", png);
        }
        Err(err) => {
            ui_state.last_command_error = Some(format!("PNG export failed: {err}"));
        }
    }
}
