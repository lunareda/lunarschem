// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for the Layout Checks and Layout panels: runs that go to the host, what
//! they found, and that a run which did not finish is never shown as clean.

mod dock_support;

use std::sync::Arc;

use dock_support::{Harness, placements};
use lunarlayout_verify::{Tool, ToolHost, ToolOutput, ToolRequest, VerifyError};
use lunarschem_engine::VerifyRun;
use lunarschem_ui_egui::{
    CHECKS_NEED_BRIDGE, CheckPage, CheckStatus, NO_LAYOUT_YET, PanelId, PanelPlacement,
    PlatformRequest, RunTarget, SimDelivery, Verdict,
};

const LAYOUT: &str = "/d/top.mag";

/// A GDSII file with one box on 68/20 in the cell `chip`.
fn chip() -> Result<Vec<u8>, lunarlayout_engine::EditError> {
    let mut layout = lunarlayout::Layout::new("chip", 0.001)?;
    layout.create_cell("chip")?;
    let mut editor = lunarlayout_engine::Editor::new(layout, None)?;
    let rect = serde_json::json!({ "layer": "68/20", "rect": [0, 0, 1, 2] });
    editor.execute("layout.shape.add", &rect)?;
    editor.to_gds(&lunarlayout::WriteOptions::default())
}

/// A PDK, a one-rectangle layout, a Magic that finds one violation and extracts one resistor.
/// With `missing`, no program can be started. With `two_pdks`, sky130B is installed too.
#[derive(Debug, Default)]
struct FakeTools {
    missing: bool,
    two_pdks: bool,
}

impl ToolHost for FakeTools {
    fn read_file(&self, path: &str, _max: usize) -> Result<Vec<u8>, VerifyError> {
        match path {
            LAYOUT | "/d/inv.mag" | "/d/nand.mag" => {
                Ok(b"magic\ntech sky130A\n<< metal1 >>\nrect 0 0 100 200\n<< end >>\n".to_vec())
            }
            "/d/chip.gds" => chip().map_err(|e| VerifyError::File {
                path: path.to_owned(),
                reason: e.to_string(),
            }),
            p if p.ends_with("sky130A_setup.tcl") => Ok(b"lappend devices rpoly".to_vec()),
            _ => Err(VerifyError::File {
                path: path.to_owned(),
                reason: "no such file".to_owned(),
            }),
        }
    }
    fn resolve(&self, path: &str) -> Option<String> {
        (path.starts_with("/d/")
            || path == "/pdk"
            || path == "/pdk/sky130A/libs.tech"
            || (self.two_pdks && path == "/pdk/sky130B/libs.tech")
            || path.ends_with("sky130A.magicrc")
            || path.ends_with("sky130A_setup.tcl"))
        .then(|| path.to_owned())
    }
    fn list_dir(&self, path: &str) -> Vec<String> {
        if path == "/pdk" {
            let names = ["sky130A", "sky130B"];
            let count = if self.two_pdks { 2 } else { 1 };
            names.iter().take(count).map(|&n| n.to_owned()).collect()
        } else {
            Vec::new()
        }
    }
    fn var(&self, name: &str) -> Option<String> {
        (name == "PDK_ROOT").then(|| "/pdk".to_owned())
    }
    fn run(&self, request: &ToolRequest) -> Result<ToolOutput, VerifyError> {
        if self.missing {
            return Err(VerifyError::ToolMissing("magic".to_owned()));
        }
        let files =
            if request.tool == Tool::Magic && request.outputs.iter().any(|o| o == "layout.spice") {
                vec![
                    ("lunarlayout_result.txt", "done\n"),
                    (
                        "layout.spice",
                        ".subckt top a b\nR0 a b rpoly w=1 l=2\n.ends\n",
                    ),
                ]
            } else {
                vec![(
                    "lunarlayout_result.txt",
                    "rule\tMetal1 width < 0.14um (met1.1)\nbox\t0\t0\t0.1\t1\ndone\n",
                )]
            };
        Ok(ToolOutput {
            exit_code: Some(0),
            log: "fake run\n".to_owned(),
            files: files
                .into_iter()
                .map(|(n, t)| (n.to_owned(), t.as_bytes().to_vec()))
                .collect(),
            duration_ms: 1,
        })
    }
}

