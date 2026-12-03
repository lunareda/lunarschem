// SPDX-License-Identifier: GPL-3.0-or-later
//! Interactive `egui::Painter` renderer and pointer navigation (pan, X-zoom,
//! box-zoom, dual A/B cursor dragging, and hover crosshair) backed by
//! [`ferroschem_waveform::PlotLayout`].

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Painter, PointerButton, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind, Vec2,
};
use ferroschem_render::PalettePreset;
use ferroschem_waveform::{
    LineStyle, MAX_PLOT_DIM, MIN_PLOT_DIM, PaneSpec, Plot, PlotColor, PlotLayout, PlotRect,
    PlotSpec, PlotTheme, ScaleMode, SignalData, TraceSpec, build_plot_layout, format_si,
    value_at_x,
};

use crate::theme::{UiTheme, UiThemeId};
use crate::waveform_viewer::WaveformUiState;

/// Frame-by-frame output from [`paint_waveform_canvas`].
#[derive(Debug, Clone, Copy)]
pub struct WaveformCanvasOutput {
    pub canvas_rect: Rect,
    pub hovered_x: Option<f64>,
}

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
///
/// Any pane containing complex signals automatically expands into a synchronized
/// Bode Magnitude (`dB`) + Phase (`deg`) pane pair.
#[must_use]
pub fn build_active_plot_spec(
    plot: &Plot,
    state: &WaveformUiState,
    width: u32,
    height: u32,
    theme: PlotTheme,
) -> Option<PlotSpec> {
    let clamped_w = width.clamp(MIN_PLOT_DIM, MAX_PLOT_DIM);
    let clamped_h = height.clamp(MIN_PLOT_DIM, MAX_PLOT_DIM);

    let mut pane_specs: Vec<PaneSpec> = Vec::new();
    let mut color_offset = 0usize;
    let palette = theme.palette();

    for pane in &state.panes {
        let mut real_traces: Vec<TraceSpec> = Vec::new();
        let mut mag_traces: Vec<TraceSpec> = Vec::new();
        let mut phase_traces: Vec<TraceSpec> = Vec::new();

        for sig_name in &pane.traces {
            let Some((_, sig)) = plot.signal_by_name(sig_name) else {
                continue;
            };
            let color = palette.trace_colors[color_offset % palette.trace_colors.len()];
            color_offset = color_offset.saturating_add(1);
            if sig.data.is_complex() {
                let mut mag = TraceSpec::mag_db(sig.name.clone());
                mag.label = Some(format!("|{}| (dB)", sig.name));
                mag.color = Some(color);
                mag_traces.push(mag);

                let mut phase = TraceSpec::phase_deg(sig.name.clone());
                phase.label = Some(format!("∠{} (deg)", sig.name));
                phase.color = Some(color);
                phase_traces.push(phase);
            } else {
                let mut tr = TraceSpec::real(sig.name.clone());
                tr.color = Some(color);
                real_traces.push(tr);
            }
        }

        if !mag_traces.is_empty() {
            if !real_traces.is_empty() {
                let mut p = PaneSpec::new(real_traces);
                p.title = pane.title.clone();
                pane_specs.push(p);
            }
            let base_title = pane.title.as_deref().unwrap_or("AC Bode");
            let mut mag_pane = PaneSpec::new(mag_traces);
            mag_pane.title = Some(format!("{base_title} — Magnitude (dB)"));
            mag_pane.y_unit_override = Some("dB".to_owned());
            pane_specs.push(mag_pane);

            let mut phase_pane = PaneSpec::new(phase_traces);
            phase_pane.title = Some(format!("{base_title} — Phase (deg)"));
            phase_pane.y_unit_override = Some("deg".to_owned());
            pane_specs.push(phase_pane);
        } else if !real_traces.is_empty() {
            let mut p = PaneSpec::new(real_traces);
            p.title = pane.title.clone();
            pane_specs.push(p);
        }
    }

    if pane_specs.is_empty() {
        return None;
    }

    Some(PlotSpec {
        width: clamped_w,
        height: clamped_h,
        x_scale: state.x_scale_override,
        x_range: state.x_range,
        x_tick_step: None,
        panes: pane_specs,
        cursors: if state.cursors_enabled {
            Some((state.cursor_a, state.cursor_b))
        } else {
            None
        },
        theme,
        show_grid: state.show_grid,
        show_minor_grid: true,
        show_legend: state.show_legend,
    })
}

