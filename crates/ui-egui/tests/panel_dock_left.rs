// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for the left dock: how it shrinks the canvas, what
//! fits inside it, the seam drag, and the tabs it shares.

mod dock_support;

use dock_support::{Harness, RAW, WORKSPACE};
use egui::{Key, Modifiers, Pos2, Rect, Vec2};
use ferroschem_ui_egui::{ActiveTool, PanelId, PanelPlacement};

/// The side docks that may stand on the left, and two that may stand opposite.
const LEFT: [PanelId; 2] = [PanelId::SimSetup, PanelId::Assistant];

/// Press on the seam between the left dock `dock` and the canvas.
fn left_seam(dock: Rect) -> Pos2 {
    Pos2::new(dock.right(), dock.center().y)
}

#[test]
fn a_left_dock_shrinks_the_canvas_from_the_left_and_fit_stays_inside() -> Result<(), String> {
    for id in LEFT {
        let mut h = Harness::new();
        h.app.deliver_raw_import("test.raw", RAW);
        h.app.close_panel(PanelId::Waveforms);
        h.idle(5);
        let before = h.canvas()?;
        h.open(id, PanelPlacement::DockLeft);
        let dock = h.rect(id).ok_or("not docked")?;
        let canvas = h.canvas()?;
        assert!(canvas.left() >= dock.right() - 1.0, "{canvas:?} {dock:?}");
        assert_eq!(canvas.right(), before.right(), "{id:?}");

        h.key(Key::F, Modifiers::NONE);
        let visible = h.app.last_layout.unoccluded_rect.ok_or("no viewport")?;
        assert!(visible.x >= f64::from(canvas.left()), "{visible:?}");
        let bounds = h.app.current_scene().bounds.ok_or("empty scene")?;
        for corner in [bounds.min, bounds.max] {
            let at = h.app.camera.world_to_screen(corner);
            assert!(
                at.x >= visible.x - 1.0 && at.x <= visible.x + visible.width + 1.0,
                "{at:?} outside {visible:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn moving_a_dock_across_the_canvas_fits_again() {
    let mut h = Harness::new();
    h.open(PanelId::Assistant, PanelPlacement::DockRight);
    h.app.set_panel_collapsed(PanelId::Inspector, false);
    h.key(Key::F, Modifiers::NONE);
    let before = h.app.camera.offset;
    h.app
        .set_panel_placement(PanelId::Assistant, PanelPlacement::DockLeft);
    h.idle(5);
    assert_ne!(h.app.camera.offset, before);
}

#[test]
fn both_side_docks_and_the_bottom_dock_leave_a_canvas() -> Result<(), String> {
    for size in [Vec2::new(1440.0, 900.0), Vec2::new(640.0, 740.0)] {
        for left in LEFT {
            for right in WORKSPACE.into_iter().filter(|&id| id != left) {
                let mut h = Harness::new();
                h.size = size;
                h.app.deliver_raw_import("test.raw", RAW);
                h.app.close_panel(PanelId::Waveforms);
                let bottom = if right == PanelId::Netlist {
                    PanelId::ScriptConsole
                } else {
                    PanelId::Netlist
                };
                h.open(right, PanelPlacement::DockRight);
                h.open(left, PanelPlacement::DockLeft);
                if bottom != left {
                    h.open(bottom, PanelPlacement::DockBottom);
                }
                let case = format!("{size:?} {left:?} {right:?}");
                let canvas = h.canvas()?;
                let l = h.rect(left).ok_or(format!("{case}: no left dock"))?;
                let r = h.rect(right).ok_or(format!("{case}: no right dock"))?;
                assert!(canvas.width() >= 129.0, "{case}: {canvas:?}");
                assert!(canvas.height() >= 200.0, "{case}: {canvas:?}");
                assert!(l.right() <= canvas.left() + 1.0, "{case}: {l:?}");
                assert!(r.left() >= canvas.right() - 1.0, "{case}: {r:?}");

                // Neither seam can be dragged over the canvas or the other dock.
                h.drag(left_seam(l), Pos2::new(size.x, l.center().y));
                assert!(h.canvas()?.width() >= 129.0, "{case}: {:?}", h.canvas()?);
                let r = h.rect(right).ok_or("no right dock")?;
                h.drag(
                    Pos2::new(r.left(), r.center().y),
                    Pos2::new(0.0, r.center().y),
                );
                assert!(h.canvas()?.width() >= 129.0, "{case}: {:?}", h.canvas()?);
            }
        }
    }
    Ok(())
}

#[test]
fn two_panels_docked_left_share_tabs() -> Result<(), String> {
    let mut h = Harness::new();
    h.open(PanelId::SimSetup, PanelPlacement::DockLeft);
    h.open(PanelId::Assistant, PanelPlacement::DockLeft);
    assert!(h.has("sim.drawer.dock_tab") && h.has("ai.panel.dock_tab"));
    assert!(h.rect(PanelId::SimSetup).is_none());

    h.click("sim.drawer.dock_tab")?;
    assert!(h.rect(PanelId::SimSetup).is_some());
    assert!(h.rect(PanelId::Assistant).is_none());
    h.click("sim.drawer.dock_tab.close")?;
    assert!(!h.app.panels.sim_setup.open);
    assert!(h.rect(PanelId::Assistant).is_some());

    // Docked panels stay open on Esc.
    h.key(Key::Escape, Modifiers::NONE);
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.app.panels.assistant.open);
    Ok(())
}

#[test]
fn dragging_the_left_seam_resizes_the_dock_and_leaves_the_canvas_alone() -> Result<(), String> {
    for id in LEFT {
        for tool in [ActiveTool::Select, ActiveTool::BoxSelect] {
            let mut h = Harness::new();
            h.app.deliver_raw_import("test.raw", RAW);
            h.app.close_panel(PanelId::Waveforms);
            h.open(id, PanelPlacement::DockLeft);
            h.app.set_tool(tool);
            h.idle(10);
            let start = h.rect(id).ok_or("not docked")?;
            h.idle(10);
            assert_eq!(h.rect(id), Some(start), "{id:?}: drifts");
            h.app.select_all();
            let selection = h.app.session.selection.clone();

            // Press just inside the canvas, within reach of the handle.
            let from = left_seam(start) + Vec2::new(2.0, 0.0);
            h.drag(from, from + Vec2::new(90.0, 0.0));
            let grown = h.rect(id).ok_or("gone")?;
            let gained = grown.width() - start.width();
            assert!((gained - 90.0).abs() <= 6.0, "{id:?}: gained {gained}");
            for _ in 0..10 {
                h.idle(1);
                assert_eq!(h.rect(id), Some(grown), "{id:?}: unstable");
            }
            assert_eq!(h.app.session.selection, selection, "{id:?} {tool:?}");

            // With the wire tool a middle drag pans, but not from the seam.
            h.app.set_tool(ActiveTool::Wire);
            h.idle(2);
            let pan = h.app.camera.offset;
            let seam = left_seam(grown) + Vec2::new(2.0, 0.0);
            middle_drag(&mut h, seam, seam + Vec2::new(0.0, 80.0));
            assert_eq!(h.app.camera.offset, pan, "{id:?}: panned");
            // Clear of the floating cards, the same drag does pan.
            let free = h.app.last_layout.unoccluded_rect.ok_or("no viewport")?;
            let inside = Pos2::new(
                (free.x + free.width * 0.5) as f32,
                (free.y + free.height * 0.5) as f32,
            );
            middle_drag(&mut h, inside, inside + Vec2::new(0.0, 80.0));
            assert_ne!(h.app.camera.offset, pan, "{id:?}: the drag does nothing");
        }
    }
    Ok(())
}

fn middle_drag(h: &mut Harness, from: Pos2, to: Pos2) {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Middle,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.frame(vec![egui::Event::PointerMoved(from)]);
    h.frame(vec![button(from, true)]);
    for step in 1..=10_u8 {
        let pos = from.lerp(to, f32::from(step) / 10.0);
        h.frame(vec![egui::Event::PointerMoved(pos)]);
    }
    h.frame(vec![button(to, false)]);
    h.idle(2);
}
