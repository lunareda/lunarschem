// SPDX-License-Identifier: GPL-3.0-or-later
//! Side cards at the canvas edges: which edge a pushed card keeps, the view
//! during a drag, narrow-window folding, expanded cards inside the canvas, and
//! the switches that fold a card under a dock. Complements `side_panels.rs`.

mod dock_support;

use dock_support::Harness;
use egui::{Event, Pos2, Rect, Vec2};
use lunarschem_ui_egui::{LunarSchemUi, PanelId, PanelPlacement};

use PanelId::{Assistant, Browser, Inspector};
use PanelPlacement::{DockLeft, DockRight};

const SIDES: [PanelId; 2] = [Browser, Inspector];
/// Clamping keeps a panel this far inside the canvas.
const CANVAS_MARGIN: f32 = 8.0;

/// A window with the given font size, laid out and settled.
fn sized(width: f32, height: f32, font: f32) -> Harness {
    let mut h = Harness {
        ctx: egui::Context::default(),
        app: LunarSchemUi::new(),
        size: Vec2::new(width, height),
    };
    h.app.set_ui_font_size(font);
    h.idle(4);
    h
}

fn card(h: &Harness, id: PanelId) -> Result<Rect, String> {
    h.rect(id).ok_or_else(|| format!("{id:?} is not drawn"))
}

fn title(h: &Harness, id: PanelId) -> Result<Pos2, String> {
    Ok(h.control(&format!("{}.title", dock_support::prefix(id)))?
        .center())
}

/// Drag a card's title by `dx` pixels.
fn shift(h: &mut Harness, id: PanelId, dx: f32) -> Result<(), String> {
    let from = title(h, id)?;
    h.drag(from, from + Vec2::new(dx, 0.0));
    h.idle(5);
    Ok(())
}

/// `id` is a tab flush against the edge that `side` names.
fn assert_tab(h: &Harness, id: PanelId, side: PanelPlacement) -> Result<Rect, String> {
    let (canvas, tab) = (h.canvas()?, card(h, id)?);
    let gap = if side == DockLeft {
        tab.left() - canvas.left()
    } else {
        canvas.right() - tab.right()
    };
    assert!(gap.abs() < 0.5, "{id:?} at {side:?}: {tab:?} in {canvas:?}");
    Ok(tab)
}

/// The room fit-to-view leaves free at the left and the right of the canvas.
fn insets(h: &Harness) -> Result<(f32, f32), String> {
    let canvas = h.canvas()?;
    let free = h.app.last_layout.unoccluded_rect.ok_or("no free rect")?;
    let left = free.x as f32 - canvas.left();
    let right = canvas.right() - (free.x + free.width) as f32;
    Ok((left, right))
}

fn camera(h: &Harness) -> (f64, f64, f64) {
    let camera = &h.app.camera;
    (camera.offset.x, camera.offset.y, camera.zoom)
}

#[test]
fn a_left_card_pushed_by_a_narrow_canvas_keeps_its_left_edge() -> Result<(), String> {
    let mut h = sized(1440.0, 900.0, 13.0);
    // Moved into the left half: it belongs to the left edge.
    shift(&mut h, Browser, 388.0)?;
    let moved = card(&h, Browser)?;
    assert!((moved.left() - 400.0).abs() < 2.0, "{moved:?}");
    h.click("browser.toggle")?;
    assert_tab(&h, Browser, DockLeft)?;
    h.click("browser.toggle")?;
    let again = card(&h, Browser)?;
    assert!((again.min - moved.min).length() < 1.0, "{again:?}");

    // Too narrow for the card at its place: the Browser folds, and it opens
    // pushed in from the right edge. (A window under 600 points wide is a
    // phone's, where the side cards are sheets instead.)
    h.size = Vec2::new(600.0, 740.0);
    h.idle(8);
    assert!(
        h.app.panels.get(Browser).collapsed,
        "narrow canvas folds it"
    );
    assert_tab(&h, Browser, DockLeft)?;
    h.click("browser.toggle")?;
    let canvas = h.canvas()?;
    let pushed = card(&h, Browser)?;
    assert!(
        pushed.right() <= canvas.right() - CANVAS_MARGIN + 1.0 && pushed.left() < moved.left(),
        "{pushed:?} in {canvas:?}"
    );
    // Its centre is right of the canvas centre, so only the edge it had says
    // left. A centre-based rule would send its tab to the right.
    assert!(
        pushed.center().x > canvas.center().x,
        "{pushed:?} in {canvas:?}"
    );
    h.click("browser.toggle")?;
    assert_tab(&h, Browser, DockLeft)?;

    // Grown back: the card returns to its place, still on the left.
    h.size = Vec2::new(1440.0, 900.0);
    h.idle(8);
    assert!(
        h.app.panels.get(Browser).collapsed,
        "growing does not unfold"
    );
    h.click("browser.toggle")?;
    let back = card(&h, Browser)?;
    assert!(
        (back.min - moved.min).length() < 2.0,
        "{back:?} vs {moved:?}"
    );
    h.click("browser.toggle")?;
    assert_tab(&h, Browser, DockLeft)?;
    Ok(())
}

