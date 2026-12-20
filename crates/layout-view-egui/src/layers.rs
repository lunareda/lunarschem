// SPDX-License-Identifier: GPL-3.0-or-later
//! The layers of a layout, each with its colour and stipple swatch, with search, hide-empty,
//! invert, focus, and single-layer solo controls. Pointing at a layer focuses it for a moment;
//! clicking its swatch keeps the focus.

use std::collections::BTreeMap;

use egui::{RichText, ScrollArea, Sense, TextEdit, Ui, Vec2};
use ferroschem_layout_view::{
    Hierarchy, LayerCount, LayerId, LayerLook, LayerStyle, Layout, StipplePattern, layer_looks,
};

use crate::look::{Fill, LayerPaint, layer_paints};
use crate::stipple::paint_swatch;
use crate::view::LayoutViewState;

/// Filter and display options kept for the layer list panel.
#[derive(Debug, Clone, Default)]
pub struct LayerPanelState {
    pub filter: String,
    pub hide_empty: bool,
}

/// A list of the layers in drawing order, with a box to show or hide each. Returns `true` when
/// visibility changed.
pub fn layer_list(
    ui: &mut Ui,
    layout: &Layout,
    styles: &[LayerStyle],
    state: &mut LayoutViewState,
) -> bool {
    layer_list_inner(ui, layout, None, styles, state)
}

/// Like [`layer_list`], plus per-layer flat shape counts and a "Used" toggle to hide layers that
/// have no shapes in `cell`.
pub fn layer_list_with_counts(
    ui: &mut Ui,
    layout: &Layout,
    hierarchy: &Hierarchy,
    cell: &str,
    styles: &[LayerStyle],
    state: &mut LayoutViewState,
) -> bool {
    let counts = layout
        .cell_position(cell)
        .and_then(|idx| hierarchy.counts(idx));
    layer_list_inner(ui, layout, counts, styles, state)
}

fn layer_list_inner(
    ui: &mut Ui,
    layout: &Layout,
    counts: Option<&BTreeMap<LayerId, LayerCount>>,
    styles: &[LayerStyle],
    state: &mut LayoutViewState,
) -> bool {
    // A host may put the list in a row beside the canvas: lay it out top-down regardless.
    ui.vertical(|ui| layer_list_body(ui, layout, counts, styles, state))
        .inner
}

