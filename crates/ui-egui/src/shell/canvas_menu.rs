// SPDX-License-Identifier: GPL-3.0-or-later
//! Context menu opened by right-clicking on desktop or long-pressing on touch
//! ([the plan](../../../../plan/mobile-browser-layout.md), section 4).
//!
//! Uses shared toolbar commands where applicable so labels, enablement, and actions
//! stay consistent across Desktop, Web/WASM, and Mobile PWA (`Sheet`).

use egui::{Context, Id, Rect, Ui};
use lunarschem_core::{Document, InstanceDrillKind, SymbolResolver, classify_instance_drill};

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::canvas::CanvasMenuTarget;
use crate::canvas::clipboard::UiRubberbandMode;
use crate::components::menu::dropdown;
use crate::components::panel::PanelId;
use crate::components::sheet::{Sheet, SheetStop};
use crate::shell::phone::is_phone;
use crate::shell::{tool_actions, tools};
use crate::style::theme::UiTheme;

const MENU_WIDTH: f32 = 232.0;

#[derive(Clone, Copy)]
enum Entry {
    Separator,
    Properties,
    ConfigureSource(usize),
    EditDirective(usize),
    AddDirective,
    DescendSubcircuit(usize),
    EditSymbol,
    DragWithWires,
    ResetLabels(usize, Option<usize>),
    /// Hide one individual symbol label on a placed component (issue #12).
    HideLabel(usize, usize),
    /// Restore all individually hidden symbol labels on a placed component (issue #12).
    ShowHiddenLabels(usize, usize),
    /// Hide or show all texts of one component with xschem's `hide_texts` (issue #12).
    ToggleTexts(usize, bool),
    SelectParentInstance(usize),
    ProbeCurrentOrPower(usize),
    ProbeWireNet(usize),
    /// Select the net label on this wire's net, or place one (as the Net
    /// Label tool does), then edit its name in the Inspector.
    EditWireLabel(usize),
    SelectAll,
    Tool(&'static tools::Tool),
}

fn push_tool(entries: &mut Vec<Entry>, id: &str) {
    if let Some(tool) = tools::tool(id) {
        entries.push(Entry::Tool(tool));
    }
}

fn build_entries(ui_state: &LunarSchemUi, target: CanvasMenuTarget) -> (Vec<Entry>, &'static str) {
    let mut entries = Vec::new();
    match target {
        CanvasMenuTarget::Instance(idx) => {
            let mut is_source = false;
            let mut is_directive = false;
            let mut has_offsets = false;
            let mut hidden_label_count = 0usize;
            let mut drillable = false;
            let mut texts_hidden = false;
            if let Document::Schematic(sch) = &ui_state.session.document
                && let Some(inst) = sch.instances.get(idx)
            {
                has_offsets = !inst.label_offsets.is_empty();
                hidden_label_count = inst.hidden_labels.len();
                texts_hidden = inst
                    .props
                    .get("hide_texts")
                    .is_some_and(|v| v.trim().eq_ignore_ascii_case("true") || v.trim() == "1");
                let resolver = ui_state.session.resolver();
                is_source = crate::sim::analysis::is_source_instance(inst, &resolver).is_some();
                is_directive = crate::sim::analysis::is_directive_text_instance(inst, &resolver);
                drillable = matches!(
                    classify_instance_drill(inst, &resolver),
                    InstanceDrillKind::Subcircuit | InstanceDrillKind::HdlBlock
                );
            }

            entries.push(Entry::Properties);
            if is_source {
                entries.push(Entry::ConfigureSource(idx));
            }
            if is_directive {
                entries.push(Entry::EditDirective(idx));
            }
            if drillable {
                entries.push(Entry::DescendSubcircuit(idx));
                push_tool(&mut entries, "doc.dissolve_subcircuit");
            }
            entries.push(Entry::EditSymbol);
            entries.push(Entry::Separator);

            push_tool(&mut entries, "edit.move");
            entries.push(Entry::DragWithWires);
            push_tool(&mut entries, "edit.rotate");
            push_tool(&mut entries, "edit.mirror");
            push_tool(&mut entries, "edit.mirror_y");
            if has_offsets {
                entries.push(Entry::ResetLabels(idx, None));
            }
            if hidden_label_count > 0 {
                entries.push(Entry::ShowHiddenLabels(idx, hidden_label_count));
            }
            entries.push(Entry::ToggleTexts(idx, texts_hidden));
            entries.push(Entry::Separator);

            if ui_state.connectivity.is_some()
                && let Document::Schematic(sch) = &ui_state.session.document
                && let Some(inst) = sch.instances.get(idx)
                && let Some(conn) = ui_state.connectivity.as_ref()
            {
                let resolver = ui_state.session.resolver();
                if let Some(sym) = inst
                    .embedded_symbol
                    .as_ref()
                    .or_else(|| resolver.resolve_symbol(&inst.symbol))
                    && crate::canvas::probe::is_electrical_device(inst, sym, conn, idx)
                    && !crate::canvas::probe::is_hierarchical_block(inst, &resolver)
                {
                    entries.push(Entry::ProbeCurrentOrPower(idx));
                }
            }
            push_tool(&mut entries, "view.fit_selection");
            entries.push(Entry::Separator);

            push_tool(&mut entries, "edit.duplicate");
            push_tool(&mut entries, "edit.copy");
            push_tool(&mut entries, "edit.cut");
            push_tool(&mut entries, "edit.delete");
            (entries, "Component")
        }
        CanvasMenuTarget::InstanceLabel(inst_idx, lbl_idx) => {
            entries.push(Entry::Properties);
            entries.push(Entry::HideLabel(inst_idx, lbl_idx));
            entries.push(Entry::ResetLabels(inst_idx, Some(lbl_idx)));
            entries.push(Entry::SelectParentInstance(inst_idx));
            (entries, "Component Label")
        }
        CanvasMenuTarget::Wire(wire_idx) => {
            entries.push(Entry::Properties);
            entries.push(Entry::EditWireLabel(wire_idx));
            if ui_state.connectivity.is_some() {
                entries.push(Entry::ProbeWireNet(wire_idx));
            }
            push_tool(&mut entries, "inspect.highlight");
            push_tool(&mut entries, "view.fit_selection");
            entries.push(Entry::Separator);
            push_tool(&mut entries, "edit.delete");
            (entries, "Wire")
        }
        CanvasMenuTarget::MultiSelection => {
            entries.push(Entry::Properties);
            push_tool(&mut entries, "doc.make_subcircuit");
            entries.push(Entry::Separator);
            push_tool(&mut entries, "edit.move");
            entries.push(Entry::DragWithWires);
            push_tool(&mut entries, "edit.rotate");
            push_tool(&mut entries, "edit.mirror");
            push_tool(&mut entries, "edit.mirror_y");
            push_tool(&mut entries, "view.fit_selection");
            entries.push(Entry::Separator);
            push_tool(&mut entries, "edit.duplicate");
            push_tool(&mut entries, "edit.copy");
            push_tool(&mut entries, "edit.cut");
            push_tool(&mut entries, "edit.delete");
            (entries, "Selection")
        }
        CanvasMenuTarget::Graphic => {
            entries.push(Entry::Properties);
            entries.push(Entry::Separator);
            push_tool(&mut entries, "edit.move");
            push_tool(&mut entries, "edit.duplicate");
            push_tool(&mut entries, "edit.copy");
            push_tool(&mut entries, "edit.cut");
            push_tool(&mut entries, "edit.delete");
            (entries, "Item")
        }
        CanvasMenuTarget::Empty => {
            push_tool(&mut entries, "tool.components");
            push_tool(&mut entries, "tool.wire");
            push_tool(&mut entries, "place.net_label");
            entries.push(Entry::AddDirective);
            push_tool(&mut entries, "edit.paste");
            entries.push(Entry::Separator);
            entries.push(Entry::SelectAll);
            push_tool(&mut entries, "view.fit");
            push_tool(&mut entries, "view.grid");
            (entries, "Canvas")
        }
    }
}

/// Draw the canvas context menu (desktop right-click dropdown or mobile bottom sheet).
pub(crate) fn show_canvas_menu(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let shown = ui_state.document_shown();
    let Some(request) = ui_state.canvas_menu else {
        ui_state.canvas_menu_of = None;
        return;
    };
    if *ui_state.canvas_menu_of.get_or_insert(shown) != shown {
        ui_state.canvas_menu = None;
        return;
    }
    let (entries, title) = build_entries(ui_state, request.target);

    let mut chosen: Option<usize> = None;
    let phone = is_phone(ctx);
    let screen = ctx.screen_rect();
    let top = layout.canvas_rect.map_or(screen.top(), |r| r.top());
    // On a phone a row is tall enough for a finger.
    let row_height = if phone { 44.0 } else { 0.0 };
    let mut rows = |ui: &mut Ui| {
        for (index, entry) in entries.iter().enumerate() {
            let (label, enabled, key) = match *entry {
                Entry::Separator => {
                    ui.separator();
                    continue;
                }
                Entry::Properties => (
                    "Edit Properties...".into(),
                    true,
                    "canvas_menu.properties".to_owned(),
                ),
                Entry::ConfigureSource(_) => (
                    "Configure Source Waveform...".into(),
                    true,
                    "canvas_menu.configure_source".to_owned(),
                ),
                Entry::EditDirective(_) => (
                    "Edit SPICE Directive...".into(),
                    true,
                    "canvas_menu.edit_directive".to_owned(),
                ),
                Entry::AddDirective => (
                    "Add SPICE Directive...".into(),
                    true,
                    "canvas_menu.add_directive".to_owned(),
                ),
                Entry::DescendSubcircuit(idx) => (
                    if ui_state.has_source(idx) {
                        "Show in Source".into()
                    } else {
                        "Descend into Subcircuit".into()
                    },
                    true,
                    "canvas_menu.descend".to_owned(),
                ),
                Entry::EditSymbol => (
                    "Edit Symbol".into(),
                    true,
                    "canvas_menu.edit_symbol".to_owned(),
                ),
                Entry::DragWithWires => (
                    "Drag with Wires  [Shift+M]".into(),
                    !ui_state.session.selection.is_empty(),
                    "canvas_menu.drag_rubberband".to_owned(),
                ),
                Entry::ResetLabels(_, lbl_opt) => (
                    if lbl_opt.is_some() {
                        "Reset Label Position".into()
                    } else {
                        "Reset Label Positions".into()
                    },
                    true,
                    "canvas_menu.reset_labels".to_owned(),
                ),
                Entry::HideLabel(_, _) => (
                    "Hide This Label".into(),
                    true,
                    "canvas_menu.hide_label".to_owned(),
                ),
                Entry::ShowHiddenLabels(_, count) => (
                    format!("Show Hidden Labels ({count})").into(),
                    true,
                    "canvas_menu.show_hidden_labels".to_owned(),
                ),
                Entry::ToggleTexts(_, hidden) => (
                    if hidden {
                        "Show Texts".into()
                    } else {
                        "Hide Texts".into()
                    },
                    true,
                    "canvas_menu.toggle_texts".to_owned(),
                ),
                Entry::SelectParentInstance(_) => (
                    "Select Component".into(),
                    true,
                    "canvas_menu.select_component".to_owned(),
                ),
                Entry::ProbeCurrentOrPower(_) => (
                    "Probe Current".into(),
                    true,
                    "canvas_menu.probe_current".to_owned(),
                ),
                Entry::ProbeWireNet(_) => (
                    "Probe Voltage".into(),
                    true,
                    "canvas_menu.probe_voltage".to_owned(),
                ),
                Entry::EditWireLabel(_) => (
                    "Add / Edit Net Label...".into(),
                    true,
                    "canvas_menu.edit_wire_label".to_owned(),
                ),
                Entry::SelectAll => (
                    "Select All".into(),
                    true,
                    "canvas_menu.select_all".to_owned(),
                ),
                Entry::Tool(tool) => (
                    tool_actions::label(ui_state, tool),
                    tool_actions::enabled(ui_state, tool).is_ok(),
                    format!("canvas_menu.{}", tool.id),
                ),
            };
            let item = ui.add_enabled(
                enabled,
                egui::Button::new(label.as_ref())
                    .min_size(egui::vec2(ui.available_width(), row_height)),
            );
            if item.clicked() {
                chosen = Some(index);
            }
            layout.register_rect(key, item.rect);
        }
    };
    let sep_count = entries
        .iter()
        .filter(|e| matches!(e, Entry::Separator))
        .count();
    let action_count = entries.len().saturating_sub(sep_count);
    let menu_rect = if phone {
        let bounds = Rect::from_min_max(egui::pos2(screen.left(), top), screen.max);
        let stop = if action_count > 7 {
            SheetStop::Full
        } else {
            SheetStop::Half
        };
        let shown = Sheet::new(Id::new("canvas_touch_sheet"), bounds, title)
            .initial(stop)
            .backdrop(true)
            .show(ctx, theme, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("canvas_touch_sheet_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| rows(ui));
            });
        if shown.closed && chosen.is_none() {
            ui_state.canvas_menu = None;
            return;
        }
        shown.rect
    } else {
        let max_h = (screen.height() - 32.0).max(180.0);
        let est_h = (action_count as f32 * 28.0 + sep_count as f32 * 10.0 + 20.0).min(max_h);
        let mut pos = request.pos;
        if pos.x + MENU_WIDTH > screen.right() - 12.0 {
            pos.x = (screen.right() - 12.0 - MENU_WIDTH).max(screen.left() + 12.0);
        } else {
            pos.x = pos.x.max(screen.left() + 12.0);
        }
        if pos.y + est_h > screen.bottom() - 12.0 {
            pos.y = (screen.bottom() - 12.0 - est_h).max(screen.top() + 12.0);
        } else {
            pos.y = pos.y.max(screen.top() + 12.0);
        }
        let anchor = Rect::from_center_size(pos, egui::Vec2::ZERO);
        dropdown(
            ctx,
            Id::new("canvas_touch_menu"),
            anchor,
            theme,
            MENU_WIDTH,
            false,
            |ui: &mut Ui| {
                ui.set_min_width(MENU_WIDTH - 12.0);
                egui::ScrollArea::vertical()
                    .id_salt("canvas_touch_menu_scroll")
                    .max_height(max_h)
                    // The menu area lays out inside last frame's size, so a long
                    // menu opened after a short one would stay short and scroll.
                    .min_scrolled_height(max_h)
                    .show(ui, |ui| rows(ui));
            },
        )
        .response
        .rect
    };
    layout.register_rect("canvas_menu", menu_rect);

    if let Some(index) = chosen {
        ui_state.canvas_menu = None;
        match entries[index] {
            Entry::Separator => {}
            Entry::Properties => ui_state.open_properties_for_selection(),
            Entry::ConfigureSource(idx) => ui_state.open_source_dialog(idx),
            Entry::EditDirective(idx) => ui_state.open_directive_dialog(Some(idx)),
            Entry::AddDirective => ui_state.open_directive_dialog(None),
            Entry::DescendSubcircuit(idx) => {
                if let Some(name) = ui_state
                    .session
                    .document
                    .as_schematic()
                    .and_then(|s| s.instances.get(idx))
                    .and_then(|i| i.instance_name())
                    .map(str::to_owned)
                    && let Err(err) = ui_state.descend_hierarchy(&name)
                {
                    ui_state.report_error(err);
                }
            }
            Entry::EditSymbol => {
                let _ = ui_state.open_selected_instance_symbol();
            }
            Entry::DragWithWires => {
                ui_state.begin_modal_move_with_rubberband(UiRubberbandMode::Orthogonal);
            }
            Entry::ResetLabels(inst_idx, lbl_opt) => {
                ui_state.reset_instance_labels(inst_idx, lbl_opt);
            }
            Entry::HideLabel(inst_idx, lbl_idx) => {
                ui_state.set_instance_label_visibility(inst_idx, &[lbl_idx], false);
            }
            Entry::ShowHiddenLabels(inst_idx, _) => {
                ui_state.show_all_instance_labels(inst_idx);
            }
            Entry::ToggleTexts(idx, hidden) => {
                let target = serde_json::json!({ "kind": "instance", "index": idx });
                let result = if hidden {
                    ui_state.remove_property(target, "hide_texts")
                } else {
                    ui_state.set_property(target, "hide_texts", "true")
                };
                if let Err(err) = result {
                    ui_state.report_error(err);
                }
            }
            Entry::SelectParentInstance(inst_idx) => {
                ui_state.select_hit(crate::canvas::HitTarget::Instance(inst_idx), false);
            }
            Entry::ProbeCurrentOrPower(idx) => {
                if let Document::Schematic(sch) = &ui_state.session.document
                    && let Some(inst) = sch.instances.get(idx)
                    && let Some(name) = inst.instance_name()
                {
                    let resolver = ui_state.session.resolver();
                    let sym = inst
                        .embedded_symbol
                        .as_ref()
                        .or_else(|| resolver.resolve_symbol(&inst.symbol));
                    let req = if let Some(s) = sym
                        && s.pins.len() != 2
                        && let Some(p0) = s.pins.first()
                    {
                        crate::canvas::probe::ProbeRequest::Current {
                            expr: crate::canvas::probe::pin_current_expr(name, s, 0),
                            label: format!("I({name}:{})", p0.name),
                            new_pane: false,
                        }
                    } else {
                        crate::canvas::probe::ProbeRequest::Current {
                            expr: format!("i({name})"),
                            label: format!("I({name})"),
                            new_pane: false,
                        }
                    };
                    ui_state.handle_probe_request(req);
                }
            }
            Entry::ProbeWireNet(wire_idx) => {
                if let Some(conn) = &ui_state.connectivity
                    && let Some(net) = conn.wire_to_net.get(&wire_idx.to_string()).cloned()
                {
                    ui_state.probe_net(&net, false);
                }
            }
            Entry::EditWireLabel(wire_idx) => {
                let res = ui_state
                    .session
                    .execute("sch.wire.label", &serde_json::json!({ "index": wire_idx }));
                match res {
                    Ok(_) => {
                        ui_state.sync_from_revision();
                        ui_state.open_panel(PanelId::Inspector);
                        ui_state.focus_inspector_primary_prop = true;
                    }
                    Err(err) => ui_state.report_error(err.to_string()),
                }
            }
            Entry::SelectAll => ui_state.execute_palette_command("sel.all"),
            Entry::Tool(tool) => tool_actions::run(ui_state, ctx, tool),
        }
        return;
    }
    // A press anywhere else closes it (Esc is handled by `escape.rs`).
    let pressed_at = ctx.input(|i| {
        i.pointer
            .any_pressed()
            .then(|| i.pointer.interact_pos())
            .flatten()
    });
    if !phone && pressed_at.is_some_and(|pos| !menu_rect.contains(pos)) {
        ui_state.canvas_menu = None;
    }
}
