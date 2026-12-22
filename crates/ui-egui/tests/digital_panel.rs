// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for the Digital panel: sources, setup, messages and results.

mod dock_support;

use dock_support::{Harness, placements};
use ferroschem_hdl::{Diagnostic, DumpFormat, HdlOutput, Severity};
use ferroschem_ui_egui::digital::actions::RUNS_NEED_HOST;
use ferroschem_ui_egui::{
    DigitalRunStatus, OpenedHdlFile, PanelId, PanelPlacement, PlatformRequest,
};

const COUNTER: &str = "module counter(input clk, output reg [3:0] q);\n  always @(posedge clk) q <= q + 1;\nendmodule\n";
const TESTBENCH: &str = "`timescale 1ns/1ps\nmodule tb;\n  reg clk = 0;\n  wire [3:0] q;\n  counter dut(.clk(clk), .q(q));\n  always #5 clk = ~clk;\n  initial #100 $finish;\nendmodule\n";
const DUMP: &str = "$timescale 1ns $end\n$scope module tb $end\n$var reg 1 ! clk $end\n$upscope $end\n$enddefinitions $end\n#0\n0!\n#5\n1!\n#10\n0!\n";

fn with_sources(runs: bool) -> Harness {
    let mut h = Harness::new();
    h.app.set_digital_runs_available(runs);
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
    h
}

#[test]
fn an_empty_panel_starts_a_testbench_and_shows_the_setup() -> Result<(), String> {
    let mut h = Harness::new();
    h.open(PanelId::Digital, PanelPlacement::Floating);
    assert!(h.has("digital.empty"));
    assert!(h.has("digital.open"));
    h.click("digital.new")?;
    h.idle(3);
    assert_eq!(h.app.digital.files.len(), 1);
    for id in [
        "digital.file.0",
        "digital.simulator",
        "digital.top",
        "digital.dump.fst",
        "digital.dump.vcd",
        "digital.end_time",
        "digital.trusted",
        "digital.run",
        "digital.editor",
    ] {
        assert!(h.has(id), "missing {id}");
    }
    h.click("digital.dump.vcd")?;
    assert_eq!(h.app.digital.dump, DumpFormat::Vcd);
    // The testbench the panel wrote is found as one.
    h.idle(2);
    assert!(
        h.app
            .digital
            .modules
            .iter()
            .any(|m| m.name == "testbench" && m.testbench)
    );
    Ok(())
}

#[test]
fn the_panel_goes_to_every_place() {
    let mut h = with_sources(false);
    for (placement, name) in placements(PanelId::Digital) {
        h.open(PanelId::Digital, placement);
        assert!(h.has("digital.editor"), "no editor when {name}");
        assert!(h.rect(PanelId::Digital).is_some(), "no panel when {name}");
    }
}

#[test]
fn without_a_host_the_run_says_where_it_works() -> Result<(), String> {
    let mut h = with_sources(false);
    assert!(h.has("digital.status"));
    h.click("digital.run")?;
    let requests = h.app.drain_platform_requests();
    assert!(
        !requests
            .iter()
            .any(|r| matches!(r, PlatformRequest::RunHdl { .. }))
    );
    h.app.run_hdl(false);
    assert_eq!(
        h.app.digital.status,
        DigitalRunStatus::Failed(RUNS_NEED_HOST.to_owned())
    );
    Ok(())
}

#[test]
fn a_run_asks_the_host_and_its_waveform_opens() -> Result<(), String> {
    let mut h = with_sources(true);
    // Full size the panel covers the waveform, which must come into view all the same.
    h.open(PanelId::Digital, PanelPlacement::FullTab);
    h.click("digital.run")?;
    let requests = h.app.drain_platform_requests();
    let (run_id, tab_id, request) = requests
        .into_iter()
        .find_map(|r| match r {
            PlatformRequest::RunHdl {
                run_id,
                tab_id,
                lint: false,
                request,
            } => Some((run_id, tab_id, request)),
            _ => None,
        })
        .ok_or("the run asked nothing of the host")?;
    assert_eq!(request.top.as_deref(), Some("tb"));
    assert!(h.has("digital.stop"));

    // An answer for an older run is ignored.
    h.app.deliver_hdl_result(
        run_id.wrapping_add(7),
        tab_id,
        false,
        Ok(HdlOutput::default()),
    );
    assert!(h.app.digital.is_running());

    h.app.deliver_hdl_result(
        run_id,
        tab_id,
        false,
        Ok(HdlOutput {
            ok: true,
            dump_bytes: DUMP.as_bytes().to_vec(),
            dump_format: Some(DumpFormat::Vcd),
            duration_ms: 4,
            ..HdlOutput::default()
        }),
    );
    h.idle(5);
    assert!(matches!(
        h.app.digital.status,
        DigitalRunStatus::Finished { ok: true, .. }
    ));
    assert!(
        h.app
            .session
            .sim_dataset()
            .is_some_and(|d| !d.plots.is_empty())
    );
    assert!(h.rect(PanelId::Waveforms).is_some());
    Ok(())
}

#[test]
fn a_message_click_shows_its_line() -> Result<(), String> {
    let mut h = with_sources(true);
    h.click("digital.file.1")?;
    assert_eq!(h.app.digital.active, 1);
    h.click("digital.check")?;
    let (run_id, tab_id) = h
        .app
        .drain_platform_requests()
        .into_iter()
        .find_map(|r| match r {
            PlatformRequest::RunHdl {
                run_id,
                tab_id,
                lint: true,
                ..
            } => Some((run_id, tab_id)),
            _ => None,
        })
        .ok_or("the check did not start")?;
    h.app.deliver_hdl_result(
        run_id,
        tab_id,
        true,
        Ok(HdlOutput {
            ok: false,
            diagnostics: vec![Diagnostic {
                file: Some("./rtl/counter.v".to_owned()),
                line: Some(2),
                column: Some(3),
                severity: Severity::Error,
                message: "Unknown module type".to_owned(),
                code: None,
            }],
            ..HdlOutput::default()
        }),
    );
    h.idle(3);
    assert_eq!(h.app.digital.counts(), (1, 0));
    assert_eq!(h.app.digital.active, 1);
    h.click("digital.diag.0")?;
    h.idle(2);
    assert_eq!(h.app.digital.active, 0);
    assert_eq!(
        h.app.digital.last_jump,
        Some(("rtl/counter.v".to_owned(), 2))
    );
    Ok(())
}

#[test]
fn top_bar_run_runs_the_testbench_when_the_digital_tab_is_in_front() -> Result<(), String> {
    let mut h = with_sources(true);
    h.open(PanelId::Digital, PanelPlacement::FullTab);
    assert!(h.app.digital_tab_active());
    h.click("top.sim")?;
    let asked = h
        .app
        .drain_platform_requests()
        .into_iter()
        .any(|r| matches!(r, PlatformRequest::RunHdl { lint: false, .. }));
    assert!(asked, "Run in the top bar did not run the testbench");
    assert!(h.app.digital.is_running());
    h.click("top.sim")?;
    assert!(!h.app.digital.is_running(), "a second press stops it");
    Ok(())
}

#[test]
fn the_browser_lists_sources_and_opens_one() -> Result<(), String> {
    let mut h = with_sources(false);
    h.app.close_panel(PanelId::Digital);
    h.idle(3);
    assert!(h.has("browser.digital.open"));
    assert!(h.has("browser.digital.1"));
    h.click("browser.digital.0")?;
    h.idle(3);
    assert_eq!(h.app.digital.active, 0);
    assert!(h.rect(PanelId::Digital).is_some());
    Ok(())
}
