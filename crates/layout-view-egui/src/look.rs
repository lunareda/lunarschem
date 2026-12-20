// SPDX-License-Identifier: GPL-3.0-or-later
//! How each layer is painted in each display mode.
//!
//! [`DisplayMode::Pdk`] paints what the layer properties file says, stipples and all. The other
//! modes paint by what a layer *is* ([`TechMap`]): conductors bottom to top with a light fill and
//! a crisp edge, contacts and vias as boxes with a cross, wells and implants as dashed outlines,
//! and pin and label shapes not at all (their text still shows). Each mode also picks which
//! layers start shown.

use std::collections::HashSet;

use ferroschem_layout_view::{
    Doping, LayerId, LayerLook, LayerRole, LayerStyle, Layout, StipplePattern, TechMap, layer_looks,
};

/// Which layers to show, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DisplayMode {
    /// Conductors, contacts, wells as outlines, labels. Implants and helper layers hidden.
    #[default]
    Clean,
    /// Metals and vias only.
    Routing,
    /// Wells, implants, diffusion, poly, and contacts: the transistors.
    Devices,
    /// The PDK's layer properties, unchanged.
    Pdk,
}

impl DisplayMode {
    pub const ALL: [Self; 4] = [Self::Clean, Self::Routing, Self::Devices, Self::Pdk];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Clean => "Clean",
            Self::Routing => "Routing",
            Self::Devices => "Devices",
            Self::Pdk => "PDK",
        }
    }

    #[must_use]
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Clean => "Conductors and vias in stack order; implants and helper layers hidden",
            Self::Routing => "Metals and vias only",
            Self::Devices => "Wells, implants, diffusion, poly and contacts",
            Self::Pdk => "The PDK's own layer colours and stipples",
        }
    }
}

/// How a layer's shapes are filled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    None,
    /// A flat colour with this alpha.
    Solid(u8),
    /// A stipple pattern with this alpha.
    Stipple(StipplePattern, u8),
}

/// How a layer's shapes are outlined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outline {
    None,
    Solid,
    Dashed,
}

/// Everything needed to paint one layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerPaint {
    /// Lower is painted first, under the rest.
    pub order: i64,
    pub color: [u8; 3],
    pub frame: [u8; 3],
    pub fill: Fill,
    pub outline: Outline,
    /// Contacts and vias: a cross through each shape.
    pub cross: bool,
}

impl LayerPaint {
    pub(crate) const FALLBACK: Self = Self {
        order: i64::MAX,
        color: [160, 160, 160],
        frame: [160, 160, 160],
        fill: Fill::Solid(110),
        outline: Outline::Solid,
        cross: false,
    };

    fn from_look(look: &LayerLook) -> Self {
        let fill = match look.stipple {
            StipplePattern::Hollow => Fill::None,
            StipplePattern::Solid => Fill::Solid(110),
            p => Fill::Stipple(p, 180),
        };
        Self {
            order: i64::try_from(look.order).unwrap_or(i64::MAX),
            color: look.color,
            frame: look.frame_color,
            fill,
            outline: Outline::Solid,
            cross: false,
        }
    }
}

/// Colours chosen to stay apart from each other on a dark background, by routing level.
const METALS: [[u8; 3]; 8] = [
    [168, 120, 240], // local interconnect
    [72, 156, 255],
    [240, 172, 64],
    [64, 206, 186],
    [236, 96, 176],
    [206, 206, 92],
    [244, 132, 84],
    [150, 160, 250],
];
const DIFFUSION: [u8; 3] = [86, 196, 104];
const POLY: [u8; 3] = [232, 76, 76];
const CUT: [u8; 3] = [226, 226, 234];
const N_DOPED: [u8; 3] = [110, 150, 230];
const P_DOPED: [u8; 3] = [226, 150, 100];
const NEUTRAL: [u8; 3] = [140, 140, 150];

/// The colour of a conductor in the role-based modes; also used for its labels.
#[must_use]
pub fn role_color(tech: &TechMap, layer: LayerId) -> Option<[u8; 3]> {
    let t = tech.get(layer);
    match t.role {
        LayerRole::Metal(n) => METALS.get(usize::from(n)).or(METALS.last()).copied(),
        LayerRole::Diffusion => Some(DIFFUSION),
        LayerRole::Poly => Some(POLY),
        LayerRole::Cut => Some(CUT),
        LayerRole::Label | LayerRole::Pin => t.attach.and_then(|a| role_color(tech, a)),
        _ => None,
    }
}

