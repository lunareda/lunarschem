// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `deck_netlist` that use its private items.

use super::*;

#[test]
fn netlist_is_put_in_words_klayout_reads_and_names_lead_back() {
    let spice = ".subckt top In out VSS\nXM1 mid In VSS VSS nfet L=1\nVsense mid Out 0\n\
                 Vdd n1 VSS 1.8\nRR1 out n2 10k $SUB=VSS $[rhigh] w=2u\nVa n2 n3 dc 0\n\
                 R2 n3 mid R=1k\nx1 out VSS inv\n.ends\n\
                 .subckt inv a b\nXM1 a b b b nfet\nXR1 a b b res\n.ends\n\
                 .subckt unused a\nR1 a a 1\n.ends\n";
    let n = DeckNetlist::new(spice, "TOP");
    assert_eq!(
        n.text,
        ".subckt top In out VSS\nXM1 out In VSS VSS nfet L=1\nVdd n1 VSS 1.8\n\
         RR1 out n2 VSS rhigh w=2u\nR2 n2 out R=1k\nx1 out VSS inv\n.ends\n\
         .subckt inv a b\nXM1 a b b b nfet\nXR1 a b b res\n.ends\n"
    );
    assert_eq!((n.joined, n.problems.len()), (2, 0));
    assert_eq!(n.net_name("TOP", "IN"), "In");
    assert_eq!(n.part_name("TOP", "NFET", "M1"), "NFET:XM1");
    // The Sky130 deck takes the letter off too, so that only the model tells `M1` from `R1`.
    assert_eq!(n.part_name("INV", "RES", "1"), "RES:XR1");
    assert_eq!(n.part_name("TOP", "NFET", "1.M1"), "NFET:XM1/M1");

    // Two pins cannot become one, and a cell nobody defined is not compared.
    let n = DeckNetlist::new(".subckt top a b\nV1 a b 0\nX1 a ghost\n.ends", "top");
    assert_eq!(n.problems.len(), 1);
    assert_eq!(n.without_contents(&BTreeSet::new()), ["ghost"]);
}
