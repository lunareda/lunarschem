// SPDX-License-Identifier: GPL-3.0-or-later
//! The ribbon floating at the top of the canvas: `View`, `Edit`, `Inspect`,
//! `Simulate` and the command search.

use egui::{Area, Id, Order, Pos2, Rect, RichText, Ui};

use crate::app::FerroSchemUi;
use crate::app::types::{
    ActiveTool, RibbonTab, ShellLayoutSnapshot, SimRunStatus, WaveformViewMode, format_grid_spacing,
};
use crate::canvas::draw::show_symbol_draw_ribbon;
use crate::components::button::tool_button;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::panel::{PanelId, PlacementSwitcher, spec as panel_spec};
use crate::shell::toolbar::{Bar, Group, SIDE_GAP, show_toolbar, side_gap};
use crate::sim::panel::{ALL_ANALYSIS_MODES, analysis_mode_label};
use crate::style::icons::{IconId, icon_label_button};
use crate::style::theme::UiTheme;

/// Floating Ribbon card anchored below Top App Bar (`View`, `Edit`, `Inspect`, `Search [S]`).
pub fn show_floating_ribbon(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let ribbon_pos = Pos2::new(
        canvas_rect.left() + side_gap(canvas_rect),
        canvas_rect.top() + 8.0,
    );
    let groups = groups(ui_state.ribbon_tab);
    // ui-components: allow: the floating toolbar card owns its own area
    let area = Area::new(Id::new("floating_ribbon"))
        .order(Order::Foreground)
        .fixed_pos(ribbon_pos)
        .show(ctx, |ui| {
            let mut bar = Bar {
                ui_state,
                theme,
                layout,
            };
            show_toolbar(&mut bar, ui, canvas_rect, &groups);
        });
    layout.ribbon_rect = Some(area.response.rect);
}

/// Mode, tab picker, the groups of the shown tab, and search.
fn groups(tab: RibbonTab) -> Vec<Group> {
    let group = |section, rank, draw| Group {
        section,
        rank,
        extra: false,
        draw,
    };
    let mut groups = vec![group(0, 5, show_mode), group(1, 1, show_tabs)];
    match tab {
        RibbonTab::View => groups.push(group(2, 2, show_view_ribbon)),
        RibbonTab::Edit => groups.extend([
            group(2, 2, show_edit_tools),
            group(3, 3, show_edit_clipboard),
            group(4, 4, show_edit_grid),
        ]),
        RibbonTab::Inspect => groups.push(group(2, 2, show_inspect_ribbon)),
        RibbonTab::Simulate => {
            groups.extend([group(2, 2, show_sim_run), group(3, 3, show_sim_waves)]);
        }
    }
    groups.push(group(5, 0, show_search));
    groups
}

fn show_mode(bar: &mut Bar<'_>, ui: &mut Ui, _icons: bool) {
    let is_schematic = bar.ui_state.session.document.as_schematic().is_some();
    let mode = if is_schematic { "Schematic" } else { "Symbol" };
    ui.label(RichText::new(mode).strong().color(bar.theme.accent));
}

fn show_tabs(bar: &mut Bar<'_>, ui: &mut Ui, _icons: bool) {
    let is_schematic = bar.ui_state.session.document.as_schematic().is_some();
    let tabs = [
        (RibbonTab::View, "View", "ribbon.tab.view"),
        (RibbonTab::Edit, "Edit", "ribbon.tab.edit"),
        (RibbonTab::Inspect, "Inspect", "ribbon.tab.inspect"),
        (RibbonTab::Simulate, "Simulate", "ribbon.tab.simulate"),
    ];
    for (tab, label, id) in tabs {
        if tab == RibbonTab::Simulate && !is_schematic {
            continue;
        }
        let response = ui.selectable_label(bar.ui_state.ribbon_tab == tab, label);
        if response.clicked() {
            bar.ui_state.ribbon_tab = tab;
        }
        bar.layout.register_rect(id, response.rect);
    }
}

fn show_search(bar: &mut Bar<'_>, ui: &mut Ui, icons: bool) {
    let response = tool_button(
        ui,
        icons,
        IconId::Search,
        "Search [S]",
        bar.ui_state.command_palette_open,
        bar.theme,
    );
    if response.clicked() {
        bar.ui_state.toggle_command_palette();
    }
    bar.layout
        .register_rect("ribbon.search_commands", response.rect);
}

