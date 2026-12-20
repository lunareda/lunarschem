// SPDX-License-Identifier: GPL-3.0-or-later
//! Built-in profiles for the common open PDKs: SkyWater sky130A, GlobalFoundries
//! gf180mcu, and IHP sg13g2.
//!
//! Layer numbers and purposes come from each PDK's KLayout layer properties, and heights from its
//! KLayout 2.5D script (`*.lyd25`), all Apache-2.0. Heights are for pictures only.

use std::collections::HashMap;

use super::{Doping, LayerRole, LayerTech, TechMap};
use crate::model::{LayerId, Layout};

type Gds = (i32, i32);

/// One known layer of a profile.
struct Entry {
    gds: Gds,
    role: LayerRole,
    doping: Option<Doping>,
    z_um: Option<(f64, f64)>,
}

const fn plain(gds: Gds, role: LayerRole) -> Entry {
    Entry {
        gds,
        role,
        doping: None,
        z_um: None,
    }
}

const fn doped(gds: Gds, role: LayerRole, doping: Doping, z_um: Option<(f64, f64)>) -> Entry {
    Entry {
        gds,
        role,
        doping: Some(doping),
        z_um,
    }
}

const fn at(gds: Gds, role: LayerRole, bottom: f64, height: f64) -> Entry {
    Entry {
        gds,
        role,
        doping: None,
        z_um: Some((bottom, height)),
    }
}

/// A PDK's layers. Layers of a known number with a datatype not listed are pins, labels, or
/// helper layers, by `pins` and `labels`; unknown numbers are helper layers.
pub struct Profile {
    pub name: &'static str,
    layers: &'static [Entry],
    /// Each cut and the conductors it joins.
    joins: &'static [(Gds, &'static [Gds])],
    pins: &'static [i32],
    labels: &'static [i32],
    /// The PDK's own layer names, one `layer/datatype name` per line.
    names: &'static str,
}

impl Profile {
    /// The PDK's name for layer `gds`, such as `Metal1.drawing`.
    fn name_of(&self, gds: Gds) -> Option<&'static str> {
        let key = format!("{}/{}", gds.0, gds.1);
        self.names.lines().find_map(|line| {
            let (at, name) = line.split_once(' ')?;
            (at == key).then_some(name.trim()).filter(|n| !n.is_empty())
        })
    }
}

/// The family a profile or PDK name belongs to, so `sky130A` and `sky130B` agree.
fn family(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    ["sky130", "gf180", "sg13g2"]
        .into_iter()
        .find(|f| name.contains(f))
}

/// Whether the profile `profile` and the PDK `pdk` are the same technology.
#[must_use]
pub fn same_family(profile: &str, pdk: &str) -> bool {
    family(profile).is_some_and(|f| family(pdk) == Some(f))
}

use Doping::{N, P};
use LayerRole::{Boundary, Cut, Diffusion, Implant, Label, Marker, Metal, Poly, Well};

const SKY130: Profile = Profile {
    name: "sky130A",
    layers: &[
        doped((64, 18), Well, N, Some((-0.4, 0.4))),
        doped((64, 20), Well, N, Some((-0.2, 0.2))),
        doped((64, 44), Well, P, Some((-0.2, 0.2))),
        at((65, 20), Diffusion, -0.1, 0.1),
        at((65, 44), Diffusion, -0.1, 0.1),
        doped((93, 44), Implant, N, None),
        doped((94, 20), Implant, P, None),
        plain((125, 44), Implant),
        plain((78, 44), Implant),
        plain((75, 20), Implant),
        at((66, 20), Poly, 0.0, 0.25),
        at((66, 44), Cut, 0.0, 0.65),
        at((67, 20), Metal(0), 0.65, 0.2),
        at((67, 44), Cut, 0.85, 0.35),
        at((68, 20), Metal(1), 1.2, 0.3),
        at((68, 44), Cut, 1.5, 0.35),
        at((69, 20), Metal(2), 1.85, 0.3),
        at((69, 44), Cut, 2.15, 0.35),
        at((70, 20), Metal(3), 2.5, 0.3),
        at((70, 44), Cut, 2.8, 0.35),
        at((71, 20), Metal(4), 3.15, 0.5),
        at((71, 44), Cut, 3.65, 0.4),
        at((72, 20), Metal(5), 4.05, 0.5),
        plain((74, 20), Metal(6)),
        plain((235, 4), Boundary),
        plain((235, 0), Boundary),
    ],
    joins: &[
        ((66, 44), &[(65, 20), (65, 44), (66, 20), (67, 20)]),
        ((67, 44), &[(67, 20), (68, 20)]),
        ((68, 44), &[(68, 20), (69, 20)]),
        ((69, 44), &[(69, 20), (70, 20)]),
        ((70, 44), &[(70, 20), (71, 20)]),
        ((71, 44), &[(71, 20), (72, 20)]),
    ],
    pins: &[16],
    labels: &[5, 6],
    names: include_str!("pdk_names/sky130A.txt"),
};

