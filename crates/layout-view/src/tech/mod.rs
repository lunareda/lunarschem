// SPDX-License-Identifier: GPL-3.0-or-later
//! What each layer of a layout *is*: a technology profile.
//!
//! A GDSII file only numbers its layers. To draw a readable view, trace a net, find transistors,
//! or cut a cross-section, the viewer has to know that `68/20` is the first metal, that `67/44`
//! joins local interconnect to it, that `93/44` is an implant, and how high each layer sits.
//!
//! [`TechMap::new`] works that out for a loaded layout: first from a built-in profile picked by
//! the layer numbers the layout uses ([`builtin`]), and otherwise from layer names (a Magic file's
//! own names, or the names in a layer properties file), see [`names`]. Layers it cannot place are
//! [`LayerRole::Other`] and are drawn as before.

pub mod builtin;
pub mod names;

use std::collections::HashMap;

use serde::Serialize;

use crate::lyp::LayerStyle;
use crate::model::{LayerId, Layout};

/// What a layer is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum LayerRole {
    /// A well, the doped region transistors sit in.
    Well,
    /// An implant, threshold or oxide layer that changes the devices under it.
    Implant,
    /// Active area: source, drain, and taps.
    Diffusion,
    /// Gate polysilicon.
    Poly,
    /// A routing layer; level 0 is local interconnect, 1 the first metal, and so on.
    Metal(u8),
    /// A contact or via joining the layers in [`TechMap::joins`].
    Cut,
    /// Text naming the net of the conductor it is attached to.
    Label,
    /// A pin shape, repeating its conductor.
    Pin,
    /// A cell or chip outline.
    Boundary,
    /// An area marker, fill, blockage, or another helper layer for tools.
    Marker,
    /// Not known.
    Other,
}

impl LayerRole {
    /// Shapes on the layer carry current.
    #[must_use]
    pub const fn conducts(self) -> bool {
        matches!(
            self,
            Self::Diffusion | Self::Poly | Self::Metal(_) | Self::Cut
        )
    }
}

/// N or P doping, for wells, implants, and the transistors they make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Doping {
    N,
    P,
}

/// What is known of one layer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LayerTech {
    pub role: LayerRole,
    pub doping: Option<Doping>,
    /// Bottom and height in micrometres, for cross-sections. Heights come from the PDK's own
    /// 2.5D view scripts and are for pictures, not for extraction.
    pub z_um: Option<(f64, f64)>,
    /// For a label or pin layer, the conductor it belongs to.
    pub attach: Option<LayerId>,
}

impl LayerTech {
    const OTHER: Self = Self {
        role: LayerRole::Other,
        doping: None,
        z_um: None,
        attach: None,
    };
}

/// What each layer of one layout is, by [`LayerId`].
#[derive(Debug, Clone, Default, Serialize)]
pub struct TechMap {
    /// The built-in profile that matched, such as `"sky130A"`; `None` when names were used.
    pub profile: Option<&'static str>,
    layers: Vec<LayerTech>,
    /// For each cut layer, the conductors it joins.
    joins: HashMap<LayerId, Vec<LayerId>>,
    /// The matched PDK's own name for each layer, when it has one.
    names: Vec<Option<&'static str>>,
}

impl TechMap {
    /// Work out the layers of `layout`. `styles` are the layer properties shown with it, used
    /// only for their names.
    #[must_use]
    pub fn new(layout: &Layout, styles: &[LayerStyle]) -> Self {
        match builtin::best_match(layout) {
            Some(profile) => builtin::apply(profile, layout),
            None => names::from_names(layout, styles),
        }
    }

    pub(crate) fn from_parts(
        profile: Option<&'static str>,
        layers: Vec<LayerTech>,
        joins: HashMap<LayerId, Vec<LayerId>>,
        names: Vec<Option<&'static str>>,
    ) -> Self {
        Self {
            profile,
            layers,
            joins,
            names,
        }
    }

    /// The matched PDK's name for `layer`, such as `Metal1.drawing`; `None` with no profile.
    #[must_use]
    pub fn pdk_name(&self, layer: LayerId) -> Option<&'static str> {
        self.names.get(layer.0 as usize).copied().flatten()
    }

    /// Whether the layer properties of the PDK named `pdk` suit this layout: false only when the
    /// layout's layer numbers match a different built-in PDK.
    #[must_use]
    pub fn suits_pdk(&self, pdk: &str) -> bool {
        self.profile.is_none_or(|p| builtin::same_family(p, pdk))
    }

    /// What `layer` is; [`LayerRole::Other`] when not known.
    #[must_use]
    pub fn get(&self, layer: LayerId) -> LayerTech {
        self.layers
            .get(layer.0 as usize)
            .copied()
            .unwrap_or(LayerTech::OTHER)
    }

    #[must_use]
    pub fn role(&self, layer: LayerId) -> LayerRole {
        self.get(layer).role
    }

    /// The conductors the cut `layer` joins; empty for any other layer.
    #[must_use]
    pub fn joins(&self, layer: LayerId) -> &[LayerId] {
        self.joins.get(&layer).map_or(&[], Vec::as_slice)
    }

    /// Shapes on `a` and `b` that touch are one net: the same conducting layer, or a cut and a
    /// layer it joins.
    #[must_use]
    pub fn connects(&self, a: LayerId, b: LayerId) -> bool {
        if a == b {
            return self.role(a).conducts();
        }
        self.joins(a).contains(&b) || self.joins(b).contains(&a)
    }

    /// Layers next to `layer` in the stack: the cuts on it, or the conductors a cut joins.
    #[must_use]
    pub fn neighbours(&self, layer: LayerId) -> Vec<LayerId> {
        let mut out: Vec<LayerId> = self.joins(layer).to_vec();
        out.extend(
            self.joins
                .iter()
                .filter(|(_, joined)| joined.contains(&layer))
                .map(|(&cut, _)| cut),
        );
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Layers known to carry current; with few of these the map says little.
    #[must_use]
    pub fn conductor_count(&self) -> usize {
        self.layers.iter().filter(|l| l.role.conducts()).count()
    }
}

#[cfg(test)]
mod tests;
