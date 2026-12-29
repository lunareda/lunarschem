// SPDX-License-Identifier: GPL-3.0-or-later
//! Dedicated popup dialog / mobile sheet for configuring independent voltage &
//! current sources (`vsource` / `isource`).

use egui::{Align, Context, Id, Layout, Pos2, Rect, Ui};
use serde_json::json;

use crate::app::{LunarSchemUi, ShellLayoutSnapshot};
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::components::overlay::Overlay;
use crate::components::sheet::{Sheet, SheetStop};
use crate::shell::phone::{is_phone, keep_focused_field_in_view};
use crate::sim::analysis::{SourceDialogState, is_source_instance};
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title};

use super::source::{
    parse_source_value, show_source_line, show_source_spec_form, source_line_value,
};

impl LunarSchemUi {
    /// Open the dedicated Source Setup popup for `instance_idx` if it is a `vsource`/`isource`.
    pub fn open_source_dialog(&mut self, instance_idx: usize) {
        let resolver = self.session.resolver();
        let Some(sch) = self.session.document.as_schematic() else {
            return;
        };
        let Some(inst) = sch.instances.get(instance_idx) else {
            return;
        };
        let Some(is_current_source) = is_source_instance(inst, &resolver) else {
            return;
        };
        let instance_name = inst
            .instance_name()
            .unwrap_or(if is_current_source { "I?" } else { "V?" })
            .to_owned();
        let raw = inst.props.get("value").unwrap_or("").to_owned();
        self.source_dialog = Some(SourceDialogState {
            instance_idx,
            is_current_source,
            instance_name,
            spec: parse_source_value(&raw),
            line: (!raw.trim().is_empty()).then_some(raw),
        });
    }
}

/// Draw the blocking Source Setup popup or mobile sheet when open.
pub(crate) fn show_source_dialog(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(mut dialog) = ui_state.source_dialog.clone() else {
        return;
    };
    let enter = std::mem::take(&mut ui_state.dialog_enter);
    let phone = is_phone(ctx);
    let screen = ctx.screen_rect();
    let top = layout.canvas_rect.map_or(screen.top(), |r| r.top());
    let bottom = (screen.bottom() - ui_state.keyboard_inset).max(top + 180.0);
    let sheet_bounds = Rect::from_min_max(
        Pos2::new(screen.left(), top),
        Pos2::new(screen.right(), bottom),
    );

    let kind_label = if dialog.is_current_source {
        "Current Source"
    } else {
        "Voltage Source"
    };
    let title = format!("Configure {kind_label} — {}", dialog.instance_name);

    enum OutcomeAction {
        Keep(Box<SourceDialogState>),
        Cancel,
        Apply(String),
    }
    let mut action: Option<OutcomeAction> = None;

    let mut render_body = |ui: &mut Ui, max_w: f32, max_scroll_h: f32, close_btn: bool| {
        let mut close_clicked = false;
        if close_btn {
            ui.horizontal(|ui| {
                ui.label(panel_title(&title, theme));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close =
                        icon_button(ui, IconId::Close, "Close [Esc]", theme.text_muted, true);
                    if close.clicked() {
                        close_clicked = true;
                    }
                    layout.register_rect("modal.source.close", close.rect);
                });
            });
            ui.separator();
        } else {
            ui.label(muted_caption(kind_label, theme));
        }

        egui::ScrollArea::vertical()
            .id_salt("source_dialog_scroll")
            .max_height(max_scroll_h)
            .auto_shrink([false, !phone])
            .show(ui, |ui| {
                let before = dialog.spec.clone();
                let outcome = show_source_spec_form(
                    ui,
                    theme,
                    layout,
                    &mut dialog.spec,
                    super::source::SourceFormOptions {
                        is_current_source: dialog.is_current_source,
                        max_width: max_w,
                        line_below: true,
                    },
                    ("modal_source", ui_state.active_tab_id, dialog.instance_idx),
                );
                if let Some(preset) = outcome.preset_value {
                    // Populate the form from the preset without closing so the user can tweak values first.
                    dialog.spec = parse_source_value(preset);
                    dialog.line = Some(preset.to_owned());
                } else if dialog.spec != before {
                    dialog.line = None;
                }
                if phone {
                    let visible = ui.clip_rect();
                    keep_focused_field_in_view(ui, visible);
                }
            });

        if close_clicked {
            action = Some(OutcomeAction::Cancel);
            return;
        }
        ui.add_space(4.0);
        show_source_line(ui, theme, layout, &mut dialog.spec, &mut dialog.line);
        ui.add_space(6.0);
        let value = source_line_value(&dialog.spec, dialog.line.as_deref());
        let outcome = Dialog::new(
            DialogButton::id("OK", "modal.source.ok"),
            DialogButton::id("Cancel", "modal.source.cancel"),
        )
        .enter(enter)
        .footer(ui, theme, layout);

        action = Some(match outcome {
            Some(DialogOutcome::Primary) => OutcomeAction::Apply(value),
            Some(DialogOutcome::Cancel | DialogOutcome::Extra) => OutcomeAction::Cancel,
            None => OutcomeAction::Keep(Box::new(dialog.clone())),
        });
    };

    if phone {
        let shown = Sheet::new(Id::new("source_dialog_sheet"), sheet_bounds, &title)
            .initial(SheetStop::Full)
            .backdrop(true)
            .show(ctx, theme, |ui| {
                let avail_w = ui.available_width();
                let max_h = (sheet_bounds.height() - 200.0).max(120.0);
                render_body(ui, avail_w, max_h, false);
            });
        layout.register_rect("modal.source.panel", shown.rect);
        if shown.closed {
            action = Some(OutcomeAction::Cancel);
        }
    } else {
        let max_w = (screen.width() - 48.0).clamp(280.0, 500.0);
        let max_scroll_h = (screen.height() - 240.0).clamp(140.0, 560.0);
        let shown = Overlay::centred(Id::new("source_dialog_modal"), screen)
            .backdrop(true)
            .show(ctx, theme, |ui| {
                ui.set_min_width(max_w.min(380.0));
                ui.set_max_width(max_w);
                render_body(ui, max_w, max_scroll_h, true);
            });
        layout.register_rect("modal.source.panel", shown.rect);
    }

    match action {
        Some(OutcomeAction::Keep(next)) => ui_state.source_dialog = Some(*next),
        Some(OutcomeAction::Cancel) => ui_state.source_dialog = None,
        Some(OutcomeAction::Apply(val)) => {
            ui_state.source_dialog = None;
            let _ = ui_state.set_property(
                json!({ "kind": "instance", "index": dialog.instance_idx }),
                "value",
                &val,
            );
        }
        None => {}
    }
    ctx.request_repaint();
}