fn with_tools(missing: bool) -> Harness {
    let tools = FakeTools {
        missing,
        ..FakeTools::default()
    };
    with_these(tools)
}

fn with_these(tools: FakeTools) -> Harness {
    let mut h = Harness::new();
    h.app.set_layout_tool_host(Some(Arc::new(tools)));
    LAYOUT.clone_into(&mut h.app.layout_checks.layout_path);
    h.open(PanelId::LayoutChecks, PanelPlacement::Floating);
    h
}

/// The layout file in front, by name.
fn front(h: &Harness) -> Option<&str> {
    h.app.active_file_tab().map(|tab| tab.name())
}

/// Start the check of `page`: what the desktop host is asked to run.
fn start(h: &mut Harness, page: CheckPage) -> Result<(u64, u64, VerifyRun), String> {
    h.app.run_layout_check(page);
    let requests = h.app.drain_platform_requests();
    let Some((run_id, tab_id, check)) = requests.into_iter().find_map(|r| match r {
        PlatformRequest::RunLayoutCheck {
            run_id,
            tab_id,
            check,
        } => Some((run_id, tab_id, check)),
        _ => None,
    }) else {
        return Err(format!(
            "no run was asked for: {:?}",
            h.app.layout_checks.status
        ));
    };
    let run = check.take().ok_or("the check was already taken")?;
    Ok((run_id, tab_id, run))
}

/// Start the check of `page` and do what a desktop host does with it: run it and hand it back.
fn run_on_host(h: &mut Harness, page: CheckPage) -> Result<(), String> {
    let (run_id, tab_id, run) = start(h, page)?;
    h.app.deliver_layout_check(run_id, tab_id, run.run());
    h.idle(3);
    Ok(())
}

#[test]
fn without_the_desktop_app_the_panel_says_so_and_asks_for_nothing() {
    let mut h = Harness::new();
    for (placement, name) in placements(PanelId::LayoutChecks) {
        h.open(PanelId::LayoutChecks, placement);
        assert!(h.has("layout_checks.run"), "no Run when {name}");
    }
    h.app.run_layout_check(CheckPage::Drc);
    assert!(
        !h.app
            .drain_platform_requests()
            .iter()
            .any(|r| matches!(r, PlatformRequest::RunLayoutCheck { .. }))
    );
    assert!(matches!(
        &h.app.layout_checks.status,
        CheckStatus::Failed { failure, .. } if format!("{failure:?}").contains(CHECKS_NEED_BRIDGE)
    ));
    assert_eq!(h.app.layout_checks.verdict(CheckPage::Drc), None);
}

/// "Clean" and "matches" stayed as they were while the layout was changed.
#[test]
fn a_result_says_when_the_layout_was_changed_after_the_check() -> Result<(), String> {
    const NOTE: &str = "layout_checks.changed_since";
    let mut h = with_tools(false);
    for page in [CheckPage::Drc, CheckPage::Extraction] {
        run_on_host(&mut h, page)?;
        assert!(!h.has(NOTE), "{page:?} was just run");
        draw(&mut h)?;
        assert!(h.has(NOTE), "{page:?} is of the layout before the change");
        let undone = h
            .app
            .session
            .execute("layout.undo", &serde_json::Value::Null);
        undone.map_err(|e| e.to_string())?;
        h.idle(2);
        assert!(!h.has(NOTE), "{page:?} is of the layout shown again");
    }

    // A change made while the tool still runs is not part of what it checked.
    let (run_id, tab_id, run) = start(&mut h, CheckPage::Drc)?;
    draw(&mut h)?;
    h.app.deliver_layout_check(run_id, tab_id, run.run());
    h.idle(3);
    assert!(h.has(NOTE));
    Ok(())
}