#[inline]
fn to_color32(c: PlotColor) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

#[inline]
fn to_egui_rect(origin: Pos2, r: PlotRect) -> Rect {
    Rect::from_min_size(
        Pos2::new(origin.x + r.x, origin.y + r.y),
        Vec2::new(r.w, r.h),
    )
}

fn domain_x_at_screen(screen_x: f32, origin_x: f32, layout: &PlotLayout) -> Option<f64> {
    let first_pane = layout.panes.first()?;
    let left = origin_x + first_pane.rect.x;
    let w = first_pane.rect.w;
    if w <= 1.0 || !screen_x.is_finite() {
        return None;
    }
    let u = f64::from((screen_x - left) / w).clamp(0.0, 1.0);
    match layout.x_scale {
        ScaleMode::Linear => {
            let x = layout.x_min + u * (layout.x_max - layout.x_min);
            x.is_finite().then_some(x)
        }
        ScaleMode::Log10 => {
            if layout.x_min <= 0.0 || layout.x_max <= 0.0 {
                return None;
            }
            let lmin = layout.x_min.log10();
            let lmax = layout.x_max.log10();
            let x = 10_f64.powf(lmin + u * (lmax - lmin));
            x.is_finite().then_some(x)
        }
    }
}

fn full_x_bounds(plot: &Plot, scale: ScaleMode) -> Option<(f64, f64)> {
    let xs = plot.x_values()?;
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &x in &xs {
        if !x.is_finite() {
            continue;
        }
        if scale == ScaleMode::Log10 && x <= 0.0 {
            continue;
        }
        if x < lo {
            lo = x;
        }
        if x > hi {
            hi = x;
        }
    }
    if !lo.is_finite() || !hi.is_finite() || hi <= lo {
        None
    } else {
        Some((lo, hi))
    }
}

fn clamp_x_range(lo: f64, hi: f64, scale: ScaleMode) -> Option<(f64, f64)> {
    if !lo.is_finite() || !hi.is_finite() || hi <= lo {
        return None;
    }
    if scale == ScaleMode::Log10 && (lo <= 0.0 || hi <= 0.0) {
        return None;
    }
    Some((lo, hi))
}