fn run_button(ui: &mut Ui, icons: bool, theme: &UiTheme) -> egui::Response {
    if icons {
        UiButton::new()
            .icon(IconId::Play)
            .tooltip("Run [F5]")
            .paint(ui, theme.accent)
    } else {
        icon_label_button(ui, IconId::Play, "Run [F5]", false, theme.accent)
    }
}

fn show_view_ribbon(bar: &mut Bar<'_>, ui: &mut Ui, icons: bool) {
    let Bar {
        ui_state,
        theme,
        layout,
    } = bar;
    let response = tool_button(ui, icons, IconId::Maximize, "Fit [F]", false, theme);
    if response.clicked() {
        ui_state.fit_to_view();
    }
    layout.register_rect("ribbon.fit", response.rect);

    let response = tool_button(
        ui,
        icons,
        IconId::Grid,
        "Grid [G]",
        ui_state.show_grid,
        theme,
    );
    if response.clicked() {
        ui_state.show_grid = !ui_state.show_grid;
    }
    layout.register_rect("ribbon.grid", response.rect);

    let response = tool_button(ui, icons, IconId::Pin, "Pins", ui_state.show_pins, theme);
    if response.clicked() {
        ui_state.show_pins = !ui_state.show_pins;
    }
    layout.register_rect("ribbon.pins", response.rect);
}

fn show_edit_tools(bar: &mut Bar<'_>, ui: &mut Ui, icons: bool) {
    let Bar {
        ui_state,
        theme,
        layout,
    } = bar;
    let response = tool_button(
        ui,
        icons,
        IconId::Select,
        "Select",
        ui_state.active_tool == ActiveTool::Select,
        theme,
    );
    if response.clicked() {
        ui_state.set_tool(ActiveTool::Select);
    }
    layout.register_rect("ribbon.tool.select", response.rect);

    let response = tool_button(
        ui,
        icons,
        IconId::BoxSelect,
        "Box [B]",
        ui_state.active_tool == ActiveTool::BoxSelect,
        theme,
    );
    if response.clicked() {
        ui_state.set_tool(ActiveTool::BoxSelect);
    }
    layout.register_rect("ribbon.tool.box_select", response.rect);

    let is_schematic = ui_state.session.document.as_schematic().is_some();
    if is_schematic {
        let response = tool_button(
            ui,
            icons,
            IconId::Wire,
            "Wire [W]",
            ui_state.active_tool == ActiveTool::Wire,
            theme,
        );
        if response.clicked() {
            ui_state.set_tool(ActiveTool::Wire);
        }
        layout.register_rect("ribbon.tool.wire", response.rect);

        if ui_state.active_tool == ActiveTool::Wire {
            let response = ui
                .small_button(ui_state.wire_draw.elbow.short_label())
                .on_hover_text("Flip Manhattan elbow [Space]");
            if response.clicked() {
                ui_state.wire_draw.elbow = ui_state.wire_draw.elbow.toggle();
                ui_state.wire_draw.elbow_locked = true;
            }
            layout.register_rect("ribbon.wire.elbow", response.rect);
        }

        let response = tool_button(
            ui,
            icons,
            IconId::Search,
            "Components [A]",
            ui_state.component_picker.open,
            theme,
        );
        if response.clicked() {
            ui_state.open_component_picker();
        }
        layout.register_rect("ribbon.tool.components", response.rect);

        let response = tool_button(
            ui,
            icons,
            IconId::Place,
            "Place [I]",
            ui_state.active_tool == ActiveTool::Place,
            theme,
        );
        if response.clicked() {
            ui_state.set_tool(ActiveTool::Place);
        }
        layout.register_rect("ribbon.tool.place", response.rect);

        if ui_state.active_tool == ActiveTool::Place {
            let mut symbols: Vec<String> = ui_state
                .session
                .library
                .symbol_names()
                .into_iter()
                .take(5)
                .map(str::to_owned)
                .collect();
            if symbols.is_empty() {
                symbols = ferroschem_engine::builtin_fundamentals()
                    .entries
                    .iter()
                    .take(5)
                    .map(|e| e.id.clone())
                    .collect();
            }
            for sym_key in symbols {
                let short = sym_key.rsplit('/').next().unwrap_or(sym_key.as_str());
                let active = ui_state.place_tool.symbol == sym_key;
                let response = ui.selectable_label(active, short);
                if response.clicked() {
                    ui_state.place_tool.symbol = sym_key.clone();
                    ui_state.place_tool.prop_overrides.clear();
                }
                layout.register_rect(format!("ribbon.place.sym.{sym_key}"), response.rect);
            }
            ui.label(
                RichText::new(format!(
                    "{}°{}",
                    ui_state.place_tool.rot.degrees(),
                    if ui_state.place_tool.flip { " F" } else { "" }
                ))
                .small()
                .color(theme.text_muted),
            );
        }
    }

    show_symbol_draw_ribbon(ui_state, ui, theme, layout, !is_schematic, icons);
}

