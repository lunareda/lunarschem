// SPDX-License-Identifier: GPL-3.0-or-later
//! Collapsible cell hierarchy browser with search, instance counts, and depth-capped recursion.

use egui::{CollapsingHeader, RichText, ScrollArea, TextEdit, Ui};
use ferroschem_layout_view::{Hierarchy, Layout};

/// Maximum tree depth rendered in the UI; protects against pathological hierarchies.
const MAX_TREE_DEPTH: usize = 32;
/// Maximum cells listed in flat search mode, and children listed under one cell.
const MAX_SEARCH_RESULTS: usize = 200;

/// Filter state kept for the cell hierarchy browser.
#[derive(Debug, Clone, Default)]
pub struct HierarchyPanelState {
    pub filter: String,
}

/// Show a searchable cell hierarchy tree. Returns `Some(cell_name)` when the user clicks a cell
/// to view it.
pub fn cell_tree(
    ui: &mut Ui,
    layout: &Layout,
    hierarchy: &Hierarchy,
    active_cell: &str,
    state: &mut HierarchyPanelState,
) -> Option<String> {
    // A host may put the tree in a row beside the canvas: lay it out top-down regardless.
    ui.vertical(|ui| cell_tree_body(ui, layout, hierarchy, active_cell, state))
        .inner
}

fn cell_tree_body(
    ui: &mut Ui,
    layout: &Layout,
    hierarchy: &Hierarchy,
    active_cell: &str,
    state: &mut HierarchyPanelState,
) -> Option<String> {
    let mut picked: Option<String> = None;

    ui.horizontal(|ui| {
        let clear_w = if state.filter.is_empty() { 0.0 } else { 24.0 };
        let width = (ui.available_width() - clear_w).max(60.0);
        ui.add(
            TextEdit::singleline(&mut state.filter)
                .hint_text("Filter cells...")
                .desired_width(width),
        );
        if !state.filter.is_empty() && ui.small_button("x").clicked() {
            state.filter.clear();
        }
    });

    let needle = state.filter.trim().to_ascii_lowercase();

    ScrollArea::vertical()
        .id_salt("layout_view_hierarchy")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if !needle.is_empty() {
                let mut shown = 0usize;
                for (idx, cell) in layout.cells.iter().enumerate() {
                    if !cell.name.to_ascii_lowercase().contains(&needle) {
                        continue;
                    }
                    if shown >= MAX_SEARCH_RESULTS {
                        ui.label(
                            RichText::new("Refine filter to see more cells...")
                                .small()
                                .weak(),
                        );
                        break;
                    }
                    shown += 1;
                    let flat = hierarchy.total_flat_shapes(idx);
                    let selected = cell.name == active_cell;
                    let label = format!("{}  ({flat})", cell.name);
                    if ui
                        .selectable_label(selected, RichText::new(label).small())
                        .clicked()
                    {
                        picked = Some(cell.name.clone());
                    }
                }
                if shown == 0 {
                    ui.label(RichText::new("No matching cells").small().weak());
                }
                return;
            }

            let tops = layout.top_cells();
            if tops.is_empty() {
                ui.label(RichText::new("No cells").small().weak());
                return;
            }
            for (slot, name) in tops.into_iter().take(MAX_SEARCH_RESULTS).enumerate() {
                if let Some(cell_idx) = layout.cell_position(name) {
                    show_node(
                        ui,
                        layout,
                        hierarchy,
                        cell_idx,
                        1,
                        active_cell,
                        0,
                        slot,
                        &mut picked,
                    );
                }
            }
        });

    picked
}

#[allow(clippy::too_many_arguments)]
fn show_node(
    ui: &mut Ui,
    layout: &Layout,
    hierarchy: &Hierarchy,
    cell_idx: usize,
    instances: u64,
    active_cell: &str,
    depth: usize,
    salt: usize,
    picked: &mut Option<String>,
) {
    let Some(cell) = layout.cells.get(cell_idx) else {
        return;
    };
    let children = if depth < MAX_TREE_DEPTH {
        hierarchy.children(cell_idx)
    } else {
        &[]
    };
    let selected = cell.name == active_cell;
    let label = if instances > 1 {
        format!("{}  x{instances}", cell.name)
    } else {
        cell.name.clone()
    };

    if children.is_empty() {
        if ui
            .selectable_label(selected, RichText::new(label).small())
            .clicked()
        {
            *picked = Some(cell.name.clone());
        }
        return;
    }

    let id = ui.make_persistent_id(("layout_hier_node", depth, salt, cell_idx));
    CollapsingHeader::new(RichText::new(label).small().strong())
        .id_salt(id)
        .default_open(depth == 0)
        .show(ui, |ui| {
            if ui
                .selectable_label(selected, RichText::new("View this cell").small())
                .clicked()
            {
                *picked = Some(cell.name.clone());
            }
            for (child_slot, child) in children.iter().enumerate().take(MAX_SEARCH_RESULTS) {
                show_node(
                    ui,
                    layout,
                    hierarchy,
                    child.cell,
                    child.instances,
                    active_cell,
                    depth + 1,
                    child_slot,
                    picked,
                );
            }
            if children.len() > MAX_SEARCH_RESULTS {
                let more = children.len() - MAX_SEARCH_RESULTS;
                ui.label(
                    RichText::new(format!("{more} more: use the filter"))
                        .small()
                        .weak(),
                );
            }
        });
}
