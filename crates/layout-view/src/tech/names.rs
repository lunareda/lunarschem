// SPDX-License-Identifier: GPL-3.0-or-later
//! Guessing what a layer is from its name, for layouts no built-in profile knows: Magic files
//! name their layers (`metal1`, `locali`, `ndiffc`), and layer properties files name GDSII
//! layers (`met1.drawing`, `Metal2.pin`, `Metal1_Label`).

use std::collections::HashMap;

use super::{Doping, LayerRole, LayerTech, TechMap};
use crate::lyp::LayerStyle;
use crate::model::{LayerId, Layout};

/// A name split into its layer and its purpose (`met1.pin` → `met1`, `pin`), in lower case.
fn split(name: &str) -> (String, String) {
    let lower = name.trim().to_ascii_lowercase();
    // A properties file may append the numbers: `met1.drawing - 68/20`.
    let lower = lower.split(" - ").next().unwrap_or("").trim().to_owned();
    if let Some((base, purpose)) = lower.split_once('.') {
        return (base.to_owned(), purpose.to_owned());
    }
    const PURPOSES: [&str; 8] = [
        "label", "pin", "text", "dummy", "slot", "blk", "res", "fill",
    ];
    if let Some((base, purpose)) = lower.rsplit_once('_')
        && PURPOSES.contains(&purpose)
    {
        return (base.to_owned(), purpose.to_owned());
    }
    (lower, String::new())
}

fn number_after(s: &str, prefix: &str) -> Option<u8> {
    s.strip_prefix(prefix)?.parse().ok()
}

/// What a contact or via joins, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CutKind {
    /// Diffusion and poly to the lowest routing layer.
    Contact,
    /// Routing level `n` to `n + 1`.
    Between(u8),
}

fn cut_kind(base: &str) -> Option<CutKind> {
    if base == "via" {
        return Some(CutKind::Between(1));
    }
    if let Some(n) = number_after(base, "topvia") {
        return Some(CutKind::Between(4 + n));
    }
    if let Some(n) = number_after(base, "via") {
        return Some(CutKind::Between(n));
    }
    if matches!(base, "mcon" | "viali") {
        return Some(CutKind::Between(0));
    }
    let contact = matches!(
        base,
        "licon"
            | "licon1"
            | "cont"
            | "contact"
            | "ct"
            | "polycont"
            | "pc"
            | "ndc"
            | "pdc"
            | "nsc"
            | "psc"
    ) || base.ends_with("cont")
        || base.ends_with("contact")
        || base.ends_with("diffc");
    contact.then_some(CutKind::Contact)
}

fn metal_level(base: &str) -> Option<u8> {
    if matches!(base, "li" | "li1" | "locali") {
        return Some(0);
    }
    if let Some(n) = number_after(base, "topmetal") {
        return Some(5 + n);
    }
    if base == "metaltop" {
        return Some(6);
    }
    ["metal", "met", "m"]
        .iter()
        .find_map(|p| number_after(base, p))
}

fn tech(role: LayerRole, doping: Option<Doping>) -> LayerTech {
    LayerTech {
        role,
        doping,
        z_um: None,
        attach: None,
    }
}

/// What the layer called `name` is likely to be.
#[must_use]
pub fn classify(name: &str) -> LayerTech {
    use LayerRole::{
        Boundary, Cut, Diffusion, Implant, Label, Marker, Metal, Other, Pin, Poly, Well,
    };
    let (base, purpose) = split(name);
    match purpose.as_str() {
        "pin" => return tech(Pin, None),
        "label" | "text" | "lbl" => return tech(Label, None),
        "boundary" => return tech(Boundary, None),
        "" | "drawing" | "dg" => {}
        _ => return tech(Marker, None),
    }
    let doping = |s: &str| match s.as_bytes().first() {
        Some(b'n') => Some(Doping::N),
        Some(b'p') => Some(Doping::P),
        _ => None,
    };
    if matches!(
        base.as_str(),
        "prboundary" | "boundary" | "pr_bndry" | "border" | "digibnd" | "bbox"
    ) {
        return tech(Boundary, None);
    }
    if base.starts_with("areaid") || base.ends_with("_mk") || base.contains("dummy") {
        return tech(Marker, None);
    }
    if matches!(base.as_str(), "nwell" | "nw" | "dnwell" | "dnw" | "nbulay") {
        return tech(Well, Some(Doping::N));
    }
    if matches!(base.as_str(), "pwell" | "pw" | "lvpwell" | "pwelliso") {
        return tech(Well, Some(Doping::P));
    }
    if matches!(
        base.as_str(),
        "nsdm"
            | "nsd"
            | "nplus"
            | "nimp"
            | "nselect"
            | "psdm"
            | "psd"
            | "pplus"
            | "pimp"
            | "pselect"
    ) {
        return tech(Implant, doping(&base));
    }
    if matches!(
        base.as_str(),
        "lvtn" | "hvtp" | "hvtr" | "hvi" | "thickgateox" | "dualgate"
    ) {
        return tech(Implant, None);
    }
    if cut_kind(&base).is_some() {
        return tech(Cut, None);
    }
    if let Some(level) = metal_level(&base) {
        return tech(Metal(level), None);
    }
    if matches!(
        base.as_str(),
        "poly" | "poly1" | "poly2" | "gatpoly" | "polysilicon"
    ) {
        return tech(Poly, None);
    }
    // Magic draws transistor gates as layers of their own.
    if matches!(base.as_str(), "nmos" | "nfet" | "pmos" | "pfet") {
        return tech(Poly, doping(&base));
    }
    if base.contains("diff")
        || matches!(
            base.as_str(),
            "active" | "activ" | "comp" | "od" | "tap" | "ntap" | "ptap"
        )
    {
        return tech(Diffusion, doping(&base));
    }
    tech(Other, None)
}

