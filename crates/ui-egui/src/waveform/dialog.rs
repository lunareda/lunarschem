// SPDX-License-Identifier: GPL-3.0-or-later
//! Modal foreground dialog for manual X/Y axis limits, tick steps, and trace expressions.

use egui::{Id, Key, LayerId, Order, Pos2, Rect, RichText, Vec2};
use ferroschem_waveform::{Plot, ScaleMode, resolve_trace_signal};

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::components::panel::{FloatingId, PanelId};
use crate::components::sheet::{Sheet, SheetStop};
use crate::style::theme::UiTheme;
use crate::waveform::state::{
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
    /// Set once the window has been put beside its viewer.
    pub placed: bool,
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
            placed: false,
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
            placed: false,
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
            placed: false,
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
            placed: false,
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
            placed: false,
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

/// Room a dialog is assumed to take, to keep dialogs off each other.
const DIALOG_SIZE: Vec2 = Vec2::new(370.0, 250.0);
const DIALOG_GAP: f32 = 8.0;

fn dialog_id(owner: FloatingId) -> Id {
    match owner {
        FloatingId::Main(_) => Id::new("waveform_axis_edit_dialog"),
        FloatingId::Pinned(key) => Id::new(("waveform_axis_edit_dialog", key)),
    }
}

/// The dialogs of other viewers on screen.
fn other_dialogs(ui_state: &FerroSchemUi, ctx: &egui::Context, owner: FloatingId) -> Vec<Rect> {
    let visible = ctx.memory(|m| m.areas().visible_layer_ids());
    let pinned = ui_state
        .pinned_panels()
        .iter()
        .map(|p| FloatingId::Pinned(p.key()));
    std::iter::once(FloatingId::Main(PanelId::Waveforms))
        .chain(pinned)
        .filter(|&other| other != owner)
        .map(dialog_id)
        .filter(|&id| visible.contains(&LayerId::new(Order::Foreground, id)))
        .filter_map(|id| ctx.memory(|m| m.area_rect(id)))
        .collect()
}

/// The free place nearest the middle of `panel`.
fn dialog_position(screen: Rect, panel: Rect, taken: &[Rect]) -> Pos2 {
    let max = (screen.max - DIALOG_SIZE).max(screen.min);
    let middle = (panel.center() - DIALOG_SIZE / 2.0).clamp(screen.min, max);
    // Flush against the sides of the dialogs already there.
    let mut xs = vec![middle.x];
    let mut ys = vec![middle.y];
    for other in taken {
        xs.push(other.right() + DIALOG_GAP);
        xs.push(other.left() - DIALOG_GAP - DIALOG_SIZE.x);
        ys.push(other.bottom() + DIALOG_GAP);
        ys.push(other.top() - DIALOG_GAP - DIALOG_SIZE.y);
    }
    xs.iter()
        .flat_map(|&x| {
            ys.iter()
                .map(move |&y| Pos2::new(x, y).clamp(screen.min, max))
        })
        .filter(|&pos| {
            let rect = Rect::from_min_size(pos, DIALOG_SIZE);
            taken.iter().all(|other| !other.intersects(rect))
        })
        .min_by(|a, b| a.distance_sq(middle).total_cmp(&b.distance_sq(middle)))
        .unwrap_or(middle)
}

/// Foreground window for manual X/Y axis bounds, tick steps, and trace
/// expressions. Each viewer has its own, opened near it.
pub(crate) fn show_axis_edit_dialog(
    ui_state: &mut FerroSchemUi,
    ui: &egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    plot: &Plot,
) {
    let Some(mut dlg) = ui_state.waveform_ui.axis_dialog.take() else {
        return;
    };
    let ctx = ui.ctx();
    let owner = ui_state.drawn_viewer();
    let window_id = dialog_id(owner);
    let layer = LayerId::new(Order::Foreground, window_id);
    let position = (!dlg.placed).then(|| {
        let taken = other_dialogs(ui_state, ctx, owner);
        dialog_position(ctx.screen_rect(), ui.max_rect(), &taken)
    });
    if position.is_some() {
        dlg.placed = true;
        // The newest dialog is the one in front.
        ui_state.panels.raise(owner);
    }
    // It stays just above its viewer in the stacking order.
    if let Some(window) = ui_state.viewer_window(owner) {
        ctx.set_sublayer(LayerId::new(Order::Foreground, window), layer);
    }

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
    let mut outcome = None;
    let enter_pressed =
        ui_state.front_dialog == Some(owner) && ctx.input(|i| i.key_pressed(Key::Enter));

    if ui_state.waveform_ui.phone.on {
        show_axis_edit_sheet(ui_state, ui, theme, layout, plot, dlg, title);
        return;
    }

    // ui-components: allow: the axis dialog is a movable, non-modal window
    let mut window = egui::Window::new(title)
        .id(window_id)
        .order(Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .frame(theme.modal_frame());
    if let Some(position) = position {
        window = window.current_pos(position);
    }
    let shown = window.show(ctx, |ui| {
        outcome = axis_dialog_body(ui, &mut dlg, theme, layout, enter_pressed, 340.0);
    });

    let mut keep_open = true;
    match outcome {
        Some(DialogOutcome::Primary) => {
            match apply_axis_dialog(&mut ui_state.waveform_ui, plot, &dlg) {
                Ok(()) => keep_open = false,
                Err(msg) => dlg.error = Some(msg),
            }
            ctx.request_repaint();
        }
        Some(DialogOutcome::Cancel) => keep_open = false,
        Some(DialogOutcome::Extra) => {
            dlg.min_draft.clear();
            dlg.max_draft.clear();
            dlg.step_draft.clear();
        }
        None => {}
    }

    if let Some(shown) = shown {
        let rect = shown.response.rect;
        layout.register_rect("waveform.dialog", rect);
        let pressed = ctx.input(|i| {
            i.pointer
                .press_origin()
                .filter(|_| i.pointer.primary_pressed())
        });
        if pressed.is_some_and(|at| ctx.layer_id_at(at) == Some(layer)) {
            ui_state.panels.raise(owner);
        }
    }

    if open && keep_open {
        ui_state.waveform_ui.axis_dialog = Some(dlg);
    }
}

/// The dialog's fields and buttons, `width` wide: in a window, or in a phone's sheet.
fn axis_dialog_body(
    ui: &mut egui::Ui,
    dlg: &mut AxisEditDialog,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    enter_pressed: bool,
    width: f32,
) -> Option<DialogOutcome> {
    ui.set_width(width);
    let field_w = (width - 20.0).max(160.0);
    match dlg.kind {
        AxisDialogKind::AddExpression { .. } | AxisDialogKind::EditTrace { .. } => {
            ui.label(
                RichText::new(
                    "Expression (e.g. v(vin)-v(vout), v(out)/v(in), db(v(out)), v(out)*i(r1))",
                )
                .small()
                .color(theme.text_muted),
            );
            let expr = ui.add(
                egui::TextEdit::singleline(&mut dlg.expr_draft)
                    .margin(crate::style::INPUT_MARGIN)
                    .hint_text("v(vin) - v(vout)")
                    .desired_width(field_w),
            );
            layout.register_rect("waveform.dialog.expr", expr.rect);
            ui.add_space(4.0);
            ui.label("Custom Label (optional)");
            ui.add(
                egui::TextEdit::singleline(&mut dlg.label_draft)
                    .margin(crate::style::INPUT_MARGIN)
                    .hint_text("Auto from expression")
                    .desired_width(field_w),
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
                            .margin(crate::style::INPUT_MARGIN)
                            .hint_text("auto")
                            .desired_width((field_w - 140.0).max(140.0)),
                    );
                    ui.end_row();

                    ui.label("Max / Top:");
                    ui.add(
                        egui::TextEdit::singleline(&mut dlg.max_draft)
                            .margin(crate::style::INPUT_MARGIN)
                            .hint_text("auto")
                            .desired_width((field_w - 140.0).max(140.0)),
                    );
                    ui.end_row();

                    ui.label("Tick Step:");
                    ui.add(
                        egui::TextEdit::singleline(&mut dlg.step_draft)
                            .margin(crate::style::INPUT_MARGIN)
                            .hint_text("auto")
                            .desired_width((field_w - 140.0).max(140.0)),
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

    let ranged = matches!(
        dlg.kind,
        AxisDialogKind::XAxis
            | AxisDialogKind::LeftYAxis { .. }
            | AxisDialogKind::RightYAxis { .. }
    );
    let mut buttons = Dialog::new(DialogButton::new("Apply"), DialogButton::new("Cancel"))
        .error(dlg.error.as_deref())
        .enter(enter_pressed);
    if ranged {
        buttons = buttons.extra(DialogButton::new("Auto"));
    }
    buttons.footer(ui, theme, layout)
}

/// On a phone the dialog is a sheet above the keyboard, its fields as wide as the screen.
fn show_axis_edit_sheet(
    ui_state: &mut FerroSchemUi,
    ui: &egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    plot: &Plot,
    mut dlg: AxisEditDialog,
    title: &str,
) {
    let ctx = ui.ctx();
    let mut bounds = ctx.screen_rect();
    bounds.max.y = (bounds.max.y - ui_state.keyboard_inset).max(bounds.min.y + 160.0);
    let enter_pressed = ctx.input(|i| i.key_pressed(Key::Enter));
    let id = Id::new("waveform_axis_sheet");
    let mut outcome = None;
    let shown = Sheet::new(id, bounds, title)
        .initial(SheetStop::Full)
        .backdrop(true)
        .show(ctx, theme, |ui| {
            ui.spacing_mut().interact_size.y = 44.0;
            ui.spacing_mut().button_padding = Vec2::new(10.0, 12.0);
            let width = ui.available_width();
            egui::ScrollArea::vertical()
                .id_salt("waveform_axis_sheet_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    outcome = axis_dialog_body(ui, &mut dlg, theme, layout, enter_pressed, width);
                });
        });
    layout.register_rect("waveform.dialog", shown.rect);
    let mut keep_open = !shown.closed;
    match outcome {
        Some(DialogOutcome::Primary) => {
            match apply_axis_dialog(&mut ui_state.waveform_ui, plot, &dlg) {
                Ok(()) => keep_open = false,
                Err(msg) => dlg.error = Some(msg),
            }
        }
        Some(DialogOutcome::Cancel) => keep_open = false,
        Some(DialogOutcome::Extra) => {
            dlg.min_draft.clear();
            dlg.max_draft.clear();
            dlg.step_draft.clear();
        }
        None => {}
    }
    if keep_open {
        ui_state.waveform_ui.axis_dialog = Some(dlg);
    } else {
        Sheet::forget(ctx, id);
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