#[test]
fn a_drc_run_lists_its_violations_and_a_marker_opens_the_layout() -> Result<(), String> {
    let mut h = with_tools(false);
    run_on_host(&mut h, CheckPage::Drc)?;
    let drc = h.app.layout_checks.drc.as_ref().ok_or("no DRC result")?;
    assert_eq!((drc.violations, drc.verdict), (1, Verdict::Fail));
    assert!(h.has("layout_checks.marker.0"));

    h.click("layout_checks.marker.0")?;
    h.idle(3);
    assert_eq!(front(&h), Some("top.mag"));
    assert!(h.has("layout.view"), "the layout is drawn");
    // The row and the view's own arrows stand on the same violation.
    assert_eq!(h.app.layout_checks.view.active_marker, Some(0));
    let layout = h.app.session.loaded_layout().ok_or("no layout")?;
    assert_eq!(layout.marker_rows, [0]);
    Ok(())
}

/// Issue 30: the panel asked for a parameter that only the command line has.
#[test]
fn with_two_fitting_pdks_the_panel_offers_both_and_runs_with_the_one_clicked() -> Result<(), String>
{
    let mut h = with_these(FakeTools {
        two_pdks: true,
        ..FakeTools::default()
    });
    "/d/chip.gds".clone_into(&mut h.app.layout_checks.layout_path);
    h.app.run_layout_check(CheckPage::Drc);
    h.idle(3);
    assert!(h.has("layout_checks.pdk.sky130B"));
    h.app.drain_platform_requests();
    h.click("layout_checks.pdk.sky130A")?;
    h.idle(2);
    assert_eq!(h.app.layout_checks.pdk, "sky130A");
    assert!(matches!(
        h.app.layout_checks.status,
        CheckStatus::Running { .. }
    ));
    Ok(())
}

#[test]
fn a_stopped_or_failed_run_is_never_called_clean() -> Result<(), String> {
    // Stopped: the late result is dropped.
    let mut h = with_tools(false);
    h.app.run_layout_check(CheckPage::Drc);
    let late = h
        .app
        .drain_platform_requests()
        .into_iter()
        .find_map(|r| match r {
            PlatformRequest::RunLayoutCheck {
                run_id,
                tab_id,
                check,
            } => Some((run_id, tab_id, check)),
            _ => None,
        });
    let (run_id, tab_id, check) = late.ok_or("no run was asked for")?;
    h.app.stop_layout_check();
    assert!(
        h.app.drain_platform_requests().iter().any(
            |r| matches!(r, PlatformRequest::CancelLayoutCheck { run_id: id } if *id == run_id)
        )
    );
    let run = check.take().ok_or("the check was already taken")?;
    h.app.deliver_layout_check(run_id, tab_id, run.run());
    assert!(matches!(
        h.app.layout_checks.status,
        CheckStatus::Stopped { .. }
    ));
    assert_eq!(h.app.layout_checks.verdict(CheckPage::Drc), None);

    // A program that is not there is named, not passed, and only on the page that ran.
    let mut h = with_tools(true);
    run_on_host(&mut h, CheckPage::Drc)?;
    assert!(matches!(
        &h.app.layout_checks.status,
        CheckStatus::Failed { failure, .. } if format!("{failure:?}").contains("magic")
    ));
    assert_eq!(h.app.layout_checks.verdict(CheckPage::Drc), None);
    assert!(h.has("layout_checks.status"));
    h.click("layout_checks.page.lvs")?;
    h.idle(2);
    assert!(
        !h.has("layout_checks.status"),
        "the DRC failure shows under LVS"
    );

    // No layout yet: nothing starts, and the panel says what to do.
    let mut h = with_tools(false);
    h.app.layout_checks.layout_path.clear();
    h.app.run_layout_check(CheckPage::Drc);
    assert!(h.app.drain_platform_requests().is_empty());
    assert!(matches!(
        &h.app.layout_checks.status,
        CheckStatus::Failed { failure, .. } if failure.message() == NO_LAYOUT_YET
    ));
    Ok(())
}

