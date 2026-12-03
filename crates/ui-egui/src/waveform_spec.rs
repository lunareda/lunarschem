// SPDX-License-Identifier: GPL-3.0-or-later
//! Declarative [`PlotSpec`] assembly from [`WaveformUiState`] (Overlay/Stacked/Mag/Phase Bode).

use ferroschem_render::PalettePreset;
use ferroschem_waveform::{
    LineStyle, MAX_PLOT_DIM, MIN_PLOT_DIM, PaneSpec, Plot, PlotColor, PlotSpec, PlotTheme,
    TraceSpec, resolve_trace_signal,
};

use crate::theme::UiThemeId;
use crate::waveform_interact::PaneMapping;
use crate::waveform_state::{BodeDisplayMode, WaveformUiState};

/// Choose a [`PlotTheme`] matching the active FerroSchem UI chrome theme and canvas palette.
#[must_use]
pub const fn plot_theme_for(theme_id: UiThemeId, palette_preset: PalettePreset) -> PlotTheme {
    match palette_preset {
        PalettePreset::Paper => PlotTheme::Paper,
        PalettePreset::LightCad => PlotTheme::Light,
        PalettePreset::DarkIc => match theme_id {
            UiThemeId::FerroLight => PlotTheme::Light,
            UiThemeId::FerroDark | UiThemeId::Gruvbox | UiThemeId::Solarized => PlotTheme::Dark,
        },
    }
}

/// Build a [`PlotSpec`] for `plot` from `state` at pixel size `width × height`.
#[must_use]
pub fn build_active_plot_spec(
    plot: &Plot,
    state: &WaveformUiState,
    width: u32,
    height: u32,
    theme: PlotTheme,
) -> Option<PlotSpec> {
    build_active_plot_spec_with_map(plot, state, width, height, theme).map(|(spec, _)| spec)
}

pub(crate) fn build_active_plot_spec_with_map(
    plot: &Plot,
    state: &WaveformUiState,
    width: u32,
    height: u32,
    theme: PlotTheme,
) -> Option<(PlotSpec, Vec<PaneMapping>)> {
    let clamped_w = width.clamp(MIN_PLOT_DIM, MAX_PLOT_DIM);
    let clamped_h = height.clamp(MIN_PLOT_DIM, MAX_PLOT_DIM);

    let mut pane_specs: Vec<PaneSpec> = Vec::new();
    let mut mappings: Vec<PaneMapping> = Vec::new();
    let mut color_offset = 0usize;
    let palette = theme.palette();

    for (ui_pane_idx, pane) in state.panes.iter().enumerate() {
        let mut real_traces: Vec<(usize, TraceSpec)> = Vec::new();
        let mut complex_entries: Vec<(usize, String, String, PlotColor, f32, LineStyle, bool)> =
            Vec::new();

        for (trace_idx, tr) in pane.traces.iter().enumerate() {
            let Ok(sig) = resolve_trace_signal(plot, &tr.expr) else {
                continue;
            };
            let color = tr
                .color
                .unwrap_or_else(|| palette.trace_colors[color_offset % palette.trace_colors.len()]);
            color_offset = color_offset.saturating_add(1);
            let label = tr.label.clone().unwrap_or_else(|| sig.name.clone());
            if sig.data.is_complex() {
                complex_entries.push((
                    trace_idx,
                    tr.expr.clone(),
                    label,
                    color,
                    tr.line_width,
                    tr.line_style,
                    tr.visible,
                ));
            } else {
                let mut ts = TraceSpec::real(tr.expr.clone());
                ts.label = tr.label.clone();
                ts.color = Some(color);
                ts.line_width = tr.line_width;
                ts.line_style = tr.line_style;
                ts.visible = tr.visible;
                real_traces.push((trace_idx, ts));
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
                for (t_idx, expr, label, color, lw, ls, vis) in &complex_entries {
                    let mut mag = TraceSpec::mag_db(expr.clone());
                    mag.label = Some(format!("|{label}| (dB)"));
                    mag.color = Some(*color);
                    mag.line_width = *lw;
                    mag.line_style = *ls;
                    mag.visible = *vis;
                    traces.push(mag);
                    if *vis {
                        trace_indices.push(*t_idx);
                    }

                    let mut ph = TraceSpec::phase_deg_overlay(expr.clone());
                    ph.label = Some(format!("∠{label} (deg)"));
                    ph.color = Some(*color);
                    ph.line_width = *lw;
                    ph.visible = *vis;
                    traces.push(ph);
                    if *vis {
                        trace_indices.push(*t_idx);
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
                for (t_idx, expr, label, color, lw, ls, vis) in &complex_entries {
                    let mut mag = TraceSpec::mag_db(expr.clone());
                    mag.label = Some(format!("|{label}| (dB)"));
                    mag.color = Some(*color);
                    mag.line_width = *lw;
                    mag.line_style = *ls;
                    mag.visible = *vis;
                    mag_traces.push(mag);

                    let mut ph = TraceSpec::phase_deg(expr.clone());
                    ph.label = Some(format!("∠{label} (deg)"));
                    ph.color = Some(*color);
                    ph.line_width = *lw;
                    ph.line_style = *ls;
                    ph.visible = *vis;
                    phase_traces.push(ph);

                    if *vis {
                        vis_indices.push(*t_idx);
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
                for (t_idx, expr, label, color, lw, ls, vis) in &complex_entries {
                    let mut ts = if is_phase {
                        TraceSpec::phase_deg(expr.clone())
                    } else {
                        TraceSpec::mag_db(expr.clone())
                    };
                    ts.label = Some(if is_phase {
                        format!("∠{label} (deg)")
                    } else {
                        format!("|{label}| (dB)")
                    });
                    ts.color = Some(*color);
                    ts.line_width = *lw;
                    ts.line_style = *ls;
                    ts.visible = *vis;
                    traces.push(ts);
                    if *vis {
                        vis_indices.push(*t_idx);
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
