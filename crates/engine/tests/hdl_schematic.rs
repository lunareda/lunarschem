// SPDX-License-Identifier: GPL-3.0-or-later
//! Digital blocks on a schematic: a symbol made from a module header, a schematic of such
//! blocks netlisted as structural Verilog, and that schematic run with the blocks' sources.
//! The run skips when Icarus Verilog is not installed.

use lunarschem_engine::Session;
use lunarschem_hdl::Simulator;
use lunarschem_hdl::native::{native_backends, skip_live_check};
use serde_json::{Value, json};

const COUNTER_V: &str = include_str!("../../hdl/tests/fixtures/counter.v");
const STIM_V: &str = "`timescale 1ns/1ps\nmodule stim (output reg clk, output reg rst, output reg en);\n  initial begin clk = 0; rst = 1; en = 1; #12 rst = 0; #200 $finish; end\n  always #5 clk = ~clk;\nendmodule\n";

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn files() -> Value {
    json!([
        { "path": "rtl/counter.v", "text": COUNTER_V },
        { "path": "rtl/stim.v", "text": STIM_V }
    ])
}

/// Where pin `name` of a symbol made by `hdl.symbol.generate` sits.
fn pin(symbol: &Value, name: &str) -> Result<(f64, f64), String> {
    symbol["pins"]
        .as_array()
        .and_then(|pins| pins.iter().find(|p| p["name"] == name))
        .and_then(|p| Some((p["at"][0].as_f64()?, p["at"][1].as_f64()?)))
        .ok_or_else(|| format!("no pin {name} in {symbol}"))
}

/// A stimulus block driving a counter block: `stim` at the origin, `counter` at x = 400.
fn schematic_session() -> Result<Session, Box<dyn std::error::Error>> {
    let mut s = Session::new();
    let stim = s.execute(
        "hdl.symbol.generate",
        &json!({ "files": files(), "module": "stim" }),
    )?;
    let counter = s.execute(
        "hdl.symbol.generate",
        &json!({ "files": files(), "module": "counter" }),
    )?;
    assert_eq!(counter["file_name"], "counter.lsym");
    assert_eq!(counter["registered"], true);
    let mut text = String::from(
        "v {xschem version=3.4.8}\nC {stim.lsym} 0 0 0 0 {name=U1}\nC {counter.lsym} 400 0 0 0 {name=U2 WIDTH=4}\n",
    );
    for net in ["clk", "rst", "en"] {
        let (x1, y1) = pin(&stim, net)?;
        let (x2, y2) = pin(&counter, net)?;
        text.push_str(&format!("N {x1} {y1} {} {y2} {{lab={net}}}\n", x2 + 400.0));
    }
    s.execute(
        "doc.load",
        &json!({ "name": "count_top.sch", "text": text }),
    )?;
    Ok(s)
}

