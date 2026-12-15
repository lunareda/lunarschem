// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

const OPAMP: &str = include_str!("../../tests/fixtures/extmodel/vendor_opamp.lib");
const DISCRETES: &str = include_str!("../../tests/fixtures/extmodel/diode_bjt.mod");

#[test]
fn rewrites_vendor_functions_exactly_and_keeps_comments() -> Result<(), ModelError> {
    let c = apply_conversions(OPAMP, &[], false)?;
    let lower = c.text.to_ascii_lowercase();
    assert!(!lower.contains("limit("), "{}", c.text);
    assert!(!lower.contains("if("));
    assert!(lower.contains("? (v(11)*1) : (v(11)*0.98)"));
    assert!(lower.contains("pow(abs(v(12)), (1))"));
    assert!(lower.contains("* (removed at import) .end"));
    assert!(c.text.contains("connections:"));
    assert!(c.skipped.is_empty());
    Ok(())
}

#[test]
fn expands_ako_and_drops_text_parameters() -> Result<(), ModelError> {
    let c = apply_conversions(DISCRETES, &[], false)?;
    assert!(!c.text.to_ascii_lowercase().contains("mfg="));
    let line = c
        .text
        .lines()
        .find(|l| l.contains("QGEN_P"))
        .unwrap_or_default();
    assert!(
        line.contains("PNP(") && line.contains("BF=180") && line.contains("VAF=74"),
        "{line}"
    );
    Ok(())
}

#[test]
fn approximate_changes_wait_for_approval_and_unknown_functions_are_refused()
-> Result<(), ModelError> {
    let sw = ".model S1 VSWITCH(VON=2 VOFF=1 RON=1 ROFF=1MEG)\n";
    assert!(matches!(
        apply_conversions(sw, &[], false),
        Err(ModelError::Refused(_))
    ));
    let ok = apply_conversions(sw, &["smooth_switch".to_owned()], false)?;
    assert!(ok.text.contains("SW(vt=1.5 vh=0.5"), "{}", ok.text);
    let bad = ".subckt f a b\nE1 a 0 VALUE={BESSEL(V(b))}\n.ends\n";
    assert!(
        matches!(apply_conversions(bad, &[], true), Err(ModelError::Refused(m)) if m.contains("bessel"))
    );
    let lap = ".subckt f a b\nE1 a 0 LAPLACE {V(b)} = {1/(1+s)}\n.ends\n";
    assert!(apply_conversions(lap, &[], true).is_err());
    Ok(())
}
