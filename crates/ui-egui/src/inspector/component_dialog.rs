// SPDX-License-Identifier: GPL-3.0-or-later
//! Dedicated popup dialog / mobile sheet for editing general schematic
//! component properties (`res`, `capa`, `ind`, `nmos`, `pmos`, `lab_pin`,
//! subcircuits, etc.) without forcing the docked Inspector open.

use std::collections::BTreeMap;

use egui::{Align, Context, Id, Layout, Pos2, Rect, Ui};
use serde_json::{Value, json};

use crate::app::{LunarSchemUi, ShellLayoutSnapshot};
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::components::overlay::Overlay;
use crate::components::panel::PanelId;
use crate::components::prop_rows::{NewProp, PropRow, PropRows};
use crate::components::sheet::{Sheet, SheetStop};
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
    pub(crate) needs_focus: bool,
    pub(crate) multiline_focused: bool,
}

impl LunarSchemUi {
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
                    .trim_end_matches(".lsym")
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
            needs_focus: true,
            multiline_focused: false,
        });
    }
}

/// Draw the blocking Edit Component popup or mobile sheet when open.
pub(crate) fn show_component_dialog(
    ui_state: &mut LunarSchemUi,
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
                let multiline: Vec<bool> =
                    dialog.rows.iter().map(|(_, v)| v.contains('\n')).collect();
                let mut rows: Vec<PropRow<'_>> = dialog
                    .rows
                    .iter_mut()
                    .map(|(key, value)| PropRow {
                        removable: key != "name",
                        key: key.as_str(),
                        draft: value,
                    })
                    .collect();
                let shown = PropRows::new(("modal.component", dialog.instance_idx))
                    .width(body_w)
                    .show(
                        ui,
                        theme,
                        &mut rows,
                        Some(NewProp {
                            key: &mut dialog.new_key,
                            value: &mut dialog.new_value,
                        }),
                    );
                let primary_row_idx = crate::inspector::PRIMARY_FOCUS_KEYS
                    .iter()
                    .find_map(|cand| rows.iter().position(|r| r.key.eq_ignore_ascii_case(cand)))
                    .unwrap_or(0);
                let (enter_key, shift) =
                    ui.input(|i| (i.key_pressed(egui::Key::Enter), i.modifiers.shift));
                let mut edited = false;
                for (row_idx, ((row, resp), &is_multi)) in rows
                    .iter_mut()
                    .zip(&shown.fields)
                    .zip(&multiline)
                    .enumerate()
                {
                    if dialog.needs_focus && row_idx == primary_row_idx {
                        resp.request_focus();
                        // The double-click that opened the dialog ends in this frame, outside the
                        // field, and takes the focus from it again.
                        let clicked = ui.input(|i| {
                            i.pointer.any_down()
                                || i.pointer.any_pressed()
                                || i.pointer.any_released()
                        });
                        if clicked {
                            ui.ctx().request_repaint();
                        } else if !ui.is_sizing_pass() {
                            dialog.needs_focus = false;
                        }
                    }
                    // One-line values stay one line: Enter applies the dialog instead.
                    if !is_multi && resp.has_focus() && enter_key && !shift {
                        *row.draft = row.draft.replace(['\r', '\n'], "");
                    } else if resp.has_focus() {
                        dialog.multiline_focused |= is_multi || row.draft.contains('\n');
                    }
                    edited |= resp.changed();
                    layout.register_rect(format!("modal.component.prop.{}", row.key), resp.rect);
                }
                if rows.is_empty() && !ui.is_sizing_pass() {
                    dialog.needs_focus = false;
                }
                drop(rows);
                for (name, rect) in &shown.controls {
                    layout.register_rect(format!("modal.component.prop.{name}"), *rect);
                }
                if let Some(add) = &shown.add {
                    edited |= add.key.changed() || add.value.changed();
                    add_clicked = add.clicked;
                }
                if edited {
                    dialog.error = None;
                }
                remove_idx = shown.remove;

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
        // `shortcuts.rs` already requires Cmd/Ctrl+Enter when `dialog.multiline_focused` is true.
        let outcome = Dialog::new(
            DialogButton::id("OK", "modal.component.ok"),
            DialogButton::id("Cancel", "modal.component.cancel"),
        )
        .error(dialog.error.as_deref())
        .enter(enter)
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
    ui_state: &mut LunarSchemUi,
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
