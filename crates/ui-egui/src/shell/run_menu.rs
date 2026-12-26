// SPDX-License-Identifier: GPL-3.0-or-later
//! The menu at Run in the top bar: which circuit a schematic is simulated with, the analysis and the last
//! run, or which check a layout gets. On a narrow bar and on a phone it opens as a sheet.

use egui::{Id, RichText, Ui};
use lunarschem_engine::{Circuit, LayoutCell};
use lunarschem_script::RunChoice;

use crate::app::tabs::file_name_from_path;
use crate::app::{LunarSchemUi, ShellLayoutSnapshot};
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::menu::mark_menu_open;
use crate::components::panel::PanelId;
use crate::components::select::Select;
use crate::components::sheet::Sheet;
use crate::components::status::{Tone, badge};
use crate::layout_checks::state::CheckPage;
use crate::shell::run_target::RunTarget;
use crate::shell::top_sim::{analysis_text, last_run};
use crate::sim::circuit::{holder, is_left_out, layout_name};
use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;

const MENU_WIDTH: f32 = 330.0;
const CHECKS_WIDTH: f32 = 210.0;
/// A row that a finger can hit.
const PHONE_ROW: f32 = 40.0;

const fn circuit_label(circuit: Circuit) -> &'static str {
    match circuit {
        Circuit::Schematic => "Schematic",
        Circuit::Layout => "With parasitics",
        Circuit::Both => "Both",
    }
}

const fn circuit_hint(circuit: Circuit) -> &'static str {
    match circuit {
        Circuit::Schematic => "The circuit as drawn",
        Circuit::Layout => "Cells with a layout, with its wires",
        Circuit::Both => "Two runs, plotted together",
    }
}

/// Whether Run has a menu for `target`.
pub(super) fn has_menu(target: RunTarget) -> bool {
    matches!(target, RunTarget::Simulation | RunTarget::LayoutCheck)
}

/// What stands on the Run button: `Run`, or the choice when there is one.
pub(super) fn choice_label(ui_state: &LunarSchemUi, target: RunTarget) -> &'static str {
    match target {
        RunTarget::LayoutCheck => ui_state.layout_checks.page.label(),
        RunTarget::Simulation => match ui_state.run_circuit() {
            Circuit::Schematic => "Run",
            Circuit::Layout => "Parasitics",
            Circuit::Both => "Both",
        },
        RunTarget::Testbench | RunTarget::Nothing(_) => "Run",
    }
}

/// Draw the arrow at Run, and its menu.
pub(super) fn show(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    compact: bool,
) {
    let target = ui_state.run_target();
    if target == RunTarget::Simulation {
        ui_state.follow_layout_cells(ui.ctx());
    }
    let tip = "What Run does";
    if compact {
        let open = UiButton::new()
            .icon(IconId::ChevronDown)
            .tooltip(tip)
            .paint(ui, theme.accent);
        if open.clicked() {
            ui_state.run_sheet_open = true;
        }
        layout.register_rect("top.sim.circuit", open.rect);
        show_sheet(ui_state, ui, theme, layout, target);
        return;
    }
    ui_state.run_sheet_open = false;
    let arrow = egui::Button::new("")
        .min_size(egui::vec2(20.0, 22.0))
        .frame(false);
    let menu = egui::menu::menu_custom_button(ui, arrow, |ui| {
        mark_menu_open(ui.ctx());
        ui.set_width(if target == RunTarget::LayoutCheck {
            CHECKS_WIDTH
        } else {
            MENU_WIDTH
        });
        if show_body(ui_state, ui, theme, layout, target, false) {
            ui.close_menu();
        }
    });
    let arrow = menu.response.on_hover_text(tip);
    arrow.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
    paint_icon(
        ui.painter(),
        egui::Rect::from_center_size(arrow.rect.center(), egui::Vec2::splat(12.0)),
        IconId::ChevronDown,
        theme.accent,
    );
    if arrow.clicked() && target == RunTarget::Simulation {
        // A file may have come into the layout folder since.
        ui_state.look_for_layouts();
    }
    layout.register_rect("top.sim.circuit", arrow.rect);
}

