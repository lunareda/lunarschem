// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lvs` that use its private items.

use super::*;

#[test]
fn missing_cells_are_found_but_devices_are_not_cells() {
    let schematic = ".subckt top a b\nXM1 a b nfet w = 1\n+ l=2\nX1 a b\n+ inv\nx2 a opaque\n.ends\n\
                         .subckt INV a b\n.ends\n* X9 a ghost\n";
    let layout =
        ".subckt top a b\nX0 a b nfet w=1\nX1 a b inv\nX2 a opaque\n.ends\n.subckt inv a b\n.ends";
    let setup = "lappend devices nfet\nforeach dev $devices";
    assert_eq!(unexplained(schematic, layout, setup), ["opaque"]);
}
