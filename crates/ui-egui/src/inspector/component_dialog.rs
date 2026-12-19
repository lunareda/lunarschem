// SPDX-License-Identifier: GPL-3.0-or-later
//! Dedicated popup dialog / mobile sheet for editing general schematic
//! component properties (`res`, `capa`, `ind`, `nmos`, `pmos`, `lab_pin`,
//! subcircuits, etc.) without forcing the docked Inspector open.

use std::collections::BTreeMap;

use egui::{Align, Context, Id, Layout, Pos2, Rect, RichText, TextEdit, Ui};
use serde_json::{Value, json};

use crate::app::{FerroSchemUi, ShellLayoutSnapshot};
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::components::overlay::Overlay;
use crate::components::panel::PanelId;
use crate::components::sheet::{Sheet, SheetStop};
use crate::components::text_access::AcceptSetValue;
use crate::shell::phone::{is_phone, keep_focused_field_in_view};
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;
use crate::style::typography::muted_caption;

const PRIMARY_KEY_ORDER: &[&str] = &[
    "name", "value", "model", "lab", "w", "l", "m", "gain", "ratio",
];

/// Draft state for editing a general schematic instance in a dedicated popup/sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentDialogState {
    pub instance_idx: usize,
    pub symbol: String,
    pub instance_name: String,
    pub rows: Vec<(String, String)>,
    pub original_props: Vec<(String, String)>,
    pub new_key: String,
    pub new_value: String,
    pub error: Option<String>,
    pub(crate) multiline_focused: bool,
}

impl FerroSchemUi {
    /// Open the generic Edit Component popup for schematic instance `instance_idx`.
    pub fn open_component_dialog(&mut self, instance_idx: usize) {
        let Some(sch) = self.session.document.as_schematic() else {
            return;
        };
        let Some(inst) = sch.instances.get(instance_idx) else {
            return;
        };

        let mut remaining: BTreeMap<String, String> = inst
            .props
            .iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        let mut rows = Vec::with_capacity(remaining.len());
        for &key in PRIMARY_KEY_ORDER {
            if let Some(val) = remaining.remove(key) {
                rows.push((key.to_owned(), val));
            }
        }
        for (key, val) in remaining {
            rows.push((key, val));
        }

        let instance_name = inst
            .instance_name()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                inst.symbol
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(&inst.symbol)
                    .trim_end_matches(".sym")
                    .trim_end_matches(".fsym")
            })
            .to_owned();

        self.component_dialog = Some(ComponentDialogState {
            instance_idx,
            symbol: inst.symbol.clone(),
            instance_name,
            original_props: rows.clone(),
            rows,
            new_key: String::new(),
            new_value: String::new(),
            error: None,
            multiline_focused: false,
        });
    }
}

