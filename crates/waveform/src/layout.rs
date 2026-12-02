// SPDX-License-Identifier: GPL-3.0-or-later
//! Renderer-agnostic waveform plot layout and min-max pixel-column decimation.

use crate::WaveformError;
use crate::model::{Plot, ScaleMode, Signal, SignalData};
use crate::spec::{
    MAX_PLOT_DIM, MIN_PLOT_DIM, PaneSpec, PlotColor, PlotPoint, PlotRect, PlotSpec, ThemePalette,
    TraceProjection,
};
use crate::units::{compute_linear_ticks, compute_log10_ticks};

/// Positioned axis tick in screen-pixel space.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutTick {
    pub pos: f32,
    pub value: f64,
    pub label: String,
}

/// Projected screen polyline ready for SVG, `tiny-skia`, or `egui::Painter`.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutPolyline {
    pub label: String,
    pub unit: String,
    pub color: PlotColor,
    pub points: Vec<PlotPoint>,
}

/// Computed screen geometry for one pane inside [`PlotLayout`].
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutPane {
    pub title: Option<String>,
    pub rect: PlotRect,
    pub y_min: f64,
    pub y_max: f64,
    pub y_unit: String,
    pub y_ticks: Vec<LayoutTick>,
    pub polylines: Vec<LayoutPolyline>,
}

/// Computed vertical cursor marker inside [`PlotLayout`].
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutCursor {
    pub label: &'static str,
    pub x_value: f64,
    pub x_px: f32,
    pub color: PlotColor,
}

/// Complete renderer-agnostic plot geometry produced by [`build_plot_layout`].
#[derive(Debug, Clone, PartialEq)]
pub struct PlotLayout {
    pub width: u32,
    pub height: u32,
    pub palette: ThemePalette,
    pub title: String,
    pub x_unit: String,
    pub x_scale: ScaleMode,
    pub x_min: f64,
    pub x_max: f64,
    pub x_ticks: Vec<LayoutTick>,
    pub panes: Vec<LayoutPane>,
    pub cursors: Vec<LayoutCursor>,
    pub show_grid: bool,
    pub show_legend: bool,
}

