// SPDX-License-Identifier: GPL-3.0-or-later
//! What each toolbar tool does, and when it is on, chosen or named otherwise.

use crate::style::typography::CANVAS_TEXT_STEP;
use ferroschem_render::TEXT_SCALE_PERCENT_RANGE;
use std::borrow::Cow;

use egui::Context;

use crate::app::FerroSchemUi;
use crate::app::types::{ActiveTool, NetlistExportFormat, SimRunStatus};
use crate::canvas::probe::is_hierarchical_block;
use crate::components::panel::PanelId;
use crate::shell::tools::Tool;

/// Built-in symbol each one-click part or power tool places.
fn preset_symbol(id: &str) -> Option<&'static str> {
    Some(match id {
        "place.resistor" => "devices/res.sym",
        "place.capacitor" => "devices/capa.sym",
        "place.inductor" => "devices/ind.sym",
        "place.diode" => "devices/diode.sym",
        "place.nmos" => "devices/nmos.sym",
        "place.pmos" => "devices/pmos.sym",
        "place.npn" => "devices/npn.sym",
        "place.vsource" => "devices/vsource.sym",
        "place.isource" => "devices/isource.sym",
        "place.ground" => "devices/gnd.sym",
        "place.supply" => "devices/vdd.sym",
        "place.port" => "devices/ipin.sym",
        "place.net_label" => "devices/lab_pin.sym",
        _ => return None,
    })
}

fn draw_tool(id: &str) -> Option<ActiveTool> {
    Some(match id {
        "tool.select" => ActiveTool::Select,
        "tool.box_select" => ActiveTool::BoxSelect,
        "tool.wire" => ActiveTool::Wire,
        "tool.place" => ActiveTool::Place,
        "tool.probe" => ActiveTool::Probe,
        "draw.pin" => ActiveTool::DrawPin,
        "draw.line" => ActiveTool::DrawLine,
        "draw.rect" => ActiveTool::DrawRect,
        "draw.arc" => ActiveTool::DrawArc,
        "draw.polygon" => ActiveTool::DrawPolygon,
        "draw.text" => ActiveTool::DrawText,
        _ => return None,
    })
}

fn panel(id: &str) -> Option<PanelId> {
    Some(match id {
        "panel.workspace" => PanelId::Workspace,
        "panel.history" => PanelId::History,
        "panel.browser" => PanelId::Browser,
        "panel.inspector" => PanelId::Inspector,
        "panel.waveforms" => PanelId::Waveforms,
        "panel.console" => PanelId::ScriptConsole,
        "panel.digital" => PanelId::Digital,
        "panel.layout" => PanelId::Layout,
        "inspect.layout_checks" => PanelId::LayoutChecks,
        "inspect.netlist" => PanelId::Netlist,
        "sim.setup" => PanelId::SimSetup,
        _ => return None,
    })
}

/// The name of the selected part, when it is a block with a sheet or HDL source to go into.
fn selected_block(ui: &FerroSchemUi) -> Option<String> {
    let mut selected = ui.session.selection.instances.iter();
    let (Some(&idx), None) = (selected.next(), selected.next()) else {
        return None;
    };
    let inst = ui.session.document.as_schematic()?.instances.get(idx)?;
    is_hierarchical_block(inst, &ui.session.resolver())
        .then(|| inst.instance_name().map(str::to_owned))
        .flatten()
}

fn is_running(ui: &FerroSchemUi) -> bool {
    if ui.digital_tab_active() {
        return ui.digital.is_running();
    }
    matches!(ui.sim_ui.status, SimRunStatus::Running { .. })
}

/// The label to show now: some tools name their state.
#[must_use]
pub fn label(ui: &FerroSchemUi, tool: &Tool) -> Cow<'static, str> {
    match tool.id {
        "edit.undo" => crate::shell::history_bar::undo_menu_label(ui),
        "edit.redo" => crate::shell::history_bar::redo_menu_label(ui),
        "sim.run" if is_running(ui) => Cow::Borrowed("Stop"),
        "edit.rubberband" => {
            Cow::Owned(format!("Rubberband: {}", ui.rubberband_mode.short_label()))
        }
        "inspect.erc" => match ui.erc_panel.counts() {
            Some((0, 0)) => Cow::Borrowed("ERC (OK)"),
            Some((e, w)) => Cow::Owned(format!("ERC ({e}E/{w}W)")),
            None => Cow::Borrowed(tool.label),
        },
        "inspect.highlight" => match ui.session.highlighted_nets().len() {
            0 => Cow::Borrowed(tool.label),
            n => Cow::Owned(format!("Highlight Net ({n})")),
        },
        _ => Cow::Borrowed(tool.label),
    }
}

