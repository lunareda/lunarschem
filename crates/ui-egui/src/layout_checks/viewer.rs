// SPDX-License-Identifier: GPL-3.0-or-later
//! Content of a layout tab, and of the Layout panel beside the schematic: the current layout,
//! with the markers of the last DRC over it, and the tools to change it when Edit is on. The
//! drawing itself and its tools are FerroLayout's widget.

use egui::{RichText, Ui};
use ferrolayout_egui::overlay::format_um;
use ferrolayout_egui::{
    ControlSink, LayoutCommand, LayoutDragAction, LayoutNavigation, LayoutView, LayoutViewStyle,
    cell_tools, cell_tree, edit_tools, item_panel, layer_list_with_counts, view_tools,
};
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::app::types::{DragAction, NavigationConfig, ShellLayoutSnapshot};
use crate::components::button::UiButton;
use crate::components::panel::{PanelFrame, PanelId, PanelView};
use crate::components::select::Select;
use crate::layout_checks::cross_probe::schematic_drawer;
use crate::layout_checks::editing::SaveTo;
use crate::layout_checks::open_layouts::LayoutOwner;
use crate::style::icons::IconId;

impl ControlSink for ShellLayoutSnapshot {
    fn register_rect(&mut self, id: &str, rect: egui::Rect) {
        ShellLayoutSnapshot::register_rect(self, id, rect);
    }
}

/// Why Edit is greyed out.
const NO_MAGIC_EDITS: &str = "Magic layouts can be viewed and checked here, not changed: their \
                              layers have no GDSII numbers. Export the layout as GDSII to edit it";

pub(crate) const VIEW: PanelView<FerroSchemUi> = PanelView {
    document: |_| String::new(),
    caption,
    header_lead: |_, _, _| {},
    header_actions: |_, _, _| {},
    body,
};

fn caption(ui_state: &FerroSchemUi) -> String {
    ui_state
        .session
        .loaded_layout()
        .map_or_else(|| "No layout".to_owned(), |l| l.layout().name.clone())
}

/// Most cells offered in the cell list; a library can hold thousands.
const MAX_CELLS_LISTED: usize = 200;
/// Panel width below which the Cells and Layers drawers are never open together.
const NARROW_DRAWERS_PX: f32 = 560.0;

fn layout_drag_action(action: DragAction) -> LayoutDragAction {
    match action {
        DragAction::Pan => LayoutDragAction::Pan,
        DragAction::MarqueeSelect => LayoutDragAction::Box,
    }
}

fn layout_navigation(nav: &NavigationConfig) -> LayoutNavigation {
    LayoutNavigation {
        primary_empty_drag: layout_drag_action(nav.primary_empty_drag),
        middle_drag: layout_drag_action(nav.middle_drag),
        secondary_drag: layout_drag_action(nav.secondary_drag),
        scroll_zooms: nav.scroll_zooms,
    }
}