fn show_edit_clipboard(bar: &mut Bar<'_>, ui: &mut Ui, _icons: bool) {
    let Bar {
        ui_state, layout, ..
    } = bar;
    let is_schematic = ui_state.session.document.as_schematic().is_some();
    let has_sel = !ui_state.session.selection.is_empty();
    let response = ui
        .add_enabled(has_sel, egui::Button::new("Copy"))
        .on_hover_text("Copy selection [Ctrl/Cmd+C]");
    if response.clicked() {
        let _ = ui_state.copy_selection(Some(ui.ctx()));
    }
    layout.register_rect("ribbon.edit.copy", response.rect);

    let response = ui
        .add_enabled(has_sel, egui::Button::new("Cut"))
        .on_hover_text("Cut selection [Ctrl/Cmd+X]");
    if response.clicked() {
        let _ = ui_state.cut_selection(Some(ui.ctx()));
    }
    layout.register_rect("ribbon.edit.cut", response.rect);

    let has_clip =
        ui_state.clipboard_snippet.is_some() || ui_state.session.clipboard_snippet().is_some();
    let response = ui
        .add_enabled(has_clip, egui::Button::new("Paste"))
        .on_hover_text("Paste clipboard [Ctrl/Cmd+V]");
    if response.clicked() {
        let _ = ui_state.begin_paste(None);
    }
    layout.register_rect("ribbon.edit.paste", response.rect);

    let response = ui
        .add_enabled(has_sel, egui::Button::new("Dup"))
        .on_hover_text("Duplicate selection [Ctrl/Cmd+D]");
    if response.clicked() {
        let _ = ui_state.duplicate_selection();
    }
    layout.register_rect("ribbon.edit.duplicate", response.rect);

    let response = ui
        .add_enabled(
            has_sel,
            egui::Button::new("Move [M]").selected(ui_state.active_tool == ActiveTool::Move),
        )
        .on_hover_text("Modal Move with R/X/Y transform [M]");
    if response.clicked() {
        ui_state.begin_modal_move();
    }
    layout.register_rect("ribbon.edit.move", response.rect);

    if is_schematic {
        let response = ui
            .small_button(ui_state.rubberband_mode.short_label())
            .on_hover_text("Cycle rubberband wire mode (Orthogonal / Straight / Off)");
        if response.clicked() {
            ui_state.rubberband_mode = ui_state.rubberband_mode.cycle();
        }
        layout.register_rect("ribbon.edit.rubberband", response.rect);
    }
}

fn show_edit_grid(bar: &mut Bar<'_>, ui: &mut Ui, icons: bool) {
    let Bar {
        ui_state,
        theme,
        layout,
    } = bar;
    let response = tool_button(
        ui,
        icons,
        IconId::Grid,
        "Snap",
        ui_state.session.snap_to_grid,
        theme,
    );
    if response.clicked() {
        ui_state.toggle_grid_snap();
    }
    layout.register_rect("ribbon.edit.snap", response.rect);

    let response = ui.small_button("-").on_hover_text("Finer grid spacing [");
    if response.clicked() {
        ui_state.step_grid_spacing(false);
    }
    layout.register_rect("ribbon.grid.finer", response.rect);

    let response = ui
        .small_button(format_grid_spacing(ui_state.grid_spacing))
        .on_hover_text("Grid spacing [ / ] (click to cycle)");
    if response.clicked() {
        ui_state.cycle_grid_spacing();
    }
    layout.register_rect("ribbon.grid.spacing", response.rect);

    let response = ui.small_button("+").on_hover_text("Coarser grid spacing ]");
    if response.clicked() {
        ui_state.step_grid_spacing(true);
    }
    layout.register_rect("ribbon.grid.coarser", response.rect);
}

