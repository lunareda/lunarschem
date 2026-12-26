// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless tests for what the pointer may do to a floating panel: a click
//! never moves or resizes it.

mod dock_support;

use dock_support::{Harness, RAW, WORKSPACE, body_control, prefix};
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use lunarschem_ui_egui::{PanelId, PanelPlacement};

/// How a pointer gets to where it presses.
#[derive(Debug, Clone, Copy)]
enum Arrival {
    /// Hovers there first.
    Hover,
    /// Jumps there from across the window in the frame it presses.
    Jump,
    /// Jumps, presses and releases all in one frame.
    OneFrame,
    /// Presses and wobbles by a few points before releasing.
    Wobble,
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn open(id: PanelId) -> Harness {
    let mut h = Harness::new();
    h.size = Vec2::new(1376.0, 640.0);
    h.app.deliver_raw_import("test.raw", RAW);
    h.app.close_panel(PanelId::Waveforms);
    h.idle(5);
    h.open(id, PanelPlacement::Floating);
    h.idle(30);
    h
}

fn click(h: &mut Harness, at: Pos2, arrival: Arrival) {
    h.frame(vec![Event::PointerMoved(Pos2::new(40.0, 120.0))]);
    h.idle(30);
    match arrival {
        Arrival::Hover => {
            h.frame(vec![Event::PointerMoved(at)]);
            h.idle(2);
            h.button(at, true);
            h.button(at, false);
        }
        Arrival::Jump => {
            h.button(at, true);
            h.button(at, false);
        }
        Arrival::OneFrame => h.frame(vec![
            Event::PointerMoved(at),
            button(at, true),
            button(at, false),
        ]),
        Arrival::Wobble => {
            h.button(at, true);
            let off = at + Vec2::new(3.0, 2.0);
            h.frame(vec![Event::PointerMoved(off)]);
            h.button(off, false);
        }
    }
    h.idle(30);
}

fn rect(h: &Harness, id: PanelId) -> Result<Rect, String> {
    h.rect(id).ok_or(format!("{id:?} not drawn"))
}

#[test]
fn a_click_never_moves_or_resizes_a_panel() -> Result<(), String> {
    let mut failures = Vec::new();
    for id in WORKSPACE {
        for arrival in [
            Arrival::Hover,
            Arrival::Jump,
            Arrival::OneFrame,
            Arrival::Wobble,
        ] {
            for target in ["title", "body", "right edge", "bottom edge"] {
                let mut h = open(id);
                let before = rect(&h, id)?;
                let at = match target {
                    "title" => h.control(&format!("{}.title", prefix(id)))?.center(),
                    "body" => h.control(body_control(id))?.center(),
                    "right edge" => Pos2::new(before.right() - 1.0, before.center().y),
                    _ => Pos2::new(before.center().x, before.bottom() - 1.0),
                };
                click(&mut h, at, arrival);
                let after = rect(&h, id)?;
                if (after.min - before.min).length() > 0.5
                    || (after.max - before.max).length() > 0.5
                {
                    failures.push(format!(
                        "{id:?} {arrival:?} {target}: {before:?} -> {after:?}"
                    ));
                }
            }
        }
    }
    // egui moves a dragged window itself: a jump onto close or expand must not
    // show that, not even for the frame before the card is put back.
    for id in WORKSPACE {
        for collapsed in [false, true] {
            let mut h = open(id);
            h.app.panels.set_collapsed(id, collapsed);
            h.idle(30);
            let before = rect(&h, id)?;
            let name = if collapsed { "expand" } else { "close" };
            let at = h.control(&format!("{}.{name}", prefix(id)))?.center();
            h.frame(vec![Event::PointerMoved(Pos2::new(40.0, 120.0))]);
            h.idle(30);
            h.button(at, true);
            let during = rect(&h, id)?;
            if (during.min - before.min).length() > 0.5 {
                failures.push(format!(
                    "{id:?} collapsed={collapsed}: {before:?} -> {during:?}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

/// The order seen live: Find dragged, ERC opened, Re-run clicked from far away,
/// then ERC's bottom edge dragged.
#[test]
fn rerunning_erc_leaves_its_panel_where_it_is() -> Result<(), String> {
    let mut h = Harness::new();
    h.size = Vec2::new(1376.0, 640.0);
    h.idle(5);
    h.open(PanelId::FindReplace, PanelPlacement::Floating);
    let title = h.control("find.title")?.center();
    h.drag(title, title + Vec2::new(-150.0, 90.0));
    h.app.open_panel(PanelId::Erc);
    h.idle(10);
    let before = rect(&h, PanelId::Erc)?;
    let rerun = h.control("erc.rerun")?.center();
    h.button(rerun, true);
    h.button(rerun, false);
    h.idle(10);
    assert!(h.app.erc_panel.report.is_some());
    assert_eq!(rect(&h, PanelId::Erc)?, before);
    assert_eq!(h.app.panels.erc.floating_pos, None);
    Ok(())
}
