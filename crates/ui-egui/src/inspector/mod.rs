// SPDX-License-Identifier: GPL-3.0-or-later
//! Content of the context `Inspector` panel, with live
//! property editing (`sch.prop.set`/`remove`) and instance transforms (`rotate`/`flip`/`delete`).

pub(crate) mod behavioral;
pub(crate) mod component_dialog;
pub(crate) mod labels;
pub(crate) mod source;
pub(crate) mod source_dialog;
pub(crate) mod symbol;

use egui::{Align, Layout, TextEdit};
use ferroschem_core::{Document, SymbolResolver};
use serde_json::{Value, json};

use crate::app::{FerroSchemUi, ShellLayoutSnapshot};
use crate::components::panel::PanelView;
use crate::components::text_access::AcceptSetValue;
use crate::style::icons::{IconId, icon_button, icon_label_button};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title_accent, section_heading};

/// Body of the context `Inspector` panel.
pub(crate) const VIEW: PanelView<FerroSchemUi> = PanelView {
    caption: |_| String::new(),
    document: |_| String::new(),
    header_lead: |_, _, _| {},
    header_actions: |_, _, _| {},
    body: |cx, ui, frame| {
        cx.sync_inspector_drafts();
        show_inspector_body(cx, ui, frame.theme, frame.layout, frame.width);
    },
};