fn layer_list_body(
    ui: &mut Ui,
    layout: &Layout,
    counts: Option<&BTreeMap<LayerId, LayerCount>>,
    styles: &[LayerStyle],
    state: &mut LayoutViewState,
) -> bool {
    let looks = layer_looks(layout, styles);
    let paints: Vec<LayerPaint> = state.tech.as_ref().map_or_else(Vec::new, |tech| {
        layer_paints(layout, styles, tech, state.mode)
    });
    // Top of the stack first, as the layers lie over each other.
    let mut order: Vec<usize> = (0..layout.layers.len()).collect();
    order.sort_by_key(|&i| paints.get(i).map_or(i64::MIN, |p| p.order.saturating_neg()));

    let mut changed = false;

    // Filter box
    ui.horizontal(|ui| {
        let clear_w = if state.layer_panel.filter.is_empty() {
            0.0
        } else {
            24.0
        };
        let width = (ui.available_width() - clear_w).max(60.0);
        ui.add(
            TextEdit::singleline(&mut state.layer_panel.filter)
                .hint_text("Filter layers...")
                .desired_width(width),
        );
        if !state.layer_panel.filter.is_empty() && ui.small_button("x").clicked() {
            state.layer_panel.filter.clear();
        }
    });

    // Quick visibility actions
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("All").clicked() {
            state.hidden.clear();
            changed = true;
        }
        if ui.small_button("None").clicked() {
            state.hidden = all_layer_ids(layout).collect();
            changed = true;
        }
        if ui
            .small_button("Inv")
            .on_hover_text("Invert layer visibility")
            .clicked()
        {
            for id in all_layer_ids(layout) {
                if !state.hidden.remove(&id) {
                    state.hidden.insert(id);
                }
            }
            changed = true;
        }
        if counts.is_some() {
            ui.toggle_value(&mut state.layer_panel.hide_empty, "Used")
                .on_hover_text("Show only layers with shapes in this cell");
        }
    });

    let needle = state.layer_panel.filter.trim().to_ascii_lowercase();
    let mut solo_target: Option<LayerId> = None;
    let mut show_all = false;
    let mut hide_all = false;

    ScrollArea::vertical()
        .id_salt("layout_view_layers")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for i in order {
                let (Some(layer), Ok(raw)) = (layout.layers.get(i), u32::try_from(i)) else {
                    continue;
                };
                let id = LayerId(raw);
                let flat_count = counts.and_then(|c| c.get(&id)).map_or(0, |n| n.flat);
                if state.layer_panel.hide_empty && counts.is_some() && flat_count == 0 {
                    continue;
                }
                let pdk_name = state
                    .tech
                    .as_ref()
                    .and_then(|t| Some((t.profile?, t.pdk_name(id)?)))
                    .filter(|_| !has_own_name(layer));
                let label = match pdk_name {
                    Some((_, name)) => format_layer_label(&ferroschem_layout_view::Layer {
                        gds: layer.gds,
                        name: name.to_owned(),
                    }),
                    None => format_layer_label(layer),
                };
                if !needle.is_empty() && !label.to_ascii_lowercase().contains(&needle) {
                    continue;
                }
                let fallback = looks.get(i).copied().unwrap_or(LayerLook {
                    order: usize::MAX,
                    color: [160, 160, 160],
                    frame_color: [160, 160, 160],
                    stipple: StipplePattern::Solid,
                    visible: true,
                });
                let look = paints.get(i).map_or(fallback, |p| swatch_look(p, fallback));
                let focused = state.focus == Some(id);

                let row = ui.horizontal(|ui| {
                    let (swatch, swatch_resp) =
                        ui.allocate_exact_size(Vec2::splat(12.0), Sense::click());
                    paint_swatch(
                        ui.painter(),
                        ui.ctx(),
                        &mut state.stipples,
                        swatch,
                        look,
                        180,
                    );
                    if swatch_resp.double_clicked() {
                        solo_target = Some(id);
                    } else if swatch_resp.clicked() {
                        state.focus = if focused { None } else { Some(id) };
                    }
                    swatch_resp.on_hover_text(
                        "Click: focus this layer and its vias \u{b7} Double-click: show it alone",
                    );

                    let mut shown = !state.hidden.contains(&id);
                    let text = if counts.is_some() && flat_count > 0 {
                        format!("{label}  ({flat_count})")
                    } else {
                        label
                    };
                    let text = RichText::new(text).small();
                    let text = if focused { text.strong() } else { text };
                    let cb = ui.checkbox(&mut shown, text);
                    let cb = match pdk_name {
                        Some((profile, _)) => cb.on_hover_text(format!(
                            "Name from the built-in {profile} profile; the file has none"
                        )),
                        None => cb,
                    };
                    if cb.changed() {
                        if shown {
                            state.hidden.remove(&id);
                        } else {
                            state.hidden.insert(id);
                        }
                        changed = true;
                    }
                    cb.context_menu(|ui| {
                        if ui.button("Solo this layer").clicked() {
                            solo_target = Some(id);
                            ui.close_menu();
                        }
                        if ui.button("Show all layers").clicked() {
                            show_all = true;
                            ui.close_menu();
                        }
                        if ui.button("Hide all layers").clicked() {
                            hide_all = true;
                            ui.close_menu();
                        }
                    });
                });
                if row.response.contains_pointer() && !state.hidden.contains(&id) {
                    state.hover_focus = Some(id);
                }
            }
        });

    if let Some(target) = solo_target {
        state.hidden = all_layer_ids(layout).filter(|&id| id != target).collect();
        changed = true;
    } else if show_all {
        state.hidden.clear();
        changed = true;
    } else if hide_all {
        state.hidden = all_layer_ids(layout).collect();
        changed = true;
    }

    changed
}

fn all_layer_ids(layout: &Layout) -> impl Iterator<Item = LayerId> {
    (0..layout.layers.len()).filter_map(|i| u32::try_from(i).ok().map(LayerId))
}

/// Whether the file or its layer properties named `layer`, beyond its GDS numbers.
fn has_own_name(layer: &ferroschem_layout_view::Layer) -> bool {
    match layer.gds {
        Some((n, d)) => !layer.name.is_empty() && layer.name != format!("{n}/{d}"),
        None => true,
    }
}

fn format_layer_label(layer: &ferroschem_layout_view::Layer) -> String {
    match (&layer.gds, layer.name.is_empty()) {
        (Some((n, d)), false) if !layer.name.contains(&format!("{n}/{d}")) => {
            format!("{}  {n}/{d}", layer.name)
        }
        (Some((n, d)), true) => format!("{n}/{d}"),
        _ => layer.name.clone(),
    }
}

/// The swatch of a layer as the current mode paints it.
fn swatch_look(paint: &LayerPaint, fallback: LayerLook) -> LayerLook {
    LayerLook {
        color: paint.color,
        frame_color: paint.frame,
        stipple: match paint.fill {
            Fill::None => StipplePattern::Hollow,
            Fill::Solid(_) => StipplePattern::Solid,
            Fill::Stipple(p, _) => p,
        },
        ..fallback
    }
}
