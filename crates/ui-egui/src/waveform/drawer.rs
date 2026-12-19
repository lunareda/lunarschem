// SPDX-License-Identifier: GPL-3.0-or-later
//! Auto-height cursor HUD strip and collapsible `Signals | Stats` side drawer for FerroWave.

use egui::RichText;
use ferrowave::{
    SignalData, WaveformDataset, analyze_bode, compute_stats, evaluate_cursors,
    evaluate_multi_plot_cursors, format_si, resolve_trace_signal,
};

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::search_box::SearchBox;
use crate::style::theme::UiTheme;
use crate::style::typography::{section_heading_style, small_mono_font_id};
use crate::waveform::analysis::drawer::{
    TabCtx, show_cursors_tab, show_measure_tab, show_notes_tab, show_spectrum_tab,
};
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
        // The Cursors tab lists every trace and corner; with it open the strip keeps to the
        // cursor positions. Otherwise it stops at three traces so that many corners do not
        // take a quarter of the plot (issue #19).
        let cursors_tab_open = wf.show_sidebar && wf.sidebar_tab == WaveformSideTab::Cursors;
        if !wf.phone.on && !cursors_tab_open {
            const MAX_TRACES: usize = 3;
            let shown = readout
                .traces
                .iter()
                .filter(|tr| tr.value_a.is_some() && tr.value_b.is_some() && tr.delta_y.is_some())
                .count();
            for tr in readout
                .traces
                .iter()
                .filter(|tr| tr.value_a.is_some() && tr.value_b.is_some() && tr.delta_y.is_some())
                .take(MAX_TRACES)
            {
                if let (Some(va), Some(vb), Some(dy)) = (tr.value_a, tr.value_b, tr.delta_y) {
                    ui.label(
                        RichText::new(format!(
                            "{} [A={} B={} Δ={}{}]",
                            tr.name,
                            format_si(va, &tr.unit, 3),
                            format_si(vb, &tr.unit, 3),
                            format_si(dy, &tr.unit, 3),
                            tr.slope.map_or_else(String::new, |m| format!(
                                " slope={}",
                                format_si(m, &format!("{}/{x_unit}", tr.unit), 3)
                            )),
                        ))
                        .font(hud_font.clone())
                        .color(theme.text_muted),
                    );
                }
            }
            if shown > MAX_TRACES {
                ui.label(
                    RichText::new(format!("+{} more in Cursors", shown - MAX_TRACES))
                        .font(hud_font.clone())
                        .color(theme.accent),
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
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (WaveformSideTab::Signals, "Signals"),
                (WaveformSideTab::Measurements, "Stats"),
                (WaveformSideTab::Cursors, "Cursors"),
                (WaveformSideTab::Measure, "Measure"),
                (WaveformSideTab::Spectrum, "Spectrum"),
                (WaveformSideTab::Notes, "Notes"),
            ] {
                if ui
                    .selectable_label(ui_state.waveform_ui.sidebar_tab == tab, label)
                    .clicked()
                {
                    ui_state.waveform_ui.sidebar_tab = tab;
                }
            }
        });
        ui.separator();

        let tab = ui_state.waveform_ui.sidebar_tab;
        show_drawer_tab(
            ui_state, ui, theme, layout, dataset, plot, tab, drawer_w, drawer_h,
        );
    });
    layout.register_rect("waveform.side_drawer", resp.response.rect);
}

