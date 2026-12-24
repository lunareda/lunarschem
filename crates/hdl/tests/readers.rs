// SPDX-License-Identifier: GPL-3.0-or-later
//! Header readers and simulator diagnostics, checked on the phase 0 test designs and on
//! logs captured from Icarus Verilog 12, Verilator 5.020 and GHDL 4.1.

use std::collections::HashMap;

use ferroschem_hdl::{
    HdlError, HdlLanguage, PortDir, Severity, Simulator, VerilogReadOptions, parse_diagnostics,
    read_hdl_modules, read_verilog_modules, read_vhdl_entities,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{FIXTURES}/{name}")).unwrap_or_default()
}

#[test]
fn reads_the_counter_in_both_languages_and_spots_testbenches() {
    let options = VerilogReadOptions::default();
    for (file, language) in [
        ("counter.v", HdlLanguage::Verilog),
        ("counter.vhd", HdlLanguage::Vhdl),
    ] {
        let modules = read_hdl_modules(file, &fixture(file), &options).unwrap_or_default();
        assert_eq!(modules.len(), 1, "{file}");
        let counter = &modules[0];
        assert_eq!(counter.name, "counter");
        assert_eq!(counter.language, language);
        assert!(!counter.is_testbench_like);
        let names: Vec<_> = counter.ports.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["clk", "rst", "en", "q"], "{file}");
        let q = counter.port("q").map(|p| (p.dir, p.width()));
        assert_eq!(q, Some((PortDir::Out, Some(4))), "{file}");
        assert_eq!(counter.port("clk").and_then(|p| p.width()), Some(1));
        assert_eq!(counter.params.len(), 1);
        assert_eq!(counter.params[0].default, "4");
    }
    for file in ["tb_counter.v", "tb_counter.vhd"] {
        let modules = read_hdl_modules(file, &fixture(file), &options).unwrap_or_default();
        assert!(modules.iter().all(|m| m.is_testbench_like), "{file}");
    }
    assert!(matches!(
        read_hdl_modules("notes.txt", "", &options),
        Err(HdlError::Invalid(_))
    ));
}

#[test]
fn verilog_reader_handles_macros_includes_and_older_headers() {
    let source = r#"
`include "widths.vh"
`define HAS_EN
// module fake(input x); in a comment is not a module
module old_style (a, b, y, en);
  parameter N = `BUS;
  input [N-1:0] a, b;
  output reg [$clog2(N):0] y;
`ifdef HAS_EN
  input en;
`else
  input disabled;
`endif
  function [3:0] f; input x; f = x; endfunction
endmodule
module wide #(parameter W = 8, parameter D = W * 2) (input logic [D-1:0] din, inout [0:W/2-1] io);
endmodule
"#;
    let include = |name: &str| (name == "widths.vh").then(|| "`define BUS 16\n".to_owned());
    let options = VerilogReadOptions {
        defines: HashMap::new(),
        include: Some(&include),
        language: Some(HdlLanguage::SystemVerilog),
    };
    let modules = read_verilog_modules(source, &options).unwrap_or_default();
    let names: Vec<_> = modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["old_style", "wide"]);

    let old = &modules[0];
    let ports: Vec<_> = old
        .ports
        .iter()
        .map(|p| (p.name.as_str(), p.dir, p.width()))
        .collect();
    assert_eq!(
        ports,
        [
            ("a", PortDir::In, Some(16)),
            ("b", PortDir::In, Some(16)),
            ("y", PortDir::Out, Some(5)),
            ("en", PortDir::In, Some(1)),
        ]
    );
    assert_eq!(old.language, HdlLanguage::SystemVerilog);

    let wide = &modules[1];
    assert_eq!(wide.port("din").and_then(|p| p.width()), Some(16));
    let io = wide.port("io").map(|p| (p.dir, p.width()));
    assert_eq!(io, Some((PortDir::InOut, Some(4))));
}

#[test]
fn vhdl_reader_handles_generics_ranges_and_other_types() {
    let source = r#"
library ieee; use ieee.std_logic_1164.all;
-- entity commented_out is end;
entity Mixed is
  generic (Bits : positive := 6; NAME : string := "x");
  port (
    D_in   : in  STD_LOGIC_VECTOR(bits - 1 downto 0);
    up     : in  std_logic_vector(0 to 2);
    count  : buffer unsigned(BITS downto 1);
    level  : out real;
    bus_io : inout std_ulogic_vector;
    done   : out bit
  );
end Mixed;
"#;
    let entities = read_vhdl_entities(source).unwrap_or_default();
    assert_eq!(entities.len(), 1);
    let mixed = &entities[0];
    assert_eq!(mixed.name, "Mixed");
    assert_eq!(mixed.params.len(), 2);
    let widths: Vec<_> = mixed
        .ports
        .iter()
        .map(|p| (p.name.as_str(), p.dir, p.width(), p.is_logic))
        .collect();
    assert_eq!(widths[0], ("D_in", PortDir::In, Some(6), true));
    assert_eq!(widths[1], ("up", PortDir::In, Some(3), true));
    assert_eq!(widths[2], ("count", PortDir::Out, Some(6), true));
    assert!(!widths[3].3, "a real port is not a logic port");
    assert_eq!(mixed.port("bus_io").map(|p| p.width()), Some(None));
    assert_eq!(widths[5], ("done", PortDir::Out, Some(1), true));
    // VHDL names ignore case.
    assert!(mixed.port("d_IN").is_some());
}

