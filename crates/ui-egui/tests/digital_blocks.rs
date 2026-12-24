// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for schematic blocks made from Verilog modules: Make Symbol,
//! Descend to the source, and runs that compile the schematic too.

mod dock_support;

use dock_support::Harness;
use ferroschem_ui_egui::{ActiveTool, OpenedHdlFile, PanelId, PanelPlacement, PlatformRequest};
use serde_json::json;

const COUNTER: &str = "module counter(input clk, output reg [3:0] q);\n  always @(posedge clk) q <= q + 1;\nendmodule\n";
const TESTBENCH: &str = "`timescale 1ns/1ps\nmodule tb;\n  reg clk = 0;\n  wire [3:0] q;\n  counter dut(.clk(clk), .q(q));\n  always #5 clk = ~clk;\n  initial #100 $finish;\nendmodule\n";

/// A blank schematic `top.sch` and the Digital tab with the counter and a testbench.
fn with_schematic() -> Result<Harness, String> {
    let mut h = Harness::new();
    h.app
        .load_document_text("top.sch", "v {xschem version=3.4.8}\n")?;
    h.app.set_digital_runs_available(true);
    h.app.deliver_hdl_files(vec![
        OpenedHdlFile {
            path: "rtl/counter.v".to_owned(),
            text: COUNTER.to_owned(),
            disk_path: None,
        },
        OpenedHdlFile {
            path: "tb.v".to_owned(),
            text: TESTBENCH.to_owned(),
            disk_path: None,
        },
    ]);
    let _ = h.app.drain_platform_requests();
    h.open(PanelId::Digital, PanelPlacement::Floating);
    h.idle(2);
    Ok(h)
}

/// Make the counter's symbol with the panel's button and place one as `U1`.
fn with_block() -> Result<Harness, String> {
    let mut h = with_schematic()?;
    h.click("digital.make_symbol")?;
    h.app
        .session
        .execute(
            "sch.instance.place",
            &json!({ "symbol": "counter.fsym", "pos": [0, 0], "name": "U1" }),
        )
        .map_err(|e| e.to_string())?;
    h.app.set_tool(ActiveTool::Select);
    h.open(PanelId::Digital, PanelPlacement::Floating);
    h.idle(2);
    Ok(h)
}

#[test]
fn make_symbol_saves_the_symbol_and_starts_placing_it() -> Result<(), String> {
    let mut h = with_schematic()?;
    assert!(h.has("digital.symbol_module"));
    assert!(!h.has("digital.include_schematic"));
    h.click("digital.make_symbol")?;
    assert_eq!(h.app.active_tool, ActiveTool::Place);
    assert_eq!(h.app.place_tool.symbol, "counter.fsym");
    let saved = h
        .app
        .drain_platform_requests()
        .into_iter()
        .find_map(|r| match r {
            PlatformRequest::SaveBlockSymbol {
                name,
                disk_path,
                text,
            } => Some((name, disk_path, text)),
            _ => None,
        })
        .ok_or("the symbol was not handed to the host")?;
    assert_eq!(saved.0, "counter.fsym");
    // No project folder, so the host asks where.
    assert_eq!(saved.1, None);
    assert!(
        saved.2.contains("(prop \"hdl_module\" \"counter\")"),
        "{}",
        saved.2
    );
    Ok(())
}

/// The editor makes a symbol of the module it shows, and not of a testbench.
#[test]
fn the_editor_makes_a_symbol_of_its_module() -> Result<(), String> {
    let mut h = with_schematic()?;
    h.app.open_source(1);
    h.idle(2);
    h.click("source.make_symbol")?;
    assert_ne!(h.app.active_tool, ActiveTool::Place);
    h.app.open_source(0);
    h.idle(2);
    h.click("source.make_symbol")?;
    assert_eq!(h.app.active_tool, ActiveTool::Place);
    assert_eq!(h.app.place_tool.symbol, "counter.fsym");
    Ok(())
}

