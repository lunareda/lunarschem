// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for the Layout Checks and Layout panels: runs that go to the host, what
//! they found, and that a run which did not finish is never shown as clean.

mod dock_support;

use std::sync::Arc;

use dock_support::{Harness, placements};
use ferroschem_ui_egui::{
    CHECKS_NEED_BRIDGE, CheckPage, CheckStatus, NO_LAYOUT_YET, PanelId, PanelPlacement,
    PlatformRequest, Verdict,
};
use ferroschem_verify::{Tool, ToolHost, ToolOutput, ToolRequest, VerifyError};

const LAYOUT: &str = "/d/top.mag";

/// A PDK, a one-rectangle layout, a Magic that finds one violation and extracts one resistor.
/// With `missing`, no program can be started.
#[derive(Debug)]
struct FakeTools {
    missing: bool,
}

impl ToolHost for FakeTools {
    fn read_file(&self, path: &str, _max: usize) -> Result<Vec<u8>, VerifyError> {
        match path {
            LAYOUT => {
                Ok(b"magic\ntech sky130A\n<< metal1 >>\nrect 0 0 100 200\n<< end >>\n".to_vec())
            }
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
            || path.ends_with("sky130A.magicrc")
            || path.ends_with("sky130A_setup.tcl"))
        .then(|| path.to_owned())
    }
    fn list_dir(&self, path: &str) -> Vec<String> {
        if path == "/pdk" {
            vec!["sky130A".to_owned()]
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
                    ("ferroschem_result.txt", "done\n"),
                    (
                        "layout.spice",
                        ".subckt top a b\nR0 a b rpoly w=1 l=2\n.ends\n",
                    ),
                ]
            } else {
                vec![(
                    "ferroschem_result.txt",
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
    let mut h = Harness::new();
    h.app
        .set_layout_tool_host(Some(Arc::new(FakeTools { missing })));
    LAYOUT.clone_into(&mut h.app.layout_checks.layout_path);
    h.open(PanelId::LayoutChecks, PanelPlacement::Floating);
    h
}

/// Start the check of `page` and do what a desktop host does with it: run it and hand it back.
fn run_on_host(h: &mut Harness, page: CheckPage) -> Result<(), String> {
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

#[test]
fn a_drc_run_lists_its_violations_and_a_marker_opens_the_layout() -> Result<(), String> {
    let mut h = with_tools(false);
    run_on_host(&mut h, CheckPage::Drc)?;
    let drc = h.app.layout_checks.drc.as_ref().ok_or("no DRC result")?;
    assert_eq!((drc.violations, drc.verdict), (1, Verdict::Fail));
    assert!(h.has("layout_checks.marker.0"));

    h.click("layout_checks.marker.0")?;
    h.idle(3);
    assert!(h.app.panel_open_here(PanelId::Layout));
    assert!(h.has("layout.view"), "the layout is drawn");
    // The row and the view's own arrows stand on the same violation.
    assert_eq!(h.app.layout_checks.view.active_marker, Some(0));
    let layout = h.app.session.loaded_layout().ok_or("no layout")?;
    assert_eq!(layout.marker_rows, [0]);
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
    assert!(h.app.panel_open_here(PanelId::Layout));
    let open = h.app.session.loaded_layout().and_then(|l| l.path.clone());
    assert_eq!(open.as_deref(), Some(LAYOUT));
    Ok(())
}
