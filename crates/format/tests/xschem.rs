// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_format::xschem` through the public API.

use ferroschem_core::LayerRole;
use ferroschem_format::xschem::{layer_from_xschem, layer_to_xschem};

#[test]
fn xschem_layer_numbers_round_trip_through_layer_role() {
    for n in 0..30 {
        let role = layer_from_xschem(n);
        assert_eq!(layer_to_xschem(role), n);
    }
    assert_eq!(layer_from_xschem(4), LayerRole::SymbolBody);
    assert_eq!(layer_from_xschem(5), LayerRole::Pin);
    assert_eq!(layer_from_xschem(8), LayerRole::Custom(8));
}