/// `Err(reason)` while a tool cannot run.
pub fn enabled(ui: &FerroSchemUi, tool: &Tool) -> Result<(), &'static str> {
    let has_sel = !ui.session.selection.is_empty();
    let modal = matches!(
        ui.active_tool,
        ActiveTool::Place | ActiveTool::Paste | ActiveTool::Move
    );
    let ok = |cond: bool, reason| if cond { Ok(()) } else { Err(reason) };
    let text_percent = ui.typography.sanitized().canvas_text_percent;
    match tool.id {
        "edit.undo" => ok(ui.step_label(false).is_some(), "Nothing to undo"),
        "edit.redo" => ok(ui.step_label(true).is_some(), "Nothing to redo"),
        "edit.copy" | "edit.cut" | "edit.duplicate" | "edit.move" | "edit.delete" => {
            ok(has_sel, "Select something first")
        }
        "edit.rotate" | "edit.mirror" | "edit.mirror_y" => {
            ok(has_sel || modal, "Select something first")
        }
        "view.fit_selection" => ok(has_sel, "Select something first"),
        "view.text_larger" => ok(
            text_percent < *TEXT_SCALE_PERCENT_RANGE.end(),
            "Schematic text is at its largest",
        ),
        "view.text_smaller" => ok(
            text_percent > *TEXT_SCALE_PERCENT_RANGE.start(),
            "Schematic text is at its smallest",
        ),
        "view.text_reset" => ok(text_percent != 100, "Schematic text is at its own size"),
        "edit.paste" => ok(
            ui.clipboard_snippet.is_some() || ui.session.clipboard_snippet().is_some(),
            "The clipboard is empty",
        ),
        "inspect.highlight" => ok(
            ui.resolve_highlight_net_target().is_some(),
            "Select a wire, pin or label first",
        ),
        "inspect.clear_highlight" => ok(
            !ui.session.highlighted_nets().is_empty(),
            "No nets are highlighted",
        ),
        "doc.descend" => ok(selected_block(ui).is_some(), "Select a subcircuit first"),
        "doc.make_subcircuit" => ok(ui.session.selected_parts() > 0, "Select parts first"),
        "doc.dissolve_subcircuit" => ok(selected_block(ui).is_some(), "Select a subcircuit first"),
        "doc.ascend" => ok(!ui.session.hier_path().is_empty(), "Already at the top"),
        "sim.run" if ui.digital_tab_active() => ok(
            ui.digital.runs_available
                && (!ui.digital.files.is_empty() || ui.hdl_includes_schematic()),
            if ui.digital.runs_available {
                "Open a testbench first"
            } else {
                crate::digital::actions::RUNS_NEED_HOST
            },
        ),
        _ => Ok(()),
    }
}

/// Whether the tool shows as chosen.
#[must_use]
pub fn selected(ui: &FerroSchemUi, tool: &Tool) -> bool {
    if let Some(sym) = preset_symbol(tool.id) {
        return ui.active_tool == ActiveTool::Place && ui.place_tool.symbol == sym;
    }
    if let Some(active) = draw_tool(tool.id) {
        // A preset part is chosen instead of the plain Place tool.
        if active == ActiveTool::Place {
            let preset = crate::shell::tools::TOOLS
                .iter()
                .filter_map(|t| preset_symbol(t.id))
                .any(|sym| sym == ui.place_tool.symbol);
            return ui.active_tool == ActiveTool::Place && !preset;
        }
        return ui.active_tool == active;
    }
    if let Some(id) = panel(tool.id) {
        return ui.panel_open_here(id);
    }
    match tool.id {
        "view.grid" => ui.show_grid,
        "view.pins" => ui.show_pins,
        "view.param_labels" => ui.show_param_labels,
        "view.compact_helpers" => ui.compact_helpers,
        "view.history_bar" => ui.show_history_bar,
        "edit.move" => ui.active_tool == ActiveTool::Move,
        "edit.snap" => ui.session.snap_to_grid,
        "tool.components" => ui.component_picker.open,
        "inspect.find" => ui.panels.find.open,
        "sim.run" => is_running(ui),
        "sim.op_badges" => ui.sim_ui.show_op_badges,
        _ => false,
    }
}

/// Whether picking the tool toggles something on and off (drawn as a toggle).
#[must_use]
pub fn toggles(tool: &Tool) -> bool {
    draw_tool(tool.id).is_some()
        || preset_symbol(tool.id).is_some()
        || panel(tool.id).is_some()
        || matches!(
            tool.id,
            "view.grid"
                | "view.pins"
                | "view.param_labels"
                | "view.compact_helpers"
                | "view.history_bar"
                | "edit.snap"
                | "tool.components"
                | "inspect.find"
                | "sim.op_badges"
        )
}

