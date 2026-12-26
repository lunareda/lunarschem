// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_script::tcl::parser` through the public API.

#![cfg(feature = "compat-xschem")]

use lunarschem_script::tcl::parser::{
    VarRef, Word, WordPart, parse_script, parse_script_with_limits,
};
use lunarschem_script::{ScriptError, ScriptLimits};

#[test]
fn parses_xschemrc_commands_comments_and_nested_substitutions() {
    let src = r#"
# Comment line \
continued comment
set XSCHEM_LIBRARY_PATH {}
append XSCHEM_LIBRARY_PATH :${XSCHEM_SHAREDIR}/xschem_library/devices
append XSCHEM_LIBRARY_PATH :[file dirname [file normalize [info script]]]
set dircolor(sky130_fd_pr$) blue
if { [info exists ::env(XSCHEM_USER_LIBRARY_PATH)] } {
    append XSCHEM_LIBRARY_PATH :$env(XSCHEM_USER_LIBRARY_PATH)
}
"#;
    let Ok(script) = parse_script(src) else {
        assert!(parse_script(src).is_ok());
        return;
    };
    assert_eq!(script.commands.len(), 5);
    assert_eq!(
        script.commands[0].words,
        vec![
            Word::Parts(vec![WordPart::Literal("set".into())]),
            Word::Parts(vec![WordPart::Literal("XSCHEM_LIBRARY_PATH".into())]),
            Word::Braced(String::new()),
        ]
    );
    assert_eq!(
        script.commands[1].words[2],
        Word::Parts(vec![
            WordPart::Literal(":".into()),
            WordPart::Var(VarRef {
                name: "XSCHEM_SHAREDIR".into(),
                index: None
            }),
            WordPart::Literal("/xschem_library/devices".into()),
        ])
    );
    assert!(matches!(
        &script.commands[2].words[2],
        Word::Parts(parts) if parts.first() == Some(&WordPart::Literal(":".into()))
            && matches!(parts.get(1), Some(WordPart::CommandSub(_)))
    ));
}

#[test]
fn parses_sky130_tcleval_and_escaped_brackets() {
    let src =
        r#"R=[to_eng [ev { 0.125 * @L / @W / @mult }]]; append txt "gm=[to_eng $devpath\[gm\]]\n""#;
    let Ok(script) = parse_script(src) else {
        assert!(parse_script(src).is_ok());
        return;
    };
    assert_eq!(script.commands.len(), 2);
    assert_eq!(script.commands[0].words.len(), 1);
    assert!(matches!(
        &script.commands[1].words[2],
        Word::Parts(parts) if parts.first() == Some(&WordPart::Literal("gm=".into()))
            && matches!(parts.get(1), Some(WordPart::CommandSub(_)))
            && parts.get(2) == Some(&WordPart::Literal("\n".into()))
    ));
}

#[test]
fn parses_array_var_with_dynamic_index_and_line_continuations() {
    let src = "set x $arr($k) \\\n  [expr {$a + 1}]";
    let Ok(script) = parse_script(src) else {
        assert!(parse_script(src).is_ok());
        return;
    };
    assert_eq!(script.commands.len(), 1);
    assert_eq!(script.commands[0].words.len(), 4);
    assert_eq!(
        script.commands[0].words[2],
        Word::Parts(vec![WordPart::Var(VarRef {
            name: "arr".into(),
            index: Some(vec![WordPart::Var(VarRef {
                name: "k".into(),
                index: None,
            })]),
        })])
    );
}

#[test]
fn rejects_unclosed_delimiters_and_excessive_nesting() {
    assert!(matches!(
        parse_script("set a {unclosed"),
        Err(ScriptError::Syntax { .. })
    ));
    assert!(matches!(
        parse_script("set a \"unclosed"),
        Err(ScriptError::Syntax { .. })
    ));
    assert!(matches!(
        parse_script("set a [expr 1"),
        Err(ScriptError::Syntax { .. })
    ));
    assert!(matches!(
        parse_script("set a {foo}bar"),
        Err(ScriptError::Syntax { .. })
    ));

    let tight = ScriptLimits {
        max_nesting_depth: 2,
        ..ScriptLimits::default()
    };
    assert!(matches!(
        parse_script_with_limits("[a [b [c]]]", &tight),
        Err(ScriptError::LimitExceeded(_))
    ));
}
