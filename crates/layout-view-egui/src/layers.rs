// SPDX-License-Identifier: GPL-3.0-or-later
//! The layers of a layout, each with its colour, to show or hide.

use egui::{Color32, RichText, ScrollArea, Sense, Ui, Vec2};
use ferroschem_layout_view::{LayerId, LayerStyle, Layout, layer_looks};

use crate::view::LayoutViewState;

/// A list of the layers in drawing order, with a box to show or hide each. Returns `true` when
/// one changed.
pub fn layer_list(
    ui: &mut Ui,
    layout: &Layout,
    styles: &[LayerStyle],
    state: &mut LayoutViewState,
) -> bool {
    let looks = layer_looks(layout, styles);
    let mut order: Vec<usize> = (0..layout.layers.len()).collect();
    order.sort_by_key(|&i| looks.get(i).map_or(usize::MAX, |l| l.order));
    let mut changed = false;
    ui.horizontal(|ui| {
        if ui.small_button("All").clicked() {
            state.hidden.clear();
            changed = true;
        }
        if ui.small_button("None").clicked() {
            state.hidden = (0..layout.layers.len())
                .filter_map(|i| u32::try_from(i).ok().map(LayerId))
                .collect();
            changed = true;
        }
    });
    ScrollArea::vertical()
        .id_salt("layout_view_layers")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for i in order {
                let (Some(layer), Ok(raw)) = (layout.layers.get(i), u32::try_from(i)) else {
                    continue;
                };
                let id = LayerId(raw);
                let [r, g, b] = looks.get(i).map_or([160, 160, 160], |l| l.color);
                ui.horizontal(|ui| {
                    let (swatch, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter()
                        .rect_filled(swatch, 2.0, Color32::from_rgb(r, g, b));
                    let mut shown = !state.hidden.contains(&id);
                    let name = match (&layer.gds, layer.name.is_empty()) {
                        (Some((n, d)), false) if layer.name != format!("{n}/{d}") => {
                            format!("{}  {n}/{d}", layer.name)
                        }
                        _ => layer.name.clone(),
                    };
                    if ui
                        .checkbox(&mut shown, RichText::new(name).small())
                        .changed()
                    {
                        if shown {
                            state.hidden.remove(&id);
                        } else {
                            state.hidden.insert(id);
                        }
                        changed = true;
                    }
                });
            }
        });
    changed
}