fn show_inspector_body(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    panel_width: f32,
) {
    if let Some(net) = ui_state.inspected_net.clone() {
        let mut probe_clicked = false;
        ui.horizontal(|ui| {
            ui.label(panel_title_accent("Net", theme.accent));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_label_button(ui, IconId::Probe, "Probe", false, theme.accent)
                    .on_hover_text("Plot V(net) in Waveform Viewer (Shift+Click for new pane)")
                    .clicked()
                {
                    probe_clicked = true;
                }
                layout.register("inspector.net.probe");
            });
        });
        if probe_clicked {
            let new_pane = ui.input(|i| i.modifiers.shift);
            ui_state.probe_net(&net.name, new_pane);
        }
        ui.label(format!("Name: {}", net.name));
        ui.label(format!("Bus Width: {}", net.bus_width));
        if net.is_global {
            let kind = net.global_kind.as_deref().unwrap_or("Global");
            ui.label(format!("Scope: {kind}"));
        }
        if net.is_port {
            ui.label("Sheet Port: yes");
        }
        if net.is_noconn {
            ui.label("NoConn: yes");
        }
        ui.label(format!("Wires: {}", net.wire_indices.len()));
        if net.signals.len() > 1 {
            let preview: Vec<&str> = net.signals.iter().take(8).map(String::as_str).collect();
            let suffix = if net.signals.len() > 8 { ", ..." } else { "" };
            ui.label(format!("Signals: {}{suffix}", preview.join(", ")));
        }
        if !net.device_pins.is_empty() {
            ui.separator();
            ui.label(section_heading(
                format!("Device Pins ({})", net.device_pins.len()),
                theme,
            ));
            for pin in &net.device_pins {
                let inst_lbl = pin.instance_name.as_deref().unwrap_or("inst");
                ui.label(format!("{inst_lbl}.{}", pin.pin_name));
            }
        }
        layout.register("inspector.net.details");
        return;
    }

    let sel = ui_state.session.selection.clone();
    if sel.len() > 1 {
        show_multi_selection(ui_state, ui, theme, layout, &sel);
        return;
    }
    if crate::inspector::symbol::show_selected_graphic_inspector(ui_state, ui, theme, layout, &sel)
    {
        return;
    }

    match &ui_state.session.document {
        Document::Schematic(sch) if sel.instances.len() == 1 => {
            if let Some(&idx) = sel.instances.first()
                && let Some(inst) = sch.instances.get(idx)
            {
                let symbol = inst.symbol.clone();
                let pos = inst.pos;
                let rot_deg = inst.rot.degrees();
                let flip = inst.flip;
                let has_label_offsets = !inst.label_offsets.is_empty();
                let prop_pairs: Vec<(String, String)> = inst
                    .props
                    .iter()
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect();
                let (
                    probe_actions,
                    is_vsource,
                    is_isource,
                    is_directive,
                    uses_generic_model,
                    label_entries,
                    all_texts_hidden,
                ) = {
                    let resolver = ui_state.session.resolver();
                    let sym = inst
                        .embedded_symbol
                        .as_ref()
                        .or_else(|| resolver.resolve_symbol(&inst.symbol));
                    let label_entries = sym
                        .map(|s| ferroschem_render::instance_label_info(inst, s, None, ""))
                        .unwrap_or_default();
                    let all_texts_hidden = inst
                        .props
                        .get("hide_texts")
                        .is_some_and(|v| v.trim().eq_ignore_ascii_case("true") || v.trim() == "1");
                    let src_kind = crate::sim::analysis::is_source_instance(inst, &resolver);
                    let is_vsource = src_kind == Some(false);
                    let is_isource = src_kind == Some(true);
                    let is_directive =
                        crate::sim::analysis::is_directive_text_instance(inst, &resolver);
                    let has_card = inst.props.get("device_model").is_some()
                        || inst.props.get("spice_sym_def").is_some()
                        || sym.is_some_and(|s| {
                            s.props.get("device_model").is_some()
                                || s.props.get("spice_sym_def").is_some()
                        });
                    let model_name = inst.props.get("model").map(str::trim).unwrap_or("");
                    let uses_generic_model = !has_card
                        && matches!(
                            model_name.to_ascii_uppercase().as_str(),
                            "NMOS" | "PMOS" | "D" | "NPN" | "PNP"
                        );
                    let probe = if let Some(conn) = ui_state.connectivity.as_ref()
                        && let Some(sym) = sym
                        && crate::canvas::probe::is_electrical_device(inst, sym, conn, idx)
                        && let Some(name) = inst
                            .props
                            .get("name")
                            .map(str::trim)
                            .filter(|n| !n.is_empty())
                    {
                        let cur = if sym.pins.len() == 2 {
                            Some((format!("i({name})"), format!("I({name})")))
                        } else {
                            sym.pins.first().map(|p0| {
                                (
                                    format!("i({name}:{})", p0.name),
                                    format!("I({name}:{})", p0.name),
                                )
                            })
                        };
                        let pwr = crate::canvas::probe::build_power_expr(idx, name, sym, conn);
                        Some((cur, pwr))
                    } else {
                        None
                    };
                    (
                        probe,
                        is_vsource,
                        is_isource,
                        is_directive,
                        uses_generic_model,
                        label_entries,
                        all_texts_hidden,
                    )
                };

                ui.label(panel_title_accent("Instance", theme.accent));
                ui.label(format!("Symbol: {symbol}"));
                ui.label(format!(
                    "Pos: ({:.1}, {:.1})  Rot: {rot_deg}°  Flip: {flip}",
                    pos.x, pos.y
                ));
                ui.horizontal(|ui| {
                    if icon_button(
                        ui,
                        IconId::RotateCw,
                        "Rotate 90° [Ctrl/Cmd+R]",
                        theme.text_primary,
                        true,
                    )
                    .clicked()
                    {
                        let _ = ui_state.rotate_selected_instances(1);
                    }
                    layout.register("inspector.action.rotate");
                    if icon_button(
                        ui,
                        IconId::FlipH,
                        "Flip Horizontal [X]",
                        theme.text_primary,
                        true,
                    )
                    .clicked()
                    {
                        let _ = ui_state.flip_selected_instances("x");
                    }
                    layout.register("inspector.action.flip_x");
                    if icon_button(
                        ui,
                        IconId::FlipV,
                        "Flip Vertical [Y]",
                        theme.text_primary,
                        true,
                    )
                    .clicked()
                    {
                        let _ = ui_state.flip_selected_instances("y");
                    }
                    layout.register("inspector.action.flip_y");
                    if icon_button(
                        ui,
                        IconId::EditSymbol,
                        "Edit Symbol in Tab",
                        theme.text_primary,
                        true,
                    )
                    .clicked()
                    {
                        let _ = ui_state.open_selected_instance_symbol();
                    }
                    layout.register("inspector.action.edit_symbol");
                    if icon_button(ui, IconId::Trash, "Delete [Del]", theme.danger, true).clicked()
                    {
                        let _ = ui_state.delete_selection();
                    }
                    layout.register("inspector.action.delete");
                });
                if has_label_offsets {
                    let reset_btn = ui.small_button("Reset Label Positions");
                    layout.register_rect("inspector.action.reset_labels", reset_btn.rect);
                    if reset_btn.clicked() {
                        let _ = ui_state
                            .session
                            .execute("sch.instance.reset_labels", &json!({ "instance": idx }));
                        ui_state.sync_from_revision();
                    }
                }

                if let Some(conn) = &ui_state.connectivity {
                    let inst_pins: Vec<_> = conn
                        .pin_to_net
                        .iter()
                        .filter(|p| p.instance_index == idx)
                        .collect();
                    if !inst_pins.is_empty() {
                        ui.separator();
                        ui.label(section_heading("Connected Pins", theme));
                        for p in inst_pins {
                            ui.label(format!("pin #{} -> {}", p.pin_index, p.net));
                        }
                    }
                }

                if let Some((cur, pwr)) = probe_actions {
                    ui.horizontal_wrapped(|ui| {
                        let shift = ui.input(|i| i.modifiers.shift);
                        if let Some((expr, label)) = cur {
                            if ui.small_button(format!("Probe {label}")).clicked() {
                                ui_state.handle_probe_request(
                                    crate::canvas::probe::ProbeRequest::Current {
                                        expr,
                                        label,
                                        new_pane: shift,
                                    },
                                );
                            }
                            layout.register("inspector.action.probe_current");
                        }
                        if let Some((expr, label)) = pwr {
                            if ui.small_button(format!("Probe {label}")).clicked() {
                                ui_state.handle_probe_request(
                                    crate::canvas::probe::ProbeRequest::Power {
                                        expr,
                                        label,
                                        new_pane: shift,
                                    },
                                );
                            }
                            layout.register("inspector.action.probe_power");
                        }
                    });
                }

                let target = json!({ "kind": "instance", "index": idx });
                if is_vsource || is_isource {
                    ui.horizontal_wrapped(|ui| {
                        let btn = ui.small_button("Configure Source...");
                        layout.register_rect("inspector.action.configure_source", btn.rect);
                        if btn.clicked() {
                            ui_state.open_source_dialog(idx);
                        }
                    });
                    if !ui_state.double_click_popup_editor {
                        let cur_val = prop_pairs
                            .iter()
                            .find(|(k, _)| k == "value")
                            .map(|(_, v)| v.as_str())
                            .unwrap_or("");
                        source::show_source_editor(
                            ui_state,
                            ui,
                            theme,
                            layout,
                            source::SourceEditorTarget {
                                instance_idx: idx,
                                target: &target,
                                current_value: cur_val,
                                is_current_source: is_isource && !is_vsource,
                                panel_width,
                            },
                        );
                    }
                } else if is_directive {
                    ui.horizontal_wrapped(|ui| {
                        let edit_btn = ui.small_button("Edit SPICE Directive... [S]");
                        layout.register_rect("inspector.action.edit_directive", edit_btn.rect);
                        if edit_btn.clicked() {
                            ui_state.open_directive_dialog(Some(idx));
                        }
                        let run_btn = ui.small_button("Run [F5]");
                        layout.register_rect("inspector.action.run_sim", run_btn.rect);
                        if run_btn.clicked() {
                            ui_state.trigger_run_sim_interactive();
                        }
                    });
                }
                if uses_generic_model {
                    ui.add(
                        egui::Label::new(muted_caption(
                            "Uses built-in generic model when simulated (define .model or change model= to override).",
                            theme,
                        ))
                        .wrap(),
                    );
                }
                crate::inspector::behavioral::show_behavioral_inspector_section(
                    ui_state,
                    ui,
                    theme,
                    layout,
                    idx,
                    &symbol,
                    &prop_pairs,
                );
                crate::inspector::labels::show_instance_labels_section(
                    ui_state,
                    ui,
                    theme,
                    layout,
                    idx,
                    &label_entries,
                    all_texts_hidden,
                );
                show_editable_properties(
                    ui_state,
                    ui,
                    theme,
                    layout,
                    target,
                    &prop_pairs,
                    panel_width,
                );
            }
        }
        Document::Schematic(sch) if sel.wires.len() == 1 => {
            if let Some(&idx) = sel.wires.first()
                && let Some(wire) = sch.wires.get(idx)
            {
                let a = wire.a;
                let b = wire.b;
                let prop_pairs: Vec<(String, String)> = wire
                    .props
                    .iter()
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect();

                ui.horizontal(|ui| {
                    ui.label(panel_title_accent("Wire", theme.accent));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, IconId::Trash, "Delete Wire [Del]", theme.danger, true)
                            .clicked()
                        {
                            let _ = ui_state.delete_selection();
                        }
                        layout.register("inspector.action.delete");
                    });
                });
                ui.label(format!(
                    "({:.1}, {:.1}) -> ({:.1}, {:.1})",
                    a.x, a.y, b.x, b.y
                ));
                if let Some(conn) = &ui_state.connectivity
                    && let Some(net_name) = conn.wire_to_net.get(&idx.to_string())
                {
                    ui.label(format!("Net: {net_name}"));
                }

                let target = json!({ "kind": "wire", "index": idx });
                show_editable_properties(
                    ui_state,
                    ui,
                    theme,
                    layout,
                    target,
                    &prop_pairs,
                    panel_width,
                );
            }
        }
        Document::Symbol(_) if sel.pins.len() == 1 => {
            if let Some(&idx) = sel.pins.first() {
                crate::inspector::symbol::show_selected_pin_inspector(
                    ui_state, ui, theme, layout, idx,
                );
            }
        }
        Document::Schematic(sch) => {
            ui.label(panel_title_accent("Schematic Summary", theme.accent));
            ui.label(format!("Wires: {}", sch.wires.len()));
            ui.label(format!("Instances: {}", sch.instances.len()));
            let gfx_count = sch.graphics.lines.len()
                + sch.graphics.rects.len()
                + sch.graphics.arcs.len()
                + sch.graphics.polygons.len()
                + sch.graphics.texts.len();
            ui.label(format!("Graphics: {gfx_count}"));
            if let Some(conn) = &ui_state.connectivity {
                ui.label(format!("Nets: {}", conn.nets.len()));
                ui.label(format!("Ports: {}", conn.ports.len()));
                if !conn.diagnostics.is_empty() {
                    ui.label(format!(
                        "Diagnostics: {}{}",
                        conn.diagnostics.len(),
                        if conn.has_shorts { " (SHORTS)" } else { "" }
                    ));
                }
            }
        }
        Document::Symbol(_) => {
            crate::inspector::symbol::show_symbol_overview_inspector(ui_state, ui, theme, layout);
        }
    }
}