#[test]
fn an_extraction_offers_the_overlay_and_explains_a_testbench_without_its_cell() -> Result<(), String>
{
    let mut h = with_tools(false);
    h.app.layout_checks.page = CheckPage::Extraction;
    run_on_host(&mut h, CheckPage::Extraction)?;
    assert_eq!(
        h.app.layout_checks.verdict(CheckPage::Extraction),
        Some(Verdict::Pass)
    );
    assert!(h.has("layout_checks.simulate"));

    // The empty sheet does not place `top`, so both runs would be the same: nothing starts.
    h.click("layout_checks.simulate")?;
    h.idle(2);
    assert!(
        !h.app
            .drain_platform_requests()
            .iter()
            .any(|r| matches!(r, PlatformRequest::RunSimulation { .. }))
    );
    assert!(
        h.app.last_error().is_some_and(|e| e.contains("top")),
        "{:?}",
        h.app.last_error()
    );
    Ok(())
}

/// LunarSchem issue 25: a testbench of `top`, simulated both ways with the choice beside Run.
#[test]
fn run_extracts_the_layout_and_simulates_the_circuit_chosen_beside_it() -> Result<(), String> {
    let mut h = with_tools(false);
    let run = |h: &mut Harness, id: &str, params: serde_json::Value| {
        let done = h.app.session.execute(id, &params);
        done.map(|_| ()).map_err(|e| e.to_string())
    };
    let cell = "v {xschem version=3.4.5 file_version=1.2}\n\
        C {devices/ipin.sym} 0 0 0 0 {name=p1 lab=a}\n\
        C {devices/ipin.sym} 0 60 0 0 {name=p2 lab=b}\n\
        C {devices/res.sym} 100 0 0 0 {name=R1 value=1k}\n";
    run(
        &mut h,
        "lib.register_schematic",
        serde_json::json!({ "name": "top.sch", "text": cell }),
    )?;
    let symbol = "v {xschem version=3.4.5 file_version=1.2}\n\
        K {type=subcircuit format=\"@name @pinlist @symname\" template=\"name=x1\"}\n\
        B 5 -2 -2 2 2 {name=a dir=in}\nB 5 -2 58 2 62 {name=b dir=in}\n";
    run(
        &mut h,
        "lib.register_symbol",
        serde_json::json!({ "name": "top.sym", "text": symbol }),
    )?;
    let place =
        serde_json::json!({ "symbol": "top.sym", "pos": [0, 0], "props": { "name": "x1" } });
    run(&mut h, "sch.instance.place", place)?;
    h.app.session.show_layout(None);
    h.app.open_layout_path(LAYOUT);
    // The layout is in front: Run checks it.
    h.idle(3);
    assert_eq!(h.app.run_target(), RunTarget::LayoutCheck);
    h.app.drain_platform_requests();
    h.key(egui::Key::F5, egui::Modifiers::NONE);
    let asked = h.app.drain_platform_requests();
    assert!(matches!(
        asked[..],
        [PlatformRequest::RunLayoutCheck { .. }]
    ));
    h.app.stop_layout_check();
    h.app.show_document_view();
    // The cells with a layout are looked for once the edits pause.
    h.idle(40);
    assert_eq!(h.app.run_target(), RunTarget::Simulation);

    h.click("top.sim.circuit")?;
    h.click("top.sim.circuit.both")?;
    h.key(egui::Key::Escape, egui::Modifiers::NONE);
    h.app.drain_platform_requests();
    h.app.run_or_stop();
    let mut labels = Vec::new();
    for _ in 0..3 {
        for request in h.app.drain_platform_requests() {
            match request {
                PlatformRequest::RunLayoutCheck {
                    run_id,
                    tab_id,
                    check,
                } => {
                    let run = check.take().ok_or("the check was already taken")?;
                    h.app.deliver_layout_check(run_id, tab_id, run.run());
                }
                PlatformRequest::RunSimulation {
                    run_id,
                    tab_id,
                    deck,
                    ..
                } => {
                    labels.push(deck.contains("Xlayout"));
                    let done = SimDelivery {
                        raw_bytes: dock_support::RAW.to_vec(),
                        ..SimDelivery::default()
                    };
                    h.app.deliver_sim_result(run_id, tab_id, Ok(done));
                }
                _ => {}
            }
        }
    }
    assert_eq!(labels, [false, true], "{:?}", h.app.last_error());
    let data = h.app.session.sim_dataset().ok_or("no results")?;
    let corners: Vec<_> = data
        .plots
        .iter()
        .filter_map(|p| p.corner.as_deref())
        .collect();
    assert_eq!(corners, ["schematic", "layout"]);
    assert!(h.app.simulated_layouts()[0].contains("LVS not run"));

    // The menu at Run says how it went.
    h.idle(3);
    h.click("top.sim.circuit")?;
    assert!(h.has("top.sim.last") && h.has("top.sim.analysis"));
    h.key(egui::Key::Escape, egui::Modifiers::NONE);

    // Stopped while it extracts, a run asks for nothing more.
    h.app.run_or_stop();
    assert!(h.app.run_target_running());
    h.app.run_or_stop();
    assert!(!h.app.run_target_running());
    Ok(())
}

