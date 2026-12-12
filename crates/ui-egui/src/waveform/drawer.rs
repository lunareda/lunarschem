// SPDX-License-Identifier: GPL-3.0-or-later
//! Auto-height cursor HUD strip and collapsible `Signals | Stats` side drawer for FerroWave.

use egui::RichText;
use ferroschem_waveform::{
    SignalData, WaveformDataset, analyze_bode, compute_stats, evaluate_cursors,
    evaluate_multi_plot_cursors, format_si, resolve_trace_signal,
};

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::search_box::SearchBox;
use crate::style::theme::UiTheme;
use crate::style::typography::{section_heading_style, small_mono_font_id};
use crate::waveform::state::{WaveformSideTab, WaveformUiState};

pub(crate) fn show_compact_cursor_hud(
    wf: &WaveformUiState,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    dataset: &WaveformDataset,
) {
    let active_idx = wf
        .active_plot_idx
        .min(dataset.plots.len().saturating_sub(1));
    let Some(plot) = dataset.plots.get(active_idx) else {
        return;
    };
    let x_unit = plot.x_signal().map_or("", |s| s.unit.as_str());
    let overlay_plots = wf.effective_overlay_plots(dataset);
    let multi_corner = overlay_plots.len() > 1;

    let readout = if multi_corner {
        let mut owned_multi: Vec<(String, String, Vec<f64>, Vec<f64>)> = Vec::new();
        for pane in &wf.panes {
            for tr in &pane.traces {
                for &p_idx in &overlay_plots {
                    if let Some(src_plot) = dataset.plots.get(p_idx)
                        && let Some(src_xs) = src_plot.x_values()
                        && let Ok(sig) = resolve_trace_signal(src_plot, &tr.expr)
                        && let SignalData::Real(ys) = sig.data
                    {
                        let label =
                            format!("{} [{}]", tr.display_name(), src_plot.display_label(p_idx));
                        owned_multi.push((label, sig.unit, src_xs, ys));
                    }
                }
            }
        }
        let multi_refs: Vec<(&str, &str, &[f64], &[f64])> = owned_multi
            .iter()
            .map(|(n, u, sx, sy)| (n.as_str(), u.as_str(), sx.as_slice(), sy.as_slice()))
            .collect();
        evaluate_multi_plot_cursors(&multi_refs, wf.cursor_a, wf.cursor_b)
    } else {
        let Some(xs) = plot.x_values() else {
            return;
        };
        let mut real_traces: Vec<(&str, &str, &[f64])> = Vec::new();
        let mut owned_resolved = Vec::new();
        for pane in &wf.panes {
            for tr in &pane.traces {
                if let Ok(sig) = resolve_trace_signal(plot, &tr.expr)
                    && let SignalData::Real(ys) = sig.data
                {
                    owned_resolved.push((tr.display_name().to_owned(), sig.unit, ys));
                }
            }
        }
        for (name, unit, ys) in &owned_resolved {
            real_traces.push((name.as_str(), unit.as_str(), ys.as_slice()));
        }
        evaluate_cursors(&xs, &real_traces, wf.cursor_a, wf.cursor_b)
    };
    let hud_font = small_mono_font_id(ui);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!(
                "A: {}  B: {}  ΔX: {}",
                format_si(readout.cursor_a, x_unit, 3),
                format_si(readout.cursor_b, x_unit, 3),
                format_si(readout.delta_x, x_unit, 3),
            ))
            .font(hud_font.clone())
            .color(theme.text_primary),
        );
        if let Some(inv) = readout.inv_delta_x
            && x_unit.eq_ignore_ascii_case("s")
        {
            ui.label(
                RichText::new(format!("1/ΔX: {}", format_si(inv, "Hz", 3)))
                    .font(hud_font.clone())
                    .color(theme.accent),
            );
        }
        let max_traces = if multi_corner { 6 } else { 3 };
        for tr in readout.traces.iter().take(max_traces) {
            if let (Some(va), Some(vb), Some(dy)) = (tr.value_a, tr.value_b, tr.delta_y) {
                ui.label(
                    RichText::new(format!(
                        "{} [A={} B={} Δ={}]",
                        tr.name,
                        format_si(va, &tr.unit, 3),
                        format_si(vb, &tr.unit, 3),
                        format_si(dy, &tr.unit, 3),
                    ))
                    .font(hud_font.clone())
                    .color(theme.text_muted),
                );
            }
        }
    });
}