fn show_inspect_ribbon(bar: &mut Bar<'_>, ui: &mut Ui, icons: bool) {
    let Bar {
        ui_state,
        theme,
        layout,
    } = bar;
    let path = ui_state.session.hier_path();
    let path_label = if path.is_empty() {
        "root"
    } else {
        path.as_str()
    };
    ui.label(format!("Path: {path_label}"));
    if let Some(conn) = &ui_state.connectivity {
        ui.separator();
        ui.label(format!("Nets: {}", conn.nets.len()));
    }
    let is_schematic = ui_state.session.document.as_schematic().is_some();
    let mut netlist = UiButton::new().icon(IconId::Spice);
    netlist = if icons {
        netlist.tooltip("Netlist")
    } else {
        netlist.label("Netlist")
    };
    netlist = netlist
        .selected(ui_state.panel_open_here(PanelId::Netlist))
        .enabled(is_schematic);
    if !is_schematic {
        netlist = netlist.tooltip("Netlist preview needs a schematic");
    }
    let netlist = netlist.show(ui, theme);
    if netlist.clicked() {
        ui_state.toggle_panel(PanelId::Netlist);
    }
    layout.register_rect("ribbon.inspect.netlist", netlist.rect);

    if is_schematic {
        let response = tool_button(ui, icons, IconId::EditSymbol, "Make Symbol", false, theme);
        if response.clicked() {
            let _ = ui_state.make_symbol_from_active_schematic("classic");
        }
        layout.register_rect("ribbon.inspect.make_symbol", response.rect);

        let hl_count = ui_state.session.highlighted_nets().len();
        let hl_target = ui_state.resolve_highlight_net_target();
        let response = ui
            .add_enabled(
                hl_target.is_some(),
                egui::Button::new(if hl_count > 0 {
                    format!("Highlight ({hl_count})")
                } else {
                    "Highlight [K]".to_owned()
                }),
            )
            .on_hover_text("Toggle net highlight (propagates across hierarchy) [K]");
        if response.clicked()
            && let Some(net_name) = hl_target
        {
            ui_state.toggle_highlight_net(&net_name);
        }
        layout.register_rect("ribbon.inspect.highlight", response.rect);

        if hl_count > 0 {
            let response = ui
                .small_button("Clear HL")
                .on_hover_text("Clear all highlighted nets [Shift+K]");
            if response.clicked() {
                ui_state.clear_highlighted_nets();
            }
            layout.register_rect("ribbon.inspect.clear_highlight", response.rect);
        }
    }

    let response = tool_button(
        ui,
        icons,
        IconId::Search,
        "Find",
        ui_state.panels.find.open,
        theme,
    )
    .on_hover_text("Find & Replace across sheet or hierarchy [Ctrl/Cmd+F / H]");
    if response.clicked() {
        ui_state.open_find_replace(false);
    }
    layout.register_rect("ribbon.inspect.find", response.rect);

    if ui_state.session.document.as_schematic().is_some() {
        let erc_label = match ui_state.erc_panel.counts() {
            Some((0, 0)) => "ERC (OK)".to_owned(),
            Some((e, w)) => format!("ERC ({e}E/{w}W)"),
            None => "Run ERC".to_owned(),
        };
        let response = ui
            .button(erc_label)
            .on_hover_text("Run Electrical Rule Check (erc.run)");
        if response.clicked() {
            ui_state.run_erc();
        }
        layout.register_rect("ribbon.inspect.erc", response.rect);
    }
    if !path.is_empty() {
        let response = tool_button(ui, icons, IconId::Ascend, "Ascend", false, theme);
        if response.clicked() {
            let _ = ui_state.ascend_hierarchy();
        }
        layout.register_rect("ribbon.inspect.path", response.rect);
    }
}

/// Smallest width of the analysis mode box.
const MODE_WIDTH: f32 = 68.0;