/// Paint an interactive waveform plot inside the available `ui` area and process
/// pointer pan, scroll zoom, Shift+drag box zoom, cursor dragging, and hover crosshair.
pub fn paint_waveform_canvas(
    ui: &mut egui::Ui,
    plot: &Plot,
    state: &mut WaveformUiState,
    plot_theme: PlotTheme,
    ui_theme: &UiTheme,
) -> WaveformCanvasOutput {
    let avail = ui.available_rect_before_wrap();
    let rect = Rect::from_min_size(
        avail.min,
        Vec2::new(avail.width().max(120.0), avail.height().max(100.0)),
    );
    let response = ui.allocate_rect(rect, Sense::click_and_drag());

    let width_px = (rect.width().round() as u32).clamp(MIN_PLOT_DIM, MAX_PLOT_DIM);
    let height_px = (rect.height().round() as u32).clamp(MIN_PLOT_DIM, MAX_PLOT_DIM);

    let Some(spec) = build_active_plot_spec(plot, state, width_px, height_px, plot_theme) else {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(4), ui_theme.surface_elevated);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Select a signal on the left (or click a net with Probe [P]) to plot.",
            FontId::proportional(13.0),
            ui_theme.text_muted,
        );
        return WaveformCanvasOutput {
            canvas_rect: rect,
            hovered_x: None,
        };
    };

    let layout = match build_plot_layout(plot, &spec) {
        Ok(l) => l,
        Err(err) => {
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, CornerRadius::same(4), ui_theme.surface_elevated);
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                format!("Unable to lay out plot: {err}"),
                FontId::proportional(12.0),
                ui_theme.danger,
            );
            return WaveformCanvasOutput {
                canvas_rect: rect,
                hovered_x: None,
            };
        }
    };

    let origin = rect.min;
    let hovered_pos = response.hover_pos();
    let hovered_x = hovered_pos.and_then(|pos| {
        let in_any_pane = layout
            .panes
            .iter()
            .any(|p| to_egui_rect(origin, p.rect).contains(pos));
        if in_any_pane {
            domain_x_at_screen(pos.x, origin.x, &layout)
        } else {
            None
        }
    });

    process_waveform_interactions(ui, &response, origin, plot, state, &layout);

    let painter = ui.painter_at(rect);
    paint_layout_into_egui(
        &painter,
        origin,
        &layout,
        state,
        hovered_pos,
        hovered_x,
        plot,
    );

    WaveformCanvasOutput {
        canvas_rect: rect,
        hovered_x,
    }
}

