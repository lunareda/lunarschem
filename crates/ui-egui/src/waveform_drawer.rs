// SPDX-License-Identifier: GPL-3.0-or-later
//! Auto-height cursor HUD strip and collapsible `Signals | Stats` side drawer for FerroWave.

use egui::RichText;
use ferroschem_waveform::{
    Plot, SignalData, analyze_bode, compute_stats, evaluate_cursors, format_si,
    resolve_trace_signal,
};

use crate::app::FerroSchemUi;
use crate::theme::UiTheme;
use crate::types::ShellLayoutSnapshot;
use crate::waveform_state::{WaveformSideTab, WaveformUiState};

pub(crate) fn show_compact_cursor_hud(
    wf: &WaveformUiState,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    plot: &Plot,
) {
    let Some(xs) = plot.x_values() else {
        return;
    };
    let x_unit = plot.x_signal().map_or("", |s| s.unit.as_str());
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
    let readout = evaluate_cursors(&xs, &real_traces, wf.cursor_a, wf.cursor_b);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!(
                "A: {}  B: {}  ΔX: {}",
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
        for tr in readout.traces.iter().take(3) {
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

pub(crate) fn show_side_drawer(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    plot: &Plot,
    drawer_w: f32,
    drawer_h: f32,
) {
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
                ui.add(
                    egui::TextEdit::singleline(&mut ui_state.waveform_ui.signal_filter)
                        .hint_text("Filter signals...")
                        .desired_width((drawer_w - 8.0).max(80.0)),
                );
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
                show_measurements_drawer(&ui_state.waveform_ui, ui, theme, plot, drawer_h);
            }
        }
    });
    layout.register_rect("waveform.side_drawer", resp.response.rect);
}

fn show_measurements_drawer(
    wf: &WaveformUiState,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    plot: &Plot,
    body_h: f32,
) {
    let Some(xs) = plot.x_values() else {
        return;
    };
    egui::ScrollArea::vertical()
        .id_salt("waveform_measurements_drawer")
        .max_height((body_h - 36.0).max(40.0))
        .show(ui, |ui| {
            for pane in &wf.panes {
                for tr in &pane.traces {
                    let Ok(sig) = resolve_trace_signal(plot, &tr.expr) else {
                        continue;
                    };
                    let label = tr.display_name();
                    ui.label(RichText::new(label).strong().small().color(theme.accent));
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
                                        "DC:   {:.2} dB\n-3dB: {}\nUGBW: {}\nPM:   {}",
                                        bode.passband_gain_db, bw, ug, pm,
                                    ))
                                    .small()
                                    .monospace()
                                    .color(theme.text_muted),
                                );
                            }
                        }
                        SignalData::Digital(_) => {}
                    }
                    ui.add_space(4.0);
                }
            }
        });
}