fn show_multi_selection(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    sel: &ferroschem_engine::SelectionSet,
) {
    ui.label(panel_title_accent("Multi-Selection", theme.accent));
    ui.label(format!("Total Selected: {}", sel.len()));
    ui.label(format!("Instances: {}", sel.instances.len()));
    ui.label(format!("Wires: {}", sel.wires.len()));
    if !sel.pins.is_empty() {
        ui.label(format!("Pins: {}", sel.pins.len()));
    }
    let gfx_total =
        sel.lines.len() + sel.rects.len() + sel.arcs.len() + sel.polygons.len() + sel.texts.len();
    if gfx_total > 0 {
        ui.label(format!(
            "Graphics: {gfx_total} (L:{} R:{} A:{} P:{} T:{})",
            sel.lines.len(),
            sel.rects.len(),
            sel.arcs.len(),
            sel.polygons.len(),
            sel.texts.len()
        ));
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if !sel.instances.is_empty() {
            if icon_button(
                ui,
                IconId::RotateCw,
                "Rotate Selected [Ctrl/Cmd+R]",
                theme.text_primary,
                true,
            )
            .clicked()
            {
                let _ = ui_state.rotate_selected_instances(1);
            }
            if icon_button(ui, IconId::FlipH, "Flip H [X]", theme.text_primary, true).clicked() {
                let _ = ui_state.flip_selected_instances("x");
            }
            if icon_button(ui, IconId::FlipV, "Flip V [Y]", theme.text_primary, true).clicked() {
                let _ = ui_state.flip_selected_instances("y");
            }
        }
        if icon_button(
            ui,
            IconId::Trash,
            "Delete Selected [Del]",
            theme.danger,
            true,
        )
        .clicked()
        {
            let _ = ui_state.delete_selection();
        }
        layout.register("inspector.action.delete");
        if ui.small_button("Clear").clicked() {
            ui_state.clear_selection();
        }
    });
}