/// Where a layer sits in the stack, for painting order: its height when known, else its role.
fn stack_order(tech: &TechMap, layer: LayerId) -> i64 {
    let t = tech.get(layer);
    if let Some((z, _)) = t.z_um {
        #[allow(clippy::cast_possible_truncation)] // a few micrometres, in nanometres
        return (z * 1000.0).round() as i64;
    }
    match t.role {
        LayerRole::Well => -3000,
        LayerRole::Implant => -2000,
        LayerRole::Diffusion => -1000,
        LayerRole::Poly | LayerRole::Cut => 0,
        LayerRole::Metal(n) => i64::from(n) * 1000 + 500,
        LayerRole::Other => 90_000,
        LayerRole::Boundary => 100_000,
        LayerRole::Marker => 110_000,
        LayerRole::Label | LayerRole::Pin => 200_000,
    }
}

fn role_paint(tech: &TechMap, layer: LayerId, look: &LayerLook) -> LayerPaint {
    let t = tech.get(layer);
    let order = stack_order(tech, layer);
    let paint = |color: [u8; 3], fill: Fill, outline: Outline| LayerPaint {
        order,
        color,
        frame: color,
        fill,
        outline,
        cross: false,
    };
    let doped = match t.doping {
        Some(Doping::N) => N_DOPED,
        Some(Doping::P) => P_DOPED,
        None => NEUTRAL,
    };
    let color = role_color(tech, layer).unwrap_or(look.color);
    match t.role {
        // The lower metals carry most of the wiring and are filled; higher ones are hatched,
        // alternating direction, so a deep stack still shows what lies beneath.
        LayerRole::Metal(n) if n <= 1 => paint(color, Fill::Solid(56), Outline::Solid),
        LayerRole::Metal(n) if n % 2 == 0 => paint(
            color,
            Fill::Stipple(StipplePattern::DiagRight, 150),
            Outline::Solid,
        ),
        LayerRole::Metal(_) => paint(
            color,
            Fill::Stipple(StipplePattern::DiagLeft, 150),
            Outline::Solid,
        ),
        LayerRole::Diffusion => paint(color, Fill::Solid(72), Outline::Solid),
        LayerRole::Poly => paint(color, Fill::Solid(96), Outline::Solid),
        LayerRole::Cut => LayerPaint {
            cross: true,
            ..paint(color, Fill::Solid(40), Outline::Solid)
        },
        LayerRole::Well | LayerRole::Implant => paint(doped, Fill::None, Outline::Dashed),
        LayerRole::Boundary => paint(NEUTRAL, Fill::None, Outline::Solid),
        LayerRole::Marker => paint(NEUTRAL, Fill::None, Outline::Dashed),
        LayerRole::Label | LayerRole::Pin => paint(color, Fill::None, Outline::None),
        LayerRole::Other => LayerPaint {
            frame: look.frame_color,
            ..paint(look.color, Fill::None, Outline::Solid)
        },
    }
}

/// How each layer of `layout` is painted in `mode`, by [`LayerId`].
#[must_use]
pub fn layer_paints(
    layout: &Layout,
    styles: &[LayerStyle],
    tech: &TechMap,
    mode: DisplayMode,
) -> Vec<LayerPaint> {
    let looks = layer_looks(layout, styles);
    looks
        .iter()
        .enumerate()
        .map(|(i, look)| {
            let id = LayerId(u32::try_from(i).unwrap_or(u32::MAX));
            match mode {
                DisplayMode::Pdk => LayerPaint::from_look(look),
                _ => role_paint(tech, id, look),
            }
        })
        .collect()
}

/// A cut that touches diffusion or poly: a contact, as opposed to a via between metals.
fn is_contact(tech: &TechMap, layer: LayerId) -> bool {
    tech.joins(layer)
        .iter()
        .any(|&j| matches!(tech.role(j), LayerRole::Diffusion | LayerRole::Poly))
}

