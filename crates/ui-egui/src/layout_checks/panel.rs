// SPDX-License-Identifier: GPL-3.0-or-later
//! Content of the Layout Checks panel: one page each for DRC, LVS and extraction, with the
//! settings, Run and Stop, and what the last run found.
//!
//! A result is only ever called clean or matching when the tool said so and checked everything.
//! A run that stopped, ran out of time or left something out says that it did not finish.

use egui::{Color32, DragValue, Key, RichText, ScrollArea, TextEdit, Ui};

use crate::app::FerroSchemUi;
use crate::app::tabs::file_name_from_path;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::code_view::CodeView;
use crate::components::panel::{PanelFrame, PanelView};
use crate::components::segmented::{Segment, Segmented};
use crate::components::text_access::AcceptSetValue;
use crate::layout_checks::actions::CHECKS_NEED_BRIDGE;
use crate::layout_checks::state::{
    CheckFailure, CheckPage, CheckStatus, DrcTool, LayoutChecksState, LvsTool, Verdict,
};
use crate::style::icons::IconId;
use crate::style::text_roles::small_mono_font_id;
use crate::style::theme::UiTheme;

pub(crate) const VIEW: PanelView<FerroSchemUi> = PanelView {
    document: |_| String::new(),
    caption,
    header_lead: |_, _, _| {},
    header_actions: |_, _, _| {},
    body,
};

fn caption(ui_state: &FerroSchemUi) -> String {
    let state = &ui_state.layout_checks;
    if let CheckStatus::Running { page, .. } = state.status {
        return format!("Running {}", page.label());
    }
    match state.verdict(state.page) {
        None => "Not run".to_owned(),
        Some(Verdict::Pass) => "Passed".to_owned(),
        Some(Verdict::Fail) => "Problems found".to_owned(),
        Some(Verdict::Incomplete) => "Did not finish".to_owned(),
    }
}

/// What the user pressed this frame, done after drawing.
#[derive(Default)]
struct Pressed {
    open_layout: bool,
    view_layout: bool,
    run: bool,
    stop: bool,
    marker: Option<usize>,
    difference: Option<usize>,
    simulate: bool,
}

fn body(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    let mut pressed = Pressed::default();
    let has_layout = ui_state.session.loaded_layout().is_some();
    // The violation the Layout panel stands on, stepped to there or picked in the list here.
    let shown_marker = ui_state
        .session
        .loaded_layout()
        .zip(ui_state.layout_checks.view.active_marker)
        .and_then(|(l, active)| l.marker_rows.get(active).copied());
    let state = &mut ui_state.layout_checks;

    let pages = Segmented::new(Some(state.page))
        .single_line()
        .segments(CheckPage::ALL.map(|page| {
            let count = match page {
                CheckPage::Drc => state.drc.as_ref().map_or(0, |r| r.violations),
                CheckPage::Lvs => state.lvs.as_ref().map_or(0, |r| r.difference_count),
                CheckPage::Extraction => 0,
            };
            Segment::new(page, page.label()).badge(count)
        }))
        .show(ui, theme);
    if let Some(&page) = pages.picked.as_ref() {
        state.page = page;
    }
    for (page, response) in &pages.options {
        let id = format!("layout_checks.page.{}", page.id());
        frame.layout.register_rect(id, response.rect);
    }

    settings(state, ui, frame, &mut pressed, has_layout);
    tools_line(state, ui, theme);
    run_row(state, ui, frame, &mut pressed);
    ui.separator();

    let page = state.page;
    ScrollArea::vertical()
        .id_salt(("layout_checks_results", page.id()))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            match page {
                CheckPage::Drc => drc_results(state, ui, frame, &mut pressed, shown_marker),
                CheckPage::Lvs => lvs_results(state, ui, frame, &mut pressed),
                CheckPage::Extraction => pex_results(state, ui, frame, &mut pressed),
            }
            log_section(state, ui, frame);
        });
    apply(ui_state, pressed);
}

fn apply(ui_state: &mut FerroSchemUi, pressed: Pressed) {
    if pressed.open_layout {
        ui_state.request_open_layout();
    }
    if pressed.view_layout {
        ui_state.show_checked_layout();
    }
    if pressed.run {
        let page = ui_state.layout_checks.page;
        ui_state.run_layout_check(page);
    }
    if pressed.stop {
        ui_state.stop_layout_check();
    }
    if let Some(index) = pressed.marker {
        ui_state.show_drc_marker(index);
    }
    if let Some(index) = pressed.difference {
        ui_state.show_lvs_difference(index);
    }
    if pressed.simulate {
        ui_state.simulate_extraction();
    }
}