const GF180: Profile = Profile {
    name: "gf180mcu",
    layers: &[
        doped((12, 0), Well, N, Some((-0.4, 0.4))),
        doped((21, 0), Well, N, Some((-0.2, 0.2))),
        doped((204, 0), Well, P, Some((-0.2, 0.2))),
        at((22, 0), Diffusion, -0.1, 0.1),
        doped((32, 0), Implant, N, None),
        doped((31, 0), Implant, P, None),
        plain((55, 0), Implant),
        at((30, 0), Poly, 0.0, 0.2),
        at((33, 0), Cut, 0.0, 0.86),
        at((34, 0), Metal(1), 0.86, 0.55),
        at((35, 0), Cut, 1.41, 0.6),
        at((36, 0), Metal(2), 2.01, 0.55),
        at((38, 0), Cut, 2.56, 0.6),
        at((42, 0), Metal(3), 3.16, 0.55),
        at((40, 0), Cut, 3.71, 0.6),
        at((46, 0), Metal(4), 4.31, 0.55),
        at((41, 0), Cut, 4.86, 0.9),
        at((81, 0), Metal(5), 5.76, 1.19),
        plain((82, 0), Cut),
        plain((53, 0), Metal(6)),
        plain((0, 0), Boundary),
    ],
    joins: &[
        ((33, 0), &[(22, 0), (30, 0), (34, 0)]),
        ((35, 0), &[(34, 0), (36, 0)]),
        ((38, 0), &[(36, 0), (42, 0)]),
        ((40, 0), &[(42, 0), (46, 0)]),
        ((41, 0), &[(46, 0), (81, 0)]),
        ((82, 0), &[(81, 0), (53, 0)]),
    ],
    pins: &[],
    labels: &[10],
    names: include_str!("pdk_names/gf180mcu.txt"),
};

const SG13G2: Profile = Profile {
    name: "ihp-sg13g2",
    layers: &[
        doped((31, 0), Well, N, Some((-0.3, 0.3))),
        doped((46, 0), Well, P, Some((-0.3, 0.3))),
        doped((32, 0), Well, N, Some((-0.6, 0.3))),
        at((1, 0), Diffusion, 0.0, 0.4),
        doped((7, 0), Implant, N, None),
        doped((14, 0), Implant, P, None),
        plain((44, 0), Implant),
        at((5, 0), Poly, 0.4, 0.14),
        at((6, 0), Cut, 0.4, 0.64),
        at((8, 0), Metal(1), 1.04, 0.42),
        at((19, 0), Cut, 1.46, 0.54),
        at((10, 0), Metal(2), 2.0, 0.49),
        at((29, 0), Cut, 2.49, 0.54),
        at((30, 0), Metal(3), 3.03, 0.49),
        at((49, 0), Cut, 3.52, 0.54),
        at((50, 0), Metal(4), 4.06, 0.49),
        at((66, 0), Cut, 4.55, 0.54),
        at((67, 0), Metal(5), 5.09, 0.49),
        at((125, 0), Cut, 5.58, 0.85),
        at((126, 0), Metal(6), 6.43, 2.0),
        at((133, 0), Cut, 8.43, 2.8),
        at((134, 0), Metal(7), 11.23, 3.0),
        plain((189, 0), Boundary),
        plain((189, 4), Boundary),
        plain((16, 0), Boundary),
        plain((63, 0), Label),
    ],
    joins: &[
        ((6, 0), &[(1, 0), (5, 0), (8, 0)]),
        ((19, 0), &[(8, 0), (10, 0)]),
        ((29, 0), &[(10, 0), (30, 0)]),
        ((49, 0), &[(30, 0), (50, 0)]),
        ((66, 0), &[(50, 0), (67, 0)]),
        ((125, 0), &[(67, 0), (126, 0)]),
        ((133, 0), &[(126, 0), (134, 0)]),
    ],
    pins: &[2],
    labels: &[1, 25],
    names: include_str!("pdk_names/sg13g2.txt"),
};

