// SPDX-License-Identifier: GPL-3.0-or-later
//! What the last DRC, LVS or extraction run found, as the Layout Checks panel lists it.
//!
//! A result is only ever called clean or matching when the tool said so and checked everything.
//! A run that stopped, ran out of time or left something out says that it did not finish.

use egui::{Color32, RichText, Ui};

use crate::app::tabs::file_name_from_path;
use crate::components::button::UiButton;
use crate::components::code_view::CodeView;
use crate::components::panel::PanelFrame;
use crate::layout_checks::panel::Pressed;
use crate::layout_checks::state::{LayoutChecksState, ShowOn, Verdict};
use crate::style::icons::IconId;
use crate::style::text_roles::small_mono_font_id;
use crate::style::theme::UiTheme;

/// The first line of a result: clean, problems found, or did not finish.
fn verdict_line(ui: &mut Ui, theme: &UiTheme, verdict: Verdict, pass: &str, fail: &str) {
    let (text, color) = match verdict {
        Verdict::Pass => (pass.to_owned(), theme.success),
        Verdict::Fail => (fail.to_owned(), theme.danger),
        Verdict::Incomplete => (
            "Did not finish: not everything was checked, so this is not a clean result.".to_owned(),
            theme.warning,
        ),
    };
    ui.add(egui::Label::new(RichText::new(text).strong().color(color)).wrap());
}

fn muted_lines(ui: &mut Ui, lines: &[String], color: Color32) {
    for line in lines {
        ui.add(egui::Label::new(RichText::new(format!("- {line}")).small().color(color)).wrap());
    }
}

fn not_run(ui: &mut Ui, theme: &UiTheme, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(theme.text_muted)).wrap());
}

pub(super) fn drc_results(
    state: &LayoutChecksState,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    pressed: &mut Pressed,
    shown_marker: Option<usize>,
) {
    let theme = frame.theme;
    let Some(drc) = &state.drc else {
        not_run(
            ui,
            theme,
            "Run DRC to check the layout against the PDK's rules.",
        );
        return;
    };
    let rules = drc
        .rules_checked
        .map_or_else(String::new, |n| format!(" in {n} rules"));
    verdict_line(
        ui,
        theme,
        drc.verdict,
        &format!("Clean: no violations{rules}."),
        &format!(
            "{} violation{} of {} rule{}.",
            drc.violations,
            plural(drc.violations),
            drc.rules.len(),
            plural(drc.rules.len())
        ),
    );
    ui.label(
        RichText::new(format!(
            "{} on {} of {}, {}, {:.1} s",
            drc.tool,
            drc.cell,
            file_name_from_path(&drc.layout),
            drc.pdk,
            drc.duration_ms as f64 / 1000.0
        ))
        .small()
        .color(theme.text_muted),
    );
    if drc.waived > 0 {
        ui.label(
            RichText::new(format!("{} waived, not counted", drc.waived))
                .small()
                .color(theme.text_muted),
        );
    }
    muted_lines(ui, &drc.problems, theme.warning);
    muted_lines(ui, &drc.notes, theme.text_muted);
    for rule in &drc.rules {
        let text = if rule.description.is_empty() {
            format!("{}  ({})", rule.rule, rule.count)
        } else {
            format!("{}  ({}): {}", rule.rule, rule.count, rule.description)
        };
        ui.add(egui::Label::new(RichText::new(text).color(theme.text_primary)).wrap());
    }
    if drc.markers.is_empty() {
        return;
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new("Click a violation to show it on the layout")
            .small()
            .color(theme.text_muted),
    );
    for (index, marker) in drc.markers.iter().enumerate() {
        let place = marker.at_um.map_or_else(
            || "place unknown".to_owned(),
            |b| {
                format!(
                    "at {:.2}, {:.2} um",
                    (b[0] + b[2]) / 2.0,
                    (b[1] + b[3]) / 2.0
                )
            },
        );
        let row = ui.selectable_label(
            shown_marker == Some(index),
            format!("{}  {}  {place}", marker.rule, marker.cell),
        );
        if row.clicked() {
            pressed.marker = Some(index);
        }
        frame
            .layout
            .register_rect(format!("layout_checks.marker.{index}"), row.rect);
    }
    if drc.markers.len() < drc.violations {
        ui.label(
            RichText::new(format!(
                "The first {} of {} are listed.",
                drc.markers.len(),
                drc.violations
            ))
            .small()
            .color(theme.text_muted),
        );
    }
}