#[test]
fn readers_refuse_unsupported_and_hostile_input() {
    let options = VerilogReadOptions::default();
    let bad = [
        "module m(my_if.master bus); endmodule",
        "module m(.a(x)); input x; endmodule",
        "`include \"missing.vh\"\nmodule m; endmodule",
        "module m(input [(((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((1:0] a); endmodule",
    ];
    for text in bad {
        let result = read_verilog_modules(text, &options);
        match result {
            Err(_) => {}
            // A range too deep to evaluate is kept as text with no width, never a crash.
            Ok(modules) => assert!(
                modules
                    .iter()
                    .all(|m| m.ports.iter().all(|p| p.width().is_none()))
            ),
        }
    }
    // An include that includes itself stops at the depth cap.
    let looping = |_: &str| Some("`include \"self.vh\"\n".to_owned());
    let options = VerilogReadOptions {
        include: Some(&looping),
        ..VerilogReadOptions::default()
    };
    assert!(read_verilog_modules("`include \"self.vh\"", &options).is_err());
    assert!(read_vhdl_entities("entity e is port (l : linkage bit); end;").is_err());
    let huge = "x".repeat(ferroschem_hdl::MAX_SOURCE_BYTES + 1);
    assert!(matches!(
        read_vhdl_entities(&huge),
        Err(HdlError::TooLarge(_))
    ));
    let ports = (0..=ferroschem_hdl::MAX_PORTS)
        .map(|i| format!("input p{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let many = format!("module m({ports}); endmodule");
    assert!(matches!(
        read_verilog_modules(&many, &VerilogReadOptions::default()),
        Err(HdlError::TooLarge(_))
    ));
}

#[test]
fn diagnostics_from_each_simulator_share_one_shape() {
    let icarus = parse_diagnostics(Simulator::Icarus, &fixture("icarus.log"));
    assert_eq!(icarus.len(), 2);
    assert!(icarus.iter().all(|d| d.severity == Severity::Error));
    assert_eq!(
        (icarus[1].file.as_deref(), icarus[1].line),
        (Some("bad.v"), Some(2))
    );
    assert_eq!(icarus[1].message, "Syntax error in continuous assignment");

    let verilator = parse_diagnostics(Simulator::Verilator, &fixture("verilator.log"));
    let summary: Vec<_> = verilator
        .iter()
        .map(|d| (d.severity, d.line, d.column, d.code.as_deref()))
        .collect();
    assert_eq!(
        summary,
        [
            (Severity::Error, Some(2), Some(14), None),
            (Severity::Warning, Some(2), Some(12), Some("WIDTHTRUNC")),
            (Severity::Warning, Some(1), Some(30), Some("UNUSEDSIGNAL")),
        ]
    );

    let ghdl = parse_diagnostics(Simulator::Ghdl, &fixture("ghdl.log"));
    let summary: Vec<_> = ghdl
        .iter()
        .map(|d| (d.file.as_deref(), d.severity, d.line, d.column))
        .collect();
    assert_eq!(
        summary,
        [
            (Some("bad.vhd"), Severity::Error, Some(1), Some(32)),
            (Some("tb_counter.vhd"), Severity::Note, Some(26), Some(5)),
            (Some("assert.vhd"), Severity::Error, Some(4), Some(5)),
        ]
    );
    assert_eq!(ghdl[0].message, "missing \";\" at end of port clause");

    // What a running testbench reports itself: a failed check must not pass for a clean run.
    for (simulator, log) in [
        (
            Simulator::Icarus,
            "ERROR: tb/tb.v:23: count is 20\n       Time: 120  Scope: tb\n",
        ),
        (
            Simulator::Verilator,
            "[120000] %Error: tb/tb.v:23: count is 20\n",
        ),
    ] {
        let found = parse_diagnostics(simulator, log);
        assert_eq!(found.len(), 1, "{found:?}");
        let error = &found[0];
        assert_eq!(error.severity, Severity::Error);
        assert_eq!(
            (error.file.as_deref(), error.line),
            (Some("tb/tb.v"), Some(23))
        );
        assert_eq!(error.message, "count is 20");
    }

    // A flood stays bounded, and a Windows path keeps its drive letter.
    let flood = "C:\\work\\a.v:3: error: x\n".repeat(ferroschem_hdl::MAX_DIAGNOSTICS + 50);
    let capped = parse_diagnostics(Simulator::Icarus, &flood);
    assert_eq!(capped.len(), ferroschem_hdl::MAX_DIAGNOSTICS);
    assert_eq!(capped[0].file.as_deref(), Some("C:\\work\\a.v"));
    assert_eq!(Simulator::from_id("IVERILOG"), Some(Simulator::Icarus));
}

/// GHDL wraps its FST files in gzip, and their waveforms were read as VCD.
#[test]
fn a_waveform_is_known_by_its_first_bytes() {
    let sniff = ferroschem_hdl::DumpFormat::sniff;
    assert_eq!(sniff(&[0, 0, 0]), Some(ferroschem_hdl::DumpFormat::Fst));
    assert_eq!(sniff(&[254, 0, 0]), Some(ferroschem_hdl::DumpFormat::Fst));
    assert_eq!(sniff(b"\n$date"), Some(ferroschem_hdl::DumpFormat::Vcd));
    assert_eq!(sniff(b"text"), None);
}