fn settings(
    state: &mut LayoutChecksState,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    pressed: &mut Pressed,
    has_layout: bool,
) {
    let theme = frame.theme;
    ui.horizontal(|ui| {
        ui.label("Layout");
        let hint = match (has_layout, state.on_bridge) {
            (true, _) => "The layout already open",
            (false, true) => ".gds file",
            (false, false) => ".gds or .mag file",
        };
        let width = (ui.available_width() - 160.0).max(120.0);
        let field = ui
            // A page has no paths: there the layout is the one that was opened.
            .add_enabled(
                !state.on_bridge,
                TextEdit::singleline(&mut state.layout_path)
                    .hint_text(hint)
                    .desired_width(width),
            )
            .accept_set_value(ui, &mut state.layout_path);
        if field.changed() {
            // What is listed was found in the file named before.
            state.forget_results();
        }
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let named = !state.on_bridge && !state.layout_path.trim().is_empty();
        frame
            .layout
            .register_rect("layout_checks.layout", field.rect);
        let open = UiButton::new()
            .icon(IconId::Upload)
            .label("Open...")
            .tooltip(if state.on_bridge {
                "Pick a .gds layout and show it. After a change in Magic or KLayout, open it again"
            } else {
                "Pick a .gds or .mag layout and show it"
            })
            .show(ui, theme);
        pressed.open_layout = open.clicked();
        frame.layout.register_rect("layout_checks.open", open.rect);
        let view = UiButton::new()
            .icon(IconId::Polygon)
            .tooltip("Show the layout")
            .enabled(has_layout || named)
            .show(ui, theme);
        pressed.view_layout = view.clicked() || (entered && named);
        frame.layout.register_rect("layout_checks.view", view.rect);
    });
    egui::CollapsingHeader::new("Settings")
        .id_salt("layout_checks_settings")
        .show(ui, |ui| {
            egui::Grid::new("layout_checks_settings_grid")
                .num_columns(2)
                .show(ui, |ui| {
                    let mut text = |ui: &mut Ui, label: &str, value: &mut String, hint: &str| {
                        ui.label(label);
                        let field = ui
                            .add(
                                TextEdit::singleline(value)
                                    .hint_text(hint)
                                    .desired_width(220.0),
                            )
                            .accept_set_value(ui, value);
                        let id =
                            format!("layout_checks.{}", label.to_lowercase().replace(' ', "_"));
                        frame.layout.register_rect(id, field.rect);
                        ui.end_row();
                    };
                    text(ui, "Cell", &mut state.cell, "The top cell");
                    text(ui, "PDK", &mut state.pdk, "$PDK, or the only one installed");
                    // The bridge knows where its own PDKs are.
                    if !state.on_bridge {
                        text(ui, "PDK root", &mut state.pdk_root, "$PDK_ROOT");
                    }
                    ui.label("Time limit");
                    let limit = ui.add(
                        DragValue::new(&mut state.timeout_min)
                            .range(1..=360)
                            .suffix(" min"),
                    );
                    frame
                        .layout
                        .register_rect("layout_checks.timeout", limit.rect);
                    ui.end_row();
                });
        });
    ui.horizontal_wrapped(|ui| match state.page {
        CheckPage::Drc => {
            ui.label("Rules from");
            let tool = Segmented::new(Some(state.drc_tool))
                .single_line()
                .options([(DrcTool::Magic, "Magic"), (DrcTool::Klayout, "KLayout")])
                .show(ui, theme);
            if let Some(&picked) = tool.picked.as_ref() {
                state.drc_tool = picked;
            }
        }
        CheckPage::Lvs => {
            ui.label("Compare with");
            let tool = Segmented::new(Some(state.lvs_tool))
                .single_line()
                .options([
                    (LvsTool::Netgen, "Magic and Netgen"),
                    (LvsTool::Klayout, "KLayout"),
                ])
                .show(ui, theme);
            if let Some(&picked) = tool.picked.as_ref() {
                state.lvs_tool = picked;
            }
            ui.label(
                RichText::new("Against the sheet shown now")
                    .small()
                    .color(theme.text_muted),
            );
        }
        CheckPage::Extraction => {
            let r = ui.checkbox(&mut state.resistance, "Wire resistance too");
            frame
                .layout
                .register_rect("layout_checks.resistance", r.rect);
        }
    });
}