#[test]
fn a_symbol_made_from_a_module_has_its_ports_as_pins() -> TestResult {
    let mut s = Session::new();
    let out = s.execute(
        "hdl.symbol.generate",
        &json!({ "files": files(), "module": "counter", "register": false }),
    )?;
    let names: Vec<&str> = out["pins"]
        .as_array()
        .map(|p| p.iter().filter_map(|p| p["name"].as_str()).collect())
        .unwrap_or_default();
    assert_eq!(names, ["clk", "rst", "en", "q[3:0]"]);
    assert_eq!(out["path"], "rtl/counter.v");
    assert_eq!(out["registered"], false);
    assert!(
        s.execute(
            "hdl.symbol.generate",
            &json!({ "files": files(), "module": "nope" })
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn a_schematic_of_blocks_netlists_and_stages_their_sources() -> TestResult {
    let mut s = schematic_session()?;
    let blocks = s.schematic_hdl_blocks();
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks.get(1).map(|b| b.module.as_str()), Some("counter"));

    let netlist = s.execute("netlist.verilog", &json!({ "top_name": "count_top" }))?;
    let text = netlist["verilog"].as_str().unwrap_or("");
    assert!(text.contains("counter"), "{text}");
    assert!(text.contains(".clk("), "{text}");

    let prepared = s.execute(
        "hdl.sim.prepare",
        &json!({ "files": files(), "schematic": true }),
    )?;
    assert_eq!(prepared["top"], "count_top", "{prepared}");
    let sources: Vec<&str> = prepared["sources"]
        .as_array()
        .map(|p| p.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    assert_eq!(
        sources,
        [
            "rtl/counter.v",
            "rtl/stim.v",
            "lunarschem_netlist/count_top.v"
        ]
    );

    // A block whose source is not given, with no project to read it from, says which file.
    let missing = s
        .execute("hdl.sim.prepare", &json!({ "schematic": true }))
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(missing.contains("rtl/counter.v"), "{missing}");
    Ok(())
}

#[test]
fn a_schematic_of_blocks_runs() -> TestResult {
    let icarus = native_backends()
        .iter()
        .any(|b| b.simulator() == Simulator::Icarus && b.version().is_ok());
    if !icarus {
        skip_live_check("Icarus Verilog is not installed", false)?;
        return Ok(());
    }
    let mut s = schematic_session()?;
    s.set_hdl_backends(native_backends());
    let run = s.execute(
        "hdl.sim.run",
        &json!({ "files": files(), "schematic": true, "dump": "vcd" }),
    )?;
    assert_eq!(run["ok"], true, "{run}");
    let groups = run["loaded"]["plots"][0]["digital"].to_string();
    assert!(groups.contains("count_top.U2"), "{groups}");
    Ok(())
}

const STIM_VHD: &str = "library ieee;\nuse ieee.std_logic_1164.all;\nentity stim is\n  port (clk : out std_logic; rst : out std_logic; en : out std_logic);\nend entity;\narchitecture sim of stim is\n  signal c : std_logic := '0';\nbegin\n  c <= not c after 5 ns;\n  clk <= c;\n  rst <= '1', '0' after 12 ns;\n  en <= '1';\nend architecture;\n";

#[test]
fn a_schematic_of_vhdl_blocks_runs_with_ghdl() -> TestResult {
    let ghdl = native_backends()
        .iter()
        .any(|b| b.simulator() == Simulator::Ghdl && b.version().is_ok());
    if !ghdl {
        skip_live_check("GHDL is not installed", false)?;
        return Ok(());
    }
    let vhdl_files = json!([
        { "path": "rtl/counter.vhd", "text": include_str!("../../hdl/tests/fixtures/counter.vhd") },
        { "path": "rtl/stim.vhd", "text": STIM_VHD }
    ]);
    let mut s = Session::new();
    s.set_hdl_backends(native_backends());
    let made = |s: &mut Session, module: &str| {
        s.execute(
            "hdl.symbol.generate",
            &json!({ "files": vhdl_files, "module": module }),
        )
    };
    let stim = made(&mut s, "stim")?;
    let counter = made(&mut s, "counter")?;
    let mut text = String::from(
        "v {xschem version=3.4.8}\nC {stim.lsym} 0 0 0 0 {name=U1}\nC {counter.lsym} 400 0 0 0 {name=U2 WIDTH=4}\n",
    );
    for net in ["clk", "rst", "en"] {
        let (x1, y1) = pin(&stim, net)?;
        let (x2, y2) = pin(&counter, net)?;
        text.push_str(&format!("N {x1} {y1} {} {y2} {{lab={net}}}\n", x2 + 400.0));
    }
    s.execute(
        "doc.load",
        &json!({ "name": "count_top.sch", "text": text }),
    )?;
    let run = s.execute(
        "hdl.sim.run",
        &json!({ "files": vhdl_files, "schematic": true, "dump": "vcd", "end_time": 2e-7 }),
    )?;
    assert_eq!(run["ok"], true, "{run}");
    assert_eq!(run["simulator"], "ghdl", "{run}");
    Ok(())
}

/// A gate-level netlist's symbol names the cell models and the primitives they use, and leaves
/// out a testbench and an unrelated module.
#[test]
fn a_gate_level_block_names_its_cell_models() -> TestResult {
    let mut s = Session::new();
    let netlist =
        "module counter_gl (input clk, output q);\n  cell_dff u0 (.CLK(clk), .Q(q));\nendmodule\n";
    let cells = "// cell_inv is unused here\nmodule cell_dff (input CLK, output Q);\n  udp_dff$P p0 (Q, CLK);\nendmodule\nmodule cell_inv (input A, output Y);\nendmodule\n";
    let prims = "primitive udp_dff$P (output reg Q, input CLK);\n  table r : ? : 1; endtable\nendprimitive\n";
    let tb = "module tb; reg clk; counter_gl dut(.clk(clk)); endmodule\n";
    let other = "module unrelated (input a, output y); endmodule\n";
    let out = s.execute(
        "hdl.symbol.generate",
        &json!({ "files": [
            { "path": "gl/counter_gl.v", "text": netlist },
            { "path": "tb/tb.v", "text": tb },
            { "path": "cells/cells.v", "text": cells },
            { "path": "cells/primitives.v", "text": prims },
            { "path": "rtl/unrelated.v", "text": other },
        ], "module": "counter_gl" }),
    )?;
    assert_eq!(
        out["sources"],
        json!(["gl/counter_gl.v", "cells/cells.v", "cells/primitives.v"]),
        "{out}"
    );
    let lsym = out["lsym"].as_str().unwrap_or_default();
    assert!(
        lsym.contains(
            "(prop \"hdl_sources\" \"gl/counter_gl.v cells/cells.v cells/primitives.v\")"
        ),
        "{lsym}"
    );
    Ok(())
}