pub const PROFILES: [&Profile; 3] = [&SKY130, &GF180, &SG13G2];

/// Fewest conducting layers a layout must share with a profile for it to be used.
const MIN_MATCHED: usize = 3;

/// The profile that knows the most of the conducting layers `layout` uses, if any knows enough.
#[must_use]
pub fn best_match(layout: &Layout) -> Option<&'static Profile> {
    let gds: Vec<Gds> = layout.layers.iter().filter_map(|l| l.gds).collect();
    let score = |p: &Profile| {
        let known = gds
            .iter()
            .filter(|g| p.layers.iter().any(|e| e.gds == **g && e.role.conducts()))
            .count();
        let foreign = gds
            .iter()
            .filter(|(n, _)| !p.layers.iter().any(|e| e.gds.0 == *n))
            .count();
        (known, std::cmp::Reverse(foreign))
    };
    PROFILES
        .iter()
        .copied()
        .map(|p| (score(p), p))
        .filter(|((known, _), _)| *known >= MIN_MATCHED)
        .max_by_key(|(s, _)| *s)
        .map(|(_, p)| p)
}

/// The built-in profile named `name`, such as `"sky130A"`.
#[must_use]
pub fn by_name(name: &str) -> Option<&'static Profile> {
    PROFILES.iter().copied().find(|p| p.name == name)
}

/// What each layer of `layout` is under `profile`.
#[must_use]
pub fn apply(profile: &'static Profile, layout: &Layout) -> TechMap {
    let id_of: HashMap<Gds, LayerId> = layout
        .layers
        .iter()
        .enumerate()
        .filter_map(|(i, l)| Some((l.gds?, LayerId(u32::try_from(i).ok()?))))
        .collect();
    // The conductor a pin or label of layer number `n` belongs to: the first listed.
    let conductor_of = |n: i32| {
        profile
            .layers
            .iter()
            .find(|e| e.gds.0 == n && e.role.conducts() && e.role != Cut)
            .and_then(|e| id_of.get(&e.gds).copied())
    };
    let layers = layout
        .layers
        .iter()
        .map(|layer| {
            let Some((n, d)) = layer.gds else {
                return super::names::classify(&layer.name);
            };
            if let Some(e) = profile.layers.iter().find(|e| e.gds == (n, d)) {
                return LayerTech {
                    role: e.role,
                    doping: e.doping,
                    z_um: e.z_um,
                    attach: None,
                };
            }
            let role = if profile.pins.contains(&d) {
                Some(LayerRole::Pin)
            } else if profile.labels.contains(&d) {
                Some(Label)
            } else {
                None
            };
            match role {
                Some(role) => LayerTech {
                    role,
                    doping: None,
                    z_um: None,
                    attach: conductor_of(n),
                },
                None => LayerTech {
                    role: Marker,
                    ..LayerTech::OTHER
                },
            }
        })
        .collect();
    let joins = profile
        .joins
        .iter()
        .filter_map(|(cut, joined)| {
            let cut = id_of.get(cut).copied()?;
            let ids: Vec<LayerId> = joined
                .iter()
                .filter_map(|g| id_of.get(g).copied())
                .collect();
            Some((cut, ids))
        })
        .collect();
    let names = layout
        .layers
        .iter()
        .map(|layer| layer.gds.and_then(|gds| profile.name_of(gds)))
        .collect();
    TechMap::from_parts(Some(profile.name), layers, joins, names)
}
