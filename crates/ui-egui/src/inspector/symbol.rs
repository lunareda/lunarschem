// SPDX-License-Identifier: GPL-3.0-or-later
//! Symbol metadata, ordered pin list, typed Pin fields, and typed Graphic
//! primitive Inspector sections (`L4 ui-egui`).

use egui::{RichText, TextEdit};
use ferroschem_core::{Document, Graphics, LayerRole, Rotation};
use ferroschem_engine::SelectionSet;
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::canvas::HitTarget;
use crate::components::select::{Select, layer_picker};
use crate::components::text_access::AcceptSetValue;
use crate::inspector::show_editable_properties;
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title_accent, section_heading};

const SYMBOL_TYPE_PRESETS: &[&str] = &[
    "subcircuit",
    "primitive",
    "resistor",
    "capacitor",
    "inductor",
    "vsource",
    "isource",
    "nmos",
    "pmos",
    "label",
    "ipin",
    "opin",
    "iopin",
    "noconn",
];

const PIN_DIR_OPTIONS: &[&str] = &["in", "out", "inout"];

/// Focus-safe draft buffers for symbol metadata, pins, netlist blocks, and selected graphics.
#[derive(Debug, Clone, Default)]
pub(crate) struct SymbolInspectorDrafts {
    pub(crate) sym_type: String,
    pub(crate) sym_format: String,
    pub(crate) sym_verilog_format: String,
    pub(crate) sym_vhdl_format: String,
    pub(crate) sym_template: String,
    pub(crate) block_key: String,
    pub(crate) block_value: String,
    pub(crate) pin_name: String,
    pub(crate) pin_dir: String,
    pub(crate) pin_x: String,
    pub(crate) pin_y: String,
    pub(crate) pin_w: String,
    pub(crate) pin_h: String,
    pub(crate) gfx_layer: LayerRole,
    pub(crate) gfx_ax: String,
    pub(crate) gfx_ay: String,
    pub(crate) gfx_bx: String,
    pub(crate) gfx_by: String,
    pub(crate) gfx_radius: String,
    pub(crate) gfx_start_deg: String,
    pub(crate) gfx_sweep_deg: String,
    pub(crate) gfx_text: String,
    pub(crate) gfx_xscale: String,
    pub(crate) gfx_yscale: String,
    pub(crate) gfx_rot: Rotation,
    pub(crate) gfx_flip: bool,
}

fn doc_graphics(doc: &Document) -> &Graphics {
    match doc {
        Document::Schematic(sch) => &sch.graphics,
        Document::Symbol(sym) => &sym.graphics,
    }
}

fn fmt_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.2}")
    }
}

pub(crate) fn layer_label(layer: LayerRole) -> String {
    match layer {
        LayerRole::SymbolBody => "symbol_body".to_owned(),
        LayerRole::Text => "text".to_owned(),
        LayerRole::Wire => "wire".to_owned(),
        LayerRole::Pin => "pin".to_owned(),
        LayerRole::PinAnnotation => "pin_annotation".to_owned(),
        LayerRole::NetAnnotation => "net_annotation".to_owned(),
        LayerRole::SimAnnotation => "sim_annotation".to_owned(),
        LayerRole::Custom(n) => format!("custom:{n}"),
    }
}

