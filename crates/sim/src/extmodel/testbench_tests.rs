// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::extmodel::inspect_model_text;

const OPAMP: &str = include_str!("../../tests/fixtures/extmodel/vendor_opamp.lib");

#[test]
fn reads_spice_numbers() {
    assert_eq!(parse_spice_number("4.7k"), Some(4700.0));
    assert_eq!(parse_spice_number("1MEG"), Some(1e6));
    assert_eq!(parse_spice_number("10uF"), Some(10e-6));
    assert_eq!(parse_spice_number("-2.5e-3"), Some(-2.5e-3));
    assert_eq!(parse_spice_number("{3}"), Some(3.0));
    assert_eq!(parse_spice_number("abc"), None);
}

#[test]
fn opamp_bench_is_a_follower_with_no_control_block() -> Result<(), ModelError> {
    let s = inspect_model_text("o.lib", OPAMP)?;
    let bench = build_testbench(&s.entries[0], OPAMP, None)?;
    let deck = bench.deck.to_ascii_lowercase();
    assert!(deck.contains(".tran"));
    assert!(!deck.contains(".control"));
    assert!(deck.contains("x1 "));
    assert!(
        bench
            .checks
            .iter()
            .any(|c| matches!(c, Check::Tracks { .. }))
    );
    // A pin count that does not match is refused, not guessed.
    assert!(build_testbench(&s.entries[0], OPAMP, Some(&[PinRole::Output])).is_err());
    Ok(())
}

#[test]
fn judging_reports_log_errors_and_missing_results() {
    let bench = TestBench {
        deck: String::new(),
        part_kind: PartKind::Diode,
        description: String::new(),
        checks: Vec::new(),
    };
    let v = judge(
        &bench,
        None,
        "Error: unknown subckt foo\nWarning: model parameter ignored\n",
    );
    assert!(!v.passed);
    assert_eq!(v.errors.len(), 1);
    assert_eq!(v.warnings.len(), 1);
    assert!(
        v.checks
            .iter()
            .any(|c| c.name == "simulation ran" && !c.passed)
    );
}