/// Name the programs this page needs that the app did not find.
fn tools_line(state: &LayoutChecksState, ui: &mut Ui, theme: &UiTheme) {
    if !state.runs_available {
        return;
    }
    let missing = state.missing_tools(state.page);
    if missing.is_empty() {
        return;
    }
    let names: Vec<String> = missing
        .iter()
        .map(|t| format!("{} (or set {})", t.label(), t.variable()))
        .collect();
    let place = if state.on_bridge {
        "the bridge's computer"
    } else {
        "this computer"
    };
    let text = format!(
        "Not found on {place}: {}. Install it to run this check.",
        names.join(", ")
    );
    ui.add(egui::Label::new(RichText::new(text).color(theme.warning)).wrap());
}

fn run_row(
    state: &LayoutChecksState,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    pressed: &mut Pressed,
) {
    let theme = frame.theme;
    ui.horizontal_wrapped(|ui| {
        if state.is_running() {
            let stop = UiButton::new()
                .icon(IconId::Stop)
                .label("Stop")
                .variant(ButtonVariant::Danger)
                .show(ui, theme);
            pressed.stop = stop.clicked();
            frame.layout.register_rect("layout_checks.stop", stop.rect);
        } else {
            let label = match state.page {
                CheckPage::Drc => "Run DRC",
                CheckPage::Lvs => "Run LVS",
                CheckPage::Extraction => "Extract",
            };
            let run = UiButton::new()
                .icon(IconId::Play)
                .label(label)
                .variant(ButtonVariant::Primary)
                .enabled(state.runs_available)
                .show(ui, theme);
            pressed.run = run.clicked();
            frame.layout.register_rect("layout_checks.run", run.rect);
        }
        let (text, color) = status_text(state, theme);
        if !text.is_empty() {
            let status = ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            frame
                .layout
                .register_rect("layout_checks.status", status.rect);
        }
    });
}

fn status_text(state: &LayoutChecksState, theme: &UiTheme) -> (String, Color32) {
    match &state.status {
        CheckStatus::Idle if !state.runs_available => {
            (CHECKS_NEED_BRIDGE.to_owned(), theme.text_muted)
        }
        CheckStatus::Idle => (String::new(), theme.text_muted),
        CheckStatus::Running { page, what, .. } => (
            format!("{} of {what} running...", page.label()),
            theme.accent,
        ),
        // A run that ended on another page says nothing here: its words belong to that page.
        CheckStatus::Stopped { page } | CheckStatus::Failed { page, .. } if *page != state.page => {
            (String::new(), theme.text_muted)
        }
        CheckStatus::Stopped { page } => (
            format!("{} stopped. Nothing was checked to the end.", page.label()),
            theme.warning,
        ),
        CheckStatus::Failed { page, failure } => {
            let color = match failure {
                CheckFailure::ToolMissing(_) | CheckFailure::Timeout(_) => theme.warning,
                CheckFailure::Other(_) => theme.danger,
            };
            let lead = match failure {
                CheckFailure::ToolMissing(_) => "could not start",
                CheckFailure::Timeout(_) => "did not finish",
                CheckFailure::Other(_) => "failed",
            };
            (
                format!("{} {lead}: {}", page.label(), failure.message()),
                color,
            )
        }
    }
}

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

fn drc_results(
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

fn lvs_results(
    state: &LayoutChecksState,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    pressed: &mut Pressed,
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
    verdict_line(
        ui,
        theme,
        lvs.verdict,
        "The layout matches the schematic.",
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
        RichText::new("Click a difference to select it on the schematic")
            .small()
            .color(theme.text_muted),
    );
    for (index, d) in lvs.differences.iter().enumerate() {
        let sides = match (&d.layout, &d.schematic) {
            (Some(l), Some(s)) => format!("layout {l}, schematic {s}"),
            (Some(l), None) => format!("only in layout: {l}"),
            (None, Some(s)) => format!("only in schematic: {s}"),
            (None, None) => String::new(),
        };
        let mut text = format!("{}  {sides}", d.kind.label());
        if !d.detail.is_empty() {
            text.push_str(&format!(". {}", d.detail));
        }
        let can_show = d.instance.is_some() || d.net.is_some();
        let row = ui.add_enabled(
            can_show,
            egui::SelectableLabel::new(lvs.shown == Some(index), text),
        );
        if row.clicked() {
            pressed.difference = Some(index);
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

fn pex_results(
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

fn log_section(state: &mut LayoutChecksState, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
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
