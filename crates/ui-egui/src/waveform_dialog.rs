// SPDX-License-Identifier: GPL-3.0-or-later
//! Modal foreground dialog for manual X/Y axis limits, tick steps, and trace expressions.

use egui::{Id, Key, Order, RichText, Vec2};
use ferroschem_waveform::{Plot, ScaleMode, resolve_trace_signal};

use crate::app::FerroSchemUi;
use crate::theme::UiTheme;
use crate::waveform_state::{
    WaveformPaneConfig, WaveformTraceConfig, WaveformUiState, parse_si_number,
};

/// Which axis or trace expression the modal dialog is editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisDialogKind {
    XAxis,
    LeftYAxis { pane_idx: usize },
    RightYAxis { pane_idx: usize },
    AddExpression { pane_idx: Option<usize> },
    EditTrace { pane_idx: usize, trace_idx: usize },
}

/// Transient modal dialog state for editing axis bounds/ticks or trace expressions.
#[derive(Debug, Clone)]
pub struct AxisEditDialog {
    pub kind: AxisDialogKind,
    pub min_draft: String,
    pub max_draft: String,
    pub step_draft: String,
    pub expr_draft: String,
    pub label_draft: String,
    pub scale_draft: ScaleMode,
    pub error: Option<String>,
}

impl AxisEditDialog {
    /// Construct an X-axis range/scale/tick editor.
    #[must_use]
    pub fn for_x_axis(range: Option<(f64, f64)>, step: Option<f64>, scale: ScaleMode) -> Self {
        Self {
            kind: AxisDialogKind::XAxis,
            min_draft: range.map_or_else(String::new, |(a, _)| format_plain_num(a)),
            max_draft: range.map_or_else(String::new, |(_, b)| format_plain_num(b)),
            step_draft: step.map_or_else(String::new, format_plain_num),
            expr_draft: String::new(),
            label_draft: String::new(),
            scale_draft: scale,
            error: None,
        }
    }

    /// Construct a Left Y-axis range/scale/tick editor.
    #[must_use]
    pub fn for_left_y(
        pane_idx: usize,
        range: Option<(f64, f64)>,
        step: Option<f64>,
        scale: ScaleMode,
    ) -> Self {
        Self {
            kind: AxisDialogKind::LeftYAxis { pane_idx },
            min_draft: range.map_or_else(String::new, |(a, _)| format_plain_num(a)),
            max_draft: range.map_or_else(String::new, |(_, b)| format_plain_num(b)),
            step_draft: step.map_or_else(String::new, format_plain_num),
            expr_draft: String::new(),
            label_draft: String::new(),
            scale_draft: scale,
            error: None,
        }
    }

    /// Construct a Right Y-axis range/scale/tick editor.
    #[must_use]
    pub fn for_right_y(pane_idx: usize, range: Option<(f64, f64)>, step: Option<f64>) -> Self {
        Self {
            kind: AxisDialogKind::RightYAxis { pane_idx },
            min_draft: range.map_or_else(String::new, |(a, _)| format_plain_num(a)),
            max_draft: range.map_or_else(String::new, |(_, b)| format_plain_num(b)),
            step_draft: step.map_or_else(String::new, format_plain_num),
            expr_draft: String::new(),
            label_draft: String::new(),
            scale_draft: ScaleMode::Linear,
            error: None,
        }
    }

    /// Construct a trace-expression add dialog.
    #[must_use]
    pub fn for_add_expr(pane_idx: Option<usize>) -> Self {
        Self {
            kind: AxisDialogKind::AddExpression { pane_idx },
            min_draft: String::new(),
            max_draft: String::new(),
            step_draft: String::new(),
            expr_draft: String::new(),
            label_draft: String::new(),
            scale_draft: ScaleMode::Linear,
            error: None,
        }
    }

    /// Construct an existing-trace expression/label editor.
    #[must_use]
    pub fn for_edit_trace(pane_idx: usize, trace_idx: usize, trace: &WaveformTraceConfig) -> Self {
        Self {
            kind: AxisDialogKind::EditTrace {
                pane_idx,
                trace_idx,
            },
            min_draft: String::new(),
            max_draft: String::new(),
            step_draft: String::new(),
            expr_draft: trace.expr.clone(),
            label_draft: trace.label.clone().unwrap_or_default(),
            scale_draft: ScaleMode::Linear,
            error: None,
        }
    }
}