#[test]
fn the_view_does_not_move_on_any_frame_of_a_drag() -> Result<(), String> {
    for (id, sign) in [(Browser, 1.0_f32), (Inspector, -1.0)] {
        let mut h = sized(1440.0, 900.0, 13.0);
        let view = camera(&h);
        let start = card(&h, id)?;
        let from = title(&h, id)?;
        h.frame(vec![Event::PointerMoved(from)]);
        h.button(from, true);
        // Out towards the far edge and back, across the middle.
        for step in 1..=60_u8 {
            let steps = if step <= 30 { step } else { 60 - step };
            let pos = from + Vec2::new(sign * 1000.0 * f32::from(steps) / 30.0, 0.0);
            h.frame(vec![Event::PointerMoved(pos)]);
            assert_eq!(camera(&h), view, "{id:?} frame {step}");
            let (left, right) = insets(&h)?;
            assert!(left >= 0.0 && right >= 0.0, "{id:?} frame {step}");
        }
        h.button(from, false);
        h.idle(3);
        assert_eq!(camera(&h), view, "{id:?} after release");
        assert!((card(&h, id)?.left() - start.left()).abs() < 1.0, "{id:?}");
    }
    Ok(())
}

#[test]
fn narrow_folding_happens_only_when_the_canvas_crosses_into_narrow() -> Result<(), String> {
    let mut h = sized(1440.0, 900.0, 13.0);
    h.size = Vec2::new(700.0, 740.0);
    h.idle(8);
    assert!(
        h.app.panels.get(Inspector).collapsed,
        "under 760 the Inspector folds"
    );
    assert!(
        !h.app.panels.get(Browser).collapsed,
        "700 is not narrow enough for the Browser"
    );
    h.click("inspector.toggle")?;
    for width in [690.0, 600.0] {
        h.size = Vec2::new(width, 740.0);
        h.idle(8);
        assert!(
            !h.app.panels.get(Inspector).collapsed,
            "{width}: no new crossing"
        );
        assert!(
            !h.app.panels.get(Browser).collapsed,
            "{width}: no new crossing"
        );
    }
    // Widening, then crossing below 680 again: both fold.
    h.size = Vec2::new(1000.0, 740.0);
    h.idle(8);
    assert!(!h.app.panels.get(Inspector).collapsed);
    h.size = Vec2::new(600.0, 740.0);
    h.idle(8);
    assert!(
        h.app.panels.get(Browser).collapsed,
        "crossing below 680 folds the Browser"
    );
    assert!(
        h.app.panels.get(Inspector).collapsed,
        "crossing folds the Inspector"
    );
    Ok(())
}

#[test]
fn expanded_cards_stay_inside_the_canvas_at_a_normal_and_a_small_window() -> Result<(), String> {
    // A normal window at the default font, and a small one at the largest.
    for (width, height, font) in [(1440.0_f32, 900.0_f32, 13.0_f32), (640.0, 740.0, 20.0)] {
        let case = format!("{font} pt {width}x{height}");
        let mut h = sized(width, height, font);
        for id in SIDES {
            h.app.set_panel_collapsed(id, false);
        }
        h.idle(8);
        let canvas = h.canvas()?;
        for id in SIDES {
            let rect = card(&h, id)?;
            let inside = rect.left() >= canvas.left() - 0.5
                && rect.right() <= canvas.right() + 0.5
                && rect.top() >= canvas.top() - 0.5
                && rect.bottom() <= canvas.bottom() + 0.5;
            assert!(inside, "{case} {id:?}: {rect:?} outside {canvas:?}");
        }
    }
    Ok(())
}