pub(super) fn lvs_results(
    state: &LayoutChecksState,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    pressed: &mut Pressed,
    compared_before: Option<String>,
    here: ShowOn,
) {
    let theme = frame.theme;
    let Some(lvs) = &state.lvs else {
        not_run(
            ui,
            theme,
            "Run LVS to compare the layout's devices and nets with the schematic shown.",
        );
        return;
    };
    if let Some(text) = compared_before {
        ui.add(egui::Label::new(RichText::new(text).color(theme.warning)).wrap());
    }
    verdict_line(
        ui,
        theme,
        lvs.verdict,
        // Its note below says that the names of the pins were not compared.
        if lvs.tool == "KLayout" {
            "The layout's connections match the schematic."
        } else {
            "The layout matches the schematic."
        },
        &format!(
            "{} difference{} between layout and schematic.",
            lvs.difference_count,
            plural(lvs.difference_count)
        ),
    );
    ui.label(
        RichText::new(format!(
            "{}: {} of {} against schematic {}, {}, {:.1} s",
            lvs.tool,
            lvs.layout_cell,
            file_name_from_path(&lvs.layout),
            lvs.schematic_cell,
            lvs.pdk,
            lvs.duration_ms as f64 / 1000.0
        ))
        .small()
        .color(theme.text_muted),
    );
    ui.label(
        RichText::new(format!(
            "Devices: {} in layout, {} in schematic. Nets: {} and {}.",
            lvs.devices.layout, lvs.devices.schematic, lvs.nets.layout, lvs.nets.schematic
        ))
        .small()
        .color(theme.text_muted),
    );
    muted_lines(ui, &lvs.problems, theme.warning);
    muted_lines(ui, &lvs.notes, theme.text_muted);
    if lvs.differences.is_empty() {
        return;
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new("Click a difference to see where it is")
            .small()
            .color(theme.text_muted),
    );
    for (index, d) in lvs.differences.iter().enumerate() {
        // The tool numbers the devices of each kind, which says little without the name on the sheet.
        let drawn = d.schematic.as_ref().map(|s| match &d.instance {
            Some(name) if name != s => format!("{name} ({s})"),
            _ => s.clone(),
        });
        let sides = match (&d.layout, &drawn) {
            (Some(l), Some(s)) => format!("layout {l}, schematic {s}"),
            (Some(l), None) => format!("only in layout: {l}"),
            (None, Some(s)) => format!("only in schematic: {s}"),
            (None, None) => String::new(),
        };
        let mut text = format!("{}  {sides}", d.kind.label());
        if !d.detail.is_empty() {
            text.push_str(&format!(". {}", d.detail));
        }
        // Where the user is already, if it can be shown there.
        let other = match here {
            ShowOn::Layout => ShowOn::Schematic,
            ShowOn::Schematic => ShowOn::Layout,
        };
        let side = [here, other].into_iter().find(|side| d.is_on(*side));
        let on = lvs.shown == Some(index);
        let row = ui.add_enabled(side.is_some(), egui::SelectableLabel::new(on, text));
        if let Some(side) = side.filter(|_| row.clicked()) {
            pressed.difference = Some((index, side));
        }
        if on && d.is_on(ShowOn::Layout) && d.is_on(ShowOn::Schematic) {
            ui.horizontal(|ui| {
                for (side, label) in [
                    (ShowOn::Layout, "On the layout"),
                    (ShowOn::Schematic, "On the schematic"),
                ] {
                    let button = ui.small_button(label);
                    if button.clicked() {
                        pressed.difference = Some((index, side));
                    }
                    let id = match side {
                        ShowOn::Layout => "layout_checks.difference_on_layout",
                        ShowOn::Schematic => "layout_checks.difference_on_schematic",
                    };
                    frame.layout.register_rect(id, button.rect);
                }
            });
        }
        frame
            .layout
            .register_rect(format!("layout_checks.difference.{index}"), row.rect);
    }
    if lvs.differences.len() < lvs.difference_count {
        ui.label(
            RichText::new(format!(
                "The first {} of {} are listed.",
                lvs.differences.len(),
                lvs.difference_count
            ))
            .small()
            .color(theme.text_muted),
        );
    }
}

pub(super) fn pex_results(
    state: &mut LayoutChecksState,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    pressed: &mut Pressed,
) {
    let theme = frame.theme;
    let Some(pex) = &state.pex else {
        not_run(
            ui,
            theme,
            "Extract the layout's parasitic capacitance (and resistance) into a netlist.",
        );
        return;
    };
    let what = if pex.resistance {
        "capacitance and resistance"
    } else {
        "capacitance"
    };
    verdict_line(
        ui,
        theme,
        if pex.complete {
            Verdict::Pass
        } else {
            Verdict::Incomplete
        },
        &format!("Extracted the {what} of {}.", pex.cell),
        "",
    );
    ui.label(
        RichText::new(format!(
            "{} devices, {} capacitors ({:.2} fF in all), {} resistors, {} ports",
            pex.devices,
            pex.capacitors,
            pex.total_capacitance_ff,
            pex.resistors,
            pex.ports.len()
        ))
        .small()
        .color(theme.text_muted),
    );
    muted_lines(ui, &pex.problems, theme.warning);
    muted_lines(ui, &pex.notes, theme.text_muted);
    if pex.complete {
        let button = UiButton::new()
            .icon(IconId::Play)
            .label("Simulate Before and After")
            .tooltip(
                "Run the open testbench twice, as drawn and with the layout's wires, \
                 and overlay both runs in the waveform viewer",
            )
            .show(ui, theme);
        pressed.simulate = button.clicked();
        frame
            .layout
            .register_rect("layout_checks.simulate", button.rect);
    }
    if !pex.netlist.is_empty() {
        egui::CollapsingHeader::new("Extracted netlist")
            .id_salt("layout_checks_pex_netlist")
            .show(ui, |ui| {
                let view = CodeView::new("layout_checks_netlist", small_mono_font_id(ui))
                    .height(220.0)
                    .show_read_only(ui, theme, &pex.netlist, None);
                frame
                    .layout
                    .register_rect("layout_checks.netlist", view.visible_rect);
            });
    }
}

pub(super) fn log_section(state: &mut LayoutChecksState, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    if state.log.is_empty() {
        return;
    }
    let toggle = ui.checkbox(&mut state.show_log, "Tool log");
    frame
        .layout
        .register_rect("layout_checks.log_toggle", toggle.rect);
    if state.show_log {
        let log = CodeView::new("layout_checks_log", small_mono_font_id(ui))
            .height(240.0)
            .show_read_only(ui, frame.theme, &state.log, None);
        frame
            .layout
            .register_rect("layout_checks.log", log.visible_rect);
    }
}

const fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}
