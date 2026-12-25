// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for symbols made from module and entity headers.

use super::*;
use crate::{VerilogReadOptions, read_hdl_modules};

fn module(path: &str, text: &str) -> HdlModule {
    read_hdl_modules(path, text, &VerilogReadOptions::default())
        .ok()
        .and_then(|m| m.into_iter().next())
        .unwrap_or_else(|| HdlModule {
            name: String::new(),
            language: HdlLanguage::Verilog,
            ports: Vec::new(),
            params: Vec::new(),
            line: 0,
            is_testbench_like: true,
        })
}

fn pins(fsym: &str) -> Vec<(String, String)> {
    fsym.lines()
        .filter_map(|l| l.trim().strip_prefix("(pin \""))
        .filter_map(|rest| {
            let (name, rest) = rest.split_once('"')?;
            let dir = rest.split("(dir ").nth(1)?.split(')').next()?;
            Some((name.to_owned(), dir.to_owned()))
        })
        .collect()
}

#[test]
fn verilog_ports_become_pins_on_their_sides() -> Result<(), HdlError> {
    let m = module(
        "rtl/counter.v",
        "module counter #(parameter WIDTH = 8) (input clk, input rst_n,\n  output reg [WIDTH-1:0] q, inout sda);\nendmodule\n",
    );
    let fsym = generate_hdl_fsym(&m, &["rtl/counter.v", "my rtl/50%.v"], &[])?;
    assert_eq!(
        pins(&fsym),
        [
            ("clk".to_owned(), "in".to_owned()),
            ("rst_n".to_owned(), "in".to_owned()),
            ("q[7:0]".to_owned(), "out".to_owned()),
            ("sda".to_owned(), "inout".to_owned()),
        ]
    );
    assert!(fsym.contains("(prop \"type\" \"hdl\")"));
    assert!(fsym.contains("(prop \"hdl_module\" \"counter\")"));
    // The names of files are apart at spaces, so one in a name is written in another way.
    let line = fsym
        .lines()
        .find_map(|l| l.trim().strip_prefix("(prop \"hdl_sources\" \""));
    let files = line
        .and_then(|l| l.strip_suffix("\")"))
        .map(ferroschem_core::file_list);
    assert_eq!(files.unwrap_or_default(), ["rtl/counter.v", "my rtl/50%.v"]);
    assert!(fsym.contains("(prop \"template\" \"name=U1 WIDTH=8\")"));
    // Inputs left of the body, outputs right, the inout below it.
    assert!(fsym.contains("(pin \"clk\" (dir in) (at -"));
    assert!(fsym.contains("(pin \"q[7:0]\" (dir out) (at "));
    assert!(!fsym.contains("(pin \"q[7:0]\" (dir out) (at -"));
    assert_eq!(hdl_symbol_file_name("counter"), "counter.fsym");
    Ok(())
}

#[test]
fn vhdl_vectors_become_bus_pins() -> Result<(), HdlError> {
    let m = module(
        "rtl/reg8.vhd",
        "library ieee; use ieee.std_logic_1164.all;\nentity reg8 is\n  port (clk : in std_logic; d : in std_logic_vector(7 downto 0);\n        q : out std_logic_vector(7 downto 0));\nend entity;\n",
    );
    let fsym = generate_hdl_fsym(&m, &["rtl/reg8.vhd"], &[])?;
    let names: Vec<String> = pins(&fsym).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["clk", "d[7:0]", "q[7:0]"]);
    assert!(fsym.contains("(prop \"hdl_language\" \"vhdl\")"));
    Ok(())
}

#[test]
fn ports_that_cannot_be_pins_are_refused() {
    let unknown = module(
        "a.v",
        "module a #(parameter W) (input [W-1:0] d);\nendmodule\n",
    );
    assert!(generate_hdl_fsym(&unknown, &["a.v"], &[]).is_err());
    let record = module("b.vhd", "entity b is port (n : in integer); end entity;\n");
    let error = generate_hdl_fsym(&record, &["b.vhd"], &[])
        .err()
        .map(|e| e.to_string());
    assert!(error.is_some_and(|e| e.contains("`n`")), "{record:?}");
}