/// The layers `mode` starts hidden.
#[must_use]
pub fn hidden_for(
    layout: &Layout,
    styles: &[LayerStyle],
    tech: &TechMap,
    mode: DisplayMode,
) -> HashSet<LayerId> {
    let looks = layer_looks(layout, styles);
    (0..layout.layers.len())
        .filter_map(|i| u32::try_from(i).ok().map(LayerId))
        .filter(|&id| {
            let role = tech.role(id);
            match mode {
                DisplayMode::Pdk => looks.get(id.0 as usize).is_some_and(|l| !l.visible),
                DisplayMode::Clean => matches!(role, LayerRole::Implant | LayerRole::Marker),
                DisplayMode::Routing => match role {
                    LayerRole::Metal(_) | LayerRole::Label | LayerRole::Pin => false,
                    LayerRole::Boundary => false,
                    LayerRole::Cut => is_contact(tech, id),
                    _ => true,
                },
                DisplayMode::Devices => match role {
                    LayerRole::Well
                    | LayerRole::Implant
                    | LayerRole::Diffusion
                    | LayerRole::Poly
                    | LayerRole::Boundary => false,
                    LayerRole::Cut => !is_contact(tech, id),
                    _ => true,
                },
            }
        })
        .collect()
}

/// The mode a layout opens in: role-based when its layers are known, the PDK's look otherwise.
#[must_use]
pub fn default_mode(tech: &TechMap) -> DisplayMode {
    if tech.conductor_count() >= 3 {
        DisplayMode::Clean
    } else {
        DisplayMode::Pdk
    }
}

/// How strongly to paint `layer` while `focus` is focused: fully, half for the layers next to it
/// in the stack, faintly for the rest.
#[must_use]
pub fn focus_weight(tech: &TechMap, focus: Option<LayerId>, layer: LayerId) -> f32 {
    match focus {
        None => 1.0,
        Some(f) if f == layer => 1.0,
        Some(f) if tech.neighbours(f).contains(&layer) => 0.5,
        Some(_) => 0.12,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferroschem_layout_view::Layer;

    #[test]
    fn each_mode_shows_its_own_layers() {
        let mut layout = Layout::default();
        let mut ids = Vec::new();
        for (n, d) in [
            (65, 20),
            (66, 20),
            (66, 44),
            (67, 20),
            (67, 44),
            (68, 20),
            (68, 44),
            (69, 20),
        ]
        .into_iter()
        .chain([(93, 44), (81, 4), (64, 20), (68, 5)])
        {
            ids.push(layout.intern_layer(Layer {
                gds: Some((n, d)),
                name: format!("{n}/{d}"),
            }));
        }
        let at = |i: usize| ids.get(i).copied().unwrap_or(LayerId(u32::MAX));
        let (diff, licon, met1, via, implant, areaid, nwell, label) =
            (at(0), at(2), at(5), at(6), at(8), at(9), at(10), at(11));
        let tech = TechMap::new(&layout, &[]);
        assert_eq!(default_mode(&tech), DisplayMode::Clean);

        let clean = hidden_for(&layout, &[], &tech, DisplayMode::Clean);
        assert!(clean.contains(&implant) && clean.contains(&areaid));
        assert!(!clean.contains(&met1) && !clean.contains(&nwell) && !clean.contains(&label));

        let routing = hidden_for(&layout, &[], &tech, DisplayMode::Routing);
        assert!(
            routing.contains(&licon),
            "a contact to diffusion is not routing"
        );
        assert!(!routing.contains(&via) && !routing.contains(&met1));
        assert!(routing.contains(&diff) && routing.contains(&nwell));

        let devices = hidden_for(&layout, &[], &tech, DisplayMode::Devices);
        assert!(
            !devices.contains(&licon) && !devices.contains(&implant) && !devices.contains(&diff)
        );
        assert!(devices.contains(&via) && devices.contains(&met1));

        // Painted bottom to top, with the via between its metals.
        let paints = layer_paints(&layout, &[], &tech, DisplayMode::Clean);
        let order = |id: LayerId| paints.get(id.0 as usize).map_or(i64::MIN, |p| p.order);
        assert!(order(diff) < order(met1) && order(met1) < order(via));
        assert!(paints.get(via.0 as usize).is_some_and(|p| p.cross));
    }
}
