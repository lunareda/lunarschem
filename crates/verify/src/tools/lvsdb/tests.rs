// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lvsdb` that use its private items.

use super::*;

const REPORT: &str = "#%lvsdb-klayout\nJ(\n W(top)\n U(0.001)\n L(l6 '6/0')\n\
     H(W B('a warning') C(top) Q('(1,2;3,4)'))\n K(D$nfet MOS4)\n\
     X(top\n  R((0 0) (9 9))\n  N(1 I('IN[0]')\n   R(l6 (-1 -2) (3 4))\n  )\n  N(2)\n  P(1 I('IN[0]'))\n\
      D(1 D$nfet$2\n   Y(1 2)\n   E(L 0.5)\n   T(S 1)\n  )\n  X(1 sub Y(0 0) P(0 1))\n )\n)\n\
     H(\n K(NFET MOS4)\n X(TOP N(1 I('IN[0]')) P(1 I('IN[0]')) D(1 NFET I(M1) E(L 0.6) T(S 1)))\n)\n\
     Z(\n X(top TOP X\n  L(M(E B('it\\'s wrong')) M(I B('a hint')))\n\
      Z(N(1 1 1) N(2 () 0) P(0 0 1) D(1 1 W))\n )\n)\n";

#[test]
fn report_gives_both_circuits_and_the_pairs() -> Result<(), VerifyError> {
    let db = parse_lvsdb(REPORT)?;
    let top = db.layout.get("top").cloned().unwrap_or_default();
    assert_eq!(top.nets.get(&1), Some(&Some("IN[0]".to_owned())));
    let device = top.devices.get(&1).cloned().unwrap_or_default();
    assert_eq!(device.class, "nfet");
    assert_eq!(device.parameters, [("L".to_owned(), 0.5)]);
    assert_eq!(top.cells.len(), 1);
    assert!(db.schematic_devices.contains("nfet"));
    assert_eq!(db.warnings, ["a warning"]);
    let pair = db.pairs.first().ok_or_else(|| broken("no pair"))?;
    assert_eq!(pair.status, PairStatus::Different);
    assert_eq!(pair.errors, ["it's wrong"]);
    assert_eq!(pair.hints, ["a hint"]);
    assert_eq!(
        pair.nets.get(1).map(|p| (p.layout, p.schematic, p.status)),
        Some((Some(2), None, PairStatus::Different))
    );
    assert_eq!(
        pair.devices.first().map(|p| p.status),
        Some(PairStatus::Warning)
    );

    // Stopped half way, at any place, or with a verdict from a newer KLayout: never a report.
    for end in (0..REPORT.len() - 2).filter(|e| REPORT.is_char_boundary(*e)) {
        assert!(parse_lvsdb(&REPORT[..end]).is_err(), "cut at {end}");
    }
    assert!(parse_lvsdb(&REPORT.replace("D(1 1 W)", "D(1 1 ?)")).is_err());
    assert!(parse_lvsdb(&format!("#%lvsdb-klayout\nJ(X({}", "A(".repeat(100_000))).is_err());
    Ok(())
}
