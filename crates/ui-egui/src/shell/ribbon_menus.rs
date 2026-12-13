// SPDX-License-Identifier: GPL-3.0-or-later
//! What the toolbar's dropdowns hold: menu items drawn from the tool table,
//! the rows that are settings rather than tools, the quick bar's overflow and
//! the customise popover.

use egui::{Align, Layout, Rect, RichText, Sense, Ui, Vec2};

use crate::app::FerroSchemUi;
use crate::app::types::{ShellLayoutSnapshot, ToolMenu, WaveformViewMode, format_grid_spacing};
use crate::components::panel::{PanelId, PlacementSwitcher, spec as panel_spec};
use crate::components::select::Select;
use crate::shell::tool_actions::{enabled, label, run, selected, toggles};
use crate::shell::tools::{TOOLS, Tool, menu_tools};
use crate::sim::panel::{ALL_ANALYSIS_MODES, analysis_mode_label};
use crate::style::icons::{IconId, icon_button, paint_icon};
use crate::style::theme::UiTheme;

/// Height of one menu item.
const ROW: f32 = 24.0;

/// One menu item: icon, name, shortcut, chosen and disabled states.
/// Returns whether it was picked.
pub(super) fn menu_row(
    ui: &mut Ui,
    ui_state: &FerroSchemUi,
    tool: &Tool,
    cursor: bool,
    theme: &UiTheme,
) -> (bool, Rect) {
    menu_row_sized(ui, ui_state, tool, cursor, theme, ROW)
}

/// A menu item `height` tall: taller in a phone's sheet, for a finger.
pub(super) fn menu_row_sized(
    ui: &mut Ui,
    ui_state: &FerroSchemUi,
    tool: &Tool,
    cursor: bool,
    theme: &UiTheme,
    height: f32,
) -> (bool, Rect) {
    let name = label(ui_state, tool);
    let state = enabled(ui_state, tool);
    let on = toggles(tool) && selected(ui_state, tool);
    let width = ui.available_width().max(160.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let response = match state {
        Ok(()) => response,
        Err(reason) => response.on_hover_text(reason),
    };
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if on {
            painter.rect_filled(rect, 4.0, ui.visuals().selection.bg_fill);
        } else if cursor || (response.hovered() && state.is_ok()) {
            // The keyboard cursor shows on greyed rows too, so it is never lost.
            painter.rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let text = if state.is_ok() {
            theme.text_primary
        } else {
            theme.text_muted.gamma_multiply(0.7)
        };
        let icon_rect =
            Rect::from_center_size(rect.left_center() + Vec2::new(14.0, 0.0), Vec2::splat(14.0));
        if let Some(icon) = tool.icon {
            paint_icon(painter, icon_rect, icon, text);
        }
        let font = egui::TextStyle::Button.resolve(ui.style());
        painter.text(
            rect.left_center() + Vec2::new(30.0, 0.0),
            egui::Align2::LEFT_CENTER,
            name.as_ref(),
            font.clone(),
            text,
        );
        if !tool.shortcut.is_empty() {
            painter.text(
                rect.right_center() - Vec2::new(8.0, 0.0),
                egui::Align2::RIGHT_CENTER,
                tool.shortcut,
                font,
                theme.text_muted,
            );
        }
    }
    (response.clicked() && state.is_ok(), rect)
}

/// The tools of `menu` that apply to the active document.
pub(super) fn items(ui_state: &FerroSchemUi, menu: ToolMenu) -> Vec<&'static Tool> {
    menu_tools(menu, ui_state.session.document.as_schematic().is_some())
}

/// Draw an open menu. Returns the tool picked, if any.
pub(super) fn show_menu(
    ui: &mut Ui,
    ui_state: &mut FerroSchemUi,
    menu: ToolMenu,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) -> Option<&'static Tool> {
    let tools = items(ui_state, menu);
    let cursor = ui_state.toolbar_menu.cursor;
    let mut picked = None;
    let mut group = None;
    for (index, tool) in tools.iter().enumerate() {
        if group.is_some_and(|g| g != tool.group) {
            ui.separator();
        }
        group = Some(tool.group);
        let at_cursor = cursor == Some(index);
        let (clicked, rect) = menu_row(ui, ui_state, tool, at_cursor, theme);
        if at_cursor {
            // Keys move through a long menu that scrolls.
            ui.scroll_to_rect(rect, None);
        }
        layout.register_rect(tool.control_id(), rect);
        if clicked {
            picked = Some(*tool);
        }
    }
    match menu {
        ToolMenu::View => grid_spacing_row(ui, ui_state, theme, layout),
        ToolMenu::Simulate => simulate_rows(ui, ui_state, theme, layout),
        _ => {}
    }
    picked
}

fn grid_spacing_row(
    ui: &mut Ui,
    ui_state: &mut FerroSchemUi,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Grid spacing").color(theme.text_muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let coarser = ui
                .small_button("+")
                .on_hover_text("Coarser grid spacing [ ] ]");
            if coarser.clicked() {
                ui_state.step_grid_spacing(true);
            }
            layout.register_rect("ribbon.grid.coarser", coarser.rect);
            let spacing = ui
                .small_button(format_grid_spacing(ui_state.grid_spacing))
                .on_hover_text("Grid spacing (click to cycle)");
            if spacing.clicked() {
                ui_state.cycle_grid_spacing();
            }
            layout.register_rect("ribbon.grid.spacing", spacing.rect);
            let finer = ui
                .small_button("-")
                .on_hover_text("Finer grid spacing [ [ ]");
            if finer.clicked() {
                ui_state.step_grid_spacing(false);
            }
            layout.register_rect("ribbon.grid.finer", finer.rect);
        });
    });
}

