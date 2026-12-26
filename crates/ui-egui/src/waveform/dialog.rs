// SPDX-License-Identifier: GPL-3.0-or-later
//! Modal foreground dialog for manual X/Y axis limits, tick steps, and trace expressions.

use egui::{Id, Key, LayerId, Order, Pos2, Rect, RichText, Vec2};
use lunarwave::{Plot, ScaleMode};
use lunarwave_egui::state::dialog::apply_axis_dialog;
pub use lunarwave_egui::state::dialog::{AxisDialogKind, AxisEditDialog};

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::components::panel::{FloatingId, PanelId};
use crate::components::sheet::{Sheet, SheetStop};
use crate::components::text_access::AcceptSetValue;
use crate::style::theme::UiTheme;
use crate::style::typography::panel_title;

/// Id of the expression field within its dialog.
const EXPR_FIELD: &str = "expr_field";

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
fn other_dialogs(ui_state: &LunarSchemUi, ctx: &egui::Context, owner: FloatingId) -> Vec<Rect> {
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
    ui_state: &mut LunarSchemUi,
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
    let mut window = egui::Window::new(panel_title(title, theme))
        .id(window_id)
        .order(Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .frame(theme.modal_frame());
    if let Some(position) = position {
        window = window.current_pos(position);
    }
    let opened = position.is_some();
    let shown = window.show(ctx, |ui| {
        if opened {
            let field = ui.id().with(EXPR_FIELD);
            ui.data_mut(|d| d.insert_temp(field, true));
        }
        outcome = axis_dialog_body(ui, &mut dlg, theme, layout, plot, enter_pressed, 340.0);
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
    plot: &Plot,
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
            let expr_id = ui.id().with(EXPR_FIELD);
            let expr = ui
                .add(
                    egui::TextEdit::singleline(&mut dlg.expr_draft)
                        .id(expr_id)
                        .margin(crate::style::INPUT_MARGIN)
                        .hint_text("v(vin) - v(vout)")
                        .desired_width(field_w),
                )
                .accept_set_value(ui, &mut dlg.expr_draft);
            // A new dialog takes the keys, or they would act on the canvas behind it. Its first
            // frame only measures it and cannot hold the focus.
            if ui.is_visible() && ui.data_mut(|d| d.remove_temp::<bool>(expr_id)).is_some() {
                expr.request_focus();
            }
            layout.register_rect("waveform.dialog.expr", expr.rect);
            show_expr_suggestions(ui, &mut dlg.expr_draft, plot);
            ui.add_space(4.0);
            ui.label("Custom Label (optional)");
            ui.add(
                egui::TextEdit::singleline(&mut dlg.label_draft)
                    .margin(crate::style::INPUT_MARGIN)
                    .hint_text("Auto from expression")
                    .desired_width(field_w),
            )
            .accept_set_value(ui, &mut dlg.label_draft);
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
                    )
                    .accept_set_value(ui, &mut dlg.min_draft);
                    ui.end_row();

                    ui.label("Max / Top:");
                    ui.add(
                        egui::TextEdit::singleline(&mut dlg.max_draft)
                            .margin(crate::style::INPUT_MARGIN)
                            .hint_text("auto")
                            .desired_width((field_w - 140.0).max(140.0)),
                    )
                    .accept_set_value(ui, &mut dlg.max_draft);
                    ui.end_row();

                    ui.label("Tick Step:");
                    ui.add(
                        egui::TextEdit::singleline(&mut dlg.step_draft)
                            .margin(crate::style::INPUT_MARGIN)
                            .hint_text("auto")
                            .desired_width((field_w - 140.0).max(140.0)),
                    )
                    .accept_set_value(ui, &mut dlg.step_draft);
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
    ui_state: &mut LunarSchemUi,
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
                    outcome =
                        axis_dialog_body(ui, &mut dlg, theme, layout, plot, enter_pressed, width);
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

fn show_expr_suggestions(ui: &mut egui::Ui, draft: &mut String, plot: &Plot) {
    ui.add_space(3.0);
    ui.horizontal_wrapped(|ui| {
        for func in ["db(", "ph(", "d(", "avg("] {
            if ui.small_button(func.trim_end_matches('(')).clicked() {
                if draft.trim().is_empty() {
                    draft.push_str(func);
                } else {
                    *draft = format!("{func}{draft})");
                }
            }
        }
    });
    let split = draft
        .rfind(|c: char| {
            !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '(' | ')' | '[' | ']'))
        })
        .map_or(0, |idx| idx + 1);
    let token = draft.get(split..).unwrap_or("").trim_start().to_owned();
    let query = token.to_ascii_lowercase();
    let matches: Vec<&str> = plot
        .signals
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != plot.x_index)
        .map(|(_, s)| s.name.as_str())
        .filter(|s| query.is_empty() || s.to_ascii_lowercase().contains(&query))
        .take(6)
        .collect();
    if matches.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for sig in matches {
            if ui.small_button(sig).clicked() {
                if token.is_empty() {
                    draft.push_str(sig);
                } else {
                    let prefix_len = draft.len().saturating_sub(token.len());
                    draft.truncate(prefix_len);
                    draft.push_str(sig);
                }
            }
        }
    });
}