/// The best name for a layer: its own, unless that is only its numbers and a properties file
/// names it.
fn name_of<'a>(layer: &'a crate::model::Layer, styles: &'a [LayerStyle]) -> &'a str {
    let named = layer
        .gds
        .and_then(|(n, d)| styles.iter().find(|s| s.layer == n && s.datatype == d))
        .map(|s| s.name.as_str())
        .filter(|n| !n.is_empty());
    let own_is_numbers = layer
        .gds
        .is_some_and(|(n, d)| layer.name == format!("{n}/{d}"));
    match named {
        Some(n) if own_is_numbers || layer.name.is_empty() => n,
        _ => layer.name.as_str(),
    }
}

/// A map from layer names alone, with cuts joined by their names.
#[must_use]
pub fn from_names(layout: &Layout, styles: &[LayerStyle]) -> TechMap {
    let names: Vec<&str> = layout.layers.iter().map(|l| name_of(l, styles)).collect();
    let mut layers: Vec<LayerTech> = names.iter().map(|n| classify(n)).collect();
    let count = layers.len();
    let ids = move || (0..count).filter_map(|i| u32::try_from(i).ok().map(LayerId));

    // Pins and labels belong to the conductor of the same base name.
    let base: Vec<String> = names.iter().map(|n| split(n).0).collect();
    let conductor_by_base: HashMap<&str, LayerId> = ids()
        .filter(|id| {
            layers
                .get(id.0 as usize)
                .is_some_and(|l| l.role.conducts() && l.role != LayerRole::Cut)
        })
        .filter_map(|id| Some((base.get(id.0 as usize)?.as_str(), id)))
        .collect();
    for (i, layer) in layers.iter_mut().enumerate() {
        if matches!(layer.role, LayerRole::Pin | LayerRole::Label) {
            layer.attach = base
                .get(i)
                .and_then(|b| conductor_by_base.get(b.as_str()).copied());
        }
    }

    let role_ids = |want: &dyn Fn(LayerRole) -> bool| -> Vec<LayerId> {
        ids()
            .filter(|id| layers.get(id.0 as usize).is_some_and(|l| want(l.role)))
            .collect()
    };
    let lowest_metal = layers
        .iter()
        .filter_map(|l| match l.role {
            LayerRole::Metal(n) => Some(n),
            _ => None,
        })
        .min();
    let mut joins: HashMap<LayerId, Vec<LayerId>> = HashMap::new();
    for id in ids() {
        if layers.get(id.0 as usize).map(|l| l.role) != Some(LayerRole::Cut) {
            continue;
        }
        let Some(kind) = base.get(id.0 as usize).and_then(|b| cut_kind(b)) else {
            continue;
        };
        let joined = match kind {
            CutKind::Contact => role_ids(&|r| {
                matches!(r, LayerRole::Diffusion | LayerRole::Poly)
                    || Some(r) == lowest_metal.map(LayerRole::Metal)
            }),
            CutKind::Between(n) => role_ids(&|r| {
                r == LayerRole::Metal(n) || Some(r) == n.checked_add(1).map(LayerRole::Metal)
            }),
        };
        joins.insert(id, joined);
    }
    TechMap::from_parts(None, layers, joins, Vec::new())
}
