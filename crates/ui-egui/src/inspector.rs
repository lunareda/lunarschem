// SPDX-License-Identifier: GPL-3.0-or-later
//! Collapsible, non-focus-stealing Right Context `Inspector` card with live
//! property editing (`sch.prop.set`/`remove`) and instance transforms (`rotate`/`flip`/`delete`).

use egui::{Align, Area, Id, Layout, Order, Pos2, Rect, RichText, TextEdit};
use ferroschem_core::{Document, SymbolResolver};
use serde_json::{Value, json};

use crate::app::{FerroSchemUi, ShellLayoutSnapshot};
use crate::icons::{IconId, icon_button, icon_label_button};
use crate::theme::UiTheme;

const INSPECTOR_WIDTH: f32 = 256.0;
const FLOATING_MARGIN: f32 = 12.0;

/// Render the floating right Context Inspector card.
pub fn show_inspector_card(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) -> f32 {
    ui_state.sync_inspector_drafts();

    let top_y = layout
        .ribbon_rect
        .map_or(canvas_rect.top() + 48.0, |r| r.bottom() + 8.0);
    let card_w = if ui_state.inspector_collapsed {
        if canvas_rect.width() < 680.0 {
            104.0
        } else {
            124.0
        }
    } else if canvas_rect.width() < 760.0 {
        (canvas_rect.width() * 0.38).clamp(150.0, INSPECTOR_WIDTH)
    } else {
        INSPECTOR_WIDTH
    };
    let pos = Pos2::new(canvas_rect.right() - card_w - FLOATING_MARGIN - 20.0, top_y);
    let max_h = (canvas_rect.bottom() - top_y - 64.0).max(120.0);

    let area = Area::new(Id::new("floating_inspector"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            theme.card_frame().show(ui, |ui| {
                ui.set_width(card_w);
                ui.set_max_height(max_h);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Inspector").strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let icon = if ui_state.inspector_collapsed {
                            IconId::ChevronDown
                        } else {
                            IconId::ChevronUp
                        };
                        if icon_button(ui, icon, "Toggle Inspector", theme.text_primary, true)
                            .clicked()
                        {
                            ui_state.inspector_collapsed = !ui_state.inspector_collapsed;
                        }
                        layout.register("inspector.toggle");
                    });
                });

                if ui_state.inspector_collapsed {
                    return;
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("inspector_scroll")
                    .max_height((max_h - 42.0).max(80.0))
                    .show(ui, |ui| {
                        show_inspector_body(ui_state, ui, theme, layout);
                    });
            });
        });

    layout.inspector_rect = Some(area.response.rect);
    if ui_state.inspector_collapsed {
        0.0
    } else {
        area.response.rect.width() + FLOATING_MARGIN * 2.0
    }
}

fn show_inspector_body(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    if let Some(net) = ui_state.inspected_net.clone() {
        let mut probe_clicked = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Net").strong().color(theme.accent));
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
            ui.label(
                RichText::new(format!("Device Pins ({})", net.device_pins.len()))
                    .small()
                    .color(theme.text_muted),
            );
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
    if crate::symbol_inspector::show_selected_graphic_inspector(ui_state, ui, theme, layout, &sel) {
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
                let prop_pairs: Vec<(String, String)> = inst
                    .props
                    .iter()
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect();
                let probe_actions = if let Some(conn) = ui_state.connectivity.as_ref() {
                    let resolver = ui_state.session.resolver();
                    let sym = inst
                        .embedded_symbol
                        .as_ref()
                        .or_else(|| resolver.resolve_symbol(&inst.symbol));
                    if let Some(sym) = sym
                        && crate::canvas_probe::is_electrical_device(inst, sym, conn, idx)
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
                        let pwr = crate::canvas_probe::build_power_expr(idx, name, sym, conn);
                        Some((cur, pwr))
                    } else {
                        None
                    }
                } else {
                    None
                };

                ui.label(RichText::new("Instance").strong().color(theme.accent));
                ui.label(format!("Symbol: {symbol}"));
                ui.label(format!(
                    "Pos: ({:.1}, {:.1})  Rot: {rot_deg}°  Flip: {flip}",
                    pos.x, pos.y
                ));
                ui.horizontal(|ui| {
                    if icon_button(
                        ui,
                        IconId::RotateCw,
                        "Rotate 90° [R]",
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

                if let Some(conn) = &ui_state.connectivity {
                    let inst_pins: Vec<_> = conn
                        .pin_to_net
                        .iter()
                        .filter(|p| p.instance_index == idx)
                        .collect();
                    if !inst_pins.is_empty() {
                        ui.separator();
                        ui.label(
                            RichText::new("Connected Pins")
                                .small()
                                .color(theme.text_muted),
                        );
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
                                    crate::canvas_probe::ProbeRequest::Current {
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
                                    crate::canvas_probe::ProbeRequest::Power {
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
                crate::behavioral_inspector::show_behavioral_inspector_section(
                    ui_state,
                    ui,
                    theme,
                    layout,
                    idx,
                    &symbol,
                    &prop_pairs,
                );
                show_editable_properties(ui_state, ui, theme, layout, target, &prop_pairs);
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
                    ui.label(RichText::new("Wire").strong().color(theme.accent));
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
                show_editable_properties(ui_state, ui, theme, layout, target, &prop_pairs);
            }
        }
        Document::Symbol(_) if sel.pins.len() == 1 => {
            if let Some(&idx) = sel.pins.first() {
                crate::symbol_inspector::show_selected_pin_inspector(
                    ui_state, ui, theme, layout, idx,
                );
            }
        }
        Document::Schematic(sch) => {
            ui.label(
                RichText::new("Schematic Summary")
                    .strong()
                    .color(theme.accent),
            );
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
            crate::symbol_inspector::show_symbol_overview_inspector(ui_state, ui, theme, layout);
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
    ui.label(
        RichText::new("Multi-Selection")
            .strong()
            .color(theme.accent),
    );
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
                "Rotate Selected [R]",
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

pub(crate) fn show_editable_properties(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    target: Value,
    prop_pairs: &[(String, String)],
) {
    ui.separator();
    ui.label(RichText::new("Properties").small().color(theme.text_muted));

    let mut commit_prop: Option<(String, String)> = None;
    let mut remove_prop: Option<String> = None;

    for (key, orig_val) in prop_pairs {
        let draft = ui_state
            .inspector_prop_drafts
            .entry(key.clone())
            .or_insert_with(|| orig_val.clone());

        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{key} =")).small());
            let resp = ui.add(TextEdit::singleline(draft).desired_width(116.0));
            if resp.lost_focus() && draft != orig_val {
                commit_prop = Some((key.clone(), draft.clone()));
            }
            if icon_button(ui, IconId::Trash, "Remove property", theme.text_muted, true).clicked() {
                remove_prop = Some(key.clone());
            }
        });
        layout.register(format!("inspector.prop.{key}"));
    }

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add(
            TextEdit::singleline(&mut ui_state.inspector_new_key)
                .hint_text("key")
                .desired_width(68.0),
        );
        ui.add(
            TextEdit::singleline(&mut ui_state.inspector_new_value)
                .hint_text("value")
                .desired_width(92.0),
        );
        let can_add = !ui_state.inspector_new_key.trim().is_empty();
        if icon_button(ui, IconId::Plus, "Add Property", theme.accent, can_add).clicked() {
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
