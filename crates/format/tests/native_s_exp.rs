// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_format::native::s_exp` through the public API.

use ferroschem_format::native::s_exp::{SExp, parse_s_exp, parse_s_exp_with_limits};
use ferroschem_format::{FormatError, ParseLimits};

#[test]
fn parses_and_queries_nested_s_expression() -> Result<(), FormatError> {
    let input = r#"
            ; FerroSchem symbol preview
            (ferroschem_sym
              (version 1) ; schema version
              (pin "P" (dir inout) (at 0 -30))
              (line (layer symbol_body) (from 0 20) (to 0 30)))
        "#;

    let root = parse_s_exp(input)?;
    let (head, children) = root
        .head_and_tail()
        .ok_or_else(|| FormatError::Syntax("expected list root".into()))?;
    assert_eq!(head, "ferroschem_sym");
    assert_eq!(children.len(), 3);

    let version = root
        .find_child("version")
        .ok_or_else(|| FormatError::Syntax("missing version".into()))?;
    assert_eq!(version.first().and_then(SExp::as_atom), Some("1"));

    let pin = root
        .find_child("pin")
        .ok_or_else(|| FormatError::Syntax("missing pin".into()))?;
    assert_eq!(pin.first().and_then(SExp::as_atom), Some("P"));
    assert!(pin[1].as_list().is_some());
    Ok(())
}

#[test]
fn round_trips_atoms_with_escapes_and_special_chars() -> Result<(), FormatError> {
    let s_exp = SExp::list(vec![
        SExp::atom("test"),
        SExp::atom(""),
        SExp::atom("plain_token"),
        SExp::atom("two words"),
        SExp::atom("line1\nline2\tindent"),
        SExp::atom(r#"quote "here" and \backslash"#),
        SExp::atom("(parens);comment"),
        SExp::list(vec![SExp::atom("empty_list"), SExp::list(vec![])]),
    ]);

    let text = s_exp.to_string();
    let reparsed = parse_s_exp(&text)?;
    assert_eq!(reparsed, s_exp);
    Ok(())
}

#[test]
fn enforces_parse_limits_and_rejects_malformed_input() {
    assert!(matches!(parse_s_exp(""), Err(FormatError::Syntax(_))));
    assert!(matches!(parse_s_exp(")"), Err(FormatError::Syntax(_))));
    assert!(matches!(parse_s_exp("(a (b)"), Err(FormatError::Syntax(_))));
    assert!(matches!(
        parse_s_exp("(a \"unclosed)"),
        Err(FormatError::Syntax(_))
    ));
    assert!(matches!(
        parse_s_exp("(a) trailing"),
        Err(FormatError::Syntax(_))
    ));

    let tight_depth = ParseLimits {
        max_nesting_depth: 2,
        ..ParseLimits::DEFAULT
    };
    assert!(parse_s_exp_with_limits("(a (b))", &tight_depth).is_ok());
    assert!(matches!(
        parse_s_exp_with_limits("(a (b (c)))", &tight_depth),
        Err(FormatError::Syntax(_))
    ));

    let tight_records = ParseLimits {
        max_records: 3,
        ..ParseLimits::DEFAULT
    };
    assert!(parse_s_exp_with_limits("(a b)", &tight_records).is_ok());
    assert!(matches!(
        parse_s_exp_with_limits("(a b c)", &tight_records),
        Err(FormatError::InputTooLarge { .. })
    ));
}
