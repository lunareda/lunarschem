// SPDX-License-Identifier: GPL-3.0-or-later
//! Simulation waveform query, measurement, operating-point summary, and plot
//! rendering commands (`sim.signals`, `sim.sample`, `sim.measure`,
//! `sim.plot.render`, `sim.op.summary`).

use ferroschem_waveform::{
    Complex64, EdgeKind, LineStyle, PaneSpec, Plot, PlotSpec, PlotTheme, ScaleMode, Signal,
    SignalData, SignalKind, TraceSpec, WaveformDataset, analyze_bode, compute_stats,
    evaluate_cursors, find_crossings, render_multi_plot_png, render_multi_plot_svg,
    render_plot_png, render_plot_svg, value_at_x,
};
use serde_json::{Value, json};

use crate::sim::{resolve_plot, summarize_dataset};
use crate::{
    EngineError, Session, base64, parse_bool_param, parse_required_f64_param, parse_u32_param,
};

const MAX_SAMPLE_POINTS: usize = 4_096;

impl Session {
    pub(crate) fn cmd_sim_signals(&self) -> Result<Value, EngineError> {
        let dataset = self.require_sim_dataset()?;
        Ok(summarize_dataset(dataset, self.is_sim_stale()))
    }

    pub(crate) fn cmd_sim_sample(&self, params: &Value) -> Result<Value, EngineError> {
        let dataset = self.require_sim_dataset()?;
        let (plot_idx, plot) = resolve_plot(dataset, params.get("plot"))?;
        let sig_name = params
            .get("signal")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                EngineError::InvalidParams("missing string parameter `signal`".into())
            })?;
        let (_, sig) = plot.signal_by_name(sig_name).ok_or_else(|| {
            EngineError::InvalidParams(format!("signal `{sig_name}` not found in plot {plot_idx}"))
        })?;
        let xs = plot
            .x_values()
            .ok_or_else(|| EngineError::InvalidParams("plot has no numeric X axis".into()))?;

        if let Some(x_val) = params.get("x").and_then(Value::as_f64) {
            if !x_val.is_finite() {
                return Err(EngineError::InvalidParams("`x` must be finite".into()));
            }
            return sample_point(plot, sig, &xs, x_val, self.is_sim_stale());
        }

        let x_min = params
            .get("x_min")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite());
        let x_max = params
            .get("x_max")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite());
        let max_points = usize::try_from(parse_u32_param(params, "max_points", 256)?)
            .unwrap_or(256)
            .clamp(1, MAX_SAMPLE_POINTS);

        let mut matching_indices: Vec<usize> = Vec::new();
        for (idx, &x) in xs.iter().enumerate() {
            if let Some(lo) = x_min
                && x < lo
            {
                continue;
            }
            if let Some(hi) = x_max
                && x > hi
            {
                continue;
            }
            matching_indices.push(idx);
        }

        let selected = downsample_indices(&matching_indices, max_points);
        let samples: Vec<Value> = selected
            .into_iter()
            .filter_map(|idx| {
                let x = *xs.get(idx)?;
                match &sig.data {
                    SignalData::Real(ys) => ys.get(idx).map(|&y| json!({ "x": x, "y": y })),
                    SignalData::Complex(cs) => cs.get(idx).map(|c| {
                        json!({
                            "x": x,
                            "re": c.re,
                            "im": c.im,
                            "magnitude_db": c.magnitude_db(),
                            "phase_deg": c.phase_deg(),
                        })
                    }),
                    SignalData::Digital(_) => {
                        sig.data.real_at(idx).map(|y| json!({ "x": x, "y": y }))
                    }
                }
            })
            .collect();

        Ok(json!({
            "plot_index": plot_idx,
            "plot_name": plot.plot_name,
            "signal": sig.name,
            "kind": sig.kind,
            "unit": sig.unit,
            "is_complex": sig.data.is_complex(),
            "stale": self.is_sim_stale(),
            "total_points_in_range": matching_indices.len(),
            "samples": samples,
        }))
    }

    pub(crate) fn cmd_sim_measure(&self, params: &Value) -> Result<Value, EngineError> {
        let dataset = self.require_sim_dataset()?;
        let (plot_idx, plot) = resolve_plot(dataset, params.get("plot"))?;
        let sig_name = params
            .get("signal")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                EngineError::InvalidParams("missing string parameter `signal`".into())
            })?;
        let all_corners = parse_bool_param(params, "all_corners", false)?;
        let window = parse_range_param(params.get("window"), "window")?;
        let cursors_pair = match (
            params.get("cursor_a").and_then(Value::as_f64),
            params.get("cursor_b").and_then(Value::as_f64),
        ) {
            (Some(a), Some(b)) if a.is_finite() && b.is_finite() => Some((a, b)),
            (None, None) => None,
            _ => {
                return Err(EngineError::InvalidParams(
                    "both `cursor_a` and `cursor_b` must be finite numbers when provided".into(),
                ));
            }
        };

        let mut primary = measure_single_plot(
            plot_idx,
            plot,
            sig_name,
            params,
            window,
            cursors_pair,
            self.is_sim_stale(),
        )?;

        if all_corners {
            let compatible = dataset.compatible_plot_indices(plot_idx);
            let mut per_corner = Vec::with_capacity(compatible.len());
            for c_idx in compatible {
                if let Some(c_plot) = dataset.plots.get(c_idx)
                    && let Ok(mut m) = measure_single_plot(
                        c_idx,
                        c_plot,
                        sig_name,
                        params,
                        window,
                        cursors_pair,
                        self.is_sim_stale(),
                    )
                    && let Some(obj) = m.as_object_mut()
                {
                    obj.insert("corner".to_owned(), json!(c_plot.display_label(c_idx)));
                    per_corner.push(m);
                }
            }
            if let Some(obj) = primary.as_object_mut() {
                obj.insert("corners".to_owned(), Value::Array(per_corner));
            }
        }
        Ok(primary)
    }

    pub(crate) fn cmd_sim_plot_render(&self, params: &Value) -> Result<Value, EngineError> {
        let dataset = self.require_sim_dataset()?;
        let (plot_idx, plot) = resolve_plot(dataset, params.get("plot"))?;
        let overlay_indices = resolve_overlay_plot_indices(dataset, plot_idx, params)?;

        let format = match params.get("format") {
            None | Some(Value::Null) => "png",
            Some(v) => v.as_str().ok_or_else(|| {
                EngineError::InvalidParams("`format` must be \"png\" or \"svg\"".into())
            })?,
        };
        let theme_name = match params.get("theme") {
            None | Some(Value::Null) => "dark",
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`theme` must be a string".into()))?,
        };
        let theme = match theme_name.to_ascii_lowercase().as_str() {
            "dark" | "dark_ic" => PlotTheme::Dark,
            "high_contrast_dark" | "obsidian" => PlotTheme::HighContrastDark,
            "light" | "light_cad" => PlotTheme::Light,
            "paper" => PlotTheme::Paper,
            "warm" | "ferro_warm" => PlotTheme::Warm,
            "warm_light" | "ferro_warm_light" => PlotTheme::WarmLight,
            _ => {
                return Err(EngineError::InvalidParams(format!(
                    "unknown theme `{theme_name}` (expected dark, high_contrast_dark, light, paper, warm or warm_light)"
                )));
            }
        };

        let width = parse_u32_param(params, "width", 800)?;
        let height = parse_u32_param(params, "height", 500)?;
        let sig_names: Vec<String> = match params.get("signals") {
            None | Some(Value::Null) => Vec::new(),
            Some(v) => {
                let arr = v.as_array().ok_or_else(|| {
                    EngineError::InvalidParams("`signals` must be an array of strings".into())
                })?;
                arr.iter()
                    .map(|item| {
                        item.as_str().map(ToOwned::to_owned).ok_or_else(|| {
                            EngineError::InvalidParams("`signals` entries must be strings".into())
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?
            }
        };
        let sig_refs: Vec<&str> = sig_names.iter().map(String::as_str).collect();
        let mut spec = PlotSpec::from_signals(plot, &sig_refs, width, height)?;
        spec.theme = theme;
        spec.show_grid = parse_bool_param(params, "show_grid", true)?;
        spec.show_legend = parse_bool_param(params, "show_legend", true)?;

        if overlay_indices.len() > 1 {
            let pal = theme.palette();
            spec.panes = expand_panes_for_corners(dataset, &spec.panes, &overlay_indices, &pal);
        }

        if let Some(scale_val) = params.get("x_scale").and_then(Value::as_str) {
            spec.x_scale = Some(match scale_val.to_ascii_lowercase().as_str() {
                "linear" => ScaleMode::Linear,
                "log10" | "log" => ScaleMode::Log10,
                _ => {
                    return Err(EngineError::InvalidParams(format!(
                        "invalid `x_scale` `{scale_val}` (expected linear or log10)"
                    )));
                }
            });
        }
        spec.x_range = parse_range_param(params.get("x_range"), "x_range")?;
        spec.cursors = parse_range_param(params.get("cursors"), "cursors")?;

        if format.eq_ignore_ascii_case("svg") {
            let svg = if overlay_indices.len() > 1 {
                render_multi_plot_svg(dataset, plot_idx, &spec)?
            } else {
                render_plot_svg(plot, &spec)?
            };
            Ok(json!({
                "format": "svg",
                "plot_index": plot_idx,
                "plots": overlay_indices,
                "plot_name": plot.plot_name,
                "width": width,
                "height": height,
                "theme": theme_name,
                "stale": self.is_sim_stale(),
                "svg": svg,
            }))
        } else if format.eq_ignore_ascii_case("png") {
            let png = if overlay_indices.len() > 1 {
                render_multi_plot_png(dataset, plot_idx, &spec)?
            } else {
                render_plot_png(plot, &spec)?
            };
            let png_base64 = base64::encode(&png);
            Ok(json!({
                "format": "png",
                "plot_index": plot_idx,
                "plots": overlay_indices,
                "plot_name": plot.plot_name,
                "width": width,
                "height": height,
                "theme": theme_name,
                "stale": self.is_sim_stale(),
                "png_base64": png_base64,
            }))
        } else {
            Err(EngineError::InvalidParams(format!(
                "unsupported format `{format}` (expected png or svg)"
            )))
        }
    }

    pub(crate) fn cmd_sim_op_summary(&self, params: &Value) -> Result<Value, EngineError> {
        let dataset = self.require_sim_dataset()?;
        let (plot_idx, plot) = if params.get("plot").is_some_and(|v| !v.is_null()) {
            resolve_plot(dataset, params.get("plot"))?
        } else {
            dataset
                .plots
                .iter()
                .enumerate()
                .find(|(_, p)| p.plot_name.to_ascii_lowercase().contains("operating point"))
                .or_else(|| {
                    dataset
                        .plots
                        .iter()
                        .enumerate()
                        .find(|(_, p)| p.point_count() == 1)
                })
                .or_else(|| dataset.plots.first().map(|p| (0, p)))
                .ok_or_else(|| {
                    EngineError::InvalidParams("simulation dataset has no plots".into())
                })?
        };

        let mut node_voltages = Vec::new();
        let mut branch_currents = Vec::new();
        let mut other = Vec::new();

        // Iterate ALL signals including index 0 (`.op` plots have no time/freq X axis).
        for sig in &plot.signals {
            let value = sig.data.real_at(0);
            let entry = json!({
                "name": sig.name,
                "kind": sig.kind,
                "unit": sig.unit,
                "value": value,
            });
            let lower = sig.name.to_ascii_lowercase();
            if sig.kind == SignalKind::Voltage || lower.starts_with("v(") {
                node_voltages.push(entry);
            } else if sig.kind == SignalKind::Current || lower.starts_with("i(") {
                branch_currents.push(entry);
            } else {
                other.push(entry);
            }
        }

        Ok(json!({
            "plot_index": plot_idx,
            "plot_name": plot.plot_name,
            "point_count": plot.point_count(),
            "stale": self.is_sim_stale(),
            "node_voltages": node_voltages,
            "branch_currents": branch_currents,
            "other": other,
        }))
    }
}

fn sample_point(
    plot: &Plot,
    sig: &Signal,
    xs: &[f64],
    x_val: f64,
    stale: bool,
) -> Result<Value, EngineError> {
    match &sig.data {
        SignalData::Real(ys) => {
            let value = value_at_x(xs, ys, x_val).ok_or_else(|| {
                EngineError::InvalidParams(format!("`x={x_val}` is outside plot X bounds"))
            })?;
            Ok(json!({
                "plot_name": plot.plot_name,
                "signal": sig.name,
                "kind": sig.kind,
                "unit": sig.unit,
                "is_complex": false,
                "stale": stale,
                "x": x_val,
                "value": value,
            }))
        }
        SignalData::Complex(cs) => {
            let res: Vec<f64> = cs.iter().map(|c| c.re).collect();
            let ims: Vec<f64> = cs.iter().map(|c| c.im).collect();
            let re = value_at_x(xs, &res, x_val).ok_or_else(|| {
                EngineError::InvalidParams(format!("`x={x_val}` is outside plot X bounds"))
            })?;
            let im = value_at_x(xs, &ims, x_val).ok_or_else(|| {
                EngineError::InvalidParams(format!("`x={x_val}` is outside plot X bounds"))
            })?;
            let c = Complex64::new(re, im);
            Ok(json!({
                "plot_name": plot.plot_name,
                "signal": sig.name,
                "kind": sig.kind,
                "unit": sig.unit,
                "is_complex": true,
                "stale": stale,
                "x": x_val,
                "re": re,
                "im": im,
                "magnitude_db": c.magnitude_db(),
                "phase_deg": c.phase_deg(),
            }))
        }
        SignalData::Digital(_) => {
            let ys: Vec<f64> = (0..xs.len())
                .map(|idx| sig.data.real_at(idx).unwrap_or(f64::NAN))
                .collect();
            let value = value_at_x(xs, &ys, x_val).ok_or_else(|| {
                EngineError::InvalidParams(format!("`x={x_val}` is outside plot X bounds"))
            })?;
            Ok(json!({
                "plot_name": plot.plot_name,
                "signal": sig.name,
                "kind": sig.kind,
                "unit": sig.unit,
                "is_complex": false,
                "stale": stale,
                "x": x_val,
                "value": value,
            }))
        }
    }
}

fn downsample_indices(indices: &[usize], max_points: usize) -> Vec<usize> {
    if indices.len() <= max_points {
        return indices.to_vec();
    }
    if max_points <= 1 {
        return indices.first().copied().into_iter().collect();
    }
    let mut out = Vec::with_capacity(max_points);
    let last = indices.len() - 1;
    for step in 0..max_points {
        let pos = (step * last) / (max_points - 1);
        if let Some(&idx) = indices.get(pos)
            && out.last().copied() != Some(idx)
        {
            out.push(idx);
        }
    }
    out
}

fn parse_range_param(raw: Option<&Value>, key: &str) -> Result<Option<(f64, f64)>, EngineError> {
    let Some(val) = raw else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let arr = val
        .as_array()
        .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be [a, b]")))?;
    if arr.len() != 2 {
        return Err(EngineError::InvalidParams(format!(
            "`{key}` must contain exactly 2 numbers"
        )));
    }
    let a = parse_required_f64_param(&json!({ "v": arr.first() }), "v")?;
    let b = parse_required_f64_param(&json!({ "v": arr.get(1) }), "v")?;
    Ok(Some((a, b)))
}

fn measure_single_plot(
    plot_idx: usize,
    plot: &Plot,
    sig_name: &str,
    params: &Value,
    window: Option<(f64, f64)>,
    cursors_pair: Option<(f64, f64)>,
    stale: bool,
) -> Result<Value, EngineError> {
    let (_, sig) = plot.signal_by_name(sig_name).ok_or_else(|| {
        EngineError::InvalidParams(format!("signal `{sig_name}` not found in plot {plot_idx}"))
    })?;
    let xs = plot
        .x_values()
        .ok_or_else(|| EngineError::InvalidParams("plot has no numeric X axis".into()))?;

    match &sig.data {
        SignalData::Real(ys) => {
            let stats = compute_stats(&xs, ys, window);
            let crossings = if let Some(threshold) = params.get("threshold").and_then(Value::as_f64)
            {
                if !threshold.is_finite() {
                    return Err(EngineError::InvalidParams(
                        "`threshold` must be finite".into(),
                    ));
                }
                let edge = match params.get("edge").and_then(Value::as_str) {
                    None | Some("both") => EdgeKind::Both,
                    Some("rising") => EdgeKind::Rising,
                    Some("falling") => EdgeKind::Falling,
                    Some(other) => {
                        return Err(EngineError::InvalidParams(format!(
                            "invalid `edge` `{other}` (expected rising, falling, or both)"
                        )));
                    }
                };
                Some(find_crossings(&xs, ys, threshold, edge, 256))
            } else {
                None
            };
            let cursors = cursors_pair.map(|(a, b)| {
                evaluate_cursors(&xs, &[(&sig.name, &sig.unit, ys.as_slice())], a, b)
            });
            Ok(json!({
                "plot_index": plot_idx,
                "plot_name": plot.plot_name,
                "signal": sig.name,
                "kind": sig.kind,
                "unit": sig.unit,
                "is_complex": false,
                "stale": stale,
                "stats": stats,
                "crossings": crossings,
                "cursors": cursors,
            }))
        }
        SignalData::Complex(cs) => {
            let ratio_storage: Vec<Complex64>;
            let values: &[Complex64] =
                if let Some(ref_name) = params.get("ref_signal").and_then(Value::as_str) {
                    let (_, ref_sig) = plot.signal_by_name(ref_name).ok_or_else(|| {
                        EngineError::InvalidParams(format!(
                            "ref_signal `{ref_name}` not found in plot {plot_idx}"
                        ))
                    })?;
                    let SignalData::Complex(ref_cs) = &ref_sig.data else {
                        return Err(EngineError::InvalidParams(format!(
                            "ref_signal `{ref_name}` is not complex"
                        )));
                    };
                    ratio_storage = cs
                        .iter()
                        .zip(ref_cs.iter())
                        .map(|(&num, &den)| complex_div(num, den))
                        .collect();
                    &ratio_storage
                } else {
                    cs.as_slice()
                };

            let bode = analyze_bode(&xs, values);
            let mag_db: Vec<f64> = values.iter().map(|c| c.magnitude_db()).collect();
            let phase_deg: Vec<f64> = values.iter().map(|c| c.phase_deg()).collect();
            let mag_db_stats = compute_stats(&xs, &mag_db, window);
            let cursors = cursors_pair.map(|(a, b)| {
                let mag_name = format!("|{}| (dB)", sig.name);
                let ph_name = format!("∠{} (deg)", sig.name);
                evaluate_cursors(
                    &xs,
                    &[
                        (&mag_name, "dB", mag_db.as_slice()),
                        (&ph_name, "deg", phase_deg.as_slice()),
                    ],
                    a,
                    b,
                )
            });
            Ok(json!({
                "plot_index": plot_idx,
                "plot_name": plot.plot_name,
                "signal": sig.name,
                "kind": sig.kind,
                "unit": sig.unit,
                "is_complex": true,
                "stale": stale,
                "bode": bode,
                "mag_db_stats": mag_db_stats,
                "cursors": cursors,
            }))
        }
        SignalData::Digital(_) => {
            let ys: Vec<f64> = (0..xs.len())
                .map(|idx| sig.data.real_at(idx).unwrap_or(f64::NAN))
                .collect();
            let stats = compute_stats(&xs, &ys, window);
            Ok(json!({
                "plot_index": plot_idx,
                "plot_name": plot.plot_name,
                "signal": sig.name,
                "kind": sig.kind,
                "unit": sig.unit,
                "is_complex": false,
                "stale": stale,
                "stats": stats,
            }))
        }
    }
}

fn resolve_overlay_plot_indices(
    dataset: &WaveformDataset,
    primary_idx: usize,
    params: &Value,
) -> Result<Vec<usize>, EngineError> {
    let compatible = dataset.compatible_plot_indices(primary_idx);
    let mut selected: Vec<usize> = Vec::new();

    if let Some(plots_val) = params.get("plots")
        && !plots_val.is_null()
    {
        let arr = plots_val.as_array().ok_or_else(|| {
            EngineError::InvalidParams("`plots` must be an array of plot indices".into())
        })?;
        for item in arr {
            let idx = item
                .as_u64()
                .and_then(|u| usize::try_from(u).ok())
                .ok_or_else(|| {
                    EngineError::InvalidParams(
                        "`plots` entries must be non-negative integers".into(),
                    )
                })?;
            if idx >= dataset.plots.len() {
                return Err(EngineError::InvalidParams(format!(
                    "plot index {idx} out of bounds"
                )));
            }
            if !compatible.contains(&idx) {
                return Err(EngineError::InvalidParams(format!(
                    "plot {idx} has incompatible X axis for overlay with plot {primary_idx}"
                )));
            }
            if !selected.contains(&idx) {
                selected.push(idx);
            }
        }
    }

    if let Some(corners_val) = params.get("corners")
        && !corners_val.is_null()
    {
        let arr = corners_val.as_array().ok_or_else(|| {
            EngineError::InvalidParams("`corners` must be an array of corner names".into())
        })?;
        for item in arr {
            let name = item.as_str().map(str::trim).ok_or_else(|| {
                EngineError::InvalidParams("`corners` entries must be strings".into())
            })?;
            let found = compatible
                .iter()
                .copied()
                .find(|&idx| {
                    dataset.plots.get(idx).is_some_and(|p| {
                        p.corner
                            .as_deref()
                            .is_some_and(|c| c.eq_ignore_ascii_case(name))
                            || p.display_label(idx).eq_ignore_ascii_case(name)
                    })
                })
                .ok_or_else(|| {
                    EngineError::InvalidParams(format!("no compatible plot for corner `{name}`"))
                })?;
            if !selected.contains(&found) {
                selected.push(found);
            }
        }
    }

    if selected.is_empty() {
        selected.push(primary_idx);
    }
    Ok(selected)
}

fn expand_panes_for_corners(
    dataset: &WaveformDataset,
    base_panes: &[PaneSpec],
    overlay_indices: &[usize],
    palette: &ferroschem_waveform::ThemePalette,
) -> Vec<PaneSpec> {
    const STYLES: [LineStyle; 3] = [LineStyle::Solid, LineStyle::Dashed, LineStyle::Dotted];
    base_panes
        .iter()
        .map(|pane| {
            let visible_count = pane.traces.iter().filter(|t| t.visible).count();
            let single_signal = visible_count <= 1;
            let mut next_traces: Vec<TraceSpec> = Vec::new();
            for (sig_idx, base_tr) in pane.traces.iter().enumerate() {
                if !base_tr.visible {
                    continue;
                }
                for (c_pos, &p_idx) in overlay_indices.iter().enumerate() {
                    let Some(c_plot) = dataset.plots.get(p_idx) else {
                        continue;
                    };
                    if ferroschem_waveform::resolve_trace_signal(c_plot, &base_tr.signal).is_err() {
                        continue;
                    }
                    let mut tr = base_tr.clone().with_plot_index(p_idx);
                    let tag = c_plot.display_label(p_idx);
                    let base_label = base_tr.label.as_deref().unwrap_or(&base_tr.signal);
                    tr.label = Some(format!("{base_label} [{tag}]"));
                    if single_signal {
                        tr.color = Some(palette.trace_colors[c_pos % palette.trace_colors.len()]);
                    } else {
                        tr.color =
                            Some(base_tr.color.unwrap_or(
                                palette.trace_colors[sig_idx % palette.trace_colors.len()],
                            ));
                        tr.line_style = STYLES[c_pos % STYLES.len()];
                    }
                    next_traces.push(tr);
                }
            }
            let mut next = pane.clone();
            if !next_traces.is_empty() {
                next.traces = next_traces;
            }
            next
        })
        .collect()
}

fn complex_div(a: Complex64, b: Complex64) -> Complex64 {
    let denom = b.re * b.re + b.im * b.im;
    if denom <= 1e-30 || !denom.is_finite() {
        return Complex64::new(f64::NAN, f64::NAN);
    }
    Complex64::new(
        (a.re * b.re + a.im * b.im) / denom,
        (a.im * b.re - a.re * b.im) / denom,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::test_fixtures::sample_ascii_multiplot;

    #[test]
    fn op_summary_bode_measure_and_plot_render_work_cleanly()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Session::new();
        s.execute(
            "sim.load_raw",
            &json!({ "raw_ascii": sample_ascii_multiplot() }),
        )?;

        // OP summary must include index 0 (`v(in)`) and `i(v1)`.
        let op = s.execute("sim.op.summary", &json!({}))?;
        let voltages = op
            .get("node_voltages")
            .and_then(Value::as_array)
            .ok_or("missing node_voltages")?;
        assert_eq!(voltages.len(), 1);
        assert_eq!(
            voltages
                .first()
                .and_then(|v| v.get("name"))
                .and_then(Value::as_str),
            Some("v(in)")
        );
        let currents = op
            .get("branch_currents")
            .and_then(Value::as_array)
            .ok_or("missing branch_currents")?;
        assert_eq!(currents.len(), 1);

        // AC Bode measurement + PNG/SVG plot rendering
        let meas = s.execute(
            "sim.measure",
            &json!({ "plot": "ac", "signal": "v(out)", "cursor_a": 100.0, "cursor_b": 100000.0 }),
        )?;
        let f3db = meas
            .get("bode")
            .and_then(|b| b.get("cutoff_3db_hz"))
            .and_then(Value::as_f64)
            .ok_or("missing cutoff_3db_hz")?;
        assert!(
            (95_000.0..=101_000.0).contains(&f3db),
            "expected ~97.7 kHz log-interpolated -3dB cutoff, got {f3db}"
        );
        assert!(meas.get("cursors").is_some());

        let png = s.execute(
            "sim.plot.render",
            &json!({ "plot": "ac", "format": "png", "width": 320, "height": 240 }),
        )?;
        let b64 = png
            .get("png_base64")
            .and_then(Value::as_str)
            .ok_or("missing png_base64")?;
        assert!(base64::decode(b64)?.starts_with(b"\x89PNG\r\n\x1a\n"));

        let svg = s.execute(
            "sim.plot.render",
            &json!({ "plot": "ac", "format": "svg", "width": 320, "height": 240 }),
        )?;
        assert!(
            svg.get("svg")
                .and_then(Value::as_str)
                .is_some_and(|text| text.contains("<svg"))
        );
        Ok(())
    }
}
