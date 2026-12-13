// SPDX-License-Identifier: GPL-3.0-or-later
use ferroschem_sim::behavioral::*;
#[allow(unused_imports)]
use ferroschem_sim::*;

#[test]
fn validates_multiline_bsource_and_extracts_nodes_and_params() {
    let expr = "* nonlinear gain\nV = {gain} * tanh(\n+ (V(inp, inm) - {voff}) / 0.25\n+ )";
    let res = validate_bsource_expr(expr);
    assert!(res.valid, "unexpected diagnostics: {:?}", res.diagnostics);
    assert_eq!(res.kind, Some(BehavioralKind::Voltage));
    assert_eq!(res.referenced_nodes, vec!["inm", "inp"]);
    assert_eq!(res.referenced_params, vec!["gain", "voff"]);
    assert_eq!(
        res.normalized_spice,
        "V = {gain} * tanh(\n+ (V(inp, inm) - {voff}) / 0.25\n+ )"
    );
}

#[test]
fn rejects_unbalanced_parens_missing_lhs_empty_probe_and_shell_escapes() {
    let missing_lhs = validate_bsource_expr("tanh(V(in))");
    assert!(!missing_lhs.valid);

    let unbalanced = validate_bsource_expr("V = 2 * (V(in) + 1");
    assert!(!unbalanced.valid);

    let empty_probe = validate_bsource_expr("V = V() + 1");
    assert!(!empty_probe.valid);

    let unsafe_expr = validate_bsource_expr("V = 1\n.control\nshell rm -rf /\n.endc");
    assert!(!unsafe_expr.valid);
}

#[test]
fn validates_presets_and_deck_b_cards_with_continuations() {
    for preset in behavioral_presets() {
        let res = validate_bsource_expr(preset.func);
        assert!(
            res.valid,
            "preset {} failed validation: {:?}",
            preset.id, res.diagnostics
        );
    }

    let good_deck = "* test\nB1 out 0 V = 1.65 + 1.65 * tanh(\n+ 5 * V(in, ref))\n.op\n.end\n";
    assert!(validate_deck_behavioral_lines(good_deck).is_empty());

    let bad_deck = "* test\nB1 out 0 V = (V(in) + 1\n.op\n.end\n";
    let diags = validate_deck_behavioral_lines(bad_deck);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].severity, "error");
    assert_eq!(diags[0].line, Some(2));
}

#[test]
fn handles_titles_hierarchical_nodes_comments_braced_exprs_and_invalid_probes() {
    // Line 1 title starting with B must not be flagged as a B-source card.
    let titled = "Bandgap Reference Circuit\nB1 out 0 V = V(x1.end) + V(pll.control_v) ; gain stage\n.op\n.end\n";
    assert!(validate_deck_behavioral_lines(titled).is_empty());

    let braced = validate_bsource_expr("V = '{gain} * tanh(5 * V(in))'");
    assert!(braced.valid, "diagnostics: {:?}", braced.diagnostics);
    assert_eq!(braced.referenced_nodes, vec!["in"]);
    assert_eq!(braced.referenced_params, vec!["gain"]);

    let bad_comma = validate_bsource_expr("V = V(a, )");
    assert!(!bad_comma.valid);
}
