// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_script::tcl::expr_eval` through the public API.

#![cfg(feature = "compat-xschem")]

use lunarschem_script::tcl::expr::{ExprValue, eval_expr, eval_expr_with_vars};
use lunarschem_script::{ScriptError, ScriptLimits};

#[test]
fn evaluates_sky130_and_ihp_geometry_expressions() {
    // Sky130 MOSFET ad/pd formulas with nf=1, W=1
    assert_eq!(
        eval_expr("int((1 + 1)/2) * 1 / 1 * 0.29"),
        Ok(ExprValue::Float(0.29))
    );
    assert_eq!(
        eval_expr("2 * int((1 + 1)/2) * (1 / 1 + 0.29)"),
        Ok(ExprValue::Float(2.58))
    );
    // IHP parallel sheet/contact resistance style math
    let Ok(val_res) = eval_expr("1.0 / (1.0 / (9.8e-10 / (2 * 5)) + 1.0 / 120.0)") else {
        assert!(eval_expr("1.0 / (1.0 / (9.8e-10 / (2 * 5)) + 1.0 / 120.0)").is_ok());
        return;
    };
    let Ok(val) = val_res.as_f64() else {
        assert!(val_res.as_f64().is_ok());
        return;
    };
    assert!(val > 0.0 && val.is_finite());
}

#[test]
fn honors_tcl_operator_precedence_and_short_circuiting() {
    assert_eq!(eval_expr("-2 ** 2"), Ok(ExprValue::Int(-4)));
    assert_eq!(eval_expr("2 ** 3 ** 2"), Ok(ExprValue::Int(512)));
    assert_eq!(eval_expr("1 + 2 * 3 << 1"), Ok(ExprValue::Int(14)));
    assert_eq!(eval_expr("-3 / 2"), Ok(ExprValue::Int(-2)));
    assert_eq!(eval_expr("-3 % 2"), Ok(ExprValue::Int(1)));
    assert_eq!(eval_expr("\"sky130\" eq \"sky130\""), Ok(ExprValue::Int(1)));
    assert_eq!(eval_expr("{abc} ne {def}"), Ok(ExprValue::Int(1)));

    // Short-circuit prevents divide-by-zero and missing variable reads.
    assert_eq!(eval_expr("0 && (1 / 0)"), Ok(ExprValue::Int(0)));
    assert_eq!(eval_expr("1 || (1 / 0)"), Ok(ExprValue::Int(1)));
    assert_eq!(eval_expr("1 ? 42 : $missing_var"), Ok(ExprValue::Int(42)));
}

#[test]
fn resolves_variables_and_enforces_safety_caps() {
    let limits = ScriptLimits::default();
    let res = eval_expr_with_vars("$W * $env(MULT) + ${L}", &limits, &mut |name, idx| match (
        name, idx,
    ) {
        ("W", None) => Some("2.5".into()),
        ("env", Some("MULT")) => Some("4".into()),
        ("L", None) => Some("0.15".into()),
        _ => None,
    });
    let Ok(val) = res else {
        assert!(res.is_ok());
        return;
    };
    let Ok(f) = val.as_f64() else {
        assert!(val.as_f64().is_ok());
        return;
    };
    assert!((f - 10.15).abs() < 1e-12);

    assert!(matches!(eval_expr("1 / 0"), Err(ScriptError::DivideByZero)));

    let tight = ScriptLimits {
        max_nesting_depth: 3,
        max_expr_tokens: 12,
        ..ScriptLimits::default()
    };
    assert!(matches!(
        eval_expr_with_vars("((((1))))", &tight, &mut |_, _| None),
        Err(ScriptError::LimitExceeded(_))
    ));
    assert!(matches!(
        eval_expr_with_vars("1 + 2 + 3 + 4 + 5 + 6 + 7", &tight, &mut |_, _| None),
        Err(ScriptError::LimitExceeded(_))
    ));
}
