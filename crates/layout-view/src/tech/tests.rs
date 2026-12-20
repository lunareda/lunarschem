// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::model::Layer;

fn layout_with(layers: &[(Option<(i32, i32)>, &str)]) -> (Layout, Vec<LayerId>) {
    let mut layout = Layout::default();
    let ids = layers
        .iter()
        .map(|(gds, name)| {
            layout.intern_layer(Layer {
                gds: *gds,
                name: (*name).to_owned(),
            })
        })
        .collect();
    (layout, ids)
}

#[test]
fn a_sky130_layout_gets_its_profile_with_pins_labels_and_vias() {
    let (layout, ids) = layout_with(&[
        (Some((65, 20)), "65/20"),
        (Some((66, 20)), "66/20"),
        (Some((66, 44)), "66/44"),
        (Some((67, 20)), "67/20"),
        (Some((67, 44)), "67/44"),
        (Some((68, 20)), "68/20"),
        (Some((68, 16)), "68/16"),
        (Some((68, 5)), "68/5"),
        (Some((81, 4)), "81/4"),
        (Some((69, 20)), "69/20"),
    ]);
    let [diff, poly, licon, li, mcon, met1, pin, label, areaid, met2] =
        <[LayerId; 10]>::try_from(ids.clone()).unwrap_or([LayerId(0); 10]);
    let map = TechMap::new(&layout, &[]);
    assert_eq!(map.profile, Some("sky130A"));
    assert_eq!(map.pdk_name(met1), Some("met1.drawing"));
    assert!(map.suits_pdk("sky130B") && !map.suits_pdk("ihp-sg13g2"));
    assert_eq!(map.role(met1), LayerRole::Metal(1));
    assert_eq!(map.role(li), LayerRole::Metal(0));
    assert_eq!(map.get(pin).role, LayerRole::Pin);
    assert_eq!(map.get(pin).attach, Some(met1));
    assert_eq!(map.get(label).attach, Some(met1));
    assert_eq!(map.role(areaid), LayerRole::Marker);
    assert!(map.get(met1).z_um.is_some());
    // The local contact joins diffusion and poly to local interconnect; mcon joins that to metal 1.
    assert!(map.connects(licon, diff) && map.connects(licon, poly) && map.connects(licon, li));
    assert!(map.connects(mcon, met1) && !map.connects(mcon, diff));
    assert!(!map.connects(met1, met2), "metals touch only through a via");
    assert!(map.connects(met1, met1));
    assert_eq!(map.neighbours(li), vec![licon, mcon]);
}

#[test]
fn ihp_numbers_are_not_taken_for_gf180_ones() {
    // 30/0 is Metal3 in sg13g2 but Poly2 in gf180mcu, and 31/0 is NWell or Pplus.
    let (layout, ids) = layout_with(&[
        (Some((1, 0)), "1/0"),
        (Some((5, 0)), "5/0"),
        (Some((6, 0)), "6/0"),
        (Some((8, 0)), "8/0"),
        (Some((19, 0)), "19/0"),
        (Some((10, 0)), "10/0"),
        (Some((30, 0)), "30/0"),
        (Some((31, 0)), "31/0"),
        (Some((8, 25)), "8/25"),
    ]);
    let map = TechMap::new(&layout, &[]);
    assert_eq!(map.profile, Some("ihp-sg13g2"));
    // A sky130 workspace must not name or colour an IHP layout with sky130 layers.
    assert!(!map.suits_pdk("sky130A"));
    let at = |i: usize| ids.get(i).copied().unwrap_or(LayerId(u32::MAX));
    let (met3, nwell, text) = (at(6), at(7), at(8));
    assert_eq!(map.role(met3), LayerRole::Metal(3));
    assert_eq!(map.pdk_name(met3), Some("Metal3.drawing"));
    assert_eq!(map.get(nwell).doping, Some(Doping::N));
    assert_eq!(map.get(text).role, LayerRole::Label);
}

#[test]
fn layer_names_place_layers_no_profile_knows() {
    let (layout, ids) = layout_with(&[
        (None, "ndiff"),
        (None, "poly"),
        (None, "ndiffc"),
        (None, "locali"),
        (None, "viali"),
        (None, "metal1"),
        (None, "Metal1_Label"),
        (None, "nwell"),
        (None, "areaid.sc"),
    ]);
    let [
        ndiff,
        poly,
        ndiffc,
        locali,
        viali,
        metal1,
        label,
        nwell,
        area,
    ] = <[LayerId; 9]>::try_from(ids.clone()).unwrap_or([LayerId(0); 9]);
    let map = TechMap::new(&layout, &[]);
    assert_eq!(map.profile, None);
    assert_eq!(map.get(ndiff).doping, Some(Doping::N));
    assert_eq!(map.role(poly), LayerRole::Poly);
    assert_eq!(map.role(nwell), LayerRole::Well);
    assert_eq!(map.role(area), LayerRole::Marker);
    assert_eq!(map.get(label).attach, Some(metal1));
    assert!(map.connects(ndiffc, ndiff) && map.connects(ndiffc, locali));
    assert!(map.connects(viali, locali) && map.connects(viali, metal1));
    assert!(!map.connects(ndiffc, metal1));
}