fn show_sheet(
    ui_state: &mut LunarSchemUi,
    ui: &Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    target: RunTarget,
) {
    if !ui_state.run_sheet_open {
        return;
    }
    let ctx = ui.ctx().clone();
    let shown = Sheet::new(Id::new("run_choice_sheet"), ctx.screen_rect(), "Run")
        .backdrop(true)
        .show(&ctx, theme, |ui| {
            let (mut run, mut left) = (false, false);
            egui::ScrollArea::vertical()
                .id_salt("run_choice_scroll")
                .show(ui, |ui| {
                    left = show_body(ui_state, ui, theme, layout, target, true);
                    ui.add_space(8.0);
                    let label = run_label(ui_state, target);
                    let button = UiButton::new()
                        .icon(IconId::Play)
                        .label(&label)
                        .variant(ButtonVariant::Primary)
                        .show(ui, theme);
                    run = button.clicked();
                    layout.register_rect("top.sim.circuit.run", button.rect);
                });
            (run, left)
        });
    layout.register_rect("top.sim.circuit.sheet", shown.rect);
    let (run, left) = shown.inner;
    if run {
        ui_state.run_or_stop();
    }
    if shown.closed || run || left {
        ui_state.run_sheet_open = false;
    }
}

fn run_label(ui_state: &LunarSchemUi, target: RunTarget) -> String {
    if target == RunTarget::LayoutCheck {
        return format!("Run {}", ui_state.layout_checks.page.label());
    }
    match ui_state.run_circuit() {
        Circuit::Schematic => "Run".to_owned(),
        Circuit::Layout => "Run with parasitics".to_owned(),
        Circuit::Both => "Run both".to_owned(),
    }
}

/// The menu's rows. `true` when the menu can close.
fn show_body(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    target: RunTarget,
    phone: bool,
) -> bool {
    if target == RunTarget::LayoutCheck {
        // On a phone a check is chosen and then run from the sheet.
        let picked = show_checks(ui_state, ui, layout, phone) && !phone;
        return show_last(ui_state, ui, theme, layout) || picked;
    }
    let no_layouts = ui_state.sim_ui.found_layouts.cells.is_empty();
    if !no_layouts || ui_state.run_circuit() != Circuit::Schematic {
        show_circuits(ui_state, ui, theme, layout, phone);
        ui.separator();
    }
    let (analysis, color, from) = analysis_text(ui_state, theme);
    let edit = ui
        .horizontal(|ui| {
            heading(ui, theme, "Analysis");
            ui.label(RichText::new(analysis).small().color(color))
                .on_hover_text(from);
            UiButton::new().label("Edit").show(ui, theme)
        })
        .inner;
    layout.register_rect("top.sim.analysis", edit.rect);
    if edit.clicked() {
        ui_state.open_directive_dialog(None);
    }
    show_last(ui_state, ui, theme, layout) || edit.clicked()
}

/// How the last run went, with the way to its log or results. `true` when it was taken.
fn show_last(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) -> bool {
    let Some((text, color, tip)) = last_run(ui_state, theme, false) else {
        return false;
    };
    let checks = ui_state.run_target() == RunTarget::LayoutCheck;
    if checks {
        ui.separator();
    }
    let open = ui
        .horizontal_wrapped(|ui| {
            heading(ui, theme, "Last run");
            ui.label(RichText::new(text).small().color(color))
                .on_hover_text(tip);
            let label = if checks { "Results" } else { "Log" };
            UiButton::new().label(label).show(ui, theme)
        })
        .inner;
    layout.register_rect("top.sim.last", open.rect);
    if open.clicked() {
        ui_state.open_panel(if checks {
            PanelId::LayoutChecks
        } else {
            PanelId::SimSetup
        });
    }
    open.clicked()
}

/// Which circuit is simulated, and the cells that come from their layouts.
fn show_circuits(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    phone: bool,
) {
    let choice = ui_state.run_choice();
    let mut next = choice.clone();
    heading(ui, theme, "Simulate");
    let circuit = ui_state.run_circuit();
    for option in [Circuit::Schematic, Circuit::Layout, Circuit::Both] {
        let row = ui
            .horizontal(|ui| {
                if phone {
                    ui.set_min_height(PHONE_ROW);
                }
                let row = ui.radio(circuit == option, circuit_label(option));
                let hint = RichText::new(circuit_hint(option));
                ui.label(hint.small().color(theme.text_muted));
                row
            })
            .inner;
        if row.clicked() {
            option.name().clone_into(&mut next.circuit);
        }
        layout.register_rect(format!("top.sim.circuit.{}", option.name()), row.rect);
    }
    ui.separator();
    heading(ui, theme, "Cells to take from their layout");
    let cells = ui_state.sim_ui.found_layouts.cells.clone();
    if cells.is_empty() {
        ui.label(
            RichText::new(
                "No cell of this testbench has a layout. Open one, or put it into the folder \
                 `layout` of the workspace.",
            )
            .small()
            .color(theme.text_muted),
        );
    }
    for cell in &cells {
        let used = circuit != Circuit::Schematic;
        show_cell(
            ui_state,
            ui,
            theme,
            layout,
            &cells,
            cell,
            &mut next,
            (used, phone),
        );
    }
    let resistance = ui.add_enabled(
        circuit != Circuit::Schematic,
        egui::Checkbox::new(
            &mut ui_state.layout_checks.resistance,
            "Wire resistance too",
        ),
    );
    layout.register_rect("top.sim.circuit.resistance", resistance.rect);
    let which = ui_state.sim_ui.which_pdk.clone();
    if !which.is_empty() {
        ui.separator();
        ui.label(RichText::new("Which PDK is the layout drawn for?").color(theme.warning));
        ui.horizontal_wrapped(|ui| {
            for name in &which {
                let button = UiButton::new().label(name).show(ui, theme);
                if button.clicked() {
                    ui_state.layout_checks.pdk.clone_from(name);
                    ui_state.sim_ui.which_pdk.clear();
                }
                layout.register_rect(format!("top.sim.circuit.pdk.{name}"), button.rect);
            }
        });
    }
    if circuit != Circuit::Schematic && !ui_state.layout_checks.runs_available {
        ui.separator();
        ui.label(
            RichText::new(
                "The wires are extracted by Magic, which a browser cannot start: choose the Local \
                 Bridge in Preferences > Simulation. Schematic runs without it.",
            )
            .small()
            .color(theme.warning),
        );
    }
    if next != choice {
        ui_state.set_run_choice(next);
    }
}