#[test]
fn side_docks_hold_across_a_symbol_tab_and_a_switch_back() -> Result<(), String> {
    let mut h = sized(1440.0, 900.0, 13.0);
    h.app.set_panel_placement(Browser, DockLeft);
    h.app.set_panel_placement(Inspector, DockRight);
    h.idle(5);
    let _symbol = h.app.open_new_symbol_tab();
    h.idle(8);
    assert_eq!(h.app.tab_count(), 2);
    for (id, side) in [(Browser, DockLeft), (Inspector, DockRight)] {
        assert_eq!(h.app.panels.get(id).placement, side, "{id:?} on the symbol");
    }
    let canvas = h.canvas()?;
    assert!(card(&h, Browser)?.right() <= canvas.left() + 1.0);
    assert!(card(&h, Inspector)?.left() >= canvas.right() - 1.0);
    assert_eq!(insets(&h)?, (0.0, 0.0));

    assert!(h.app.switch_tab(0));
    h.idle(8);
    for (id, side) in [(Browser, DockLeft), (Inspector, DockRight)] {
        assert_eq!(
            h.app.panels.get(id).placement,
            side,
            "{id:?} back on the schematic"
        );
    }
    let canvas = h.canvas()?;
    assert!(card(&h, Browser)?.right() <= canvas.left() + 1.0);
    assert!(card(&h, Inspector)?.left() >= canvas.right() - 1.0);
    Ok(())
}

#[test]
fn the_users_toggle_wins_over_a_dock_for_both_side_cards() -> Result<(), String> {
    for (id, side) in [(Browser, DockLeft), (Inspector, DockRight)] {
        let mut h = sized(1440.0, 900.0, 13.0);
        let toggle = format!("{}.toggle", dock_support::prefix(id));
        // Folded before the dock comes; then opened by the user while it is on.
        h.click(&toggle)?;
        h.open(Assistant, side);
        assert!(h.app.panels.get(id).collapsed, "{id:?} under the dock");
        h.click(&toggle)?;
        assert!(!h.app.panels.get(id).collapsed, "{id:?}");
        h.app.close_panel(Assistant);
        h.idle(5);
        assert!(
            !h.app.panels.get(id).collapsed,
            "{id:?}: the user's own choice was lost"
        );
    }
    Ok(())
}

#[test]
fn other_floating_panels_keep_clear_of_a_side_card_standing_at_an_edge() -> Result<(), String> {
    let mut h = sized(1440.0, 900.0, 13.0);
    h.open(PanelId::Netlist, PanelPlacement::Floating);
    h.idle(5);
    let browser = card(&h, Browser)?;
    let netlist = card(&h, PanelId::Netlist)?;
    assert!(
        netlist.left() >= browser.right() - 0.5,
        "{netlist:?} over {browser:?}"
    );

    h.open(PanelId::Erc, PanelPlacement::Floating);
    h.idle(5);
    let inspector = card(&h, Inspector)?;
    let erc = card(&h, PanelId::Erc)?;
    assert!(
        erc.right() <= inspector.left() + 0.5,
        "{erc:?} over {inspector:?}"
    );
    Ok(())
}

#[test]
fn ai_turning_off_under_a_dock_keeps_a_folded_browser_a_tab_and_restores_an_open_one()
-> Result<(), String> {
    // Folded by the user before the Assistant docks: still a tab after AI is off.
    let mut h = sized(1440.0, 900.0, 13.0);
    h.click("browser.toggle")?;
    h.click("inspector.toggle")?;
    h.open(Assistant, DockLeft);
    h.app.set_show_ai_features(false);
    h.idle(5);
    let tab = assert_tab(&h, Browser, DockLeft)?;
    let inspector = assert_tab(&h, Inspector, DockRight)?;
    assert!(
        !tab.intersect(inspector).is_positive(),
        "{tab:?} {inspector:?}"
    );

    // Open before the Assistant docks: the dock folds it, and AI off gives it back.
    let mut h = sized(1440.0, 900.0, 13.0);
    h.click("inspector.toggle")?;
    let start = card(&h, Browser)?;
    h.open(Assistant, DockLeft);
    assert!(h.app.panels.get(Browser).collapsed);
    h.app.set_show_ai_features(false);
    h.idle(5);
    assert!(
        !h.app.panels.get(Browser).collapsed,
        "the dock's fold was not undone"
    );
    assert_eq!(card(&h, Browser)?, start);
    Ok(())
}