/// Draw the blocking Edit Component popup or mobile sheet when open.
pub(crate) fn show_component_dialog(
    ui_state: &mut FerroSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(mut dialog) = ui_state.component_dialog.clone() else {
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
    let title = format!("Edit Component — {}", dialog.instance_name);

    enum Action {
        Keep(Box<ComponentDialogState>),
        Cancel,
        OpenInspector,
        Apply(Vec<(String, String)>),
    }
    let mut action: Option<Action> = None;

    let mut render_body = |ui: &mut Ui, max_w: f32, max_scroll_h: f32, close_btn: bool| {
        let mut close_clicked = false;
        let mut inspector_clicked = false;

        if close_btn {
            ui.horizontal(|ui| {
                ui.label(crate::style::typography::panel_title(&title, theme));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close =
                        icon_button(ui, IconId::Close, "Close [Esc]", theme.text_muted, true);
                    if close.clicked() {
                        close_clicked = true;
                    }
                    layout.register_rect("modal.component.close", close.rect);
                });
            });
            ui.separator();
        }

        ui.horizontal_wrapped(|ui| {
            ui.label(muted_caption(format!("Symbol: {}", dialog.symbol), theme));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let btn = ui
                    .small_button("Open in Inspector")
                    .on_hover_text("Close dialog and expand docked/floating Inspector");
                if btn.clicked() {
                    inspector_clicked = true;
                }
                layout.register_rect("modal.component.inspector", btn.rect);
            });
        });
        ui.add_space(6.0);

        dialog.multiline_focused = false;
        let mut remove_idx: Option<usize> = None;
        let mut add_clicked = false;

        egui::ScrollArea::vertical()
            .id_salt("component_dialog_scroll")
            .max_height(max_scroll_h)
            .auto_shrink([false, !phone])
            .show(ui, |ui| {
                let body_w = ui.available_width().min(max_w).max(160.0);
                let margin_x =
                    f32::from(crate::style::INPUT_MARGIN.left + crate::style::INPUT_MARGIN.right);
                let gap = ui.spacing().item_spacing.x.max(4.0);
                let trash_reserve = 28.0;

                for (idx, (key, value)) in dialog.rows.iter_mut().enumerate() {
                    let multiline = value.contains('\n') || value.len() > 28;
                    let removable = key != "name";
                    if multiline {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{key} =")).color(theme.text_muted));
                            if removable {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let del = icon_button(
                                        ui,
                                        IconId::Trash,
                                        "Delete property",
                                        theme.danger,
                                        true,
                                    );
                                    if del.clicked() {
                                        remove_idx = Some(idx);
                                    }
                                });
                            }
                        });
                        let edit_w = (body_w - margin_x - 4.0).max(80.0);
                        let resp = ui
                            .add(
                                TextEdit::multiline(value)
                                    .desired_rows(2)
                                    .margin(crate::style::INPUT_MARGIN)
                                    .desired_width(edit_w),
                            )
                            .accept_set_value(ui, value);
                        if resp.has_focus() {
                            dialog.multiline_focused = true;
                        }
                        if resp.changed() {
                            dialog.error = None;
                        }
                        layout.register_rect(format!("modal.component.prop.{key}"), resp.rect);
                    } else {
                        ui.horizontal(|ui| {
                            let lbl =
                                ui.label(RichText::new(format!("{key} =")).color(theme.text_muted));
                            let action_w = if removable { trash_reserve } else { 4.0 };
                            let edit_w =
                                (body_w - lbl.rect.width() - gap - action_w - margin_x).max(70.0);
                            let resp = ui
                                .add(
                                    TextEdit::singleline(value)
                                        .margin(crate::style::INPUT_MARGIN)
                                        .desired_width(edit_w),
                                )
                                .accept_set_value(ui, value);
                            if resp.changed() {
                                dialog.error = None;
                            }
                            layout.register_rect(format!("modal.component.prop.{key}"), resp.rect);
                            if removable {
                                let del = icon_button(
                                    ui,
                                    IconId::Trash,
                                    "Delete property",
                                    theme.danger,
                                    true,
                                );
                                if del.clicked() {
                                    remove_idx = Some(idx);
                                }
                            }
                        });
                    }
                    ui.add_space(3.0);
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let add_space = (body_w - trash_reserve - gap * 2.0 - margin_x * 2.0).max(90.0);
                    let key_w = (add_space * 0.36).clamp(48.0, 120.0);
                    let val_w = (add_space - key_w).max(52.0);
                    let key_edit = ui
                        .add(
                            TextEdit::singleline(&mut dialog.new_key)
                                .margin(crate::style::INPUT_MARGIN)
                                .hint_text("key")
                                .desired_width(key_w),
                        )
                        .accept_set_value(ui, &mut dialog.new_key);
                    layout.register_rect("modal.component.prop.new_key", key_edit.rect);
                    let val_edit = ui
                        .add(
                            TextEdit::singleline(&mut dialog.new_value)
                                .margin(crate::style::INPUT_MARGIN)
                                .hint_text("value")
                                .desired_width(val_w),
                        )
                        .accept_set_value(ui, &mut dialog.new_value);
                    layout.register_rect("modal.component.prop.new_value", val_edit.rect);
                    if key_edit.changed() || val_edit.changed() {
                        dialog.error = None;
                    }
                    let add_btn = icon_button(
                        ui,
                        IconId::Plus,
                        "Add property",
                        theme.accent,
                        !dialog.new_key.trim().is_empty(),
                    );
                    layout.register_rect("modal.component.prop.add", add_btn.rect);
                    if add_btn.clicked() {
                        add_clicked = true;
                    }
                });

                if phone {
                    let visible = ui.clip_rect();
                    keep_focused_field_in_view(ui, visible);
                }
            });

        if let Some(idx) = remove_idx {
            dialog.rows.remove(idx);
            dialog.error = None;
        }
        if add_clicked {
            fold_pending_new_prop(&mut dialog);
        }

        if close_clicked {
            action = Some(Action::Cancel);
            return;
        }
        if inspector_clicked {
            action = Some(Action::OpenInspector);
            return;
        }

        ui.add_space(6.0);
        let submit_enter = enter && !dialog.multiline_focused;
        let outcome = Dialog::new(
            DialogButton::id("OK", "modal.component.ok"),
            DialogButton::id("Cancel", "modal.component.cancel"),
        )
        .error(dialog.error.as_deref())
        .enter(submit_enter)
        .footer(ui, theme, layout);

        action = Some(match outcome {
            Some(DialogOutcome::Primary) => {
                let mut next = dialog.clone();
                if let Err(msg) = fold_pending_new_prop_checked(&mut next) {
                    next.error = Some(msg);
                    Action::Keep(Box::new(next))
                } else {
                    Action::Apply(next.rows)
                }
            }
            Some(DialogOutcome::Cancel | DialogOutcome::Extra) => Action::Cancel,
            None => Action::Keep(Box::new(dialog.clone())),
        });
    };

    if phone {
        let shown = Sheet::new(Id::new("component_dialog_sheet"), sheet_bounds, &title)
            .initial(SheetStop::Full)
            .backdrop(true)
            .show(ctx, theme, |ui| {
                let avail_w = ui.available_width();
                let max_h = (sheet_bounds.height() - 150.0).max(160.0);
                render_body(ui, avail_w, max_h, false);
            });
        layout.register_rect("modal.component.panel", shown.rect);
        if shown.closed {
            action = Some(Action::Cancel);
        }
    } else {
        let max_w = (screen.width() - 48.0).clamp(280.0, 460.0);
        let max_scroll_h = (screen.height() - 180.0).clamp(160.0, 560.0);
        let shown = Overlay::centred(Id::new("component_dialog_modal"), screen)
            .backdrop(true)
            .show(ctx, theme, |ui| {
                ui.set_min_width(max_w.min(360.0));
                ui.set_max_width(max_w);
                render_body(ui, max_w, max_scroll_h, true);
            });
        layout.register_rect("modal.component.panel", shown.rect);
    }

    match action {
        Some(Action::Keep(next)) => ui_state.component_dialog = Some(*next),
        Some(Action::Cancel) => ui_state.component_dialog = None,
        Some(Action::OpenInspector) => {
            ui_state.component_dialog = None;
            ui_state.open_panel(PanelId::Inspector);
        }
        Some(Action::Apply(next_rows)) => {
            ui_state.component_dialog = None;
            apply_component_edits(
                ui_state,
                dialog.instance_idx,
                &dialog.instance_name,
                &dialog.original_props,
                &next_rows,
            );
        }
        None => {}
    }
    ctx.request_repaint();
}