pub(crate) fn sync_symbol_inspector_drafts(ui: &mut FerroSchemUi) {
    let drafts = &mut ui.symbol_inspector_drafts;
    let sel = &ui.session.selection;

    if let Document::Symbol(sym) = &ui.session.document {
        drafts.sym_type = sym.props.get("type").unwrap_or_default().to_owned();
        drafts.sym_format = sym.props.get("format").unwrap_or_default().to_owned();
        drafts.sym_verilog_format = sym
            .props
            .get("verilog_format")
            .unwrap_or_default()
            .to_owned();
        drafts.sym_vhdl_format = sym.props.get("vhdl_format").unwrap_or_default().to_owned();
        drafts.sym_template = sym.props.get("template").unwrap_or_default().to_owned();

        if sel.len() == 1
            && let Some(&idx) = sel.pins.first()
            && let Some(pin) = sym.pins.get(idx)
        {
            drafts.pin_name = pin.name.clone();
            drafts.pin_dir = pin.dir.as_str().to_owned();
            drafts.pin_x = fmt_num(pin.pos.x);
            drafts.pin_y = fmt_num(pin.pos.y);
            drafts.pin_w = fmt_num(pin.size.x);
            drafts.pin_h = fmt_num(pin.size.y);
        }
    }

    if sel.len() != 1 {
        return;
    }
    let graphics = doc_graphics(&ui.session.document);
    if let Some(&idx) = sel.lines.first()
        && let Some(line) = graphics.lines.get(idx)
    {
        drafts.gfx_layer = line.layer;
        drafts.gfx_ax = fmt_num(line.a.x);
        drafts.gfx_ay = fmt_num(line.a.y);
        drafts.gfx_bx = fmt_num(line.b.x);
        drafts.gfx_by = fmt_num(line.b.y);
    } else if let Some(&idx) = sel.rects.first()
        && let Some(rect) = graphics.rects.get(idx)
    {
        drafts.gfx_layer = rect.layer;
        drafts.gfx_ax = fmt_num(rect.a.x);
        drafts.gfx_ay = fmt_num(rect.a.y);
        drafts.gfx_bx = fmt_num(rect.b.x);
        drafts.gfx_by = fmt_num(rect.b.y);
    } else if let Some(&idx) = sel.arcs.first()
        && let Some(arc) = graphics.arcs.get(idx)
    {
        drafts.gfx_layer = arc.layer;
        drafts.gfx_ax = fmt_num(arc.center.x);
        drafts.gfx_ay = fmt_num(arc.center.y);
        drafts.gfx_radius = fmt_num(arc.radius);
        drafts.gfx_start_deg = fmt_num(arc.start_angle);
        drafts.gfx_sweep_deg = fmt_num(arc.arc_angle);
    } else if let Some(&idx) = sel.polygons.first()
        && let Some(poly) = graphics.polygons.get(idx)
    {
        drafts.gfx_layer = poly.layer;
    } else if let Some(&idx) = sel.texts.first()
        && let Some(text) = graphics.texts.get(idx)
    {
        drafts.gfx_layer = text.layer;
        drafts.gfx_text = text.text.clone();
        drafts.gfx_ax = fmt_num(text.pos.x);
        drafts.gfx_ay = fmt_num(text.pos.y);
        drafts.gfx_xscale = fmt_num(text.xscale);
        drafts.gfx_yscale = fmt_num(text.yscale);
        drafts.gfx_rot = text.rot;
        drafts.gfx_flip = text.flip;
    }
}

