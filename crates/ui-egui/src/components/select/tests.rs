// SPDX-License-Identifier: GPL-3.0-or-later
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