fn body(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    let mut open = false;
    let mut checks = false;
    let in_tab = ui_state
        .active_file_tab()
        .is_some_and(|tab| tab.layout().is_some());
    if in_tab && ui.ctx().viewport_id() != egui::ViewportId::ROOT {
        // One view, so it is drawn in one place at a time.
        ui.label(RichText::new("Shown in its tab in the main window.").color(theme.text_muted));
        return;
    }
    if ui_state.session.loaded_layout().is_none() {
        ui.add_space(8.0);
        let hint = ui.add(
            egui::Label::new(
                RichText::new(
                    "Open a .gds, .mag, .def or .lef layout, or run a check, to see the layout here. Or draw a new one.",
                )
                .color(theme.text_muted),
            )
            .wrap(),
        );
        frame.layout.register_rect("layout.empty", hint.rect);
        let button = UiButton::new()
            .icon(IconId::Upload)
            .label("Open Layout...")
            .show(ui, theme);
        frame.layout.register_rect("layout.open", button.rect);
        if button.clicked() {
            ui_state.request_open_layout();
        }
        let button = UiButton::new()
            .icon(IconId::Plus)
            .label("New Layout")
            .show(ui, theme);
        frame.layout.register_rect("layout.new", button.rect);
        if button.clicked() {
            ui_state.new_layout();
        }
        return;
    }
    ui_state.follow_schematic_in_layout();
    let behind = ui_state.schematic_behind_has_selection();
    let has_schematic = ui_state.schematic_is_beside();
    let mut show_picked = false;
    let mut listed = None;
    let mut click = None;
    let navigation = layout_navigation(&ui_state.navigation);
    let Some(loaded) = ui_state.session.loaded_layout() else {
        return;
    };
    let state = &mut ui_state.layout_checks;
    let focus = state.focus.take();
    if let Some((place, _)) = focus {
        state.view.zoom_to_um(place);
    }
    let top = loaded.top.clone();
    let editor = &loaded.editor;
    let (chip, hierarchy) = (loaded.layout(), loaded.hierarchy());
    let cell = editor.cell().to_owned();
    let mut commands = Vec::new();
    let mut asks = Vec::new();
    let mut save = false;
    let mut picked_cell: Option<String> = None;
    let mut fit = false;
    // Below this width the Cells and Layers drawers take turns. Measured once, before the toolbar
    // fills the row, so both places agree.
    let narrow = ui.available_width() < NARROW_DRAWERS_PX;
    ui.horizontal_wrapped(|ui| {
        let b = UiButton::new()
            .icon(IconId::Upload)
            .tooltip("Open another layout")
            .show(ui, theme);
        open = b.clicked();
        frame.layout.register_rect("layout.open", b.rect);
        let b = UiButton::new()
            .icon(IconId::Maximize)
            .label("Fit")
            .tooltip("Show the whole cell (or double-click the layout)")
            .show(ui, theme);
        fit = b.clicked();
        frame.layout.register_rect("layout.fit", b.rect);
        let can_edit = editor.has_gds_layers();
        state.editing &= can_edit;
        let e = ui
            .add_enabled_ui(can_edit, |ui| ui.toggle_value(&mut state.editing, "Edit"))
            .inner
            .on_hover_text(
                "Draw and change the layout. Off, nothing in it can be moved by accident",
            )
            .on_disabled_hover_text(NO_MAGIC_EDITS);
        if e.changed() {
            state.view.cancel_interaction();
        }
        frame.layout.register_rect("layout.edit", e.rect);
        if state.editing || loaded.is_modified() {
            let b = UiButton::new()
                .icon(IconId::Save)
                .label("Save")
                .tooltip("Save the layout to its file")
                .enabled(loaded.is_modified())
                .show(ui, theme);
            save = b.clicked();
            frame.layout.register_rect("layout.save", b.rect);
        }
        let mut cells: Vec<String> = chip.top_cells().iter().map(|c| (*c).to_owned()).collect();
        if !cells.contains(&cell) {
            cells.insert(0, cell.clone());
        }
        cells.truncate(MAX_CELLS_LISTED);
        if cells.len() > 1 {
            let mut picked = cell.clone();
            let select = Select::new("layout.cell", &mut picked)
                .options(cells.iter().map(|c| (c.clone(), c.clone())))
                .show(ui);
            frame
                .layout
                .register_rect("layout.cell", select.response.rect);
            if select.changed {
                picked_cell = Some(picked);
            }
        } else {
            ui.label(RichText::new(&cell).strong());
        }
        let marker_count = loaded.markers.len();
        let mut step_delta: isize = 0;
        if marker_count > 0 {
            let t = ui.checkbox(
                &mut state.view.show_markers,
                format!("DRC ({marker_count})"),
            );
            frame.layout.register_rect("layout.markers", t.rect);
            let prev = ui.small_button("<").on_hover_text("Previous DRC marker");
            if prev.clicked() {
                step_delta = -1;
            }
            frame.layout.register_rect("layout.marker_prev", prev.rect);
            if let Some(active) = state.view.active_marker {
                ui.label(
                    RichText::new(format!("{}/{marker_count}", active + 1))
                        .small()
                        .color(theme.text_muted),
                );
            }
            let next = ui.small_button(">").on_hover_text("Next DRC marker");
            if next.clicked() {
                step_delta = 1;
            }
            frame.layout.register_rect("layout.marker_next", next.rect);
        }
        if step_delta != 0 {
            state
                .view
                .step_marker(&loaded.markers, step_delta, chip.dbu_um);
        }
        if let Some(name) = state.view.difference_tools(ui, frame.layout) {
            picked_cell = Some(name);
        }
        let g = ui.checkbox(&mut state.view.show_grid, "Grid");
        frame.layout.register_rect("layout.grid", g.rect);
        view_tools(ui, &mut state.view, frame.layout);
        ui.label(RichText::new("Depth").small().color(theme.text_muted));
        for (label, depth) in [
            ("0", Some(0)),
            ("1", Some(1)),
            ("2", Some(2)),
            ("All", None),
        ] {
            let r =
                ui.selectable_label(state.view.max_depth == depth, RichText::new(label).small());
            if r.clicked() {
                state.view.max_depth = depth;
            }
            frame
                .layout
                .register_rect(format!("layout.depth.{label}"), r.rect);
        }
        let t = ui.checkbox(&mut state.show_layers, "Layers");
        if t.changed() && state.show_layers && narrow {
            state.view.show_hierarchy = false;
            state.schematic.open = false;
        }
        frame.layout.register_rect("layout.layers", t.rect);
        let c = ui.checkbox(&mut state.view.show_hierarchy, "Cells");
        if c.changed() && state.view.show_hierarchy && narrow {
            state.show_layers = false;
            state.schematic.open = false;
        }
        frame.layout.register_rect("layout.cells", c.rect);
        let s = ui
            .checkbox(&mut state.schematic.open, "Schematic")
            .on_hover_text("Find the nets and devices of the schematic, and place its devices");
        if s.changed() && state.schematic.open && narrow {
            state.show_layers = false;
            state.view.show_hierarchy = false;
        }
        frame.layout.register_rect("layout.schematic", s.rect);
        let b = UiButton::new()
            .icon(IconId::Ruler)
            .label("Checks")
            .tooltip("Run DRC, LVS or extraction on this layout")
            .show(ui, theme);
        checks = b.clicked();
        frame.layout.register_rect("layout.checks", b.rect);
    });
    if state.editing {
        ui.horizontal_wrapped(|ui| {
            edit_tools(ui, editor, &loaded.styles, &mut state.view, frame.layout);
        });
    }
    if fit {
        state.view.fit();
    }
    for warning in chip.warnings.iter().take(3) {
        ui.label(RichText::new(warning).small().color(theme.warning));
    }
    // Markers are placed in the top cell.
    let markers = if cell == top {
        &loaded.markers[..]
    } else {
        &[]
    };
    let style = LayoutViewStyle {
        background: theme.surface_base,
        marker: theme.danger,
        cell_box: theme.text_muted,
        grid: theme.text_muted.gamma_multiply(0.18),
        axis: theme.text_muted.gamma_multiply(0.42),
        accent: theme.accent,
        text_muted: theme.text_muted,
        unconnected: theme.text_primary,
        fill_alpha: 110,
    };
    let status_h = ui.text_style_height(&egui::TextStyle::Small) + 6.0;
    let mut shown = None;
    let show_hier = state.view.show_hierarchy;
    let show_schematic = state.schematic.open && !(narrow && show_hier);
    let show_layers = state.show_layers && !(narrow && (show_hier || show_schematic));
    let drawers = [show_hier, show_schematic, show_layers];
    let drawers = drawers.into_iter().filter(|open| *open).count();
    ui.horizontal_top(|ui| {
        let avail_w = ui.available_width();
        let drawer_cap = if narrow {
            avail_w * 0.45
        } else {
            // The drawing keeps two fifths, whatever is open.
            #[allow(clippy::cast_precision_loss)] // at most three
            let shared = avail_w * 0.6 / drawers.max(1) as f32;
            shared.min(avail_w / 3.0)
        };
        if show_schematic {
            let width = 210.0_f32.min(drawer_cap);
            ui.allocate_ui(egui::vec2(width, ui.available_height() - status_h), |ui| {
                ui.set_width(width);
                ui.vertical(|ui| {
                    listed = schematic_drawer(ui, editor, state, has_schematic, frame);
                });
            });
        }
        if show_hier {
            let width = 200.0_f32.min(drawer_cap);
            ui.allocate_ui(egui::vec2(width, ui.available_height() - status_h), |ui| {
                ui.set_width(width);
                ui.vertical(|ui| {
                    if state.editing {
                        cell_tools(ui, editor, &mut state.view, frame.layout);
                    }
                    let tree = &mut state.view.hierarchy_panel;
                    let picked = cell_tree(ui, chip, hierarchy, &cell, tree);
                    picked_cell = picked.or(picked_cell.take());
                });
            });
        }
        if show_layers {
            let width = 210.0_f32.min(drawer_cap);
            ui.allocate_ui(egui::vec2(width, ui.available_height() - status_h), |ui| {
                ui.set_width(width);
                ui.vertical(|ui| {
                    if state.editing {
                        item_panel(ui, editor, &loaded.styles, &mut state.view, frame.layout);
                        ui.separator();
                    }
                    layer_list_with_counts(
                        ui,
                        chip,
                        hierarchy,
                        &cell,
                        &loaded.styles,
                        &mut state.view,
                    );
                });
            });
        }
        let size = egui::vec2(
            ui.available_width(),
            (ui.available_height() - status_h).max(80.0),
        );
        ui.allocate_ui(size, |ui| {
            let view = if state.editing {
                LayoutView::editing(editor)
            } else {
                LayoutView::viewing(editor)
            };
            let view = view
                .styles(&loaded.styles)
                .markers(markers)
                .style(style)
                .navigation(navigation)
                .show_with_sink(ui, &mut state.view, frame.layout);
            shown = Some(view);
        });
    });
    // Set after drawing: a layout drawn for the first time starts its view over.
    if let Some((_, marker)) = focus {
        state.view.active_marker = marker;
    }
    let file = loaded.path.clone();
    let mut asked = None;
    let mut to_source = None;
    if let Some(view) = shown {
        // The names are those of the top cell.
        if view.response.clicked() && cell == top {
            asked = view.hover_um;
        }
        commands = view.commands;
        asks = view.asks;
        click = view.click;
        let mut parts = Vec::new();
        if let Some((x, y)) = view.hover_um {
            parts.push(format!("{x:.3}, {y:.3} um"));
        }
        if let Some(sel) = &state.view.selected {
            let w_um = sel.bbox.width() * chip.dbu_um;
            let h_um = sel.bbox.height() * chip.dbu_um;
            let gds = sel
                .gds
                .map_or_else(String::new, |(l, d)| format!(" ({l}/{d})"));
            parts.push(format!(
                "Selected: {}{gds}  {} x {}  {:.3} um^2",
                sel.layer_name,
                format_um(w_um),
                format_um(h_um),
                sel.area_um2
            ));
        }
        if let Some(info) = view.info {
            parts.push(info);
        }
        if view.truncated {
            parts.push("Zoom in to see every shape".to_owned());
        }
        if let Some(e) = view.error {
            parts.push(e);
        }
        ui.horizontal(|ui| {
            if behind {
                let b = ui
                    .small_button("Show in Schematic")
                    .on_hover_text("Go to the schematic, where this is selected");
                frame
                    .layout
                    .register_rect("layout.show_in_schematic", b.rect);
                show_picked = b.clicked();
            }
            if let Some(named) = ui_state.named_in_layout(file.as_deref()) {
                if let Some(source) = &named.source {
                    let b = ui
                        .small_button("Show in Source")
                        .on_hover_text("Go to the declaration of this net");
                    frame.layout.register_rect("layout.show_in_source", b.rect);
                    to_source = b.clicked().then(|| source.clone());
                }
                parts.insert(0, named.text.clone());
            }
            let text = RichText::new(parts.join("   ")).small();
            ui.add(egui::Label::new(text.color(theme.text_muted)).truncate());
        });
    }
    let layer = ui_state.layout_checks.view.selected.as_ref();
    let layer = layer.and_then(|shape| shape.gds);
    if let (Some(at), Some(file)) = (asked, &file) {
        ui_state.name_in_layout(file, at, layer);
    }
    if let Some((path, line)) = to_source {
        ui_state.show_source_line(&path, line);
    }
    if let Some(name) = picked_cell.filter(|name| *name != cell) {
        commands.push(LayoutCommand {
            id: "layout.cell.open",
            params: json!({ "name": name }),
        });
    }
    if commands.iter().any(|c| c.id.starts_with("layout.devices.")) {
        // What was placed is there to be moved and wired.
        ui_state.layout_checks.editing = true;
    }
    ui_state.run_layout_commands(commands);
    ui_state.ask_for_cells(asks);
    if let Some(click) = click {
        ui_state.clicked_in_layout(click);
    }
    if listed.is_some() {
        ui_state.select_from_layout(listed.as_ref());
    }
    if show_picked {
        ui_state.show_picked_in_schematic();
    }
    if save && let LayoutOwner::File(id) = ui_state.open_layouts.owner {
        ui_state.save_layout(id, false, SaveTo::Its);
    }
    if open {
        ui_state.request_open_layout();
    }
    if checks {
        ui_state.open_panel(PanelId::LayoutChecks);
    }
}