fn format_plain_num(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    if v == 0.0 {
        return "0".to_owned();
    }
    let abs = v.abs();
    if !(1e-3..1e5).contains(&abs) {
        format!("{v:.4e}")
    } else {
        let mut s = format!("{v:.6}");
        if s.contains('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
        }
        s
    }
}

/// Modal foreground window for manual X/Y axis bounds, tick steps, and trace expressions.
pub(crate) fn show_axis_edit_dialog(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    plot: &Plot,
) {
    let Some(mut dlg) = ui_state.waveform_ui.axis_dialog.take() else {
        return;
    };

    let title = match dlg.kind {
        AxisDialogKind::XAxis => "X Axis Settings",
        AxisDialogKind::LeftYAxis { pane_idx } => {
            if pane_idx == 0 {
                "Left Y Axis Settings"
            } else {
                "Pane Y Axis Settings"
            }
        }
        AxisDialogKind::RightYAxis { .. } => "Right Y Axis Settings",
        AxisDialogKind::AddExpression { .. } => "Add Trace Expression",
        AxisDialogKind::EditTrace { .. } => "Edit Trace Expression",
    };

    let mut open = true;
    let mut keep_open = true;
    let enter_pressed = ctx.input(|i| i.key_pressed(Key::Enter));
    let esc_pressed = ctx.input(|i| i.key_pressed(Key::Escape));

    egui::Window::new(title)
        .id(Id::new("waveform_axis_edit_dialog"))
        .order(Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .frame(theme.card_frame())
        .show(ctx, |ui| {
            ui.set_width(320.0);
            match dlg.kind {
                AxisDialogKind::AddExpression { .. } | AxisDialogKind::EditTrace { .. } => {
                    ui.label(
                        RichText::new(
                            "Expression (e.g. v(vin)-v(vout), v(out)/v(in), db(v(out)), v(out)*i(r1))",
                        )
                        .small()
                        .color(theme.text_muted),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut dlg.expr_draft)
                            .hint_text("v(vin) - v(vout)")
                            .desired_width(300.0),
                    );
                    ui.add_space(4.0);
                    ui.label(RichText::new("Custom Label (optional)").small());
                    ui.add(
                        egui::TextEdit::singleline(&mut dlg.label_draft)
                            .hint_text("Auto from expression")
                            .desired_width(300.0),
                    );
                }
                AxisDialogKind::XAxis
                | AxisDialogKind::LeftYAxis { .. }
                | AxisDialogKind::RightYAxis { .. } => {
                    ui.label(
                        RichText::new(
                            "Leave blank for autoscale. Supports SI suffixes (e.g. 100u, 2.5k, 1meg).",
                        )
                        .small()
                        .color(theme.text_muted),
                    );
                    egui::Grid::new("axis_edit_grid")
                        .num_columns(2)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Min / Bottom:");
                            ui.add(
                                egui::TextEdit::singleline(&mut dlg.min_draft)
                                    .hint_text("auto")
                                    .desired_width(180.0),
                            );
                            ui.end_row();

                            ui.label("Max / Top:");
                            ui.add(
                                egui::TextEdit::singleline(&mut dlg.max_draft)
                                    .hint_text("auto")
                                    .desired_width(180.0),
                            );
                            ui.end_row();

                            ui.label("Tick Step:");
                            ui.add(
                                egui::TextEdit::singleline(&mut dlg.step_draft)
                                    .hint_text("auto")
                                    .desired_width(180.0),
                            );
                            ui.end_row();
                        });

                    if !matches!(dlg.kind, AxisDialogKind::RightYAxis { .. }) {
                        ui.horizontal(|ui| {
                            ui.label("Scale:");
                            ui.selectable_value(&mut dlg.scale_draft, ScaleMode::Linear, "Linear");
                            ui.selectable_value(&mut dlg.scale_draft, ScaleMode::Log10, "Log10");
                        });
                    }
                }
            }

            if let Some(err) = &dlg.error {
                ui.add_space(4.0);
                ui.label(RichText::new(err).small().color(theme.danger));
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Apply").clicked() || enter_pressed {
                    match apply_axis_dialog(&mut ui_state.waveform_ui, plot, &dlg) {
                        Ok(()) => keep_open = false,
                        Err(msg) => dlg.error = Some(msg),
                    }
                }
                if ui.button("Cancel").clicked() || esc_pressed {
                    keep_open = false;
                }
                if matches!(
                    dlg.kind,
                    AxisDialogKind::XAxis
                        | AxisDialogKind::LeftYAxis { .. }
                        | AxisDialogKind::RightYAxis { .. }
                ) && ui.button("Auto").clicked()
                {
                    dlg.min_draft.clear();
                    dlg.max_draft.clear();
                    dlg.step_draft.clear();
                }
            });
        });

    if open && keep_open {
        ui_state.waveform_ui.axis_dialog = Some(dlg);
    }
}

