// SPDX-License-Identifier: GPL-3.0-or-later
//! Independent checks of the left dock (catch-up tests): the width kept across
//! a close, the seam with the wire tool, hand-overs, AI features and symbols.

mod dock_support;

use PanelId::{Assistant, SimSetup};
use PanelPlacement::{DockLeft, DockRight, Floating};
use dock_support::{Harness, RAW};
use egui::{Pos2, Vec2};
use ferroschem_ui_egui::{ActiveTool, PanelId, PanelPlacement};

const WIDE: Vec2 = Vec2::new(1440.0, 900.0);
const SYMBOL: &str = "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1\"}\n";
const WIRES: &str = "v {xschem version=3.4.8}\nN 0 0 40 0 {}\nN 0 40 40 40 {}\n";

/// A harness with a waveform loaded and its panel closed, so the docks are the
/// only panels on screen.
fn quiet(size: Vec2) -> Harness {
    let mut h = Harness::new();
    h.size = size;
    h.app.deliver_raw_import("test.raw", RAW);
    h.app.close_panel(PanelId::Waveforms);
    h.idle(5);
    h
}

#[test]
fn the_left_dock_keeps_its_width_when_closed_and_reopened() -> Result<(), String> {
    let mut h = quiet(WIDE);
    h.open(SimSetup, DockLeft);
    let grip = h.rect(SimSetup).ok_or("not docked")?;
    let from = Pos2::new(grip.right() - 1.0, grip.center().y);
    h.drag(from, from + Vec2::new(150.0, 0.0));
    let width = h.rect(SimSetup).ok_or("gone")?.width();
    h.app.close_panel(SimSetup);
    h.idle(5);
    h.open(SimSetup, DockLeft);
    let again = h.rect(SimSetup).ok_or("not docked")?.width();
    assert!((again - width).abs() <= 1.0, "{width} then {again}");
    h.open(Assistant, DockLeft);
    let shared = h.rect(Assistant).ok_or("not docked")?.width();
    assert!((shared - width).abs() <= 1.0, "{width} then {shared}");
    Ok(())
}

#[test]
fn a_drag_on_the_left_seam_with_the_wire_tool_draws_no_wire() -> Result<(), String> {
    let mut h = quiet(WIDE);
    h.app.load_document_text("seam.sch", WIRES)?;
    h.open(Assistant, DockLeft);
    h.app.set_tool(ActiveTool::Wire);
    h.idle(5);
    let revision = h.app.session.revision();
    let dock = h.rect(Assistant).ok_or("not docked")?;
    let from = Pos2::new(dock.right() + 2.0, dock.center().y);
    h.drag(from, from + Vec2::new(-120.0, 60.0));
    assert_eq!(
        h.app.session.revision(),
        revision,
        "a wire was drawn from the seam"
    );
    // The drag went to the dock: it is not left at its old width.
    assert_ne!(h.rect(Assistant).map(|r| r.width()), Some(dock.width()));
    Ok(())
}

#[test]
fn moves_and_a_close_in_the_same_frame_hand_over_correctly() -> Result<(), String> {
    let mut h = quiet(WIDE);
    let base = h.canvas()?.left();
    h.open(SimSetup, Floating);
    h.open(Assistant, Floating);
    h.app.set_panel_placement(SimSetup, DockLeft);
    h.app.set_panel_placement(Assistant, DockLeft);
    h.app.close_panel(Assistant);
    h.idle(5);
    assert!(!h.app.panels.assistant.open && h.rect(Assistant).is_none());
    assert!(h.rect(SimSetup).is_some(), "no hand-over to Sim Setup");
    assert!(h.canvas()?.left() > base + 100.0);
    // Moving the only panel of the dock away in the same frame empties it.
    h.app.set_panel_placement(SimSetup, DockRight);
    h.idle(5);
    assert!(
        (h.canvas()?.left() - base).abs() <= 1.0,
        "{:?}",
        h.canvas()?
    );
    Ok(())
}

#[test]
fn turning_ai_features_off_keeps_the_sim_setup_and_gives_back_the_dock() -> Result<(), String> {
    let mut h = quiet(WIDE);
    let base = h.canvas()?.left();
    h.open(SimSetup, DockLeft);
    h.open(Assistant, DockLeft);
    h.app.set_show_ai_features(false);
    h.idle(5);
    let dock = h
        .rect(SimSetup)
        .ok_or("Sim Setup lost with the Assistant")?;
    assert!(h.canvas()?.left() >= dock.right() - 1.0);
    assert!(h.rect(Assistant).is_none());
    assert!(!h.has("ai.panel.dock_tab"));
    h.app.close_panel(SimSetup);
    h.idle(5);
    assert!(
        (h.canvas()?.left() - base).abs() <= 1.0,
        "{:?}",
        h.canvas()?
    );
    Ok(())
}

#[test]
fn a_symbol_hides_sim_setup_on_the_left_and_not_the_assistant() -> Result<(), String> {
    let mut h = quiet(WIDE);
    let base = h.canvas()?.left();
    h.open(SimSetup, DockLeft);
    h.open(Assistant, DockLeft);
    h.app.load_document_text("part.sym", SYMBOL)?;
    h.idle(5);
    assert!(h.rect(SimSetup).is_none(), "Sim Setup docked over a symbol");
    assert!(h.app.panels.sim_setup.open);
    assert!(
        h.rect(Assistant).is_some(),
        "the Assistant hid with a symbol"
    );
    h.app.close_panel(Assistant);
    h.idle(5);
    assert!(
        (h.canvas()?.left() - base).abs() <= 1.0,
        "{:?}",
        h.canvas()?
    );
    Ok(())
}
