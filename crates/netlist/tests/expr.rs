// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_netlist::expr` through the public API.

use ferroschem_netlist::expr::eval_expr;

#[test]
fn evaluates_sky130_mosfet_constant_expressions() {
    assert_eq!(
        eval_expr("ad=expr('int((1 + 1)/2) * 1 / 1 * 0.29')"),
        "ad=0.29"
    );
    assert_eq!(
        eval_expr("pd=expr('2*int((1 + 1)/2) * (1 / 1 + 0.29)')"),
        "pd=2.58"
    );
    assert_eq!(
        eval_expr("ad=expr('int((2 + 1)/2) * 0.5 / 2 * 0.29')"),
        "ad=0.0725"
    );
    assert_eq!(eval_expr("nrd=expr('0.29 / 1 ')"), "nrd=0.29");
}

#[test]
fn strips_expr_wrapper_when_symbolic_parameters_remain() {
    assert_eq!(
        eval_expr("ad=expr('int((1 + 1)/2) * W_N / 1 * 0.29')"),
        "ad='int((1 + 1)/2) * W_N / 1 * 0.29'"
    );
    assert_eq!(
        eval_expr("ad=expr(3*xa) pd=expr(2*(3+xa))"),
        "ad=3*xa pd=2*(3+xa)"
    );
}

#[test]
fn supports_engineering_units_functions_ternary_and_precedence() {
    assert_eq!(eval_expr("expr(1k + 500)"), "1500");
    assert_eq!(eval_expr("expr(2meg * 1u)"), "2");
    assert_eq!(eval_expr("expr(1.5e-3 * 2k)"), "3");
    assert_eq!(eval_expr("expr_eng(4700)"), "4.7k");
    assert_eq!(eval_expr("expr_eng4(0.0000012346)"), "1.235u");
    assert_eq!(eval_expr("expr(int(-1.7))"), "-1");
    assert_eq!(eval_expr("expr(sqrt(16) + round1(1.26))"), "5.3");
    assert_eq!(eval_expr("expr(log(100) + round(ln(e)))"), "3");
    assert_eq!(eval_expr("expr(2 > 1 ? 10 : 20)"), "10");
    assert_eq!(eval_expr("expr(2 == 3 ? 10 : 20)"), "20");
    assert_eq!(eval_expr("expr(-2^2)"), "-4");
    assert_eq!(eval_expr("expr(2^3^2)"), "512");
    assert_eq!(eval_expr("expr(10 % 3)"), "1");
}

#[test]
fn falls_back_safely_on_div_by_zero_and_deep_nesting() {
    assert_eq!(eval_expr("x=expr(1 / 0)"), "x=1 / 0");
    let deep = format!("expr({}1{})", "(".repeat(80), ")".repeat(80));
    let stripped = eval_expr(&deep);
    assert!(!stripped.contains("expr("));
    assert!(stripped.contains('1'));
}

#[test]
fn ignores_non_expr_identifiers_and_unclosed_parens() {
    assert_eq!(eval_expr("my_expr(1+1)"), "my_expr(1+1)");
    assert_eq!(eval_expr("expr(1+1"), "expr(1+1");
}