#[test]
fn descend_on_a_block_shows_its_source() -> Result<(), String> {
    let mut h = with_block()?;
    h.app.digital.active = 1;
    h.app.descend_hierarchy("U1")?;
    assert_eq!(h.app.digital.active, 0);
    assert_eq!(
        h.app.digital.last_jump,
        Some(("rtl/counter.v".to_owned(), 1))
    );
    // The sheet did not change.
    assert!(h.app.session.hier_path().is_empty());

    // The palette's Descend does the same for the selected block.
    h.app.digital.active = 1;
    h.app.digital.last_jump = None;
    h.app
        .session
        .execute("sel.set", &json!({ "instances": [0] }))
        .map_err(|e| e.to_string())?;
    h.app.execute_palette_command("hier.descend");
    assert_eq!(h.app.digital.active, 0);
    assert!(h.app.last_error().is_none(), "{:?}", h.app.last_error());
    Ok(())
}

/// A schematic drawn from a source is that module: its parts lead to their lines, and a run does not
/// compile the module a second time.
#[test]
fn a_part_of_a_drawn_schematic_shows_its_line() -> Result<(), String> {
    let mut h = with_block()?;
    let drawn = r#"(ferroschem_sch (version 1) (prop "hdl_drawn_from" "rtl/counter.v")
  (instance "counter.fsym" (at 0 0) (rot 0) (flip false) (prop "name" "U1"))
  (instance "devices/res.sym" (at 400 0) (rot 0) (flip false) (prop "name" "add1") (prop "hdl_src" "rtl/counter.v:2")))"#;
    h.app.load_document_text("drawn.fsch", drawn)?;
    assert!(!h.app.hdl_includes_schematic());
    h.app.descend_hierarchy("add1")?;
    let line = ("rtl/counter.v".to_owned(), 2);
    assert_eq!(h.app.digital.last_jump, Some(line));
    Ok(())
}

#[test]
fn a_run_compiles_the_schematic_with_its_blocks() -> Result<(), String> {
    let mut h = with_block()?;
    assert!(h.has("digital.include_schematic"));
    assert!(h.app.hdl_includes_schematic());
    // With a source it is a mixed circuit, which no Verilog simulator can compile.
    let source = json!({ "symbol": "devices/vsource.sym", "pos": [900, 0] });
    let placed = h.app.session.execute("sch.instance.place", &source);
    assert!(placed.is_ok() && !h.app.hdl_includes_schematic());
    let undone = h.app.session.execute("edit.undo", &json!({}));
    assert!(undone.is_ok() && h.app.hdl_includes_schematic());
    h.app.digital.top = Some("top".to_owned());
    h.app.run_hdl(true);
    let request = h
        .app
        .drain_platform_requests()
        .into_iter()
        .find_map(|r| match r {
            PlatformRequest::RunHdl { request, .. } => Some(request),
            _ => None,
        })
        .ok_or_else(|| format!("no run: {:?}", h.app.digital.status))?;
    assert!(
        request
            .sources
            .iter()
            .any(|s| s == "ferroschem_netlist/top.v"),
        "{:?}",
        request.sources
    );
    h.app.stop_hdl();
    let _ = h.app.drain_platform_requests();

    // Unticked, the run takes the files alone.
    h.click("digital.include_schematic")?;
    assert!(!h.app.hdl_includes_schematic());
    h.app.digital.top = None;
    h.app.run_hdl(true);
    let request = h
        .app
        .drain_platform_requests()
        .into_iter()
        .find_map(|r| match r {
            PlatformRequest::RunHdl { request, .. } => Some(request),
            _ => None,
        })
        .ok_or_else(|| format!("no run: {:?}", h.app.digital.status))?;
    assert!(
        !request
            .sources
            .iter()
            .any(|s| s.starts_with("ferroschem_netlist/"))
    );
    Ok(())
}