pub(crate) fn show_symbol_overview_inspector(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(sym) = ui_state.session.document.as_symbol() else {
        return;
    };
    let pin_summaries: Vec<(usize, String, String)> = sym
        .pins
        .iter()
        .enumerate()
        .map(|(i, p)| (i, p.name.clone(), p.dir.as_str().to_owned()))
        .collect();
    let prop_pairs: Vec<(String, String)> = sym
        .props
        .iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let block_pairs: Vec<(String, String)> = sym
        .netlist_blocks
        .iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let orig_type = sym.props.get("type").unwrap_or_default().to_owned();
    let orig_format = sym.props.get("format").unwrap_or_default().to_owned();
    let orig_verilog = sym
        .props
        .get("verilog_format")
        .unwrap_or_default()
        .to_owned();
    let orig_vhdl = sym.props.get("vhdl_format").unwrap_or_default().to_owned();
    let orig_template = sym.props.get("template").unwrap_or_default().to_owned();
    let shape_counts = (
        sym.graphics.lines.len(),
        sym.graphics.rects.len(),
        sym.graphics.arcs.len(),
        sym.graphics.polygons.len(),
        sym.graphics.texts.len(),
    );

    ui.label(panel_title_accent("Symbol Metadata", theme.accent));
    ui.label(muted_caption(
        format!(
            "Pins: {}  L:{} R:{} A:{} P:{} T:{}",
            pin_summaries.len(),
            shape_counts.0,
            shape_counts.1,
            shape_counts.2,
            shape_counts.3,
            shape_counts.4
        ),
        theme,
    ));

    let mut commit_doc_prop: Option<(&str, String)> = None;
    ui.horizontal(|ui| {
        ui.label("type");
        let mut sym_type = ui_state.symbol_inspector_drafts.sym_type.clone();
        let fallback = if sym_type.is_empty() {
            "(none)".to_owned()
        } else {
            sym_type.clone()
        };
        let picked = Select::new("sym_type_preset", &mut sym_type)
            .options(SYMBOL_TYPE_PRESETS.iter().map(|&p| (p.to_owned(), p)))
            .fallback_text(fallback)
            .width(96.0)
            .show(ui);
        if picked.changed {
            ui_state.symbol_inspector_drafts.sym_type = sym_type.clone();
            commit_doc_prop = Some(("type", sym_type));
        }
        let resp = ui
            .add(
                TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.sym_type)
                    .margin(crate::style::INPUT_MARGIN)
                    .desired_width(82.0),
            )
            .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.sym_type);
        if resp.commits(ui) && ui_state.symbol_inspector_drafts.sym_type != orig_type {
            commit_doc_prop = Some(("type", ui_state.symbol_inspector_drafts.sym_type.clone()));
        }
    });
    layout.register("inspector.sym.type");

    for (id, label, draft, orig) in [
        (
            "format",
            "SPICE format",
            &mut ui_state.symbol_inspector_drafts.sym_format,
            &orig_format,
        ),
        (
            "verilog_format",
            "Verilog format",
            &mut ui_state.symbol_inspector_drafts.sym_verilog_format,
            &orig_verilog,
        ),
        (
            "vhdl_format",
            "VHDL format",
            &mut ui_state.symbol_inspector_drafts.sym_vhdl_format,
            &orig_vhdl,
        ),
    ] {
        ui.label(RichText::new(label).color(theme.text_muted));
        let resp = ui
            .add(
                TextEdit::singleline(draft)
                    .margin(crate::style::INPUT_MARGIN)
                    .desired_width(222.0),
            )
            .accept_set_value(ui, draft);
        if resp.commits(ui) && draft != orig {
            commit_doc_prop = Some((id, draft.clone()));
        }
        layout.register(format!("inspector.sym.{id}"));
    }

    ui.label(RichText::new("template").color(theme.text_muted));
    let tpl_resp = ui
        .add(
            TextEdit::multiline(&mut ui_state.symbol_inspector_drafts.sym_template)
                .margin(crate::style::INPUT_MARGIN)
                .desired_rows(2)
                .desired_width(222.0),
        )
        .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.sym_template);
    if tpl_resp.commits(ui) && ui_state.symbol_inspector_drafts.sym_template != orig_template {
        commit_doc_prop = Some((
            "template",
            ui_state.symbol_inspector_drafts.sym_template.clone(),
        ));
    }
    layout.register("inspector.sym.template");

    if let Some((k, v)) = commit_doc_prop {
        let target = json!({ "kind": "document" });
        if v.is_empty() {
            let _ = ui_state.remove_property(target, k);
        } else {
            let _ = ui_state.set_property(target, k, &v);
        }
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.label(section_heading("Ordered Pins (@pinlist)", theme));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_button(ui, IconId::Plus, "Add Pin", theme.accent, true).clicked() {
                let idx = pin_summaries.len();
                let y = (idx as f64) * 20.0;
                let name = next_unique_pin_name(ui_state);
                let _ = ui_state.exec_symbol_command(
                    "sym.pin.add",
                    &json!({ "name": name, "dir": "inout", "pos": [0.0, y], "snap": false }),
                );
            }
            layout.register("inspector.sym.add_pin");
        });
    });

    let mut select_pin: Option<usize> = None;
    let mut reorder: Option<(usize, usize)> = None;
    let mut delete_pin: Option<usize> = None;
    let total_pins = pin_summaries.len();
    for (idx, name, dir) in &pin_summaries {
        ui.horizontal(|ui| {
            if ui
                .selectable_label(false, format!("#{idx} {name} ({dir})"))
                .clicked()
            {
                select_pin = Some(*idx);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, IconId::Trash, "Delete pin", theme.danger, true).clicked() {
                    delete_pin = Some(*idx);
                }
                layout.register(format!("inspector.sym.pin_del.{idx}"));
                if icon_button(
                    ui,
                    IconId::ChevronDown,
                    "Move pin down",
                    theme.text_primary,
                    *idx + 1 < total_pins,
                )
                .clicked()
                {
                    reorder = Some((*idx, *idx + 1));
                }
                layout.register(format!("inspector.sym.pin_down.{idx}"));
                if icon_button(
                    ui,
                    IconId::ChevronUp,
                    "Move pin up",
                    theme.text_primary,
                    *idx > 0,
                )
                .clicked()
                {
                    reorder = Some((*idx, *idx - 1));
                }
                layout.register(format!("inspector.sym.pin_up.{idx}"));
            });
        });
    }
    if let Some(idx) = select_pin {
        ui_state.select_hit(HitTarget::Pin(idx), false);
    } else if let Some((from, to)) = reorder {
        let _ = ui_state.exec_symbol_command("sym.pin.reorder", &json!({ "from": from, "to": to }));
    } else if let Some(idx) = delete_pin {
        let _ = ui_state.exec_symbol_command("sym.pin.delete", &json!({ "index": idx }));
    }

    show_netlist_blocks_editor(ui_state, ui, theme, layout, &block_pairs);
    show_editable_properties(
        ui_state,
        ui,
        theme,
        layout,
        json!({ "kind": "document" }),
        &prop_pairs,
        ui.available_width(),
    );
}