/// Start a new row if a combo box showing `text` would leave the canvas.
///
/// `ComboBox` draws inside its own `ui.horizontal`, so a wrapping row never
/// moves it down by itself.
fn wrap_before_combo(ui: &mut Ui, text: &str, min_width: f32) {
    if !ui.layout().main_wrap() {
        return;
    }
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text_width = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, ui.visuals().text_color())
        .size()
        .x;
    let spacing = ui.spacing();
    let width =
        (text_width + spacing.icon_spacing + spacing.icon_width + spacing.button_padding.x * 2.0)
            .max(min_width);
    // The row may run into the gap kept on each side of the pill.
    if width > ui.available_size_before_wrap().x + SIDE_GAP * 2.0 {
        ui.end_row();
    }
}

fn show_sim_run(bar: &mut Bar<'_>, ui: &mut Ui, icons: bool) {
    let Bar {
        ui_state,
        theme,
        layout,
    } = bar;
    ui_state.sync_sim_drafts_from_session();

    let is_running = matches!(ui_state.sim_ui.status, SimRunStatus::Running { .. });
    if is_running {
        let mut stop = UiButton::new()
            .icon(IconId::Stop)
            .variant(ButtonVariant::Danger)
            .selected(true);
        stop = if icons {
            stop.tooltip("Stop")
        } else {
            stop.label("Stop")
        };
        let response = stop.show(ui, theme);
        if response.clicked() {
            ui_state.cancel_running_sim();
        }
        layout.register_rect("ribbon.sim.stop", response.rect);
    } else {
        let response = run_button(ui, icons, theme);
        if response.clicked() {
            ui_state.trigger_run_sim();
        }
        layout.register_rect("ribbon.sim.run", response.rect);
    }

    let prev_mode = ui_state.sim_ui.mode;
    wrap_before_combo(ui, analysis_mode_label(prev_mode), MODE_WIDTH);
    let mode = egui::ComboBox::from_id_salt("ribbon_sim_mode")
        .width(MODE_WIDTH)
        .selected_text(analysis_mode_label(ui_state.sim_ui.mode))
        .show_ui(ui, |ui| {
            for mode in ALL_ANALYSIS_MODES {
                ui.selectable_value(&mut ui_state.sim_ui.mode, mode, analysis_mode_label(mode));
            }
        });
    if ui_state.sim_ui.mode != prev_mode {
        let _ = ui_state.apply_sim_config_drafts();
    }
    layout.register_rect("ribbon.sim.mode", mode.response.rect);

    let response = tool_button(
        ui,
        icons,
        IconId::Spice,
        "Setup & Log",
        ui_state.panel_open_here(PanelId::SimSetup),
        theme,
    );
    if response.clicked() {
        ui_state.toggle_panel(PanelId::SimSetup);
    }
    layout.register_rect("ribbon.sim.drawer", response.rect);

    let response = tool_button(
        ui,
        icons,
        IconId::Probe,
        "Probe [P]",
        ui_state.active_tool == ActiveTool::Probe,
        theme,
    );
    if response.clicked() {
        ui_state.set_tool(ActiveTool::Probe);
    }
    layout.register_rect("ribbon.tool.probe", response.rect);
}

fn show_sim_waves(bar: &mut Bar<'_>, ui: &mut Ui, icons: bool) {
    let Bar {
        ui_state,
        theme,
        layout,
    } = bar;
    // Probes made while the plot was out of sight.
    let unread = ui_state.waveform_ui.unread_probes;
    let heading = if unread > 0 {
        format!("Waveforms (+{unread}):")
    } else {
        "Waveforms:".to_owned()
    };
    ui.label(RichText::new(heading).color(theme.text_muted));
    let switched = PlacementSwitcher {
        allowed: panel_spec(PanelId::Waveforms).allowed,
        selected: ui_state.waveform_choice(),
        off: true,
        labelled: !icons,
    }
    .show(ui, theme);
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

    let response = ui
        .selectable_label(ui_state.sim_ui.show_op_badges, "OP")
        .on_hover_text("Toggle DC operating-point canvas voltage badges");
    if response.clicked() {
        ui_state.sim_ui.show_op_badges = !ui_state.sim_ui.show_op_badges;
    }
    layout.register_rect("ribbon.sim.op_badges", response.rect);

    let response = tool_button(ui, icons, IconId::Upload, "Import .raw", false, theme);
    if response.clicked() {
        ui_state.request_import_raw();
    }
    layout.register_rect("ribbon.sim.import_raw", response.rect);
}