/// Run the tool. Disabled tools do nothing.
pub fn run(ui: &mut FerroSchemUi, ctx: &Context, tool: &Tool) {
    if enabled(ui, tool).is_err() {
        return;
    }
    if let Some(sym) = preset_symbol(tool.id) {
        ui.arm_quick_place(sym);
        return;
    }
    if let Some(active) = draw_tool(tool.id) {
        ui.set_tool(active);
        return;
    }
    if let Some(id) = panel(tool.id) {
        ui.toggle_panel(id);
        return;
    }
    match tool.id {
        "doc.make_symbol" => {
            let _ = ui.make_symbol_from_active_schematic("classic");
        }
        "doc.make_symbol_power" => {
            let _ = ui.make_symbol_from_active_schematic("power_tb");
        }
        "doc.descend" => {
            if let Some(name) = selected_block(ui)
                && let Err(err) = ui.descend_hierarchy(&name)
            {
                ui.report_error(err);
            }
        }
        "doc.make_subcircuit" => ui.open_subcircuit_dialog(),
        "doc.dissolve_subcircuit" => ui.dissolve_subcircuit(),
        "doc.ascend" => {
            let _ = ui.ascend_hierarchy();
        }
        "doc.export_spice" => ui.request_export_netlist(NetlistExportFormat::Spice),
        "doc.export_verilog" => ui.request_export_netlist(NetlistExportFormat::Verilog),
        "doc.export_vhdl" => ui.request_export_netlist(NetlistExportFormat::Vhdl),
        "doc.export_xschem" => ui.request_export_xschem(),
        "view.fit" => ui.fit_to_view(),
        "view.fit_selection" => ui.fit_selection(),
        "view.zoom_in" => ui.zoom_center(1.25),
        "view.zoom_out" => ui.zoom_center(0.8),
        "view.grid" => ui.show_grid = !ui.show_grid,
        "view.pins" => ui.show_pins = !ui.show_pins,
        "view.param_labels" => ui.show_param_labels = !ui.show_param_labels,
        "view.text_larger" => {
            let percent = ui.typography.sanitized().canvas_text_percent;
            ui.set_canvas_text_percent(percent.saturating_add(CANVAS_TEXT_STEP));
        }
        "view.text_smaller" => {
            let percent = ui.typography.sanitized().canvas_text_percent;
            ui.set_canvas_text_percent(percent.saturating_sub(CANVAS_TEXT_STEP));
        }
        "view.text_reset" => ui.set_canvas_text_percent(100),
        "view.compact_helpers" => ui.set_compact_helpers(!ui.compact_helpers),
        "view.history_bar" => ui.show_history_bar = !ui.show_history_bar,
        "edit.undo" => ui.step_history(false),
        "edit.redo" => ui.step_history(true),
        "tool.components" => ui.open_component_picker(),
        "edit.copy" => {
            let _ = ui.copy_selection(Some(ctx));
        }
        "edit.cut" => {
            let _ = ui.cut_selection(Some(ctx));
        }
        "edit.paste" => {
            let _ = ui.begin_paste(None);
        }
        "edit.duplicate" => {
            let _ = ui.duplicate_selection();
        }
        "edit.move" => {
            ui.begin_modal_move();
        }
        "edit.rotate" => ui.rotate_active_op_or_selection(1),
        "edit.mirror" => ui.flip_active_op_or_selection("x"),
        "edit.mirror_y" => ui.flip_active_op_or_selection("y"),
        "edit.delete" => {
            let _ = ui.delete_selection();
        }
        "edit.rubberband" => ui.rubberband_mode = ui.rubberband_mode.cycle(),
        "edit.snap" => ui.toggle_grid_snap(),
        "inspect.highlight" => {
            if let Some(net) = ui.resolve_highlight_net_target() {
                ui.toggle_highlight_net(&net);
            }
        }
        "inspect.clear_highlight" => ui.clear_highlighted_nets(),
        "inspect.find" => ui.open_find_replace(false),
        "inspect.erc" => ui.run_erc(),
        "sim.run" if ui.digital_tab_active() => {
            if ui.digital.is_running() {
                ui.stop_hdl();
            } else {
                ui.run_hdl(false);
            }
        }
        "sim.run" => {
            if is_running(ui) {
                ui.cancel_running_sim();
            } else {
                ui.trigger_run_sim_interactive();
            }
        }
        "sim.directive" => ui.open_directive_dialog(None),
        "sim.op_badges" => ui.sim_ui.show_op_badges = !ui.sim_ui.show_op_badges,
        "sim.open_waves" => ui.request_open_waveforms(),
        "sim.import_raw" => ui.request_import_raw(),
        "library.import_model" => ui.request_import_model_file(),
        _ => {}
    }
}
