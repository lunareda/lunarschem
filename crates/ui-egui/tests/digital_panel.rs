// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for the Digital panel: sources, setup, messages and results.

mod dock_support;

use dock_support::{Harness, placements};
use egui::{Event, Key, Modifiers, MouseWheelUnit, Vec2};
use lunarschem_hdl::{Diagnostic, DumpFormat, HdlOutput, Severity};
use lunarschem_ui_egui::digital::actions::RUNS_NEED_HOST;
use lunarschem_ui_egui::{
    DigitalRunStatus, MAX_FILE_TABS, OpenedHdlFile, PanelId, PanelPlacement, PlatformRequest,
};
use serde_json::json;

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
    h.click("digital.settings")?;
    h.idle(1);
    for id in [
        "digital.simulator",
        "digital.top",
        "digital.dump.fst",
        "digital.dump.vcd",
        "digital.end_time",
        "digital.trusted",
        "digital.run",
        "source.text",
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

/// What does not fit in a low panel is reached by scrolling.
#[test]
fn a_low_panel_scrolls_to_its_last_rows() -> Result<(), String> {
    let mut h = with_sources(true);
    h.open(PanelId::Digital, PanelPlacement::DockBottom);
    h.app.digital.diagnostics = (1..=40)
        .map(|line| Diagnostic {
            severity: Severity::Warning,
            file: Some("tb.v".to_owned()),
            line: Some(line),
            column: None,
            message: "unused".to_owned(),
            code: None,
        })
        .collect();
    h.idle(3);
    let before = h.control("digital.settings")?;
    h.frame(vec![
        Event::PointerMoved(before.center()),
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -120.0),
            modifiers: Modifiers::NONE,
        },
    ]);
    h.idle(10);
    let after = h.control("digital.settings")?;
    assert!(after.top() < before.top() - 20.0, "{before:?} {after:?}");
    Ok(())
}

