// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless tests for what the pointer may do to a floating panel: a click
//! never moves or resizes it, and an edge drag does just what it says.

mod dock_support;

use dock_support::{Harness, RAW, body_control, prefix};
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use ferroschem_ui_egui::components::panel::spec;
use ferroschem_ui_egui::{PanelId, PanelPlacement};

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
    for id in PanelId::ALL {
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
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

#[test]
fn an_edge_drag_follows_the_pointer_and_leaves_the_other_corner() -> Result<(), String> {
    let mut failures = Vec::new();
    for id in PanelId::ALL {
        for hover in [true, false] {
            for (right, delta) in [(true, 60.0), (true, -60.0), (false, 40.0), (false, -100.0)] {
                let mut h = open(id);
                // Moved first, as a user would have, so it is off its default.
                let title = h.control(&format!("{}.title", prefix(id)))?.center();
                h.drag(title, title + Vec2::new(-40.0, -10.0));
                h.idle(30);
                let before = rect(&h, id)?;
                let from = if right {
                    Pos2::new(before.right() - 1.0, before.center().y)
                } else {
                    Pos2::new(before.center().x, before.bottom() - 1.0)
                };
                let step = if right {
                    Vec2::new(delta, 0.0)
                } else {
                    Vec2::new(0.0, delta)
                };
                h.frame(vec![Event::PointerMoved(Pos2::new(40.0, 120.0))]);
                if hover {
                    h.frame(vec![Event::PointerMoved(from)]);
                    h.idle(2);
                }
                h.button(from, true);
                for n in 1..=30_u8 {
                    let at = from + step * (f32::from(n) / 30.0);
                    h.frame(vec![Event::PointerMoved(at)]);
                }
                h.button(from + step, false);
                h.idle(30);
                let after = rect(&h, id)?;
                let case = format!("{id:?} hover={hover} right={right} {delta}: ");
                if (after.min - before.min).length() > 0.5 {
                    failures.push(format!("{case}corner moved {before:?} -> {after:?}"));
                }
                let (gained, least, edge) = if right {
                    let edge = h.app.last_layout.canvas_rect.ok_or("no canvas")?.right();
                    (
                        after.width() - before.width(),
                        spec(id).min_size.x + 30.0,
                        edge - after.right(),
                    )
                } else {
                    let edge = h.app.last_layout.canvas_rect.ok_or("no canvas")?.bottom();
                    (
                        after.height() - before.height(),
                        spec(id).min_size.y + 30.0,
                        edge - after.bottom(),
                    )
                };
                let size = if right { after.width() } else { after.height() };
                let stopped = (delta < 0.0 && size <= least) || (delta > 0.0 && edge <= 9.0);
                if !stopped && (gained - delta).abs() > 4.0 {
                    failures.push(format!("{case}gained {gained} {before:?} -> {after:?}"));
                }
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

/// egui moves a dragged window itself; that must not show, not even for the
/// one frame before the panel would be put back.
#[test]
fn a_jump_onto_a_button_does_not_move_the_panel_for_even_a_frame() -> Result<(), String> {
    let mut failures = Vec::new();
    for id in PanelId::ALL {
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
