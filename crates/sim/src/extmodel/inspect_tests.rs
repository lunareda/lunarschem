// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::extmodel::{Dialect, Severity};

const OPAMP: &str = include_str!("../../tests/fixtures/extmodel/vendor_opamp.lib");
const DISCRETES: &str = include_str!("../../tests/fixtures/extmodel/diode_bjt.mod");

#[test]
fn reads_an_opamp_macro_model_with_its_pin_ladder() -> Result<(), ModelError> {
    let s = inspect_model_text("vendor_opamp.lib", OPAMP)?;
    assert!(s.is_safe());
    assert_eq!(s.dialect, Dialect::VendorMacro);
    assert_eq!(s.entries.len(), 1);
    let e = &s.entries[0];
    assert_eq!(e.name, "GENOPA");
    assert_eq!(e.part_kind, PartKind::OpAmp);
    let roles: Vec<PinRole> = e.pins.iter().map(|p| p.role).collect();
    assert_eq!(
        roles,
        [
            PinRole::InPlus,
            PinRole::InMinus,
            PinRole::SupplyPos,
            PinRole::SupplyNeg,
            PinRole::Output
        ]
    );
    assert!(e.missing.is_empty());
    // LIMIT and IF need rewriting; `.END` is dropped.
    let codes: Vec<&str> = s
        .issues
        .iter()
        .filter(|i| i.severity == Severity::Convert)
        .map(|i| i.code.as_str())
        .collect();
    for code in ["limit_function", "if_function", "pwr_function", "end_card"] {
        assert!(codes.contains(&code), "{code} missing from {codes:?}");
    }
    Ok(())
}

#[test]
fn reads_model_cards_and_their_kinds() -> Result<(), ModelError> {
    let s = inspect_model_text("d.mod", DISCRETES)?;
    let kinds: Vec<(&str, PartKind)> = s
        .entries
        .iter()
        .map(|e| (e.name.as_str(), e.part_kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("DGEN", PartKind::Diode),
            ("QGEN_N", PartKind::Npn),
            ("QGEN_P", PartKind::Pnp)
        ]
    );
    let d = &s.entries[0];
    assert!(
        d.params
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("bv") && v == "100")
    );
    Ok(())
}

#[test]
fn refuses_files_that_run_commands_and_lists_missing_parts() -> Result<(), ModelError> {
    let text = ".subckt amp a b\nX1 a b inner\n.ends\n.control\nshell rm -rf /\n.endc\n";
    let s = inspect_model_text("bad.lib", text)?;
    assert!(!s.is_safe());
    assert!(s.issues.iter().any(|i| i.code == "runs_commands"));
    assert_eq!(s.entries[0].missing, ["inner"]);
    // A file that was cut off would swallow the rest of any netlist that carries it.
    let cut = inspect_model_text("cut.lib", ".subckt amp a b\nR1 a b 1k\n")?;
    assert!(!cut.is_safe() && cut.issues.iter().any(|i| i.code == "missing_ends"));
    assert!(matches!(
        inspect_model_text("x", "* only a comment\n"),
        Err(ModelError::Empty(_))
    ));
    Ok(())
}
