// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lua` that use its private items.

use super::*;

#[test]
fn evaluates_multispan_lua_inline_with_shortcuts_tables_and_spice_brackets() {
    let mut pdk_vars = BTreeMap::new();
    pdk_vars.insert("CORNER".into(), "tt".into());

    let mut props = BTreeMap::new();
    props.insert("W".into(), "2.0".into());
    props.insert("L".into(), "0.15".into());
    props.insert("R_STR".into(), "10k".into());
    props.insert("math".into(), "ignored_shadow".into());

    let ctx = LuaInlineContext {
        props,
        pdk_vars: &pdk_vars,
        schematic_name: Some("top.lsch"),
        symbol_name: Some("nfet.lsym"),
        hier_path: "x1.",
    };
    let limits = ScriptLimits::default();

    assert!(contains_lua_eval("W=lua(W * 2)"));
    assert!(!contains_lua_eval("my_lua(1 + 1)"));

    let out = expand_lua_spans(
        "X1 BUS[3:0] W=lua(to_eng(W * 1e-6)) R=lua(to_eng(from_eng(R_STR) * 2)) corner=lua(pdk.CORNER) hi=lua(local a = tonumber(props.W); return a + 3) parens=lua(\"(ok)\")",
        &ctx,
        &limits,
    );
    assert_eq!(
        out,
        Ok("X1 BUS[3:0] W=2u R=20k corner=tt hi=5 parens=(ok)".to_owned())
    );
    // `math` prop did not shadow `math` stdlib:
    assert_eq!(
        expand_lua_spans("sq=lua(math.floor(W * 1.5))", &ctx, &limits),
        Ok("sq=3".to_owned())
    );

    let too_many_spans = "lua(1)".repeat(MAX_INLINE_LUA_SPANS + 1);
    assert!(matches!(
        expand_lua_spans(&too_many_spans, &ctx, &limits),
        Err(ScriptError::LimitExceeded(_))
    ));
}