fn show_netlist_blocks_editor(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    block_pairs: &[(String, String)],
) {
    ui.separator();
    ui.label(section_heading("Netlist Blocks", theme));
    let mut remove_key: Option<String> = None;
    for (k, v) in block_pairs {
        let preview: String = v.lines().next().unwrap_or("").chars().take(24).collect();
        ui.horizontal(|ui| {
            ui.label(format!("{k}: {preview}"));
            if icon_button(ui, IconId::Trash, "Remove block", theme.text_muted, true).clicked() {
                remove_key = Some(k.clone());
            }
        });
    }
    if let Some(k) = remove_key {
        let _ = ui_state.exec_symbol_command("doc.netlist_block.remove", &json!({ "key": k }));
    }

    let row_w = ui.available_width();
    let key_w = (row_w * 0.38).clamp(96.0, 128.0);
    let val_w = (row_w - key_w - 40.0).clamp(72.0, 160.0);
    ui.horizontal(|ui| {
        ui.add(
            TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.block_key)
                .margin(crate::style::INPUT_MARGIN)
                .hint_text("spice/verilog")
                .desired_width(key_w),
        )
        .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.block_key);
        ui.add(
            TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.block_value)
                .margin(crate::style::INPUT_MARGIN)
                .hint_text("block text")
                .desired_width(val_w),
        )
        .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.block_value);
        let can_set = !ui_state.symbol_inspector_drafts.block_key.trim().is_empty();
        if icon_button(ui, IconId::Plus, "Set Netlist Block", theme.accent, can_set).clicked() {
            let k = ui_state.symbol_inspector_drafts.block_key.trim().to_owned();
            let v = ui_state.symbol_inspector_drafts.block_value.clone();
            if ui_state
                .exec_symbol_command("doc.netlist_block.set", &json!({ "key": k, "value": v }))
                .is_ok()
            {
                ui_state.symbol_inspector_drafts.block_key.clear();
                ui_state.symbol_inspector_drafts.block_value.clear();
            }
        }
        layout.register("inspector.sym.block_set");
    });
}