#[test]
fn a_typed_path_drops_old_results_and_return_shows_that_layout() -> Result<(), String> {
    let mut h = with_tools(false);
    run_on_host(&mut h, CheckPage::Drc)?;
    h.app.layout_checks.layout_path = "/d/top".to_owned();
    h.click("layout_checks.layout")?;
    h.key(egui::Key::End, egui::Modifiers::NONE);
    h.frame(vec![egui::Event::Text(".mag".to_owned())]);
    assert_eq!(h.app.layout_checks.layout_path, LAYOUT);
    assert!(h.app.layout_checks.drc.is_none(), "found in another file");

    h.key(egui::Key::Enter, egui::Modifiers::NONE);
    h.idle(3);
    assert_eq!(front(&h), Some("top.mag"));
    let open = h.app.session.loaded_layout().and_then(|l| l.path.clone());
    assert_eq!(open.as_deref(), Some(LAYOUT));
    Ok(())
}

/// Two schematics with their layouts in one folder: each check runs on the layout of the schematic
/// it was started from, and its result stays with that layout.
#[test]
fn each_schematic_keeps_to_its_own_layout() -> Result<(), String> {
    let mut h = with_tools(false);
    h.app.layout_checks.layout_path.clear();
    let sheet = "(lunarschem_sch (version 1))\n";
    for name in ["inv", "nand"] {
        let path = format!("/d/{name}.lsch");
        h.app
            .open_document(&format!("{name}.lsch"), sheet, Some(path))?;
    }
    h.idle(2);
    let doc = |h: &Harness, name: &str| {
        h.app
            .find_open_path(&format!("/d/{name}.lsch"))
            .ok_or(format!("{name}.lsch is not open"))
    };
    let checked = |h: &Harness| h.app.layout_checks.drc.as_ref().map(|r| r.cell.clone());

    // Opened one by one with `nand.lsch` shown; each brings its own schematic along.
    h.app.open_layout_path("/d/inv.mag");
    h.idle(2);
    assert_eq!(front(&h), Some("inv.mag"));
    assert_eq!(h.app.active_tab_index(), doc(&h, "inv")?);
    h.app.open_layout_path("/d/nand.mag");
    h.idle(2);
    assert_eq!(front(&h), Some("nand.mag"));
    assert_eq!(h.app.active_tab_index(), doc(&h, "nand")?);
    // The same file again goes to its tab.
    h.app.open_layout_path("/d/inv.mag");
    assert_eq!(h.app.file_tabs().len(), 2);

    // From the schematics, and with the other one shown before the run ends.
    let inv = doc(&h, "inv")?;
    let nand = doc(&h, "nand")?;
    h.app.reveal_tab(inv);
    let (run_id, tab_id, run) = start(&mut h, CheckPage::Drc)?;
    h.app.reveal_tab(nand);
    h.idle(2);
    h.app.deliver_layout_check(run_id, tab_id, run.run());
    h.idle(2);
    assert_eq!(checked(&h), None, "inv's result under nand");
    run_on_host(&mut h, CheckPage::Drc)?;
    assert_eq!(checked(&h).as_deref(), Some("nand"));
    h.app.reveal_tab(inv);
    h.idle(2);
    assert_eq!(checked(&h).as_deref(), Some("inv"));
    let markers = h.app.session.loaded_layout().map(|l| l.markers.len());
    assert_eq!(markers, Some(1), "inv's marker is on inv's layout");

    // A layout an agent loads for the schematic shown gets a tab too, and is what is checked.
    h.app
        .session
        .execute("layout.load", &serde_json::json!({ "path": LAYOUT }))
        .map_err(|e| e.to_string())?;
    h.idle(2);
    assert_eq!(h.app.file_tabs().len(), 3);
    run_on_host(&mut h, CheckPage::Drc)?;
    assert_eq!(checked(&h).as_deref(), Some("top"));

    // Closing a layout in front goes back to its schematic.
    let id = h.app.file_tabs()[1].id();
    h.app.show_file_tab(id);
    h.idle(1);
    h.click("layout.close")?;
    h.idle(2);
    assert_eq!((front(&h), h.app.file_tabs().len()), (None, 2));
    assert_eq!(h.app.active_tab_index(), nand);
    assert!(h.app.session.loaded_layout().is_none());
    Ok(())
}