/// Compute a complete [`PlotLayout`] from `plot` and `spec`.
pub fn build_plot_layout(plot: &Plot, spec: &PlotSpec) -> Result<PlotLayout, WaveformError> {
    if spec.width < MIN_PLOT_DIM
        || spec.height < MIN_PLOT_DIM
        || spec.width > MAX_PLOT_DIM
        || spec.height > MAX_PLOT_DIM
    {
        return Err(WaveformError::InvalidDimensions {
            width: spec.width,
            height: spec.height,
            max: MAX_PLOT_DIM,
        });
    }
    if spec.panes.is_empty() {
        return Err(WaveformError::InvalidRange);
    }

    plot.validate()?;
    let x_sig = plot
        .x_signal()
        .ok_or_else(|| WaveformError::SignalNotFound("x_axis".to_owned()))?;
    let xs = plot.x_values().ok_or(WaveformError::NonFiniteAxis)?;
    if xs.is_empty() {
        return Err(WaveformError::InvalidRange);
    }

    let x_scale = spec.x_scale.unwrap_or(plot.default_x_scale);
    let (x_min, x_max) = resolve_x_range(&xs, spec.x_range, x_scale)?;
    let x_unit = if x_sig.unit.is_empty() {
        x_sig.kind.default_unit().to_owned()
    } else {
        x_sig.unit.clone()
    };

    let palette = spec.theme.palette();
    let pad_left = 74.0_f32;
    let pad_right = 24.0_f32;
    let pad_top = 34.0_f32;
    let pad_bottom = 36.0_f32;
    let pane_gap = 22.0_f32;

    let total_w = (spec.width as f32 - pad_left - pad_right).max(24.0);
    let total_h = (spec.height as f32 - pad_top - pad_bottom).max(24.0);
    let n_panes = spec.panes.len() as f32;
    let pane_h = ((total_h - pane_gap * (n_panes - 1.0)).max(24.0)) / n_panes;

    let raw_x_ticks = match x_scale {
        ScaleMode::Linear => compute_linear_ticks(x_min, x_max, 7, &x_unit),
        ScaleMode::Log10 => compute_log10_ticks(x_min, x_max, &x_unit),
    };
    let x_ticks = raw_x_ticks
        .into_iter()
        .filter_map(|t| {
            let u = map_x_norm(t.value, x_min, x_max, x_scale)?;
            Some(LayoutTick {
                pos: pad_left + (u as f32) * total_w,
                value: t.value,
                label: t.label,
            })
        })
        .collect();

    let mut panes = Vec::with_capacity(spec.panes.len());
    for (pane_idx, pane_spec) in spec.panes.iter().enumerate() {
        let pane_y = pad_top + (pane_idx as f32) * (pane_h + pane_gap);
        let rect = PlotRect {
            x: pad_left,
            y: pane_y,
            w: total_w,
            h: pane_h,
        };
        let pane = build_pane(plot, &xs, x_min, x_max, x_scale, pane_spec, rect, &palette)?;
        panes.push(pane);
    }

    let mut cursors = Vec::new();
    if let Some((ca, cb)) = spec.cursors {
        for (label, val, color) in [("A", ca, palette.cursor_a), ("B", cb, palette.cursor_b)] {
            if let Some(u) = map_x_norm(val, x_min, x_max, x_scale)
                && (0.0..=1.0).contains(&u)
            {
                cursors.push(LayoutCursor {
                    label,
                    x_value: val,
                    x_px: pad_left + (u as f32) * total_w,
                    color,
                });
            }
        }
    }

    let title = if plot.plot_name.is_empty() {
        plot.title.clone()
    } else if plot.title.is_empty() {
        plot.plot_name.clone()
    } else {
        format!("{} — {}", plot.title, plot.plot_name)
    };

    Ok(PlotLayout {
        width: spec.width,
        height: spec.height,
        palette,
        title,
        x_unit,
        x_scale,
        x_min,
        x_max,
        x_ticks,
        panes,
        cursors,
        show_grid: spec.show_grid,
        show_legend: spec.show_legend,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_pane(
    plot: &Plot,
    xs: &[f64],
    x_min: f64,
    x_max: f64,
    x_scale: ScaleMode,
    pane_spec: &PaneSpec,
    rect: PlotRect,
    palette: &ThemePalette,
) -> Result<LayoutPane, WaveformError> {
    if pane_spec.traces.is_empty() {
        return Err(WaveformError::InvalidRange);
    }

    let mut series_list: Vec<(String, String, PlotColor, Vec<f64>)> =
        Vec::with_capacity(pane_spec.traces.len());
    let mut y_data_min = f64::INFINITY;
    let mut y_data_max = f64::NEG_INFINITY;
    let mut default_unit = String::new();

    for (idx, trace_spec) in pane_spec.traces.iter().enumerate() {
        let (_, sig) = plot
            .signal_by_name(&trace_spec.signal)
            .ok_or_else(|| WaveformError::SignalNotFound(trace_spec.signal.clone()))?;
        let ys = extract_projected_y(sig, trace_spec.projection);
        for (p_idx, &y) in ys.iter().enumerate() {
            let Some(&x) = xs.get(p_idx) else { break };
            if x >= x_min && x <= x_max && y.is_finite() {
                if y < y_data_min {
                    y_data_min = y;
                }
                if y > y_data_max {
                    y_data_max = y;
                }
            }
        }
        let unit = match trace_spec.projection {
            TraceProjection::MagnitudeDb => "dB".to_owned(),
            TraceProjection::PhaseDeg => "deg".to_owned(),
            TraceProjection::Real => sig.unit.clone(),
        };
        if default_unit.is_empty() {
            default_unit.clone_from(&unit);
        }
        let label = trace_spec.label.clone().unwrap_or_else(|| sig.name.clone());
        let color = trace_spec
            .color
            .unwrap_or_else(|| palette.trace_colors[idx % palette.trace_colors.len()]);
        series_list.push((label, unit, color, ys));
    }

    let y_unit = pane_spec.y_unit_override.clone().unwrap_or(default_unit);

    let (y_min, y_max) = resolve_y_range(y_data_min, y_data_max, pane_spec.y_range)?;
    let raw_y_ticks = compute_linear_ticks(y_min, y_max, 5, &y_unit);
    let y_ticks = raw_y_ticks
        .into_iter()
        .filter_map(|t| {
            let v = map_y_norm(t.value, y_min, y_max)?;
            Some(LayoutTick {
                pos: rect.bottom() - (v as f32) * rect.h,
                value: t.value,
                label: t.label,
            })
        })
        .collect();

    let max_cols = (rect.w.ceil() as usize).max(64);
    let mut polylines = Vec::with_capacity(series_list.len());
    for (label, unit, color, ys) in series_list {
        let points =
            project_and_decimate(xs, &ys, x_min, x_max, x_scale, y_min, y_max, rect, max_cols);
        polylines.push(LayoutPolyline {
            label,
            unit,
            color,
            points,
        });
    }

    Ok(LayoutPane {
        title: pane_spec.title.clone(),
        rect,
        y_min,
        y_max,
        y_unit,
        y_ticks,
        polylines,
    })
}

fn extract_projected_y(sig: &Signal, projection: TraceProjection) -> Vec<f64> {
    match (&sig.data, projection) {
        (SignalData::Complex(cs), TraceProjection::MagnitudeDb) => {
            cs.iter().map(|c| c.magnitude_db()).collect()
        }
        (SignalData::Complex(cs), TraceProjection::PhaseDeg) => {
            cs.iter().map(|c| c.phase_deg()).collect()
        }
        (SignalData::Complex(cs), TraceProjection::Real) => cs.iter().map(|c| c.re).collect(),
        (SignalData::Real(vs), TraceProjection::MagnitudeDb) => vs
            .iter()
            .map(|&v| crate::model::Complex64::new(v, 0.0).magnitude_db())
            .collect(),
        (SignalData::Real(vs), TraceProjection::PhaseDeg) => vec![0.0; vs.len()],
        (SignalData::Real(vs), TraceProjection::Real) => vs.clone(),
        (SignalData::Digital(_), _) => (0..sig.data.len())
            .map(|i| sig.data.real_at(i).unwrap_or(f64::NAN))
            .collect(),
    }
}

fn resolve_x_range(
    xs: &[f64],
    explicit: Option<(f64, f64)>,
    scale: ScaleMode,
) -> Result<(f64, f64), WaveformError> {
    let (mut lo, mut hi) = if let Some((a, b)) = explicit {
        if !a.is_finite() || !b.is_finite() {
            return Err(WaveformError::InvalidRange);
        }
        if a <= b { (a, b) } else { (b, a) }
    } else {
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        for &x in xs {
            if !x.is_finite() {
                continue;
            }
            if scale == ScaleMode::Log10 && x <= 0.0 {
                continue;
            }
            if x < min_x {
                min_x = x;
            }
            if x > max_x {
                max_x = x;
            }
        }
        if !min_x.is_finite() || !max_x.is_finite() {
            return Err(WaveformError::InvalidRange);
        }
        (min_x, max_x)
    };

    if scale == ScaleMode::Log10 {
        if hi <= 0.0 {
            return Err(WaveformError::InvalidRange);
        }
        if lo <= 0.0 {
            lo = (hi * 1e-6).max(1e-12);
        }
        if (hi - lo).abs() <= lo * 1e-12 {
            lo *= 0.5;
            hi *= 2.0;
        }
    } else if (hi - lo).abs() <= 1e-18 {
        let pad = (lo.abs() * 0.05).max(0.5);
        lo -= pad;
        hi += pad;
    }
    Ok((lo, hi))
}

fn resolve_y_range(
    data_min: f64,
    data_max: f64,
    explicit: Option<(f64, f64)>,
) -> Result<(f64, f64), WaveformError> {
    if let Some((a, b)) = explicit {
        if !a.is_finite() || !b.is_finite() {
            return Err(WaveformError::InvalidRange);
        }
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        if (hi - lo).abs() <= 1e-18 {
            return Ok((lo - 0.5, hi + 0.5));
        }
        return Ok((lo, hi));
    }

    if !data_min.is_finite() || !data_max.is_finite() {
        return Ok((-1.0, 1.0));
    }
    let span = data_max - data_min;
    if span <= 1e-12 {
        let pad = (data_min.abs() * 0.1).max(0.5);
        Ok((data_min - pad, data_max + pad))
    } else {
        let pad = span * 0.06;
        Ok((data_min - pad, data_max + pad))
    }
}

fn map_x_norm(x: f64, x_min: f64, x_max: f64, scale: ScaleMode) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    match scale {
        ScaleMode::Linear => {
            let span = x_max - x_min;
            if span <= 0.0 {
                None
            } else {
                Some((x - x_min) / span)
            }
        }
        ScaleMode::Log10 => {
            if x <= 0.0 || x_min <= 0.0 || x_max <= x_min {
                return None;
            }
            let lmin = x_min.log10();
            let lmax = x_max.log10();
            let span = lmax - lmin;
            if span <= 0.0 {
                None
            } else {
                Some((x.log10() - lmin) / span)
            }
        }
    }
}

fn map_y_norm(y: f64, y_min: f64, y_max: f64) -> Option<f64> {
    if !y.is_finite() {
        return None;
    }
    let span = y_max - y_min;
    if span <= 0.0 {
        None
    } else {
        Some((y - y_min) / span)
    }
}

#[allow(clippy::too_many_arguments)]
fn project_and_decimate(
    xs: &[f64],
    ys: &[f64],
    x_min: f64,
    x_max: f64,
    x_scale: ScaleMode,
    y_min: f64,
    y_max: f64,
    rect: PlotRect,
    max_cols: usize,
) -> Vec<PlotPoint> {
    let n = xs.len().min(ys.len());
    let mut raw_pts = Vec::new();
    for i in 0..n {
        let (Some(&x), Some(&y)) = (xs.get(i), ys.get(i)) else {
            break;
        };
        if x < x_min || x > x_max {
            continue;
        }
        let Some(ux) = map_x_norm(x, x_min, x_max, x_scale) else {
            continue;
        };
        let Some(uy) = map_y_norm(y, y_min, y_max) else {
            continue;
        };
        let px = rect.x + (ux.clamp(0.0, 1.0) as f32) * rect.w;
        let py = rect.bottom() - (uy.clamp(0.0, 1.0) as f32) * rect.h;
        raw_pts.push(PlotPoint { x: px, y: py });
    }

    let threshold = max_cols.saturating_mul(4);
    if raw_pts.len() <= threshold || max_cols == 0 {
        return raw_pts;
    }

    // Min-max bucket decimation preserves vertical spikes/ringing inside each pixel column.
    #[derive(Clone, Copy)]
    struct Bucket {
        first: PlotPoint,
        min: PlotPoint,
        max: PlotPoint,
        last: PlotPoint,
    }

    let mut buckets: Vec<Option<Bucket>> = vec![None; max_cols];
    for pt in raw_pts {
        let col = if rect.w <= 0.0 {
            0
        } else {
            let norm = ((pt.x - rect.x) / rect.w).clamp(0.0, 0.999_999);
            ((norm * (max_cols as f32)) as usize).min(max_cols - 1)
        };
        if let Some(Some(b)) = buckets.get_mut(col) {
            if pt.y < b.min.y {
                b.min = pt;
            }
            if pt.y > b.max.y {
                b.max = pt;
            }
            b.last = pt;
        } else if let Some(slot) = buckets.get_mut(col) {
            *slot = Some(Bucket {
                first: pt,
                min: pt,
                max: pt,
                last: pt,
            });
        }
    }

    let mut out = Vec::with_capacity(max_cols * 4);
    for b in buckets.into_iter().flatten() {
        out.push(b.first);
        if b.min.y != b.first.y {
            out.push(b.min);
        }
        if b.max.y != b.first.y && b.max.y != b.min.y {
            out.push(b.max);
        }
        if b.last.y != b.max.y && b.last.y != b.min.y && b.last.y != b.first.y {
            out.push(b.last);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Complex64, Signal, SignalKind};

    #[test]
    fn from_signals_auto_splits_complex_ac_sweep_into_bode_panes() {
        let plot = Plot {
            title: "RC Filter".to_owned(),
            plot_name: "AC Analysis".to_owned(),
            date: String::new(),
            x_index: 0,
            default_x_scale: ScaleMode::Log10,
            signals: vec![
                Signal::new_complex(
                    "frequency",
                    SignalKind::Frequency,
                    vec![
                        Complex64::new(10.0, 0.0),
                        Complex64::new(1_000.0, 0.0),
                        Complex64::new(100_000.0, 0.0),
                    ],
                ),
                Signal::new_complex(
                    "v(out)",
                    SignalKind::Voltage,
                    vec![
                        Complex64::new(1.0, -0.01),
                        Complex64::new(0.5, -0.5),
                        Complex64::new(0.0001, -0.01),
                    ],
                ),
            ],
        };

        let spec = PlotSpec::from_signals(&plot, &[], 800, 480);
        assert!(spec.is_ok());
        if let Ok(spec) = spec {
            assert_eq!(spec.panes.len(), 2);
            let layout = build_plot_layout(&plot, &spec);
            assert!(layout.is_ok());
            if let Ok(layout) = layout {
                assert_eq!(layout.x_scale, ScaleMode::Log10);
                assert_eq!(layout.panes.len(), 2);
                assert_eq!(layout.panes[0].y_unit, "dB");
                assert_eq!(layout.panes[1].y_unit, "deg");
                assert!(layout.panes[0].rect.bottom() < layout.panes[1].rect.y);
            }
        }
    }

    #[test]
    fn min_max_decimation_caps_vertices_and_preserves_spikes() {
        let n = 100_000;
        let mut xs = Vec::with_capacity(n);
        let mut ys = Vec::with_capacity(n);
        for i in 0..n {
            xs.push((i as f64) * 1e-6);
            ys.push(if i == 50_000 { 12.0 } else { 0.0 });
        }
        let plot = Plot {
            title: "Spike".to_owned(),
            plot_name: "Transient".to_owned(),
            date: String::new(),
            x_index: 0,
            default_x_scale: ScaleMode::Linear,
            signals: vec![
                Signal::new_real("time", SignalKind::Time, xs),
                Signal::new_real("v(spike)", SignalKind::Voltage, ys),
            ],
        };
        let spec = PlotSpec::from_signals(&plot, &["v(spike)"], 640, 360);
        assert!(spec.is_ok());
        if let Ok(spec) = spec {
            let layout = build_plot_layout(&plot, &spec);
            assert!(layout.is_ok());
            if let Ok(layout) = layout {
                let pts = &layout.panes[0].polylines[0].points;
                assert!(pts.len() <= 640 * 4);
                // The 12.0 spike must map near the top of the pane (y_min ~ -0.72, y_max ~ 12.72).
                let min_px_y = pts.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
                let pane = layout.panes[0].rect;
                assert!(min_px_y < pane.y + pane.h * 0.15);
            }
        }
    }
}