pub(crate) fn show_selected_pin_inspector(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    idx: usize,
) {
    let Some(sym) = ui_state.session.document.as_symbol() else {
        return;
    };
    let Some(pin) = sym.pins.get(idx) else {
        return;
    };
    let total_pins = sym.pins.len();
    let prop_pairs: Vec<(String, String)> = pin
        .props
        .iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();

    ui.label(panel_title_accent(format!("Pin #{idx}"), theme.accent));
    ui.horizontal(|ui| {
        ui.label("Name");
        ui.add(
            TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.pin_name)
                .margin(crate::style::INPUT_MARGIN)
                .desired_width(140.0),
        )
        .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.pin_name);
    });
    ui.horizontal(|ui| {
        ui.label("Dir");
        let fallback = ui_state.symbol_inspector_drafts.pin_dir.clone();
        Select::new(
            "pin_dir_combo",
            &mut ui_state.symbol_inspector_drafts.pin_dir,
        )
        .options(PIN_DIR_OPTIONS.iter().map(|&d| (d.to_owned(), d)))
        .fallback_text(fallback)
        .width(80.0)
        .show(ui);
        ui.add(
            TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.pin_dir)
                .margin(crate::style::INPUT_MARGIN)
                .desired_width(64.0),
        )
        .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.pin_dir);
    });
    ui.horizontal(|ui| {
        ui.label("Pos");
        ui.add(
            TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.pin_x)
                .margin(crate::style::INPUT_MARGIN)
                .desired_width(64.0),
        )
        .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.pin_x);
        ui.add(
            TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.pin_y)
                .margin(crate::style::INPUT_MARGIN)
                .desired_width(64.0),
        )
        .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.pin_y);
    });
    ui.horizontal(|ui| {
        ui.label("Size");
        ui.add(
            TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.pin_w)
                .margin(crate::style::INPUT_MARGIN)
                .desired_width(64.0),
        )
        .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.pin_w);
        ui.add(
            TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.pin_h)
                .margin(crate::style::INPUT_MARGIN)
                .desired_width(64.0),
        )
        .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.pin_h);
    });

    ui.horizontal(|ui| {
        if ui.button("Apply Pin").clicked()
            && let (Ok(x), Ok(y), Ok(w), Ok(h)) = (
                ui_state.symbol_inspector_drafts.pin_x.trim().parse::<f64>(),
                ui_state.symbol_inspector_drafts.pin_y.trim().parse::<f64>(),
                ui_state.symbol_inspector_drafts.pin_w.trim().parse::<f64>(),
                ui_state.symbol_inspector_drafts.pin_h.trim().parse::<f64>(),
            )
        {
            let _ = ui_state.exec_symbol_command(
                "sym.pin.update",
                &json!({
                    "index": idx,
                    "name": ui_state.symbol_inspector_drafts.pin_name.trim(),
                    "dir": ui_state.symbol_inspector_drafts.pin_dir.trim(),
                    "pos": [x, y],
                    "size": [w, h],
                    "snap": false,
                }),
            );
        }
        layout.register("inspector.pin.apply");
        if icon_button(
            ui,
            IconId::ChevronUp,
            "Move pin up",
            theme.text_primary,
            idx > 0,
        )
        .clicked()
        {
            let _ = ui_state
                .exec_symbol_command("sym.pin.reorder", &json!({ "from": idx, "to": idx - 1 }));
        }
        if icon_button(
            ui,
            IconId::ChevronDown,
            "Move pin down",
            theme.text_primary,
            idx + 1 < total_pins,
        )
        .clicked()
        {
            let _ = ui_state
                .exec_symbol_command("sym.pin.reorder", &json!({ "from": idx, "to": idx + 1 }));
        }
        if icon_button(ui, IconId::Trash, "Delete Pin [Del]", theme.danger, true).clicked() {
            let _ = ui_state.delete_selection();
        }
        layout.register("inspector.action.delete");
    });

    show_editable_properties(
        ui_state,
        ui,
        theme,
        layout,
        json!({ "kind": "pin", "index": idx }),
        &prop_pairs,
        ui.available_width(),
    );
}