/// Docking the checks, or showing a violation from there, keeps the layout in front: they used to
/// dock in the schematic behind it. A panel for the schematic only still goes there.
#[test]
fn the_checks_dock_beside_the_layout_in_front() -> Result<(), String> {
    let mut h = with_tools(false);
    h.app.open_layout_path(LAYOUT);
    h.idle(2);
    for (placement, button) in [
        (PanelPlacement::DockRight, "layout_checks.placement.right"),
        (PanelPlacement::DockBottom, "layout_checks.placement.bottom"),
    ] {
        h.click(button)?;
        assert_eq!(h.app.panels.placement(PanelId::LayoutChecks), placement);
        assert_eq!(front(&h), Some("top.mag"), "{placement:?}");
        let checks = h.rect(PanelId::LayoutChecks).ok_or("no checks")?;
        let layout = h.rect(PanelId::Layout).ok_or("no layout")?;
        assert!(!layout.shrink(2.0).intersects(checks), "{placement:?}");
    }
    run_on_host(&mut h, CheckPage::Drc)?;
    h.click("layout_checks.marker.0")?;
    assert_eq!(front(&h), Some("top.mag"));
    assert_eq!(h.app.layout_checks.view.active_marker, Some(0));

    h.app
        .set_panel_placement(PanelId::Waveforms, PanelPlacement::DockRight);
    h.app.open_panel(PanelId::Waveforms);
    h.idle(2);
    assert_eq!(front(&h), None);
    assert!(h.rect(PanelId::LayoutChecks).is_some(), "docked there too");
    Ok(())
}

/// What the host is asked to save: the save, the tab, and the file if it is known.
fn asked_save(h: &mut Harness) -> Result<(u64, u64, Option<String>, String), String> {
    let requests = h.app.drain_platform_requests();
    requests
        .into_iter()
        .find_map(|r| match r {
            PlatformRequest::SaveLayout {
                save_id,
                tab_id,
                path,
                suggested_name,
            } => Some((save_id, tab_id, path, suggested_name)),
            _ => None,
        })
        .ok_or_else(|| "no layout save was asked for".to_owned())
}

/// Shapes in the open cell of the layout in front.
fn shapes(h: &Harness) -> Option<usize> {
    let editor = &h.app.session.loaded_layout()?.editor;
    Some(editor.open_cell()?.shapes.len())
}

fn draw(h: &mut Harness) -> Result<(), String> {
    let rect = serde_json::json!({ "layer": "68/20", "rect": [0, 0, 1, 2] });
    let drawn = h.app.session.execute("layout.shape.add", &rect);
    drawn.map_err(|e| e.to_string())?;
    h.idle(2);
    Ok(())
}