fn process_waveform_interactions(
    ui: &egui::Ui,
    response: &egui::Response,
    origin: Pos2,
    plot: &Plot,
    state: &mut WaveformUiState,
    layout: &PlotLayout,
) {
    if response.double_clicked() {
        state.x_range = None;
        state.box_zoom_start = None;
        state.dragging_cursor = None;
        return;
    }

    let shift_held = ui.input(|i| i.modifiers.shift);
    let pointer_pos = response
        .interact_pointer_pos()
        .or_else(|| response.hover_pos());

    // Start dragging cursor A/B when pressing within ±8 px of a cursor line.
    if response.drag_started_by(PointerButton::Primary)
        && let Some(pos) = pointer_pos
    {
        if state.cursors_enabled
            && let Some(hit_cursor) = layout.cursors.iter().find_map(|c| {
                let cx = origin.x + c.x_px;
                ((pos.x - cx).abs() <= 8.0).then_some(c.label)
            })
        {
            state.dragging_cursor = Some(hit_cursor);
        } else if shift_held {
            state.box_zoom_start = Some(pos);
        }
    }

    if let Some(label) = state.dragging_cursor {
        if response.dragged_by(PointerButton::Primary)
            && let Some(pos) = pointer_pos
            && let Some(x_val) = domain_x_at_screen(pos.x, origin.x, layout)
        {
            if label == "A" {
                state.cursor_a = x_val;
            } else {
                state.cursor_b = x_val;
            }
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if response.drag_stopped() {
            state.dragging_cursor = None;
        }
        return;
    }

    // Shift + primary drag = X-axis box zoom.
    if let Some(start) = state.box_zoom_start {
        if response.drag_stopped() {
            if let Some(end) = pointer_pos
                && (end.x - start.x).abs() >= 6.0
                && let (Some(x0), Some(x1)) = (
                    domain_x_at_screen(start.x, origin.x, layout),
                    domain_x_at_screen(end.x, origin.x, layout),
                )
            {
                let (lo, hi) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
                if let Some(range) = clamp_x_range(lo, hi, layout.x_scale) {
                    state.x_range = Some(range);
                }
            }
            state.box_zoom_start = None;
        }
        return;
    }

    // Primary or middle drag = horizontal pan in linear or log10 space.
    if (response.dragged_by(PointerButton::Primary) || response.dragged_by(PointerButton::Middle))
        && let Some(first_pane) = layout.panes.first()
    {
        let dx_px = response.drag_delta().x;
        let w = first_pane.rect.w;
        if dx_px.abs() > 0.0 && w > 1.0 {
            let frac = f64::from(-dx_px / w);
            match layout.x_scale {
                ScaleMode::Linear => {
                    let span = layout.x_max - layout.x_min;
                    let shift = frac * span;
                    let mut lo = layout.x_min + shift;
                    let mut hi = layout.x_max + shift;
                    if let Some((full_lo, full_hi)) = full_x_bounds(plot, ScaleMode::Linear) {
                        if lo < full_lo {
                            let d = full_lo - lo;
                            lo = full_lo;
                            hi = (hi + d).min(full_hi);
                        }
                        if hi > full_hi {
                            let d = hi - full_hi;
                            hi = full_hi;
                            lo = (lo - d).max(full_lo);
                        }
                    }
                    if let Some(range) = clamp_x_range(lo, hi, ScaleMode::Linear) {
                        state.x_range = Some(range);
                    }
                }
                ScaleMode::Log10 if layout.x_min > 0.0 && layout.x_max > 0.0 => {
                    let lmin = layout.x_min.log10();
                    let lmax = layout.x_max.log10();
                    let shift = frac * (lmax - lmin);
                    let lo = 10_f64.powf(lmin + shift);
                    let hi = 10_f64.powf(lmax + shift);
                    if let Some(range) = clamp_x_range(lo, hi, ScaleMode::Log10) {
                        state.x_range = Some(range);
                    }
                }
                ScaleMode::Log10 => {}
            }
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
    }

    // Scroll wheel / trackpad pinch = X-axis zoom anchored at cursor X.
    if response.hovered()
        && let Some(first_pane) = layout.panes.first()
        && let Some(hover) = response.hover_pos()
    {
        let (scroll_y, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let zoom_factor = if (pinch - 1.0).abs() > 0.002 {
            Some((1.0 / f64::from(pinch)).clamp(0.4, 2.5))
        } else if scroll_y.abs() > 0.5 {
            Some((1.0 - f64::from(scroll_y) * 0.0025).clamp(0.5, 2.0))
        } else {
            None
        };
        if let Some(factor) = zoom_factor
            && first_pane.rect.w > 1.0
        {
            let u = f64::from((hover.x - (origin.x + first_pane.rect.x)) / first_pane.rect.w)
                .clamp(0.0, 1.0);
            match layout.x_scale {
                ScaleMode::Linear => {
                    let anchor = layout.x_min + u * (layout.x_max - layout.x_min);
                    let new_span = (layout.x_max - layout.x_min) * factor;
                    if new_span > 1e-18 {
                        let lo = anchor - u * new_span;
                        let hi = lo + new_span;
                        if let Some(range) = clamp_x_range(lo, hi, ScaleMode::Linear) {
                            state.x_range = Some(range);
                        }
                    }
                }
                ScaleMode::Log10 if layout.x_min > 0.0 && layout.x_max > 0.0 => {
                    let lmin = layout.x_min.log10();
                    let lmax = layout.x_max.log10();
                    let anchor = lmin + u * (lmax - lmin);
                    let new_span = (lmax - lmin) * factor;
                    if new_span > 1e-6 {
                        let lo = 10_f64.powf(anchor - u * new_span);
                        let hi = 10_f64.powf(anchor + (1.0 - u) * new_span);
                        if let Some(range) = clamp_x_range(lo, hi, ScaleMode::Log10) {
                            state.x_range = Some(range);
                        }
                    }
                }
                ScaleMode::Log10 => {}
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_layout_into_egui(
    painter: &Painter,
    origin: Pos2,
    layout: &PlotLayout,
    state: &WaveformUiState,
    hovered_pos: Option<Pos2>,
    hovered_x: Option<f64>,
    plot: &Plot,
) {
    let pal = layout.palette;
    let outer = Rect::from_min_size(origin, Vec2::new(layout.width as f32, layout.height as f32));
    painter.rect_filled(outer, CornerRadius::same(4), to_color32(pal.background));

    if !layout.title.is_empty() {
        painter.text(
            Pos2::new(origin.x + 14.0, origin.y + 8.0),
            Align2::LEFT_TOP,
            &layout.title,
            FontId::proportional(12.0),
            to_color32(pal.text),
        );
    }

    for pane in &layout.panes {
        let pane_rect = to_egui_rect(origin, pane.rect);
        painter.rect_filled(pane_rect, CornerRadius::ZERO, to_color32(pal.plot_bg));

        if layout.show_grid {
            if layout.show_minor_grid {
                let minor_stroke = Stroke::new(0.75_f32, to_color32(pal.grid_minor));
                for &mx in &layout.x_minor_ticks {
                    let x = origin.x + mx;
                    if x >= pane_rect.left() && x <= pane_rect.right() {
                        painter.line_segment(
                            [
                                Pos2::new(x, pane_rect.top()),
                                Pos2::new(x, pane_rect.bottom()),
                            ],
                            minor_stroke,
                        );
                    }
                }
                for &my in &pane.y_minor_ticks {
                    let y = origin.y + my;
                    if y >= pane_rect.top() && y <= pane_rect.bottom() {
                        painter.line_segment(
                            [
                                Pos2::new(pane_rect.left(), y),
                                Pos2::new(pane_rect.right(), y),
                            ],
                            minor_stroke,
                        );
                    }
                }
            }
            let grid_stroke = Stroke::new(1.0_f32, to_color32(pal.grid));
            for xt in &layout.x_ticks {
                let x = origin.x + xt.pos;
                if x >= pane_rect.left() && x <= pane_rect.right() {
                    painter.line_segment(
                        [
                            Pos2::new(x, pane_rect.top()),
                            Pos2::new(x, pane_rect.bottom()),
                        ],
                        grid_stroke,
                    );
                }
            }
            for yt in &pane.y_ticks {
                let y = origin.y + yt.pos;
                if y >= pane_rect.top() && y <= pane_rect.bottom() {
                    painter.line_segment(
                        [
                            Pos2::new(pane_rect.left(), y),
                            Pos2::new(pane_rect.right(), y),
                        ],
                        grid_stroke,
                    );
                }
            }
        }

        // Left Y-axis ticks + labels
        for yt in &pane.y_ticks {
            let y = origin.y + yt.pos;
            painter.text(
                Pos2::new(pane_rect.left() - 6.0, y),
                Align2::RIGHT_CENTER,
                &yt.label,
                FontId::monospace(10.0),
                to_color32(pal.text_muted),
            );
        }

        // Right Y-axis ticks + labels (when dual-axis pane is active)
        if let Some(right) = &pane.right_y {
            for yt in &right.y_ticks {
                let y = origin.y + yt.pos;
                painter.text(
                    Pos2::new(pane_rect.right() + 6.0, y),
                    Align2::LEFT_CENTER,
                    &yt.label,
                    FontId::monospace(10.0),
                    to_color32(pal.text_muted),
                );
            }
        }

        if let Some(title) = &pane.title {
            painter.text(
                Pos2::new(pane_rect.left() + 8.0, pane_rect.top() + 6.0),
                Align2::LEFT_TOP,
                title,
                FontId::proportional(11.0),
                to_color32(pal.text_muted),
            );
        }

        // Clipped trace polylines
        let pane_painter = painter.with_clip_rect(pane_rect);
        for poly in &pane.polylines {
            if poly.points.len() < 2 {
                continue;
            }
            let pts: Vec<Pos2> = poly
                .points
                .iter()
                .map(|pt| Pos2::new(origin.x + pt.x, origin.y + pt.y))
                .collect();
            paint_styled_polyline(
                &pane_painter,
                &pts,
                Stroke::new(poly.line_width.clamp(0.5, 6.0), to_color32(poly.color)),
                poly.line_style,
            );
        }

        if layout.show_legend {
            let mut lx = pane_rect.right() - 8.0;
            let ly = pane_rect.top() + 8.0;
            for poly in pane.polylines.iter().rev() {
                let col = to_color32(poly.color);
                let galley = painter.layout_no_wrap(
                    poly.label.clone(),
                    FontId::monospace(10.0),
                    to_color32(pal.text),
                );
                let w = galley.size().x + 18.0;
                lx -= w;
                if lx < pane_rect.left() + 60.0 {
                    break;
                }
                let chip = Rect::from_min_size(Pos2::new(lx, ly - 2.0), Vec2::new(w, 16.0));
                painter.rect_filled(
                    chip,
                    CornerRadius::same(3),
                    to_color32(pal.background).linear_multiply(0.85),
                );
                painter.line_segment(
                    [
                        Pos2::new(chip.left() + 4.0, chip.center().y),
                        Pos2::new(chip.left() + 12.0, chip.center().y),
                    ],
                    Stroke::new(2.0_f32, col),
                );
                painter.galley(
                    Pos2::new(chip.left() + 15.0, ly),
                    galley,
                    to_color32(pal.text),
                );
                lx -= 6.0;
            }
        }

        painter.rect_stroke(
            pane_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, to_color32(pal.border)),
            StrokeKind::Inside,
        );
    }

    // Bottom X-axis ticks + labels under the last pane
    if let Some(last_pane) = layout.panes.last() {
        let bottom_y = origin.y + last_pane.rect.bottom();
        for xt in &layout.x_ticks {
            let x = origin.x + xt.pos;
            painter.line_segment(
                [Pos2::new(x, bottom_y), Pos2::new(x, bottom_y + 4.0)],
                Stroke::new(1.0_f32, to_color32(pal.axis)),
            );
            painter.text(
                Pos2::new(x, bottom_y + 6.0),
                Align2::CENTER_TOP,
                &xt.label,
                FontId::monospace(10.0),
                to_color32(pal.text_muted),
            );
        }
    }

    // Dual A/B cursors spanning all panes
    if let (Some(first), Some(last)) = (layout.panes.first(), layout.panes.last()) {
        let top_y = origin.y + first.rect.y;
        let bot_y = origin.y + last.rect.bottom();
        for cursor in &layout.cursors {
            let cx = origin.x + cursor.x_px;
            let col = to_color32(cursor.color);
            painter.line_segment(
                [Pos2::new(cx, top_y), Pos2::new(cx, bot_y)],
                Stroke::new(1.5_f32, col),
            );
            let pill = Rect::from_center_size(Pos2::new(cx, top_y - 8.0), Vec2::new(18.0, 14.0));
            painter.rect_filled(pill, CornerRadius::same(3), col);
            painter.text(
                pill.center(),
                Align2::CENTER_CENTER,
                cursor.label,
                FontId::monospace(10.0),
                Color32::from_rgb(16, 18, 24),
            );
        }
    }

    // Box-zoom overlay
    if let (Some(start), Some(cur)) = (state.box_zoom_start, hovered_pos)
        && let (Some(first), Some(last)) = (layout.panes.first(), layout.panes.last())
    {
        let min_x = start.x.min(cur.x);
        let max_x = start.x.max(cur.x);
        let zrect = Rect::from_min_max(
            Pos2::new(min_x, origin.y + first.rect.y),
            Pos2::new(max_x, origin.y + last.rect.bottom()),
        );
        painter.rect(
            zrect,
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(56, 189, 248, 36),
            Stroke::new(1.0_f32, Color32::from_rgb(56, 189, 248)),
            StrokeKind::Inside,
        );
    }

    // Hover crosshair + interpolated value readout
    if let (Some(hx), Some(pos)) = (hovered_x, hovered_pos)
        && let (Some(first), Some(last)) = (layout.panes.first(), layout.panes.last())
    {
        let top_y = origin.y + first.rect.y;
        let bot_y = origin.y + last.rect.bottom();
        painter.line_segment(
            [Pos2::new(pos.x, top_y), Pos2::new(pos.x, bot_y)],
            Stroke::new(1.0_f32, to_color32(pal.text_muted).linear_multiply(0.6)),
        );
        if let Some(xs) = plot.x_values() {
            let mut lines = vec![format!("x = {}", format_si(hx, &layout.x_unit, 3))];
            for pane in &state.panes {
                for sig_name in pane.traces.iter().take(4) {
                    if let Some((_, sig)) = plot.signal_by_name(sig_name) {
                        match &sig.data {
                            SignalData::Real(ys) => {
                                if let Some(v) = value_at_x(&xs, ys, hx) {
                                    lines.push(format!(
                                        "{} = {}",
                                        sig.name,
                                        format_si(v, &sig.unit, 3)
                                    ));
                                }
                            }
                            SignalData::Complex(cs) => {
                                let mags: Vec<f64> = cs.iter().map(|c| c.magnitude_db()).collect();
                                if let Some(db) = value_at_x(&xs, &mags, hx) {
                                    lines.push(format!("|{}| = {:.2} dB", sig.name, db));
                                }
                            }
                            SignalData::Digital(_) => {}
                        }
                    }
                }
            }
            let tip_text = lines.join("\n");
            let galley = painter.layout(
                tip_text,
                FontId::monospace(10.0),
                to_color32(pal.text),
                260.0,
            );
            let pad = Vec2::new(8.0, 6.0);
            let mut tip_min = Pos2::new(pos.x + 12.0, pos.y - galley.size().y - 12.0);
            if tip_min.x + galley.size().x + pad.x * 2.0 > outer.right() {
                tip_min.x = (pos.x - galley.size().x - pad.x * 2.0 - 12.0).max(outer.left() + 4.0);
            }
            if tip_min.y < outer.top() {
                tip_min.y = pos.y + 12.0;
            }
            let tip_rect = Rect::from_min_size(tip_min, galley.size() + pad * 2.0);
            painter.rect(
                tip_rect,
                CornerRadius::same(4),
                to_color32(pal.background).linear_multiply(0.94),
                Stroke::new(1.0_f32, to_color32(pal.border)),
                StrokeKind::Inside,
            );
            painter.galley(tip_min + pad, galley, to_color32(pal.text));
        }
    }
}

fn paint_styled_polyline(painter: &Painter, pts: &[Pos2], stroke: Stroke, style: LineStyle) {
    match style {
        LineStyle::Solid => {
            painter.add(Shape::line(pts.to_vec(), stroke));
        }
        LineStyle::Dashed | LineStyle::Dotted => {
            let (dash_len, gap_len) = match style {
                LineStyle::Dashed => (6.0_f32, 4.0_f32),
                LineStyle::Dotted => (2.0_f32, 3.0_f32),
                LineStyle::Solid => return,
            };
            let cycle = dash_len + gap_len;
            let mut dist = 0.0_f32;
            for win in pts.windows(2) {
                let (a, b) = (win[0], win[1]);
                let delta = b - a;
                let seg_len = delta.length();
                if seg_len <= 1e-4 {
                    continue;
                }
                let dir = delta / seg_len;
                let mut walked = 0.0_f32;
                while walked < seg_len {
                    let phase = (dist + walked) % cycle;
                    if phase < dash_len {
                        let draw_end = (walked + (dash_len - phase)).min(seg_len);
                        painter.line_segment([a + dir * walked, a + dir * draw_end], stroke);
                        walked = draw_end;
                    } else {
                        let skip_end = (walked + (cycle - phase)).min(seg_len);
                        walked = skip_end;
                    }
                }
                dist += seg_len;
            }
        }
    }
}