fn heading(ui: &mut Ui, theme: &UiTheme, text: &str) {
    ui.label(RichText::new(text).small().color(theme.text_muted));
}

/// One cell with its tick, its file and how LVS stands.
#[allow(clippy::too_many_arguments)]
fn show_cell(
    ui_state: &LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    cells: &[LayoutCell],
    cell: &LayoutCell,
    next: &mut RunChoice,
    (used, phone): (bool, bool),
) {
    let inside = holder(next, cells, cell).map(str::to_owned);
    let file = next
        .layouts
        .get(&cell.cell)
        .map_or_else(|| layout_name(cell), |f| file_name_from_path(f).to_owned());
    ui.horizontal_wrapped(|ui| {
        if phone {
            ui.set_min_height(PHONE_ROW);
        }
        let mut on = inside.is_some() || !is_left_out(next, &cell.cell);
        let tick = ui.add_enabled(
            used && inside.is_none(),
            egui::Checkbox::new(&mut on, &cell.cell),
        );
        if tick.changed() {
            next.without.retain(|c| !c.eq_ignore_ascii_case(&cell.cell));
            if !on {
                next.without.push(cell.cell.clone());
            }
        }
        layout.register_rect(format!("top.sim.circuit.cell.{}", cell.cell), tick.rect);
        if let Some(outer) = &inside {
            let note = RichText::new(format!("in the layout of {outer}"));
            ui.label(note.small().color(theme.text_muted));
            return;
        }
        if cell.others.is_empty() {
            ui.label(RichText::new(file).small().color(theme.text_muted))
                .on_hover_text(&cell.layout);
        } else {
            let mut picked = next.layouts.get(&cell.cell).cloned().unwrap_or_default();
            let mut files = vec![(String::new(), layout_name(cell))];
            files.extend(cell.others.iter().map(|f| (f.clone(), short_path(f))));
            let select = Select::new(("run_layout_file", &cell.cell), &mut picked)
                .options(files)
                .width(120.0)
                .show(ui);
            if select.changed {
                next.layouts.remove(&cell.cell);
                if !picked.is_empty() {
                    next.layouts.insert(cell.cell.clone(), picked);
                }
            }
        }
        let path = next.layouts.get(&cell.cell).unwrap_or(&cell.layout);
        let (text, tone) = match ui_state.lvs_of(&cell.cell, path) {
            Some(true) => ("LVS match", Tone::Success),
            Some(false) => ("LVS mismatch", Tone::Warning),
            None => ("LVS not run", Tone::Neutral),
        };
        badge(ui, text, tone, theme);
    });
}

/// The file with its folder, to tell files of one name apart.
fn short_path(path: &str) -> String {
    let mut parts: Vec<&str> = path.rsplit('/').take(2).collect();
    parts.reverse();
    parts.join("/")
}

/// The checks of a layout.
fn show_checks(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    layout: &mut ShellLayoutSnapshot,
    phone: bool,
) -> bool {
    let mut picked = false;
    for page in CheckPage::ALL {
        let row = ui
            .horizontal(|ui| {
                if phone {
                    ui.set_min_height(PHONE_ROW);
                }
                ui.radio(ui_state.layout_checks.page == page, page.label())
            })
            .inner;
        if row.clicked() {
            ui_state.layout_checks.page = page;
            picked = true;
        }
        layout.register_rect(format!("top.sim.check.{}", page.id()), row.rect);
    }
    picked
}