fn fold_pending_new_prop(dialog: &mut ComponentDialogState) {
    let _ = fold_pending_new_prop_checked(dialog);
}

fn fold_pending_new_prop_checked(dialog: &mut ComponentDialogState) -> Result<(), String> {
    let key = dialog.new_key.trim().to_owned();
    let val = dialog.new_value.trim().to_owned();
    if key.is_empty() {
        if !val.is_empty() {
            return Err("Enter a property key before applying.".to_owned());
        }
        return Ok(());
    }
    if let Some((_, existing)) = dialog.rows.iter_mut().find(|(k, _)| k == &key) {
        *existing = val;
    } else {
        dialog.rows.push((key, val));
    }
    dialog.new_key.clear();
    dialog.new_value.clear();
    dialog.error = None;
    Ok(())
}

fn apply_component_edits(
    ui_state: &mut FerroSchemUi,
    instance_idx: usize,
    instance_name: &str,
    original: &[(String, String)],
    updated: &[(String, String)],
) {
    let target = json!({ "kind": "instance", "index": instance_idx });
    let orig_map: BTreeMap<&str, &str> = original
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let next_map: BTreeMap<&str, &str> = updated
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();

    let mut commands: Vec<Value> = Vec::new();
    for &orig_key in orig_map.keys() {
        if !next_map.contains_key(orig_key) {
            commands.push(json!({
                "id": "sch.prop.remove",
                "params": { "target": target, "key": orig_key },
            }));
        }
    }
    for (key, val) in updated {
        if orig_map.get(key.as_str()).copied() != Some(val.as_str()) {
            commands.push(json!({
                "id": "sch.prop.set",
                "params": { "target": target, "key": key, "value": val },
            }));
        }
    }

    match commands.len() {
        0 => {}
        1 => {
            if let Some(cmd) = commands.into_iter().next()
                && let (Some(id), Some(params)) =
                    (cmd.get("id").and_then(Value::as_str), cmd.get("params"))
                && let Err(err) = ui_state.session.execute(id, params)
            {
                ui_state.report_error(err.to_string());
                return;
            }
            ui_state.sync_from_revision();
        }
        _ => {
            let label = format!("Edit {instance_name}");
            if let Err(err) = ui_state.session.execute(
                "edit.batch",
                &json!({ "label": label, "commands": commands }),
            ) {
                ui_state.report_error(err.to_string());
                return;
            }
            ui_state.sync_from_revision();
        }
    }
}
