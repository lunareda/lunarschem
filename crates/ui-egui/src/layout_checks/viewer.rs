// SPDX-License-Identifier: GPL-3.0-or-later
//! Content of the Layout panel: the layout last opened or checked, read-only, with the markers of
//! the last DRC over it. The drawing itself is the standalone layout viewer widget.

use egui::{RichText, Ui};
use ferroschem_layout_view_egui::{LayoutView, LayoutViewStyle, layer_list};

use crate::app::FerroSchemUi;
use crate::components::button::UiButton;
use crate::components::panel::{PanelFrame, PanelId, PanelView};
use crate::components::select::Select;
use crate::style::icons::IconId;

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
        .map_or_else(|| "No layout".to_owned(), |l| l.layout.name.clone())
}

/// Most cells offered in the cell list; a library can hold thousands.
const MAX_CELLS_LISTED: usize = 200;

fn body(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    let mut open = false;
    let mut checks = false;
    let Some(loaded) = ui_state.session.loaded_layout() else {
        ui.add_space(8.0);
        let hint = ui.add(
            egui::Label::new(
                RichText::new(
                    "Open a .gds or .mag layout, or run a check, to see the layout here.",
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
        return;
    };
    let state = &mut ui_state.layout_checks;
    if let Some(place) = state.focus_um.take() {
        state.view.zoom_to_um(place);
    }
    let top = loaded.top.clone();
    let cell = if state.view_cell.is_empty() || loaded.layout.cell(&state.view_cell).is_none() {
        top.clone()
    } else {
        state.view_cell.clone()
    };
    let mut fit = false;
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
        let mut cells: Vec<String> = loaded
            .layout
            .top_cells()
            .iter()
            .map(|c| (*c).to_owned())
            .collect();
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
                state.view_cell = if picked == top { String::new() } else { picked };
            }
        } else {
            ui.label(RichText::new(&cell).strong());
        }
        let markers = loaded.markers.len();
        if markers > 0 {
            let t = ui.checkbox(
                &mut state.view.show_markers,
                format!("DRC markers ({markers})"),
            );
            frame.layout.register_rect("layout.markers", t.rect);
        }
        let t = ui.checkbox(&mut state.show_layers, "Layers");
        frame.layout.register_rect("layout.layers", t.rect);
        let b = UiButton::new()
            .icon(IconId::Ruler)
            .label("Checks")
            .tooltip("Run DRC, LVS or extraction on this layout")
            .show(ui, theme);
        checks = b.clicked();
        frame.layout.register_rect("layout.checks", b.rect);
    });
    if fit {
        state.view.fit();
    }
    for warning in loaded.layout.warnings.iter().take(3) {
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
        fill_alpha: 110,
    };
    let status_h = ui.text_style_height(&egui::TextStyle::Small) + 6.0;
    let mut shown = None;
    ui.horizontal_top(|ui| {
        if state.show_layers {
            let width = 180.0_f32.min(ui.available_width() / 3.0);
            ui.allocate_ui(egui::vec2(width, ui.available_height() - status_h), |ui| {
                ui.set_width(width);
                layer_list(ui, &loaded.layout, &loaded.styles, &mut state.view);
            });
        }
        let size = egui::vec2(
            ui.available_width(),
            (ui.available_height() - status_h).max(80.0),
        );
        ui.allocate_ui(size, |ui| {
            let view = LayoutView::new(&loaded.layout, &loaded.hierarchy, &cell)
                .styles(&loaded.styles)
                .markers(markers)
                .style(style)
                .show(ui, &mut state.view);
            frame
                .layout
                .register_rect("layout.view", view.response.rect);
            shown = Some(view);
        });
    });
    if let Some(view) = shown {
        let mut parts = Vec::new();
        if let Some((x, y)) = view.hover_um {
            parts.push(format!("{x:.3}, {y:.3} um"));
        }
        if view.truncated {
            parts.push("Zoom in to see every shape".to_owned());
        }
        if let Some(e) = view.error {
            parts.push(e);
        }
        ui.label(
            RichText::new(parts.join("   "))
                .small()
                .color(theme.text_muted),
        );
    }
    if open {
        ui_state.request_open_layout();
    }
    if checks {
        ui_state.open_panel(PanelId::LayoutChecks);
    }
}