pub(crate) fn show_selected_graphic_inspector(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    sel: &SelectionSet,
) -> bool {
    if sel.len() != 1 {
        return false;
    }
    let graphics = doc_graphics(&ui_state.session.document);
    let (target_kind, idx, prop_pairs, poly_len) = if let Some(&i) = sel.lines.first()
        && let Some(item) = graphics.lines.get(i)
    {
        ("line", i, collect_props(&item.props), 0)
    } else if let Some(&i) = sel.rects.first()
        && let Some(item) = graphics.rects.get(i)
    {
        ("rect", i, collect_props(&item.props), 0)
    } else if let Some(&i) = sel.arcs.first()
        && let Some(item) = graphics.arcs.get(i)
    {
        ("arc", i, collect_props(&item.props), 0)
    } else if let Some(&i) = sel.polygons.first()
        && let Some(item) = graphics.polygons.get(i)
    {
        ("polygon", i, collect_props(&item.props), item.points.len())
    } else if let Some(&i) = sel.texts.first()
        && let Some(item) = graphics.texts.get(i)
    {
        ("text", i, collect_props(&item.props), 0)
    } else {
        return false;
    };

    ui.label(panel_title_accent(
        format!("{} #{idx}", target_kind.to_ascii_uppercase()),
        theme.accent,
    ));
    show_layer_combo(ui, &mut ui_state.symbol_inspector_drafts.gfx_layer);

    match target_kind {
        "line" | "rect" => {
            show_xy_pair(
                ui,
                "A",
                &mut ui_state.symbol_inspector_drafts.gfx_ax,
                &mut ui_state.symbol_inspector_drafts.gfx_ay,
            );
            show_xy_pair(
                ui,
                "B",
                &mut ui_state.symbol_inspector_drafts.gfx_bx,
                &mut ui_state.symbol_inspector_drafts.gfx_by,
            );
        }
        "arc" => {
            show_xy_pair(
                ui,
                "Center",
                &mut ui_state.symbol_inspector_drafts.gfx_ax,
                &mut ui_state.symbol_inspector_drafts.gfx_ay,
            );
            ui.horizontal(|ui| {
                ui.label("R");
                ui.add(
                    TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.gfx_radius)
                        .margin(crate::style::INPUT_MARGIN)
                        .desired_width(50.0),
                )
                .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.gfx_radius);
                ui.label("Start");
                ui.add(
                    TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.gfx_start_deg)
                        .margin(crate::style::INPUT_MARGIN)
                        .desired_width(40.0),
                )
                .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.gfx_start_deg);
                ui.label("Swp");
                ui.add(
                    TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.gfx_sweep_deg)
                        .margin(crate::style::INPUT_MARGIN)
                        .desired_width(40.0),
                )
                .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.gfx_sweep_deg);
            });
        }
        "polygon" => {
            ui.label(format!("Vertices: {poly_len}"));
        }
        "text" => {
            ui.add(
                TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.gfx_text)
                    .margin(crate::style::INPUT_MARGIN)
                    .desired_width(216.0),
            )
            .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.gfx_text);
            show_xy_pair(
                ui,
                "Pos",
                &mut ui_state.symbol_inspector_drafts.gfx_ax,
                &mut ui_state.symbol_inspector_drafts.gfx_ay,
            );
            ui.horizontal(|ui| {
                ui.label("Scale");
                ui.add(
                    TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.gfx_xscale)
                        .margin(crate::style::INPUT_MARGIN)
                        .desired_width(44.0),
                )
                .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.gfx_xscale);
                ui.add(
                    TextEdit::singleline(&mut ui_state.symbol_inspector_drafts.gfx_yscale)
                        .margin(crate::style::INPUT_MARGIN)
                        .desired_width(44.0),
                )
                .accept_set_value(ui, &mut ui_state.symbol_inspector_drafts.gfx_yscale);
                if ui
                    .small_button(format!(
                        "{}°",
                        ui_state.symbol_inspector_drafts.gfx_rot.degrees()
                    ))
                    .clicked()
                {
                    ui_state.symbol_inspector_drafts.gfx_rot = ui_state
                        .symbol_inspector_drafts
                        .gfx_rot
                        .rotate_quarter_turns(1);
                }
                ui.checkbox(&mut ui_state.symbol_inspector_drafts.gfx_flip, "Flip");
            });
        }
        _ => {}
    }

    ui.horizontal(|ui| {
        if ui.button("Apply").clicked() {
            apply_graphic_inspector(ui_state, target_kind, idx);
        }
        layout.register("inspector.gfx.apply");
        if icon_button(ui, IconId::Trash, "Delete [Del]", theme.danger, true).clicked() {
            let _ = ui_state.delete_selection();
        }
        layout.register("inspector.action.delete");
    });

    show_editable_properties(
        ui_state,
        ui,
        theme,
        layout,
        json!({ "kind": target_kind, "index": idx }),
        &prop_pairs,
        ui.available_width(),
    );
    true
}