#[test]
fn the_panel_goes_to_every_place() {
    let mut h = with_sources(false);
    for (placement, name) in placements(PanelId::Digital) {
        h.open(PanelId::Digital, placement);
        assert!(h.has("digital.run"), "nothing in it when {name}");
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
    // It has a tab of its own (one without results is closed), and the open schematic has none.
    let tab = h.app.active_file_tab().ok_or("no tab")?;
    assert_eq!(tab.name(), "tb.vcd");
    assert!(h.app.session.sim_dataset().is_none());
    Ok(())
}

#[test]
fn a_run_without_signals_says_so_and_opens_no_waveform() -> Result<(), String> {
    let mut h = with_sources(true);
    h.app.run_hdl(false);
    let asked = h.app.drain_platform_requests();
    let (run_id, tab_id) = asked
        .into_iter()
        .find_map(|r| match r {
            PlatformRequest::RunHdl { run_id, tab_id, .. } => Some((run_id, tab_id)),
            _ => None,
        })
        .ok_or("the run did not start")?;
    let empty = "$timescale 1ps $end\n$enddefinitions $end\n#0\n";
    let output = HdlOutput {
        ok: true,
        dump_bytes: empty.as_bytes().to_vec(),
        dump_format: Some(DumpFormat::Vcd),
        ..HdlOutput::default()
    };
    h.app.deliver_hdl_result(run_id, tab_id, false, Ok(output));
    h.idle(3);
    let front = h.app.active_file_tab().map(|tab| tab.name());
    assert_ne!(front, Some("tb.vcd"));
    assert!(h.app.panel_open_here(PanelId::Digital));
    assert!(matches!(
        &h.app.digital.status,
        DigitalRunStatus::Finished { ok: true, summary } if summary.contains("no signals")
    ));
    assert!(!h.app.digital.tests.results.is_empty());

    // It stays with its project, and is not shown as the next one's.
    h.app.workspace_opened("/a", Vec::new());
    h.app.workspace_opened("/a", Vec::new());
    assert_ne!(h.app.digital.status, DigitalRunStatus::Idle);
    h.app.workspace_opened("/b", Vec::new());
    assert_eq!(h.app.digital.status, DigitalRunStatus::Idle);
    assert!(h.app.digital.tests.results.is_empty());
    Ok(())
}

/// The tab of another workspace's testbench stays open, but the new workspace neither lists nor runs it.
#[test]
fn a_test_of_another_workspace_is_not_run_in_this_one() {
    let mut h = with_sources(true);
    let bench = OpenedHdlFile {
        path: "tb/tb_old.v".to_owned(),
        text: "module tb_old; initial $finish; endmodule\n".to_owned(),
        disk_path: Some("/old/tb/tb_old.v".to_owned()),
    };
    h.app.workspace_opened("/old", Vec::new());
    h.app.deliver_hdl_project(vec![bench]);
    let index = h.app.digital.files.len() - 1;
    h.app.open_source(index);
    h.idle(3);
    let lists = |h: &Harness| h.app.hdl_tests().iter().any(|t| t == "tb_old");
    let runs = |h: &mut Harness| {
        h.app.drain_platform_requests();
        h.app.run_or_stop();
        let asked = h.app.drain_platform_requests();
        h.app.stop_hdl();
        let is_run = |r: &PlatformRequest| matches!(r, PlatformRequest::RunHdl { .. });
        asked.iter().any(is_run)
    };
    assert!(lists(&h) && runs(&mut h));
    for (root, own) in [("/new", false), ("/newer", false), ("/old", true)] {
        h.app.workspace_opened(root, Vec::new());
        h.app.open_source(index);
        h.idle(3);
        assert_eq!((lists(&h), runs(&mut h)), (own, own), "{root}");
    }
}

#[test]
fn a_message_click_shows_its_line() -> Result<(), String> {
    let mut h = with_sources(true);
    h.app.open_source(1);
    h.app.run_hdl(true);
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
    // The library browser goes with the schematic, not with a source in front of it.
    h.click("top.tab.0")?;
    assert!(h.has("browser.digital.open"));
    assert!(h.has("browser.digital.1"));
    h.click("browser.digital.0")?;
    h.idle(3);
    assert_eq!(h.app.digital.active, 0);
    assert!(h.has("source.text"));
    Ok(())
}

/// The keys that act on the document act on the source while it is being typed in.
#[test]
fn a_source_tab_edits_saves_and_replaces() -> Result<(), String> {
    let mut h = with_sources(true);
    h.app.close_panel(PanelId::Digital);
    h.app.open_source(0);
    h.idle(3);
    // Below the last line, where the box is empty.
    let below = h.control("source.text")?.center_bottom() - egui::vec2(0.0, 8.0);
    h.button(below, true);
    h.button(below, false);
    h.frame(vec![Event::Text("// note ".to_owned())]);
    h.idle(2);
    let changed = h.app.unsaved_sources();
    let text = changed.first().map(|s| s.text.as_str());
    assert_eq!(text, Some(format!("{COUNTER}// note ").as_str()));

    // A moved cursor is no step of its own: the first undo takes the text back, and redo brings it.
    for _ in 0..3 {
        h.key(Key::ArrowUp, Modifiers::NONE);
        h.idle(90);
    }
    h.key(Key::Z, Modifiers::COMMAND);
    h.idle(2);
    assert!(h.app.unsaved_sources().is_empty(), "undo takes it back");
    h.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    h.idle(2);
    let changed = h.app.unsaved_sources();
    let text = changed.first().map(|s| s.text.as_str());
    assert_eq!(text, Some(format!("{COUNTER}// note ").as_str()));
    h.key(Key::Z, Modifiers::COMMAND);
    h.idle(2);

    // Typed faster than the frames come: every key keeps its place.
    let enter = || Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    h.frame(vec![
        Event::Text("// a".to_owned()),
        enter(),
        Event::Text("// b".to_owned()),
        enter(),
        enter(),
        Event::Text("// c".to_owned()),
    ]);
    h.idle(4);
    let changed = h.app.unsaved_sources();
    let text = changed.first().map(|s| s.text.as_str());
    assert_eq!(text, Some(format!("{COUNTER}// a\n// b\n\n// c").as_str()));
    for _ in 0..8 {
        h.key(Key::Z, Modifiers::COMMAND);
        h.idle(1);
    }
    assert!(h.app.unsaved_sources().is_empty());

    h.key(Key::F, Modifiers::COMMAND);
    h.idle(2);
    h.frame(vec![Event::Text("CLK".to_owned())]);
    h.click("source.replace")?;
    h.frame(vec![Event::Text("clock".to_owned())]);
    h.idle(2);
    h.click("source.replace_all")?;
    h.idle(2);
    let changed = h.app.unsaved_sources();
    let text = changed.first().map(|s| s.text.as_str()).unwrap_or_default();
    assert_eq!(text, COUNTER.replace("clk", "clock"));

    h.key(Key::S, Modifiers::COMMAND);
    h.idle(2);
    let asked = h.app.drain_platform_requests();
    assert!(asked.iter().any(
        |r| matches!(r, PlatformRequest::SaveSource { path: None, suggested_name, .. } if suggested_name == "counter.v")
    ));
    Ok(())
}

/// Names are offered while typing, a rename goes through every source, and the sources are checked
/// once typing pauses.
#[test]
fn a_source_tab_completes_renames_and_checks_while_typing() -> Result<(), String> {
    let mut h = with_sources(true);
    h.app.close_panel(PanelId::Digital);
    h.app.show_source_line("tb.v", 5);
    h.idle(3);
    // The cursor is at the start of `  counter dut(`.
    h.frame(vec![Event::Text("coun".to_owned())]);
    h.idle(2);
    assert!(h.has("source.offers"));
    h.key(Key::Tab, Modifiers::NONE);
    let text = |h: &Harness, path: &str| {
        let files = &h.app.digital.files;
        let file = files.iter().find(|f| f.path == path);
        file.map(|f| f.text.clone()).unwrap_or_default()
    };
    assert!(text(&h, "tb.v").contains("\ncounter"), "the offer is taken");

    h.app.show_source_line("rtl/counter.v", 1);
    h.idle(3);
    for _ in 0..8 {
        h.key(Key::ArrowRight, Modifiers::NONE);
    }
    h.key(Key::F2, Modifiers::NONE);
    h.idle(2);
    h.key(Key::A, Modifiers::COMMAND);
    h.frame(vec![Event::Text("count4".to_owned())]);
    h.key(Key::Enter, Modifiers::NONE);
    h.idle(2);
    assert!(text(&h, "rtl/counter.v").starts_with("module count4("));
    assert!(text(&h, "tb.v").contains("  count4 dut("));
    assert_eq!(h.app.unsaved_sources().len(), 2, "both wait to be saved");

    let _ = h.app.drain_platform_requests();
    for _ in 0..90 {
        h.idle(1);
    }
    let asked = h.app.drain_platform_requests();
    assert!(
        asked
            .iter()
            .any(|r| matches!(r, PlatformRequest::RunHdl { lint: true, .. }))
    );
    assert!(!h.app.digital.is_running(), "Run is free for the user");
    Ok(())
}

/// With all the tabs open that there can be, a change from outside was dropped without a word.
#[test]
fn a_changed_source_gets_a_tab_when_the_user_can_open_no_more() {
    let mut h = Harness::new();
    let files = (0..=MAX_FILE_TABS).map(|n| OpenedHdlFile {
        path: format!("m{n}.v"),
        text: format!("module m{n}; endmodule\n"),
        disk_path: None,
    });
    h.app.deliver_hdl_project(files.collect());
    for n in 0..MAX_FILE_TABS {
        h.app.open_source(n);
    }
    h.idle(2);
    let last = format!("m{MAX_FILE_TABS}.v");
    let edit = json!({ "path": last, "text": "// changed\n" });
    let edited = h.app.session.execute("hdl.source.edit", &edit);
    assert!(edited.is_ok(), "{edited:?}");
    h.idle(2);
    let unsaved = h.app.unsaved_sources();
    let unsaved: Vec<_> = unsaved.iter().map(|s| (&*s.path, &*s.text)).collect();
    assert_eq!(unsaved, [(&*last, "// changed\n")]);
}

/// The answer of a layout run shows its verdict, and mistakes in the sources can be gone to.
#[test]
fn a_layout_run_shows_its_steps_and_what_came_of_it() -> Result<(), String> {
    use lunarschem_hdl::{LayoutReport, LayoutStep};
    use lunarschem_ui_egui::digital::layout_flow::LayoutFlowStatus;

    let mut h = with_sources(true);
    h.idle(2);
    let running = |run_id| LayoutFlowStatus::Running { run_id, step: None };
    h.app.digital.layout.open = true;
    h.app.digital.layout.status = running(2);
    let step = LayoutStep::from_folder("28-openroad-globalplacement").ok_or("a step")?;
    h.app.deliver_layout_flow_step(2, step.clone());
    let now = &h.app.digital.layout.status;
    assert!(matches!(now, LayoutFlowStatus::Running { step: Some(s), .. } if *s == step));
    h.app.deliver_layout_flow(1, Err("an older run".to_owned()));
    assert!(h.app.digital.layout.is_running(), "that one was replaced");

    let mistake = Diagnostic {
        file: Some("rtl/counter.v".to_owned()),
        line: Some(2),
        column: None,
        code: None,
        severity: Severity::Error,
        message: "no such signal".to_owned(),
    };
    let report = LayoutReport {
        top: "counter".to_owned(),
        diagnostics: vec![mistake],
        ..LayoutReport::default()
    };
    h.app.deliver_layout_flow(2, Ok(report));
    h.idle(2);
    assert_eq!(h.app.digital.layout.status, LayoutFlowStatus::Done);
    assert!(h.has("digital.layout.verdict") && !h.has("digital.layout.open"));
    let _ = h.click("digital.diag.0");
    h.idle(2);
    let shown = h.app.digital.last_jump.clone();
    assert_eq!(shown, Some(("rtl/counter.v".to_owned(), 2)));
    Ok(())
}

/// Every testbench is run in turn, one that fails or cannot start does not end it, and a row shows
/// what its testbench said.
#[test]
fn all_testbenches_run_and_each_keeps_its_result() -> Result<(), String> {
    let mut h = with_sources(true);
    let file = |path: &str, text: &str| OpenedHdlFile {
        path: path.to_owned(),
        text: text.to_owned(),
        disk_path: None,
    };
    h.app.deliver_hdl_files(vec![
        file(
            "tb_two.v",
            &TESTBENCH.replace("module tb;", "module tb_two;"),
        ),
        // A Python test is not run in a design that is not trusted.
        file(
            "test_counter.py",
            "import cocotb\n@cocotb.test()\nasync def counts(dut):\n    pass\n",
        ),
    ]);
    h.idle(3);
    assert_eq!(h.app.hdl_tests(), ["tb", "tb_two", "test_counter.py"]);
    h.click("digital.run_all")?;
    for (name, ok) in [("tb", false), ("tb_two", true)] {
        let requests = h.app.drain_platform_requests();
        let asked = requests.into_iter().find_map(|r| match r {
            PlatformRequest::RunHdl {
                run_id,
                tab_id,
                request,
                ..
            } => Some((run_id, tab_id, request)),
            _ => None,
        });
        let (run_id, tab_id, request) = asked.ok_or("the next one was not started")?;
        assert_eq!(request.top.as_deref(), Some(name));
        let mut output = HdlOutput {
            ok,
            dump_bytes: DUMP.as_bytes().to_vec(),
            ..HdlOutput::default()
        };
        if !ok {
            output.diagnostics.push(Diagnostic {
                file: Some("tb.v".to_owned()),
                line: Some(2),
                column: None,
                severity: Severity::Error,
                message: "q is wrong".to_owned(),
                code: None,
            });
        }
        h.app.deliver_hdl_result(run_id, tab_id, false, Ok(output));
    }
    h.idle(2);
    let digital = &h.app.digital;
    let summary = "1 of 3 testbenches passed".to_owned();
    assert_eq!(
        digital.status,
        DigitalRunStatus::Finished { summary, ok: false }
    );
    assert_eq!(digital.diagnostics.len(), 2);
    assert!(digital.tests.results.get("tb_two").is_some_and(|r| r.ok));
    h.click("digital.test.0")?;
    assert_eq!(h.app.digital.top.as_deref(), Some("tb"));
    assert_eq!(h.app.digital.diagnostics.len(), 1);

    // Run above a testbench runs that one, not the one chosen before.
    h.app.close_panel(PanelId::Digital);
    h.app.open_source(2);
    h.idle(3);
    h.click("source.run")?;
    let asked = h.app.drain_platform_requests().into_iter().any(|r| {
        matches!(r, PlatformRequest::RunHdl { request, .. } if request.top.as_deref() == Some("tb_two"))
    });
    assert!(asked, "another testbench was run");
    Ok(())
}

/// Two sources side by side: a click puts one in use, each keeps its own edits, and closing one
/// leaves the other.
#[test]
fn two_sources_are_worked_on_side_by_side() -> Result<(), String> {
    let mut h = with_sources(false);
    h.app.panels.close(PanelId::Digital);
    let tabs: Vec<u64> = h.app.file_tabs().iter().map(|tab| tab.id()).collect();
    let [first, second] = tabs[..] else {
        return Err(format!("{} tabs", tabs.len()));
    };
    h.app.show_file_tab(second);
    h.app.show_beside(second);
    h.idle(3);
    assert_eq!(h.app.active_file_tab().map(|tab| tab.id()), Some(first));
    assert_eq!(h.app.front_source(), Some(second), "it stays in use");

    // The one in front is drawn last, so its text has the name.
    let first_line = h.control("source.text")?.center_top() + egui::vec2(0.0, 10.0);
    h.button(first_line, true);
    h.button(first_line, false);
    h.idle(2);
    assert_eq!(h.app.front_source(), Some(first));
    h.key(Key::Slash, Modifiers::COMMAND);
    h.idle(2);
    let dirty = |h: &Harness, tab| h.app.source_file(tab).is_some_and(|f| f.is_dirty());
    assert!(dirty(&h, first) && !dirty(&h, second));
    // Undo takes the step of the side in use, though the other one is drawn first.
    let path = h.app.source_file(second).map(|f| f.path.clone());
    h.app.show_source_line(&path.unwrap_or_default(), 1);
    h.idle(2);
    h.key(Key::Slash, Modifiers::COMMAND);
    h.idle(2);
    assert!(dirty(&h, first) && dirty(&h, second));
    h.click("source.text")?;
    assert_eq!(h.app.front_source(), Some(first));
    h.app.execute_palette_command("edit.undo");
    h.idle(3);
    assert!(!dirty(&h, first) && dirty(&h, second));

    h.app.show_file_tab(second);
    assert_eq!(h.app.front_source(), Some(second));
    assert_eq!(h.app.active_file_tab().map(|tab| tab.id()), Some(first));
    h.app.close_file_tab(second);
    h.idle(2);
    assert!(h.app.beside().is_none());
    assert_eq!(h.app.front_source(), Some(first));
    Ok(())
}

/// An assistant sees the text as it is in the tab, and its edit gets there only with the user's yes.
#[test]
fn an_assistants_edit_of_a_source_goes_into_its_tab_when_approved() -> Result<(), String> {
    let mut h = with_sources(true);
    h.idle(2);
    let read = |h: &mut Harness| {
        let path = h.app.digital.files.first().map(|f| f.path.clone());
        let params = json!({ "path": path });
        let read = h.app.session.execute("hdl.source.read", &params);
        read.map_err(|e| e.to_string())
    };
    let before = read(&mut h)?;
    let (path, text) = (
        before["path"].clone(),
        before["text"].as_str().unwrap_or_default(),
    );
    let edit = json!({ "path": path, "text": format!("// from an agent\n{text}\n") });
    let staged = json!({ "commands": [{ "id": "hdl.source.edit", "params": edit }] });
    let session = &mut h.app.session;
    session
        .execute("ai.proposal.stage", &staged)
        .map_err(|e| e.to_string())?;
    h.idle(2);
    let in_tab = |h: &Harness| {
        h.app
            .digital
            .files
            .first()
            .is_some_and(|f| f.text.starts_with("// from an agent"))
    };
    assert!(!in_tab(&h));
    h.app.approve_proposal(1, false)?;
    h.idle(2);
    assert!(in_tab(&h));
    let changed = h
        .app
        .digital
        .files
        .first()
        .is_some_and(|f| f.text != f.saved);
    assert!(changed, "it is not saved by itself");
    assert!(
        read(&mut h)?["text"]
            .as_str()
            .is_some_and(|t| t.starts_with("// from an agent"))
    );
    // The text was never clicked, and the edit can still be taken back and brought again.
    for (redo, there) in [(false, false), (true, true)] {
        h.app
            .execute_palette_command(if redo { "edit.redo" } else { "edit.undo" });
        h.idle(3);
        assert_eq!(in_tab(&h), there);
    }
    Ok(())
}
