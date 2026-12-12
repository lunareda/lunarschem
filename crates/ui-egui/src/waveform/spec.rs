// SPDX-License-Identifier: GPL-3.0-or-later
//! Declarative [`PlotSpec`] assembly from [`WaveformUiState`] (Overlay/Stacked/Mag/Phase Bode).

use ferroschem_render::PalettePreset;
use ferroschem_waveform::{
    LineStyle, MAX_PLOT_DIM, MIN_PLOT_DIM, PaneSpec, PlotColor, PlotSpec, PlotTheme, TraceSpec,
    WaveformDataset, resolve_trace_signal,
};

use crate::style::theme::{UiTheme, UiThemeId};
use crate::waveform::interact::PaneMapping;
use crate::waveform::state::{BodeDisplayMode, WaveformUiState};

const CORNER_LINE_STYLES: [LineStyle; 3] = [LineStyle::Solid, LineStyle::Dashed, LineStyle::Dotted];

#[derive(Clone)]
struct ComplexEntry {
    trace_idx: usize,
    expr: String,
    label: String,
    color: PlotColor,
    line_width: f32,
    line_style: LineStyle,
    visible: bool,
    plot_index: Option<usize>,
}

/// Choose a [`PlotTheme`] matching the active FerroSchem UI chrome theme and canvas palette.
#[must_use]
pub const fn plot_theme_for(theme_id: UiThemeId, palette_preset: PalettePreset) -> PlotTheme {
    match palette_preset {
        PalettePreset::Paper => PlotTheme::Paper,
        PalettePreset::LightCad | PalettePreset::FerroWarmLight => PlotTheme::Light,
        PalettePreset::DarkIc
        | PalettePreset::FerroWarm
        | PalettePreset::Gruvbox
        | PalettePreset::Solarized => {
            if UiTheme::from_id(theme_id).is_dark {
                PlotTheme::Dark
            } else {
                PlotTheme::Light
            }
        }
    }
}

/// Build a [`PlotSpec`] for `dataset`'s active plot (and any compatible overlays)
/// from `state` at pixel size `width × height`.
#[must_use]
pub fn build_active_plot_spec(
    dataset: &WaveformDataset,
    state: &WaveformUiState,
    width: u32,
    height: u32,
    theme: PlotTheme,
) -> Option<PlotSpec> {
    build_active_plot_spec_with_map(dataset, state, width, height, theme).map(|(spec, _)| spec)
}

