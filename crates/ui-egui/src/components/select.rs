// SPDX-License-Identifier: GPL-3.0-or-later
//! [`Select`]: one value out of many in a dropdown, and [`layer_picker`],
//! the one list of drawing layers.
//!
//! Dropdowns used to be written out each time with `ComboBox` and a loop of
//! `selectable_label`. Three places kept their own list of layers, with three
//! sets of names for the same layer.

use egui::{ComboBox, CursorIcon, Id, Response, Ui, WidgetText};
use ferroschem_core::LayerRole;

/// A dropdown bound to `value`.
#[must_use]
pub struct Select<'a, T> {
    id: Id,
    value: &'a mut T,
    options: Vec<(T, String, Option<String>)>,
    width: Option<f32>,
    selected_text: Option<String>,
}

/// What a [`Select`] reports after drawing.
#[derive(Debug)]
pub struct SelectResponse {
    /// The closed dropdown button.
    pub response: Response,
    /// The value was changed from the list this frame.
    pub changed: bool,
}

impl<'a, T: Clone + PartialEq> Select<'a, T> {
    pub fn new(id_salt: impl std::hash::Hash, value: &'a mut T) -> Self {
        Self {
            id: Id::new(id_salt),
            value,
            options: Vec::new(),
            width: None,
            selected_text: None,
        }
    }

    pub fn option(mut self, value: T, label: impl Into<String>) -> Self {
        self.options.push((value, label.into(), None));
        self
    }

    /// An option with a hover text that explains it.
    pub fn option_with_tooltip(
        mut self,
        value: T,
        label: impl Into<String>,
        tooltip: impl Into<String>,
    ) -> Self {
        self.options
            .push((value, label.into(), Some(tooltip.into())));
        self
    }

    pub fn options<L: Into<String>>(mut self, options: impl IntoIterator<Item = (T, L)>) -> Self {
        self.options
            .extend(options.into_iter().map(|(v, l)| (v, l.into(), None)));
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Text on the closed button when the value matches no option.
    pub fn fallback_text(mut self, text: impl Into<String>) -> Self {
        self.selected_text = Some(text.into());
        self
    }

    pub fn show(self, ui: &mut Ui) -> SelectResponse {
        let Self {
            id,
            value,
            options,
            width,
            selected_text,
        } = self;
        let current = options
            .iter()
            .find(|(v, _, _)| v == value)
            .map(|(_, label, _)| label.clone())
            .or(selected_text)
            .unwrap_or_default();
        let mut combo = ComboBox::from_id_salt(id).selected_text(WidgetText::from(current));
        if let Some(width) = width {
            combo = combo.width(width);
        }
        let mut changed = false;
        let inner = combo.show_ui(ui, |ui| {
            crate::components::menu::mark_menu_open(ui.ctx());
            for (option, label, tooltip) in &options {
                let mut picked = ui
                    .selectable_label(option == value, label.as_str())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if let Some(tooltip) = tooltip {
                    picked = picked.on_hover_text(tooltip.as_str());
                }
                if picked.clicked() && option != value {
                    *value = option.clone();
                    changed = true;
                }
            }
        });
        SelectResponse {
            response: inner.response.on_hover_cursor(CursorIcon::PointingHand),
            changed,
        }
    }
}

/// One drawing or display layer and the name shown for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerInfo {
    pub role: LayerRole,
    pub name: &'static str,
    /// Shapes can be drawn on it in the symbol editor.
    pub drawable: bool,
    /// It can be hidden in the Browser's Layers list.
    pub hideable: bool,
}

/// Every layer the UI names, in the order lists show them.
pub const LAYERS: [LayerInfo; 9] = [
    LayerInfo::new(LayerRole::Wire, "Wires", true, true),
    LayerInfo::new(LayerRole::SymbolBody, "Symbol Body", true, true),
    LayerInfo::new(LayerRole::Pin, "Pins", true, true),
    LayerInfo::new(LayerRole::Text, "Text", true, true),
    LayerInfo::new(LayerRole::PinAnnotation, "Pin Numbers", false, true),
    LayerInfo::new(LayerRole::NetAnnotation, "Net Labels", false, true),
    LayerInfo::new(LayerRole::SimAnnotation, "Sim Back-Annotation", false, true),
    LayerInfo::new(LayerRole::Custom(3), "Generic (3)", true, false),
    LayerInfo::new(LayerRole::Custom(7), "Accent (7)", true, false),
];

impl LayerInfo {
    const fn new(role: LayerRole, name: &'static str, drawable: bool, hideable: bool) -> Self {
        Self {
            role,
            name,
            drawable,
            hideable,
        }
    }
}

/// The name shown for `role`, also for custom layers outside [`LAYERS`].
pub fn layer_name(role: LayerRole) -> String {
    match LAYERS.iter().find(|info| info.role == role) {
        Some(info) => info.name.to_owned(),
        None => match role {
            LayerRole::Custom(n) => format!("Custom ({n})"),
            _ => format!("{role:?}"),
        },
    }
}

/// A dropdown of the drawable layers.
pub fn layer_picker(
    ui: &mut Ui,
    id_salt: &str,
    layer: &mut LayerRole,
    width: f32,
) -> SelectResponse {
    let fallback = layer_name(*layer);
    Select::new(id_salt, layer)
        .options(
            LAYERS
                .iter()
                .filter(|info| info.drawable)
                .map(|info| (info.role, info.name)),
        )
        .fallback_text(fallback)
        .width(width)
        .show(ui)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layer_has_one_name_and_custom_layers_get_one_too() {
        let mut names: Vec<&str> = LAYERS.iter().map(|info| info.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), LAYERS.len());
        for info in LAYERS {
            assert_eq!(layer_name(info.role), info.name);
        }
        assert!(layer_name(LayerRole::Custom(12)).contains("12"));
    }
}