pub(crate) fn show_side_drawer(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    dataset: &WaveformDataset,
    drawer_w: f32,
    drawer_h: f32,
) {
    let active_idx = ui_state
        .waveform_ui
        .active_plot_idx
        .min(dataset.plots.len().saturating_sub(1));
    let Some(plot) = dataset.plots.get(active_idx) else {
        return;
    };
    let resp = ui.vertical(|ui| {
        ui.set_width(drawer_w);
        ui.set_height(drawer_h);
        ui.horizontal(|ui| {
            if ui
                .selectable_label(
                    ui_state.waveform_ui.sidebar_tab == WaveformSideTab::Signals,
                    "Signals",
                )
                .clicked()
            {
                ui_state.waveform_ui.sidebar_tab = WaveformSideTab::Signals;
            }
            if ui
                .selectable_label(
                    ui_state.waveform_ui.sidebar_tab == WaveformSideTab::Measurements,
                    "Stats",
                )
                .clicked()
            {
                ui_state.waveform_ui.sidebar_tab = WaveformSideTab::Measurements;
            }
        });
        ui.separator();

        match ui_state.waveform_ui.sidebar_tab {
            WaveformSideTab::Signals => {
                SearchBox::new(&mut ui_state.waveform_ui.signal_filter)
                    .hint("Filter signals...")
                    .width((drawer_w - 8.0).max(80.0))
                    .show(ui, theme);
                let query = ui_state
                    .waveform_ui
                    .signal_filter
                    .trim()
                    .to_ascii_lowercase();
                egui::ScrollArea::vertical()
                    .id_salt("waveform_signal_list")
                    .max_height((drawer_h - 60.0).max(40.0))
                    .show(ui, |ui| {
                        for sig in plot.signals.iter().skip(1) {
                            if !query.is_empty() && !sig.name.to_ascii_lowercase().contains(&query)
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
            }
            WaveformSideTab::Measurements => {
                show_measurements_drawer(&ui_state.waveform_ui, ui, theme, dataset, drawer_h);
            }
        }
    });
    layout.register_rect("waveform.side_drawer", resp.response.rect);
}

fn show_measurements_drawer(
    wf: &WaveformUiState,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    dataset: &WaveformDataset,
    body_h: f32,
) {
    let overlay_plots = wf.effective_overlay_plots(dataset);
    let multi_corner = overlay_plots.len() > 1;
    egui::ScrollArea::vertical()
        .id_salt("waveform_measurements_drawer")
        .max_height((body_h - 36.0).max(40.0))
        .show(ui, |ui| {
            for pane in &wf.panes {
                for tr in &pane.traces {
                    for &p_idx in &overlay_plots {
                        let Some(src_plot) = dataset.plots.get(p_idx) else {
                            continue;
                        };
                        let Some(xs) = src_plot.x_values() else {
                            continue;
                        };
                        let Ok(sig) = resolve_trace_signal(src_plot, &tr.expr) else {
                            continue;
                        };
                        let label = if multi_corner {
                            format!("{} [{}]", tr.display_name(), src_plot.display_label(p_idx))
                        } else {
                            tr.display_name().to_owned()
                        };
                        ui.label(
                            RichText::new(label)
                                .text_style(section_heading_style())
                                .color(theme.accent),
                        );
                        let stats_font = small_mono_font_id(ui);
                        match &sig.data {
                            SignalData::Real(ys) => {
                                if let Some(stats) = compute_stats(&xs, ys, wf.x_range) {
                                    ui.label(
                                        RichText::new(format!(
                                            "min: {}\nmax: {}\npp:  {}\navg: {}\nrms: {}",
                                            format_si(stats.min, &sig.unit, 3),
                                            format_si(stats.max, &sig.unit, 3),
                                            format_si(stats.peak_to_peak, &sig.unit, 3),
                                            format_si(stats.mean, &sig.unit, 3),
                                            format_si(stats.rms, &sig.unit, 3),
                                        ))
                                        .font(stats_font.clone())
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
                                            "DC:   {:.2} dB\n-3dB: {}\nUGBW: {}\nPM:   {}",
                                            bode.passband_gain_db, bw, ug, pm,
                                        ))
                                        .font(stats_font.clone())
                                        .color(theme.text_muted),
                                    );
                                }
                            }
                            SignalData::Digital(_) => {}
                        }
                        ui.add_space(4.0);
                    }
                }
            }
        });
}