pub(crate) fn build_active_plot_spec_with_map(
    dataset: &WaveformDataset,
    state: &WaveformUiState,
    width: u32,
    height: u32,
    theme: PlotTheme,
) -> Option<(PlotSpec, Vec<PaneMapping>)> {
    if dataset.plots.is_empty() {
        return None;
    }
    let overlay_plots = state.effective_overlay_plots(dataset);
    if overlay_plots.is_empty() {
        return None;
    }
    let multi_corner = overlay_plots.len() > 1;

    let clamped_w = width.clamp(MIN_PLOT_DIM, MAX_PLOT_DIM);
    let clamped_h = height.clamp(MIN_PLOT_DIM, MAX_PLOT_DIM);

    let mut pane_specs: Vec<PaneSpec> = Vec::new();
    let mut mappings: Vec<PaneMapping> = Vec::new();
    let mut color_offset = 0usize;
    let palette = theme.palette();

    for (ui_pane_idx, pane) in state.panes.iter().enumerate() {
        let mut real_traces: Vec<(usize, TraceSpec)> = Vec::new();
        let mut complex_entries: Vec<ComplexEntry> = Vec::new();
        let visible_signal_count = pane.traces.iter().filter(|t| t.visible).count();
        let use_color_per_corner =
            !multi_corner || visible_signal_count <= 1 || state.color_by_corner;

        for (trace_idx, tr) in pane.traces.iter().enumerate() {
            let exists_in_any = overlay_plots.iter().any(|&p_idx| {
                dataset
                    .plots
                    .get(p_idx)
                    .is_some_and(|p| resolve_trace_signal(p, &tr.expr).is_ok())
            });
            if !exists_in_any {
                continue;
            }
            let base_color = tr
                .color
                .unwrap_or_else(|| palette.trace_colors[color_offset % palette.trace_colors.len()]);
            color_offset = color_offset.saturating_add(1);

            for (corner_ord, &p_idx) in overlay_plots.iter().enumerate() {
                let Some(src_plot) = dataset.plots.get(p_idx) else {
                    continue;
                };
                let Ok(sig) = resolve_trace_signal(src_plot, &tr.expr) else {
                    continue;
                };
                let base_label = tr.label.clone().unwrap_or_else(|| sig.name.clone());
                let label = if multi_corner {
                    let corner_tag = src_plot.display_label(p_idx);
                    format!("{base_label} [{corner_tag}]")
                } else {
                    base_label
                };
                let color = if multi_corner && use_color_per_corner {
                    palette.trace_colors[corner_ord % palette.trace_colors.len()]
                } else {
                    base_color
                };
                let line_style = if multi_corner && !use_color_per_corner {
                    CORNER_LINE_STYLES[corner_ord % CORNER_LINE_STYLES.len()]
                } else {
                    tr.line_style
                };
                let plot_index = multi_corner.then_some(p_idx);

                if sig.data.is_complex() {
                    complex_entries.push(ComplexEntry {
                        trace_idx,
                        expr: tr.expr.clone(),
                        label,
                        color,
                        line_width: tr.line_width,
                        line_style,
                        visible: tr.visible,
                        plot_index,
                    });
                } else {
                    let mut ts = TraceSpec::real(tr.expr.clone());
                    ts.label = if multi_corner {
                        Some(label)
                    } else {
                        tr.label.clone()
                    };
                    ts.color = Some(color);
                    ts.line_width = tr.line_width;
                    ts.line_style = line_style;
                    ts.visible = tr.visible;
                    ts.plot_index = plot_index;
                    real_traces.push((trace_idx, ts));
                }
            }
        }

        if complex_entries.is_empty() {
            let trace_indices = real_traces
                .iter()
                .filter(|(_, t)| t.visible)
                .map(|(i, _)| *i)
                .collect();
            let mut ps = PaneSpec::new(real_traces.into_iter().map(|(_, t)| t).collect());
            ps.title = pane.title.clone();
            ps.y_range = pane.y_range;
            ps.y_scale = pane.y_scale;
            ps.y_tick_step = pane.y_tick_step;
            pane_specs.push(ps);
            mappings.push(PaneMapping {
                ui_pane_idx,
                is_phase_pane: false,
                is_bode_overlay: false,
                has_complex: false,
                trace_indices,
            });
            continue;
        }

        if !real_traces.is_empty() {
            let trace_indices = real_traces
                .iter()
                .filter(|(_, t)| t.visible)
                .map(|(i, _)| *i)
                .collect();
            let mut ps = PaneSpec::new(real_traces.into_iter().map(|(_, t)| t).collect());
            ps.title = pane.title.clone();
            ps.y_range = pane.y_range;
            ps.y_scale = pane.y_scale;
            ps.y_tick_step = pane.y_tick_step;
            pane_specs.push(ps);
            mappings.push(PaneMapping {
                ui_pane_idx,
                is_phase_pane: false,
                is_bode_overlay: false,
                has_complex: false,
                trace_indices,
            });
        }

        let base_title = pane.title.as_deref().unwrap_or("AC Bode");
        match pane.bode_mode {
            BodeDisplayMode::Overlay => {
                let mut traces = Vec::with_capacity(complex_entries.len() * 2);
                let mut trace_indices = Vec::with_capacity(complex_entries.len() * 2);
                for entry in &complex_entries {
                    let mut mag = TraceSpec::mag_db(entry.expr.clone());
                    mag.label = Some(format!("|{}| (dB)", entry.label));
                    mag.color = Some(entry.color);
                    mag.line_width = entry.line_width;
                    mag.line_style = entry.line_style;
                    mag.visible = entry.visible;
                    mag.plot_index = entry.plot_index;
                    traces.push(mag);
                    if entry.visible {
                        trace_indices.push(entry.trace_idx);
                    }

                    let mut ph = TraceSpec::phase_deg_overlay(entry.expr.clone());
                    ph.label = Some(format!("∠{} (deg)", entry.label));
                    ph.color = Some(entry.color);
                    ph.line_width = entry.line_width;
                    ph.line_style = entry.line_style;
                    ph.visible = entry.visible;
                    ph.plot_index = entry.plot_index;
                    traces.push(ph);
                    if entry.visible {
                        trace_indices.push(entry.trace_idx);
                    }
                }
                let mut ps = PaneSpec::new(traces);
                ps.title = Some(format!("{base_title} (Mag dB | Phase deg)"));
                ps.y_range = pane.y_range;
                ps.y_tick_step = pane.y_tick_step;
                ps.y_unit_override = Some("dB".to_owned());
                ps.right_y_range = pane.right_y_range;
                ps.right_y_tick_step = pane.right_y_tick_step;
                ps.right_y_unit_override = Some("deg".to_owned());
                pane_specs.push(ps);
                mappings.push(PaneMapping {
                    ui_pane_idx,
                    is_phase_pane: false,
                    is_bode_overlay: true,
                    has_complex: true,
                    trace_indices,
                });
            }
            BodeDisplayMode::Stacked => {
                let mut mag_traces = Vec::with_capacity(complex_entries.len());
                let mut phase_traces = Vec::with_capacity(complex_entries.len());
                let mut vis_indices = Vec::new();
                for entry in &complex_entries {
                    let mut mag = TraceSpec::mag_db(entry.expr.clone());
                    mag.label = Some(format!("|{}| (dB)", entry.label));
                    mag.color = Some(entry.color);
                    mag.line_width = entry.line_width;
                    mag.line_style = entry.line_style;
                    mag.visible = entry.visible;
                    mag.plot_index = entry.plot_index;
                    mag_traces.push(mag);

                    let mut ph = TraceSpec::phase_deg(entry.expr.clone());
                    ph.label = Some(format!("∠{} (deg)", entry.label));
                    ph.color = Some(entry.color);
                    ph.line_width = entry.line_width;
                    ph.line_style = entry.line_style;
                    ph.visible = entry.visible;
                    ph.plot_index = entry.plot_index;
                    phase_traces.push(ph);

                    if entry.visible {
                        vis_indices.push(entry.trace_idx);
                    }
                }
                let mut mag_pane = PaneSpec::new(mag_traces);
                mag_pane.title = Some(format!("{base_title} — Magnitude (dB)"));
                mag_pane.y_range = pane.y_range;
                mag_pane.y_tick_step = pane.y_tick_step;
                mag_pane.y_unit_override = Some("dB".to_owned());
                pane_specs.push(mag_pane);
                mappings.push(PaneMapping {
                    ui_pane_idx,
                    is_phase_pane: false,
                    is_bode_overlay: false,
                    has_complex: true,
                    trace_indices: vis_indices.clone(),
                });

                let mut ph_pane = PaneSpec::new(phase_traces);
                ph_pane.title = Some(format!("{base_title} — Phase (deg)"));
                ph_pane.y_range = pane.right_y_range;
                ph_pane.y_tick_step = pane.right_y_tick_step;
                ph_pane.y_unit_override = Some("deg".to_owned());
                pane_specs.push(ph_pane);
                mappings.push(PaneMapping {
                    ui_pane_idx,
                    is_phase_pane: true,
                    is_bode_overlay: false,
                    has_complex: true,
                    trace_indices: vis_indices,
                });
            }
            BodeDisplayMode::MagOnly | BodeDisplayMode::PhaseOnly => {
                let is_phase = pane.bode_mode == BodeDisplayMode::PhaseOnly;
                let mut traces = Vec::with_capacity(complex_entries.len());
                let mut vis_indices = Vec::new();
                for entry in &complex_entries {
                    let mut ts = if is_phase {
                        TraceSpec::phase_deg(entry.expr.clone())
                    } else {
                        TraceSpec::mag_db(entry.expr.clone())
                    };
                    ts.label = Some(if is_phase {
                        format!("∠{} (deg)", entry.label)
                    } else {
                        format!("|{}| (dB)", entry.label)
                    });
                    ts.color = Some(entry.color);
                    ts.line_width = entry.line_width;
                    ts.line_style = entry.line_style;
                    ts.visible = entry.visible;
                    ts.plot_index = entry.plot_index;
                    traces.push(ts);
                    if entry.visible {
                        vis_indices.push(entry.trace_idx);
                    }
                }
                let mut ps = PaneSpec::new(traces);
                ps.title = Some(if is_phase {
                    format!("{base_title} — Phase (deg)")
                } else {
                    format!("{base_title} — Magnitude (dB)")
                });
                ps.y_range = if is_phase {
                    pane.right_y_range
                } else {
                    pane.y_range
                };
                ps.y_tick_step = if is_phase {
                    pane.right_y_tick_step
                } else {
                    pane.y_tick_step
                };
                ps.y_unit_override = Some(if is_phase { "deg" } else { "dB" }.to_owned());
                pane_specs.push(ps);
                mappings.push(PaneMapping {
                    ui_pane_idx,
                    is_phase_pane: is_phase,
                    is_bode_overlay: false,
                    has_complex: true,
                    trace_indices: vis_indices,
                });
            }
        }
    }

    if pane_specs.is_empty() {
        return None;
    }

    let spec = PlotSpec {
        width: clamped_w,
        height: clamped_h,
        x_scale: state.x_scale_override,
        x_range: state.x_range,
        x_tick_step: state.x_tick_step,
        panes: pane_specs,
        cursors: if state.cursors_enabled {
            Some((state.cursor_a, state.cursor_b))
        } else {
            None
        },
        theme,
        show_grid: state.show_grid,
        show_minor_grid: state.show_minor_grid,
        show_legend: state.show_legend,
    };
    Some((spec, mappings))
}