fn is_long_property(key: &str, orig_val: &str, draft: &str) -> bool {
    matches!(
        key,
        "value" | "device_model" | "spice_sym_def" | "format" | "template" | "func" | "description"
    ) || orig_val.len() > 20
        || draft.len() > 20
        || orig_val.contains('\n')
        || draft.contains('\n')
        || orig_val.contains(' ')
        || draft.contains(' ')
}

fn is_multiline_property(key: &str, orig_val: &str, draft: &str) -> bool {
    matches!(
        key,
        "device_model" | "spice_sym_def" | "format" | "template" | "description"
    ) || orig_val.contains('\n')
        || draft.contains('\n')
}

pub(crate) fn show_editable_properties(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    target: Value,
    prop_pairs: &[(String, String)],
    panel_width: f32,
) {
    ui.separator();
    ui.label(section_heading("Properties", theme));

    let inner_w = ui.available_width().min(panel_width).max(120.0);
    let margin_x =
        f32::from(crate::style::INPUT_MARGIN.left + crate::style::INPUT_MARGIN.right) + 4.0;
    let spacing_x = ui.spacing().item_spacing.x;
    let trash_reserve = ui.spacing().interact_size.y.max(22.0) + spacing_x + 4.0;

    let mut commit_prop: Option<(String, String)> = None;
    let mut remove_prop: Option<String> = None;
    let primary_key: Option<&str> = ["value", "lab", "model", "func"]
        .into_iter()
        .find(|cand| prop_pairs.iter().any(|(k, _)| k == cand))
        .or_else(|| prop_pairs.first().map(|(k, _)| k.as_str()));
    let focus_primary = std::mem::take(&mut ui_state.focus_inspector_primary_prop);

    for (key, orig_val) in prop_pairs {
        let draft = ui_state
            .inspector_prop_drafts
            .entry(key.clone())
            .or_insert_with(|| orig_val.clone());

        let long_field = is_long_property(key, orig_val, draft);
        let multiline_field = is_multiline_property(key, orig_val, draft);

        let resp = if long_field {
            ui.horizontal(|ui| {
                ui.set_max_width(inner_w);
                ui.label(format!("{key} ="));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, IconId::Trash, "Remove property", theme.text_muted, true)
                        .clicked()
                    {
                        remove_prop = Some(key.clone());
                    }
                });
            });
            let edit_w = (inner_w - margin_x).max(80.0);
            let approx_chars_per_line = (edit_w / 7.5).max(18.0) as usize;
            let visual_lines = (draft.len() / approx_chars_per_line + 1)
                .max(draft.lines().count().max(1))
                .clamp(1, 5) as u8;
            let rows = if multiline_field {
                visual_lines.max(2)
            } else {
                visual_lines
            };
            let edit = TextEdit::multiline(draft)
                .margin(crate::style::INPUT_MARGIN)
                .desired_rows(usize::from(rows))
                .desired_width(edit_w);
            ui.add(edit).accept_set_value(ui, draft)
        } else {
            let mut row_resp: Option<egui::Response> = None;
            ui.horizontal(|ui| {
                ui.set_max_width(inner_w);
                let lbl = ui.label(format!("{key} ="));
                let input_w =
                    (inner_w - lbl.rect.width() - spacing_x - trash_reserve - margin_x).max(60.0);
                let resp = ui
                    .add(
                        TextEdit::singleline(draft)
                            .margin(crate::style::INPUT_MARGIN)
                            .desired_width(input_w),
                    )
                    .accept_set_value(ui, draft);
                if icon_button(ui, IconId::Trash, "Remove property", theme.text_muted, true)
                    .clicked()
                {
                    remove_prop = Some(key.clone());
                }
                row_resp = Some(resp);
            });
            row_resp.unwrap_or_else(|| ui.label(String::new()))
        };

        if focus_primary && primary_key == Some(key.as_str()) {
            resp.request_focus();
        }
        let esc_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if resp.lost_focus() && esc_pressed {
            *draft = orig_val.clone();
        } else {
            let enter_pressed = if long_field {
                let (enter, shift, cmd) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::Enter),
                        i.modifiers.shift,
                        i.modifiers.command,
                    )
                });
                if multiline_field {
                    resp.has_focus() && enter && cmd
                } else if (resp.has_focus() || resp.changed()) && enter && !shift {
                    if draft.contains('\n') {
                        *draft = draft.replace(['\r', '\n'], "");
                    }
                    true
                } else {
                    false
                }
            } else {
                resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            };
            if enter_pressed {
                resp.surrender_focus();
            }
            if (resp.commits(ui) || enter_pressed) && draft != orig_val {
                commit_prop = Some((key.clone(), draft.clone()));
            }
        }
        layout.register_rect(format!("inspector.prop.{key}"), resp.rect);
    }

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.set_max_width(inner_w);
        let avail = (inner_w - trash_reserve - 2.0 * spacing_x - 2.0 * margin_x).max(96.0);
        let key_w = (avail * 0.36).clamp(48.0, 96.0);
        let val_w = (avail - key_w).max(48.0);
        let key = ui
            .add(
                TextEdit::singleline(&mut ui_state.inspector_new_key)
                    .margin(crate::style::INPUT_MARGIN)
                    .hint_text("key")
                    .desired_width(key_w),
            )
            .accept_set_value(ui, &mut ui_state.inspector_new_key);
        layout.register_rect("inspector.prop.new_key", key.rect);
        let val = ui
            .add(
                TextEdit::singleline(&mut ui_state.inspector_new_value)
                    .margin(crate::style::INPUT_MARGIN)
                    .hint_text("value")
                    .desired_width(val_w),
            )
            .accept_set_value(ui, &mut ui_state.inspector_new_value);
        let can_add = !ui_state.inspector_new_key.trim().is_empty();
        let enter_add = can_add
            && (key.has_focus() || val.has_focus())
            && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if icon_button(ui, IconId::Plus, "Add Property", theme.accent, can_add).clicked()
            || enter_add
        {
            let new_key = ui_state.inspector_new_key.trim().to_owned();
            let new_val = ui_state.inspector_new_value.clone();
            commit_prop = Some((new_key, new_val));
            ui_state.inspector_new_key.clear();
            ui_state.inspector_new_value.clear();
        }
        layout.register("inspector.prop.add");
    });

    if let Some((k, v)) = commit_prop {
        let _ = ui_state.set_property(target, &k, &v);
    } else if let Some(k) = remove_prop {
        let _ = ui_state.remove_property(target, &k);
    }
}