/// One tab of the side drawer, `width` by `height`: in the drawer, or in a phone's sheet.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_drawer_tab(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    dataset: &WaveformDataset,
    plot: &ferrowave::Plot,
    tab: WaveformSideTab,
    drawer_w: f32,
    drawer_h: f32,
) {
    match tab {
        WaveformSideTab::Signals => {
            let search = SearchBox::new(&mut ui_state.waveform_ui.signal_filter)
                .hint("Filter signals... (/)")
                .width((drawer_w - 8.0).max(80.0))
                .focus_pending(&mut ui_state.waveform_ui.extras.focus_signal_filter)
                .show(ui, theme);
            layout.register_rect("waveform.signal_filter", search.rect);
            let query = ui_state
                .waveform_ui
                .signal_filter
                .trim()
                .to_ascii_lowercase();
            let names: Vec<&str> = plot
                .signals
                .iter()
                .skip(1)
                .map(|s| s.name.as_str())
                .chain(plot.digital_traces().map(|t| t.name.as_str()))
                .filter(|n| query.is_empty() || n.to_ascii_lowercase().contains(&query))
                .collect();
            let grouped = group_by_hierarchy(&names);
            let ordered: Vec<&str> = grouped
                .iter()
                .flat_map(|(_, m)| m.iter().copied())
                .collect();
            if ordered.is_empty() {
                ui_state.waveform_ui.extras.signal_highlight = 0;
            } else if ui_state.waveform_ui.extras.signal_highlight >= ordered.len() {
                ui_state.waveform_ui.extras.signal_highlight = ordered.len().saturating_sub(1);
            }
            let filter_focused = search.response.has_focus();
            if filter_focused && !ordered.is_empty() {
                let (down, up, shift) = ui.input_mut(|i| {
                    (
                        i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                        i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                        i.modifiers.shift,
                    )
                });
                if down {
                    ui_state.waveform_ui.extras.signal_highlight =
                        (ui_state.waveform_ui.extras.signal_highlight + 1) % ordered.len();
                } else if up {
                    ui_state.waveform_ui.extras.signal_highlight = ui_state
                        .waveform_ui
                        .extras
                        .signal_highlight
                        .checked_sub(1)
                        .unwrap_or(ordered.len() - 1);
                }
                if search.submitted
                    && let Some(&picked) = ordered.get(ui_state.waveform_ui.extras.signal_highlight)
                {
                    let digital = plot.digital_traces().any(|t| t.name == picked);
                    if digital {
                        ui_state.waveform_ui.toggle_digital_trace(picked, shift);
                    } else {
                        ui_state.waveform_ui.toggle_trace(picked, shift);
                    }
                }
            }
            let highlighted_name = filter_focused
                .then(|| {
                    ordered
                        .get(ui_state.waveform_ui.extras.signal_highlight)
                        .copied()
                })
                .flatten();
            egui::ScrollArea::vertical()
                .id_salt("waveform_signal_list")
                .max_height((drawer_h - 60.0).max(40.0))
                .show(ui, |ui| {
                    for (group, members) in grouped {
                        if group.is_empty() {
                            for name in members {
                                let hl = highlighted_name == Some(name);
                                signal_row(&mut ui_state.waveform_ui, ui, layout, plot, name, hl);
                            }
                        } else {
                            egui::CollapsingHeader::new(group)
                                .id_salt(("waveform_sig_group", group))
                                .default_open(true)
                                .show(ui, |ui| {
                                    for name in members {
                                        let hl = highlighted_name == Some(name);
                                        signal_row(
                                            &mut ui_state.waveform_ui,
                                            ui,
                                            layout,
                                            plot,
                                            name,
                                            hl,
                                        );
                                    }
                                });
                        }
                    }
                });
        }
        WaveformSideTab::Measurements => {
            show_measurements_drawer(&ui_state.waveform_ui, ui, theme, dataset, drawer_h);
        }
        tab => {
            let chrome = super::wave_chrome(theme);
            let ctx = TabCtx {
                theme: &chrome,
                dataset,
                width: drawer_w,
                height: drawer_h,
            };
            let wf = &mut ui_state.waveform_ui;
            match tab {
                WaveformSideTab::Cursors => show_cursors_tab(wf, ui, &ctx, layout),
                WaveformSideTab::Measure => show_measure_tab(wf, ui, &ctx, layout),
                WaveformSideTab::Spectrum => show_spectrum_tab(wf, ui, &ctx, layout),
                _ => show_notes_tab(wf, ui, &ctx, layout),
            }
        }
    }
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

fn signal_row(
    wf: &mut WaveformUiState,
    ui: &mut egui::Ui,
    layout: &mut ShellLayoutSnapshot,
    plot: &ferrowave::Plot,
    name: &str,
    highlighted: bool,
) {
    let digital = plot.digital_traces().any(|t| t.name == name);
    let active = wf.contains_trace(name);
    ui.horizontal(|ui| {
        let mut row = ui
            .selectable_label(active, leaf_name(name))
            .interact(egui::Sense::click_and_drag())
            .on_hover_text(format!(
                "{name}\nDrag onto a pane, or Shift-click for a new pane"
            ));
        if highlighted {
            row = row.highlight();
        }
        if row.drag_started_by(egui::PointerButton::Primary)
            && let Some(pos) = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| row.interact_pointer_pos())
        {
            wf.extras.dragging_trace = Some(
                crate::waveform::state::overlays::TraceDrag::from_browser(name, digital, pos),
            );
        }
        if row.clicked() {
            let shift = ui.input(|i| i.modifiers.shift);
            if digital {
                wf.toggle_digital_trace(name, shift);
            } else {
                wf.toggle_trace(name, shift);
            }
        }
        if ui
            .small_button("+")
            .on_hover_text("Add to new stacked pane")
            .clicked()
        {
            if digital {
                wf.toggle_digital_trace(name, true);
            } else {
                wf.add_pane_for(name);
            }
        }
    });
    layout.register(format!("waveform.sig.{name}"));
}

/// The hierarchy path of a simulator signal name: `v(x1.x2.out)` sits under `x1.x2`.
fn hierarchy_of(name: &str) -> &str {
    let inner = name
        .find('(')
        .and_then(|open| name.strip_suffix(')').map(|n| &n[open + 1..]))
        .unwrap_or(name);
    inner.rfind('.').map_or("", |dot| &inner[..dot])
}

fn leaf_name(name: &str) -> String {
    let group = hierarchy_of(name);
    if group.is_empty() {
        return name.to_owned();
    }
    name.replacen(&format!("{group}."), "", 1)
}

/// Signals grouped by their hierarchy path, top-level signals first, groups in name order.
pub(crate) fn group_by_hierarchy<'a>(names: &[&'a str]) -> Vec<(&'a str, Vec<&'a str>)> {
    let mut groups: std::collections::BTreeMap<&str, Vec<&str>> = std::collections::BTreeMap::new();
    for &name in names {
        groups.entry(hierarchy_of(name)).or_default().push(name);
    }
    groups.into_iter().collect()
}