/// A click on a layout in the browser's workspace reads it again: not over unsaved changes.
#[test]
fn reading_a_layout_again_keeps_its_unsaved_changes() -> Result<(), String> {
    let mut h = with_tools(false);
    h.app.new_layout();
    h.idle(3);
    draw(&mut h)?;
    h.app.request_save();
    let (save, id, ..) = asked_save(&mut h)?;
    let gds = h.app.layout_to_write(id, save, "/d/inv.gds")?;

    h.app.open_layout_bytes("box.gds", &gds, &[]);
    h.idle(2);
    let before = shapes(&h).ok_or("no layout")?;
    draw(&mut h)?;
    h.app.open_layout_bytes("box.gds", &gds, &[]);
    h.idle(2);
    assert_eq!(shapes(&h), Some(before + 1));
    Ok(())
}

/// A layout is drawn, undone and saved in its tab; closing one with changes asks first.
#[test]
fn a_new_layout_is_drawn_saved_and_not_closed_by_accident() -> Result<(), String> {
    let mut h = with_tools(false);
    h.app.new_layout();
    h.idle(3);
    assert_eq!(front(&h), Some("rc_lowpass"), "named as the schematic");
    assert!(h.has("layout.edit") && h.has("layout.save"));
    let (tab, wires) = (h.app.file_tabs()[0].id(), h.app.session.history().len());
    assert!(h.app.unsaved_layouts().is_empty());

    draw(&mut h)?;
    let view = h.control("layout.view")?;
    assert_eq!(shapes(&h), Some(1));
    assert_eq!(h.app.unsaved_layouts().len(), 1);

    // Undo goes to the layout wherever the pointer is.
    for over in [view.center(), egui::pos2(view.center().x, 2.0)] {
        h.frame(vec![egui::Event::PointerMoved(over)]);
        h.key(egui::Key::Z, egui::Modifiers::COMMAND);
        h.idle(2);
        assert_eq!(shapes(&h), Some(0), "{over:?}");
        h.key(
            egui::Key::Z,
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        );
        h.idle(2);
        assert_eq!(shapes(&h), Some(1), "{over:?}");
    }
    assert_eq!(h.app.session.history().len(), wires, "the schematic's own");

    // Closing asks; Save closes the tab only when the file is written.
    h.click("layout.close")?;
    h.idle(2);
    h.click("modal.close_tab.save")?;
    h.idle(2);
    let (save, id, path, name) = asked_save(&mut h)?;
    assert_eq!((id, path, name.as_str()), (tab, None, "rc_lowpass.gds"));
    h.app.abandon_layout_save(id, save);
    assert_eq!(h.app.unsaved_layouts().len(), 1, "a cancelled save");

    // Saved while more was drawn: that stays unsaved, and the tab open.
    h.app.request_save();
    let (save, id, ..) = asked_save(&mut h)?;
    let gds = h.app.layout_to_write(id, save, "/d/inv.gds")?;
    assert!(lunarlayout::parse_gds(&gds).is_ok());
    // A box by its two corners on the canvas.
    let open = h.app.session.loaded_layout().ok_or("no layout")?;
    let view = &mut h.app.layout_checks.view;
    view.set_edit_layer(open.layout(), "68/20");
    h.click("layout.tool.box")?;
    let view = h.control("layout.view")?;
    let start = view.left_center() + egui::vec2(60.0, 0.0);
    for corner in [start, start + egui::vec2(40.0, 30.0)] {
        h.frame(vec![egui::Event::PointerMoved(corner)]);
        h.button(corner, true);
        h.button(corner, false);
        h.idle(2);
    }
    assert_eq!(shapes(&h), Some(2));
    h.app.finish_layout_save(id, save, "/d/inv.gds");
    h.idle(2);
    assert_eq!(front(&h), Some("inv.gds"));
    assert_eq!(h.app.unsaved_layouts().len(), 1);

    // Opening the file does not read it over the changes.
    h.app.open_layout_path("/d/inv.gds");
    h.idle(2);
    assert_eq!((shapes(&h), h.app.file_tabs().len()), (Some(2), 1));

    h.click("layout.close")?;
    h.idle(2);
    h.click("modal.close_tab.discard")?;
    h.idle(2);
    assert!(h.app.file_tabs().is_empty());
    Ok(())
}