fn apply_graphic_inspector(ui_state: &mut FerroSchemUi, kind: &str, idx: usize) {
    let d = &ui_state.symbol_inspector_drafts;
    let layer = layer_label(d.gfx_layer);
    match kind {
        "line" | "rect" => {
            if let (Ok(ax), Ok(ay), Ok(bx), Ok(by)) = (
                d.gfx_ax.trim().parse::<f64>(),
                d.gfx_ay.trim().parse::<f64>(),
                d.gfx_bx.trim().parse::<f64>(),
                d.gfx_by.trim().parse::<f64>(),
            ) {
                let cmd = if kind == "line" {
                    "gfx.line.update"
                } else {
                    "gfx.rect.update"
                };
                let _ = ui_state.exec_symbol_command(
                    cmd,
                    &json!({ "index": idx, "a": [ax, ay], "b": [bx, by], "layer": layer, "snap": false }),
                );
            }
        }
        "arc" => {
            if let (Ok(cx), Ok(cy), Ok(r), Ok(start), Ok(sweep)) = (
                d.gfx_ax.trim().parse::<f64>(),
                d.gfx_ay.trim().parse::<f64>(),
                d.gfx_radius.trim().parse::<f64>(),
                d.gfx_start_deg.trim().parse::<f64>(),
                d.gfx_sweep_deg.trim().parse::<f64>(),
            ) {
                let _ = ui_state.exec_symbol_command(
                    "gfx.arc.update",
                    &json!({
                        "index": idx, "center": [cx, cy], "radius": r,
                        "start_angle": start, "arc_angle": sweep, "layer": layer, "snap": false
                    }),
                );
            }
        }
        "polygon" => {
            let _ = ui_state.exec_symbol_command(
                "gfx.polygon.update",
                &json!({ "index": idx, "layer": layer, "snap": false }),
            );
        }
        "text" => {
            if let (Ok(x), Ok(y), Ok(xs), Ok(ys)) = (
                d.gfx_ax.trim().parse::<f64>(),
                d.gfx_ay.trim().parse::<f64>(),
                d.gfx_xscale.trim().parse::<f64>(),
                d.gfx_yscale.trim().parse::<f64>(),
            ) {
                let _ = ui_state.exec_symbol_command(
                    "gfx.text.update",
                    &json!({
                        "index": idx, "text": d.gfx_text, "pos": [x, y],
                        "xscale": xs, "yscale": ys, "rot": d.gfx_rot.degrees(),
                        "flip": d.gfx_flip, "layer": layer, "snap": false
                    }),
                );
            }
        }
        _ => {}
    }
}

fn show_layer_combo(ui: &mut egui::Ui, layer: &mut LayerRole) {
    ui.horizontal(|ui| {
        ui.label("Layer");
        layer_picker(ui, "gfx_layer_combo", layer, 120.0);
    });
}

fn show_xy_pair(ui: &mut egui::Ui, label: &str, x: &mut String, y: &mut String) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(
            TextEdit::singleline(x)
                .margin(crate::style::INPUT_MARGIN)
                .desired_width(64.0),
        )
        .accept_set_value(ui, x);
        ui.add(
            TextEdit::singleline(y)
                .margin(crate::style::INPUT_MARGIN)
                .desired_width(64.0),
        )
        .accept_set_value(ui, y);
    });
}

fn collect_props(props: &ferroschem_core::Properties) -> Vec<(String, String)> {
    props
        .iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

pub(crate) fn next_unique_pin_name(ui_state: &FerroSchemUi) -> String {
    let prefix = ui_state.symbol_draw.pin_prefix.trim();
    let prefix = if prefix.is_empty() { "P" } else { prefix };
    let existing: Vec<&str> = ui_state
        .session
        .document
        .as_symbol()
        .map(|s| s.pins.iter().map(|p| p.name.as_str()).collect())
        .unwrap_or_default();
    for idx in 1..10_000 {
        let cand = format!("{prefix}{idx}");
        if !existing.contains(&cand.as_str()) {
            return cand;
        }
    }
    format!("{prefix}1")
}