fn simulate_rows(
    ui: &mut Ui,
    ui_state: &mut FerroSchemUi,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.separator();
    ui_state.sync_sim_drafts_from_session();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Analysis").color(theme.text_muted));
        let prev = ui_state.sim_ui.mode;
        let mode = Select::new("ribbon_sim_mode", &mut ui_state.sim_ui.mode)
            .options(ALL_ANALYSIS_MODES.map(|m| (m, analysis_mode_label(m))))
            .width(110.0)
            .show(ui);
        if ui_state.sim_ui.mode != prev {
            let _ = ui_state.apply_sim_config_drafts();
        }
        layout.register_rect("ribbon.sim.mode", mode.response.rect);
    });
    let unread = ui_state.waveform_ui.unread_probes;
    let heading = if unread > 0 {
        format!("Waveforms (+{unread})")
    } else {
        "Waveforms".to_owned()
    };
    ui.label(RichText::new(heading).color(theme.text_muted));
    let switched = ui
        .horizontal(|ui| {
            PlacementSwitcher {
                allowed: panel_spec(PanelId::Waveforms).allowed,
                selected: ui_state.waveform_choice(),
                off: true,
                labelled: false,
            }
            .show(ui, theme)
        })
        .inner;
    for (choice, rect) in switched.rects {
        let id = match WaveformViewMode::from_placement(choice) {
            WaveformViewMode::Closed => "ribbon.sim.wave.off",
            WaveformViewMode::SplitRight => "ribbon.sim.wave.split_right",
            WaveformViewMode::SplitBottom => "ribbon.sim.wave.docked",
            WaveformViewMode::Floating => "ribbon.sim.wave.floating",
            WaveformViewMode::FullPage => "ribbon.sim.wave.full",
            WaveformViewMode::Window => "ribbon.sim.wave.window",
        };
        layout.register_rect(id, rect);
    }
    if let Some(choice) = switched.clicked {
        ui_state.set_waveform_mode(WaveformViewMode::from_placement(choice));
    }
}

/// The quick bar tools that did not fit. Returns the tool picked.
pub(super) fn show_overflow(
    ui: &mut Ui,
    ui_state: &FerroSchemUi,
    tools: &[&'static Tool],
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) -> Option<&'static Tool> {
    let mut picked = None;
    for tool in tools {
        let (clicked, rect) = menu_row(ui, ui_state, tool, false, theme);
        layout.register_rect(format!("toolbar.overflow.{}", tool.id), rect);
        if clicked {
            picked = Some(*tool);
        }
    }
    picked
}

/// Tick tools on or off per group, move groups, hide the quick bar, restore.
pub(super) fn show_customise(
    ui: &mut Ui,
    ui_state: &mut FerroSchemUi,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    list_height: f32,
) {
    let prefs = &mut ui_state.toolbar_prefs;
    let shown = ui.checkbox(&mut prefs.quick_bar_shown, "Show quick bar");
    layout.register_rect("toolbar.customise.quick_bar", shown.rect);
    ui.separator();
    let mut order = prefs.group_order();
    // Groups not on the quick bar yet come after, in table order.
    for t in TOOLS.iter().filter(|t| t.quick()) {
        if !order.contains(&t.group) {
            order.push(t.group);
        }
    }
    let on_bar = prefs.group_order().len();
    egui::ScrollArea::vertical()
        .id_salt("toolbar_customise_scroll")
        .max_height(list_height)
        .show(ui, |ui| {
            for (index, group) in order.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(group.label())
                            .strong()
                            .color(theme.text_primary),
                    );
                    if index < on_bar {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            // Drawn icons: the bundled fonts have no arrow glyphs.
                            let later = index + 1 < on_bar;
                            if icon_button(
                                ui,
                                IconId::ChevronDown,
                                "Move group later",
                                theme.text_muted,
                                later,
                            )
                            .clicked()
                            {
                                prefs.move_group(*group, false);
                            }
                            if icon_button(
                                ui,
                                IconId::ChevronUp,
                                "Move group earlier",
                                theme.text_muted,
                                index > 0,
                            )
                            .clicked()
                            {
                                prefs.move_group(*group, true);
                            }
                        });
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    for t in TOOLS.iter().filter(|t| t.quick() && t.group == *group) {
                        let mut on = prefs.has(t.id);
                        let response = ui.checkbox(&mut on, t.label);
                        if response.changed() {
                            prefs.set(t.id, on);
                        }
                        layout.register_rect(format!("toolbar.customise.{}", t.id), response.rect);
                    }
                });
                ui.add_space(2.0);
            }
        });
    ui.separator();
    let restore = ui.button("Restore defaults");
    if restore.clicked() {
        ui_state.toolbar_prefs = crate::shell::toolbar_prefs::ToolbarPrefs::default();
    }
    layout.register_rect("toolbar.customise.restore", restore.rect);
}

/// Run a picked tool and close what was open.
pub(super) fn pick(ui_state: &mut FerroSchemUi, ctx: &egui::Context, tool: &Tool) {
    ui_state.toolbar_menu.open = None;
    ui_state.toolbar_menu.cursor = None;
    ui_state.toolbar_menu.overflow = false;
    run(ui_state, ctx, tool);
}