/// The tools are away until Edit is on, and Edit keeps the view. A Magic layout, which could not be
/// saved, is only viewed.
#[test]
fn an_opened_layout_is_changed_only_after_edit() -> Result<(), String> {
    let mut h = with_tools(false);
    h.app.open_layout_path("/d/chip.gds");
    h.idle(2);
    assert!(!h.has("layout.tool.box") && !h.has("layout.save"));
    let shown = h.app.session.loaded_layout().ok_or("no layout")?;
    let hidden: std::collections::HashSet<_> =
        shown.layout().layer_ids("68/20").into_iter().collect();
    assert_eq!(hidden.len(), 1);
    h.app.layout_checks.view.hidden.clone_from(&hidden);
    h.click("layout.edit")?;
    assert!(h.has("layout.tool.box") && h.has("layout.save"));
    assert_eq!(h.app.layout_checks.view.hidden, hidden);

    // Undo from the menus is the layout's while it is in front, not the schematic's behind it.
    let steps = h.app.session.history().cursor();
    draw(&mut h)?;
    h.app.execute_palette_command("edit.undo");
    h.idle(2);
    assert_eq!(shapes(&h), Some(1));
    assert_eq!(h.app.session.history().cursor(), steps);
    assert!(h.app.unsaved_layouts().is_empty());

    // Saved to the file it is from.
    draw(&mut h)?;
    h.click("layout.save")?;
    let (save, id, path, _) = asked_save(&mut h)?;
    let path = path.ok_or("no file to save to")?;
    h.app.layout_to_write(id, save, &path)?;
    h.app.finish_layout_save(id, save, &path);
    h.idle(2);
    assert!(h.app.unsaved_layouts().is_empty());
    assert_eq!(h.app.layout_checks.view.hidden, hidden, "the view stays");

    h.app.open_layout_path(LAYOUT);
    h.idle(2);
    h.click("layout.edit")?;
    assert!(!h.app.layout_checks.editing && !h.has("layout.tool.box"));
    Ok(())
}

/// Do what a desktop host does with the cells asked for. Returns how many questions there were.
fn read_cells(h: &mut Harness) -> usize {
    let requests = h.app.drain_platform_requests();
    let mut count = 0;
    for request in requests {
        if let PlatformRequest::ReadCells { tab_id, read } = request {
            count += 1;
            if let Some(answer) = read.answer() {
                h.app.deliver_cells(tab_id, answer);
            }
        }
    }
    h.idle(2);
    count
}

/// A cell of a file goes into the layout that asked, though another one is in front when it was read.
#[test]
fn a_cell_of_another_file_is_placed_in_the_layout_that_asked() -> Result<(), String> {
    let mut h = with_tools(false);
    h.app.new_layout();
    h.idle(3);
    let tab = h.app.file_tabs()[0].id();
    h.click("layout.tool.cell")?;
    h.idle(2);
    // The libraries of the PDK first, without anybody asking for them.
    assert_eq!(read_cells(&mut h), 1);
    h.click("layout.place_file")?;
    h.idle(2);
    let asked = h.app.drain_platform_requests();
    assert!(asked.contains(&PlatformRequest::OpenCellFileDialog { tab_id: tab }));

    h.app.open_layout_path("/d/nand.mag");
    h.idle(2);
    h.app.pick_cell_file(tab, "/d/chip.gds");
    assert_eq!(front(&h), Some("nand.mag"));
    h.app.show_file_tab(tab);
    h.idle(2);
    // The list of the file, then its only cell.
    assert_eq!((read_cells(&mut h), read_cells(&mut h)), (1, 1));
    h.click("layout.view")?;
    h.idle(2);
    let layout = h.app.session.loaded_layout().ok_or("no layout")?;
    assert!(layout.layout().cell("chip").is_some());
    assert_eq!(layout.editor.open_cell().map(|c| c.refs.len()), Some(1));
    assert_eq!(layout.editor.undo_label(), Some("Place Cell"));
    Ok(())
}