fn apply_axis_dialog(
    state: &mut WaveformUiState,
    plot: &Plot,
    dlg: &AxisEditDialog,
) -> Result<(), String> {
    match dlg.kind {
        AxisDialogKind::AddExpression { pane_idx } => {
            let expr = dlg.expr_draft.trim();
            resolve_trace_signal(plot, expr).map_err(|e| e.to_string())?;
            let mut tr = WaveformTraceConfig::new(expr);
            let lbl = dlg.label_draft.trim();
            if !lbl.is_empty() {
                tr.label = Some(lbl.to_owned());
            }
            if let Some(idx) = pane_idx
                && let Some(pane) = state.panes.get_mut(idx)
            {
                pane.traces.push(tr);
                state.select_pane(idx);
            } else {
                state.panes.push(WaveformPaneConfig::with_traces(vec![tr]));
                if let Some(last) = state.panes.len().checked_sub(1) {
                    state.select_pane(last);
                }
            }
            Ok(())
        }
        AxisDialogKind::EditTrace {
            pane_idx,
            trace_idx,
        } => {
            let expr = dlg.expr_draft.trim();
            resolve_trace_signal(plot, expr).map_err(|e| e.to_string())?;
            let Some(tr) = state
                .panes
                .get_mut(pane_idx)
                .and_then(|p| p.traces.get_mut(trace_idx))
            else {
                return Err("Trace no longer exists.".to_owned());
            };
            tr.expr = expr.to_owned();
            let lbl = dlg.label_draft.trim();
            tr.label = (!lbl.is_empty()).then(|| lbl.to_owned());
            Ok(())
        }
        AxisDialogKind::XAxis
        | AxisDialogKind::LeftYAxis { .. }
        | AxisDialogKind::RightYAxis { .. } => {
            let range = parse_optional_range(&dlg.min_draft, &dlg.max_draft, dlg.scale_draft)?;
            let step = parse_optional_step(&dlg.step_draft)?;
            state.push_zoom_snapshot();
            match dlg.kind {
                AxisDialogKind::XAxis => {
                    state.x_range = range;
                    state.x_tick_step = step;
                    state.x_scale_override = Some(dlg.scale_draft);
                }
                AxisDialogKind::LeftYAxis { pane_idx } => {
                    if let Some(pane) = state.panes.get_mut(pane_idx) {
                        pane.y_range = range;
                        pane.y_tick_step = step;
                        pane.y_scale = dlg.scale_draft;
                    }
                }
                AxisDialogKind::RightYAxis { pane_idx } => {
                    if let Some(pane) = state.panes.get_mut(pane_idx) {
                        pane.right_y_range = range;
                        pane.right_y_tick_step = step;
                    }
                }
                AxisDialogKind::AddExpression { .. } | AxisDialogKind::EditTrace { .. } => {}
            }
            Ok(())
        }
    }
}

fn parse_optional_range(
    min_s: &str,
    max_s: &str,
    scale: ScaleMode,
) -> Result<Option<(f64, f64)>, String> {
    let a_trim = min_s.trim();
    let b_trim = max_s.trim();
    if a_trim.is_empty() && b_trim.is_empty() {
        return Ok(None);
    }
    let a = parse_si_number(a_trim).ok_or_else(|| "Invalid Min value.".to_owned())?;
    let b = parse_si_number(b_trim).ok_or_else(|| "Invalid Max value.".to_owned())?;
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    if (hi - lo).abs() <= 1e-18 {
        return Err("Min and Max must be distinct.".to_owned());
    }
    if scale == ScaleMode::Log10 && lo <= 0.0 {
        return Err("Log10 scale requires positive bounds (> 0).".to_owned());
    }
    Ok(Some((lo, hi)))
}

fn parse_optional_step(step_s: &str) -> Result<Option<f64>, String> {
    let t = step_s.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let s = parse_si_number(t).ok_or_else(|| "Invalid Tick Step.".to_owned())?;
    if s <= 0.0 {
        return Err("Tick Step must be positive.".to_owned());
    }
    Ok(Some(s))
}
