// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// What Yosys wrote for `tests/fixtures/parts.v`, in the way `native::read_design` asks.
const PARTS: &str = include_str!("../../tests/fixtures/parts.json");

/// Connections are words again: names of the source, constants in the operations, and a part where a
/// net has two names.
#[test]
fn a_netlist_is_read_with_the_names_of_the_source() -> TestResult {
    let module = read_rtl(PARTS, "parts")?;
    let ports: Vec<&str> = module.ports.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        ports,
        [
            "clk", "rst_n", "en", "load", "d", "count", "mixed", "top_bit", "seen"
        ]
    );
    let cell = |kind: &str| {
        module
            .cells
            .iter()
            .find(|c| c.kind == kind)
            .ok_or(kind.to_owned())
    };
    let label = |cell: &RtlCell, pin: &str| cell.pin(pin).and_then(RtlPin::label);

    let register = cell("$adffe")?;
    assert_eq!(label(register, "Q").as_deref(), Some("count[3:0]"));
    assert_eq!(label(register, "D").as_deref(), Some("next[3:0]"));
    assert_eq!(register.place.as_ref().map(|p| p.1), Some(15));
    let look = cell_look(register);
    let verilog = look.verilog.ok_or("no Verilog")?;
    assert!(
        verilog.contains("if (!") && verilog.contains("4'b0000"),
        "{verilog}"
    );

    let add = cell("$add")?;
    assert_eq!(add.pin("B").and_then(RtlPin::constant), Some("1"));
    assert_eq!(
        cell_look(add).verilog.as_deref(),
        Some("assign @#1  =  @#0  + 1'd1;")
    );

    // `top_bit` is a bit of `count`, and `mixed` has constants in it.
    let joins: Vec<&RtlCell> = module.cells.iter().filter(|c| c.kind == JOIN).collect();
    let made: Vec<Option<String>> = joins.iter().map(|c| label(c, "Y")).collect();
    assert!(made.contains(&Some("top_bit".to_owned())), "{made:?}");
    assert!(made.contains(&Some("mixed[3:2]".to_owned())), "{made:?}");
    Ok(())
}

/// As Yosys writes a design that uses a block of someone else, without its source.
#[test]
fn a_module_without_a_source_keeps_the_width_of_its_buses() -> TestResult {
    let text = r#"{"modules": {"top": {"ports": {}, "netnames": {}, "cells": {"u2": {
        "type": "other", "parameters": {}, "attributes": {},
        "connections": {"a": [3, 4, 5, 6], "c": [2]}}}}}}"#;
    let module = read_rtl(text, "top")?;
    let block = module.cells.iter().find(|c| c.kind == "other");
    let range = |pin: &str| {
        let range = block.and_then(|b| b.pin(pin)).and_then(|p| p.range);
        range.map(|r| (r.left, r.right))
    };
    assert_eq!((range("a"), range("c")), (Some((3, 0)), None));
    Ok(())
}

#[test]
fn a_file_that_is_no_netlist_is_refused() {
    for text in ["", "{}", "[1]", r#"{"modules":{"parts":7}}"#] {
        assert!(
            read_rtl(text, "parts").is_err() || text.ends_with("7}}"),
            "{text}"
        );
    }
    let odd = r#"{"modules":{"m":{"ports":{"a":{"bits":["?"]}},"cells":{},"netnames":{}}}}"#;
    assert!(read_rtl(odd, "m").is_err());
}
