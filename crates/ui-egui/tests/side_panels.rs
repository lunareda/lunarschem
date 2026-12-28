// SPDX-License-Identifier: GPL-3.0-or-later
//! The Browser and the Inspector as panels of the panel host: their docks,
//! their edge tabs, and how they clear the toolbars and the other panels.

mod dock_support;

use dock_support::{Harness, WORKSPACE};
use egui::{Event, Key, Modifiers, Pos2, Rect, Vec2};
use lunarschem_ui_egui::components::panel::FloatingId;
use lunarschem_ui_egui::{LunarSchemUi, NetlistExportFormat, PanelId, PanelPlacement};

use PanelId::{Browser, Inspector, Netlist};
use PanelPlacement::{DockBottom, DockLeft, DockRight, Floating, FullTab, Window};

const SIDES: [PanelId; 2] = [Browser, Inspector];
const SYMBOL: &str = "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1\"}\n";

/// The widths of the cards at the 13 pt font, frame included.
fn browser_width() -> f32 {
    (13.0_f32 * 17.0).max(248.0) + 22.0
}

fn inspector_width() -> f32 {
    (13.0_f32 * 21.0).max(304.0) + 22.0
}

/// A window that has had this size from its first frame.
fn sized(width: f32, height: f32) -> Harness {
    let mut h = Harness {
        ctx: egui::Context::default(),
        app: LunarSchemUi::new(),
        size: Vec2::new(width, height),
    };
    // The recorded numbers are those of the 13 pt font.
    h.app.set_ui_font_size(13.0);
    h.idle(4);
    h
}

fn large() -> Harness {
    sized(1440.0, 900.0)
}

/// A window at `font` points with both side cards collapsed to tabs.
fn tabs(width: f32, height: f32, font: f32) -> Harness {
    let mut h = sized(width, height);
    h.app.set_ui_font_size(font);
    for id in SIDES {
        h.app.set_panel_collapsed(id, true);
    }
    h.idle(8);
    h
}

fn card(h: &Harness, id: PanelId) -> Result<Rect, String> {
    h.rect(id).ok_or_else(|| format!("{id:?} is not drawn"))
}

/// The room fit-to-view leaves free at the left and right of the canvas.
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

fn escape(h: &mut Harness) {
    h.key(Key::Escape, Modifiers::NONE);
}

/// `id` is a tab flush against the `side` edge of the canvas.
fn assert_tab(h: &Harness, id: PanelId, side: PanelPlacement) -> Result<Rect, String> {
    let (canvas, tab) = (h.canvas()?, card(h, id)?);
    let gap = if side == DockLeft {
        tab.left() - canvas.left()
    } else {
        canvas.right() - tab.right()
    };
    assert!(gap.abs() < 0.5, "{id:?} {side:?}: {tab:?} in {canvas:?}");
    assert!(tab.width() <= 34.0, "{id:?}: {tab:?}");
    assert!(tab.height() > tab.width(), "{id:?}: {tab:?}");
    Ok(tab)
}

fn top(h: &Harness) -> Result<f32, String> {
    let ribbon = h.app.last_layout.ribbon_rect.ok_or("no ribbon")?;
    Ok(ribbon.bottom() + 8.0)
}

/// The first tab that meets the ribbon or the bottom pill, if any.
fn meets_toolbar(h: &Harness) -> Option<String> {
    let layout = &h.app.last_layout;
    for id in SIDES {
        // A tab or a bar that is not drawn is a failure, not a pass.
        let Some(rect) = h.rect(id) else {
            return Some(format!("{id:?} tab is not drawn"));
        };
        for (name, bar) in [
            ("ribbon", layout.ribbon_rect),
            ("bottom pill", layout.nav_pill_rect),
        ] {
            let Some(bar) = bar else {
                return Some(format!("the {name} is not drawn"));
            };
            if bar.intersect(rect).is_positive() {
                return Some(format!("{id:?} tab {rect:?} meets the {name} {bar:?}"));
            }
        }
    }
    None
}

#[test]
fn a_card_dragged_to_the_middle_reserves_nothing_and_keeps_the_view() -> Result<(), String> {
    for (id, reserved) in [(Browser, 0), (Inspector, 1)] {
        let mut h = large();
        let start = card(&h, id)?;
        let view = camera(&h);
        let free = [browser_width() + 24.0, inspector_width() + 24.0];
        let from = h.control(&format!("{}.title", dock_support::prefix(id)))?;
        let delta = Vec2::new(500.0 - start.left(), 60.0);
        h.drag(from.center(), from.center() + delta);
        h.idle(5);
        let moved = card(&h, id)?;
        assert!(
            (moved.min - (start.min + delta)).length() < 2.0,
            "{id:?}: {moved:?}"
        );
        let mut expected = free;
        expected[reserved] = 0.0;
        assert_eq!(insets(&h)?, (expected[0], expected[1]), "{id:?}");
        assert_eq!(camera(&h), view, "{id:?}: the view moved");
        h.idle(10);
        assert_eq!(card(&h, id)?, moved, "{id:?}: position lost");

        // Back against an edge, the other one, it reserves that side.
        let from = h.control(&format!("{}.title", dock_support::prefix(id)))?;
        let target = if id == Browser {
            Vec2::new(1440.0, 0.0)
        } else {
            Vec2::new(-1440.0, 0.0)
        };
        h.drag(from.center(), from.center() + target);
        h.idle(5);
        let (left, right) = insets(&h)?;
        let (near, other) = if id == Browser {
            (right, left)
        } else {
            (left, right)
        };
        // The wider of the two cards on that side sets the room.
        assert_eq!(near, inspector_width() + 24.0, "{id:?}");
        assert_eq!(other, 0.0, "{id:?}");
        assert_eq!(camera(&h), view, "{id:?}: the view moved");
    }
    Ok(())
}

#[test]
fn a_resized_inspector_stays_against_the_right_edge() -> Result<(), String> {
    let mut h = large();
    let start = card(&h, Inspector)?;
    let from = Pos2::new(start.left(), start.center().y);
    h.drag(from, from - Vec2::new(80.0, 0.0));
    h.idle(5);
    let wide = card(&h, Inspector)?;
    assert!(
        (wide.width() - start.width() - 80.0).abs() <= 6.0,
        "{wide:?}"
    );
    assert!((wide.right() - start.right()).abs() < 2.0, "{wide:?}");
    assert_eq!(insets(&h)?.1, wide.width() + 24.0);
    h.click("inspector.toggle")?;
    h.click("inspector.toggle")?;
    assert_eq!(card(&h, Inspector)?.width(), wide.width());

    // A browser resized from its right edge keeps its left edge.
    let mut h = large();
    let start = card(&h, Browser)?;
    let from = Pos2::new(start.right() - 0.5, start.center().y);
    h.drag(from, from + Vec2::new(80.0, 0.0));
    h.idle(5);
    let wide = card(&h, Browser)?;
    assert!(
        (wide.width() - start.width() - 80.0).abs() <= 6.0,
        "{wide:?}"
    );
    assert!((wide.left() - start.left()).abs() < 1.0, "{wide:?}");
    Ok(())
}

#[test]
fn both_dock_alone_or_as_tabs_for_schematics_and_symbols() -> Result<(), String> {
    for symbol in [false, true] {
        let mut h = large();
        if symbol {
            h.app.load_document_text("part.sym", SYMBOL)?;
            h.idle(5);
        }
        h.app.set_panel_placement(Browser, DockLeft);
        h.app.set_panel_placement(Inspector, DockRight);
        h.idle(5);
        let canvas = h.canvas()?;
        assert!(card(&h, Browser)?.right() <= canvas.left() + 1.0);
        assert!(card(&h, Inspector)?.left() >= canvas.right() - 1.0);
        assert_eq!(insets(&h)?, (0.0, 0.0));
        for id in SIDES {
            let p = dock_support::prefix(id);
            assert!(!h.has(&format!("{p}.close")), "{id:?}");
            assert!(h.has(&format!("{p}.toggle")), "{id:?}");
        }
        for side in [DockLeft, DockRight] {
            h.app.set_panel_placement(Browser, side);
            h.app.set_panel_placement(Inspector, side);
            h.idle(5);
            for name in ["browser.dock_tab", "inspector.dock_tab"] {
                assert!(h.has(name), "{side:?} {name}");
                assert!(!h.has(&format!("{name}.close")), "{side:?} {name}");
            }
            h.click("browser.dock_tab")?;
            assert!(h.has("browser.palette"));
            h.click("inspector.dock_tab")?;
            assert!(h.rect(Browser).is_none());
        }
    }
    Ok(())
}

#[test]
fn collapse_from_a_dock_gives_a_tab_on_that_side() -> Result<(), String> {
    for id in SIDES {
        for side in [DockLeft, DockRight] {
            let mut h = large();
            let start = card(&h, id)?;
            let toggle = format!("{}.toggle", dock_support::prefix(id));
            h.app.set_panel_placement(id, side);
            h.idle(5);
            h.click(&toggle)?;
            let state = *h.app.panels.get(id);
            assert_eq!(
                (state.placement, state.collapsed),
                (Floating, true),
                "{id:?} {side:?}"
            );
            assert_tab(&h, id, side)?;
            h.click(&toggle)?;
            assert!(!h.app.panels.get(id).collapsed, "{id:?} {side:?}");
            // Floating at that side's default place.
            let (canvas, opened) = (h.canvas()?, card(&h, id)?);
            let x = if side == DockLeft {
                canvas.left() + 12.0
            } else {
                canvas.right() - 10.0 - start.width()
            };
            assert_eq!(opened.min, Pos2::new(x, start.top()), "{id:?} {side:?}");
            assert_eq!(opened.width(), start.width(), "{id:?} {side:?}");
        }
    }
    Ok(())
}

#[test]
fn a_tab_goes_to_the_nearer_edge_and_tabs_on_one_edge_stack() -> Result<(), String> {
    let mut h = large();
    let from = h.control("browser.title")?.center();
    h.drag(from, from + Vec2::new(900.0, 40.0));
    h.idle(5);
    let moved = card(&h, Browser)?;
    h.click("browser.toggle")?;
    let alone = assert_tab(&h, Browser, DockRight)?;
    assert_eq!(alone.top(), top(&h)?);
    // The Inspector's default place keeps clear of it.
    let inspector = card(&h, Inspector)?;
    assert!(!inspector.intersect(alone).is_positive(), "{inspector:?}");

    h.click("inspector.toggle")?;
    let browser = assert_tab(&h, Browser, DockRight)?;
    let inspector = assert_tab(&h, Inspector, DockRight)?;
    assert!(
        inspector.top() > browser.bottom() && inspector.top() - browser.bottom() <= 8.0,
        "{browser:?} {inspector:?}"
    );
    h.click("browser.toggle")?;
    assert_eq!(card(&h, Browser)?, moved);
    assert_eq!(assert_tab(&h, Inspector, DockRight)?.top(), top(&h)?);

    // The Inspector dragged into the left half gives its tab to the left.
    let mut h = large();
    let start = card(&h, Inspector)?;
    let from = h.control("inspector.title")?.center();
    h.drag(from, from + Vec2::new(500.0 - start.left(), 0.0));
    h.idle(5);
    h.click("inspector.toggle")?;
    assert_tab(&h, Inspector, DockLeft)?;

    // A tab stands beside a docked Assistant, not under it.
    let mut h = large();
    h.open(PanelId::Assistant, DockLeft);
    let tab = assert_tab(&h, Browser, DockLeft)?;
    let dock = h.rect(PanelId::Assistant).ok_or("not docked")?;
    assert!(tab.left() >= dock.right() - 1.0, "{tab:?} {dock:?}");
    Ok(())
}

#[test]
fn auto_collapse_gives_tabs_and_a_dock_gives_the_card_back() -> Result<(), String> {
    for (id, side) in [(Browser, DockLeft), (Inspector, DockRight)] {
        let mut h = large();
        let start = card(&h, id)?;
        h.open(PanelId::Assistant, side);
        assert_tab(&h, id, side)?;
        h.app.close_panel(PanelId::Assistant);
        h.idle(5);
        assert_eq!(card(&h, id)?, start, "{id:?}");

        h.size = Vec2::new(640.0, 740.0);
        h.idle(5);
        assert_tab(&h, id, side)?;
    }
    Ok(())
}

#[test]
fn tabs_clear_the_toolbars_on_normal_and_low_canvases() {
    // A normal window at the default font, a small one at the largest, and the
    // lowest window that is not a phone's at the largest, where the tabs give
    // up their titles and chevrons and use the room beside the ribbon. Lower
    // windows are phones', whose side panels are sheets.
    for (width, height, font, ribbon) in [
        (1440.0, 900.0, 13.0, None),
        (
            640.0,
            740.0,
            20.0,
            Some(lunarschem_ui_egui::ToolMenu::Simulate),
        ),
        (640.0, 480.0, 20.0, None),
    ] {
        let mut h = tabs(width, height, font);
        h.app.toolbar_menu.open = ribbon;
        h.idle(6);
        let bad = meets_toolbar(&h);
        assert!(
            bad.is_none(),
            "{width}x{height} at {font} pt {ribbon:?}: {bad:?}"
        );
    }
}

#[test]
fn escape_never_closes_or_collapses_them() -> Result<(), String> {
    let mut h = large();
    h.app.open_netlist_preview(NetlistExportFormat::Spice);
    h.idle(5);
    // Each becomes the card used last, then Esc passes it by.
    for id in SIDES {
        let prefix = dock_support::prefix(id);
        h.app.open_panel(Netlist);
        h.idle(3);
        h.app.panels.raise(FloatingId::Main(id));
        h.click(&format!("{prefix}.title"))?;
        escape(&mut h);
        assert!(!h.app.panels.netlist.open, "{id:?}");
        escape(&mut h);
        assert!(h.app.panels.is_expanded(id, true), "{id:?}");
    }

    // A focused field inside loses its focus and nothing else happens.
    h.app
        .select_hit(lunarschem_ui_egui::HitTarget::Instance(0), false);
    h.idle(5);
    h.click("inspector.prop.new_key")?;
    h.frame(vec![Event::Text("abc".to_owned())]);
    assert_eq!(h.app.inspector_new_key, "abc");
    escape(&mut h);
    assert!(h.app.panels.is_expanded(Inspector, true));
    assert!(!h.app.session.selection.is_empty());
    h.frame(vec![Event::Text("d".to_owned())]);
    assert_eq!(h.app.inspector_new_key, "abc", "focus was not dropped");
    // Enter in the field adds the property.
    h.click("inspector.prop.new_value")?;
    h.frame(vec![Event::Text("5".to_owned())]);
    h.key(Key::Enter, Modifiers::NONE);
    h.idle(2);
    let sheet = h.app.session.document.as_schematic();
    let first = sheet.and_then(|sheet| sheet.instances.first());
    assert!(first.is_some_and(|part| part.props.get("abc") == Some("5")));
    // The next press reaches the selection.
    escape(&mut h);
    assert!(h.app.session.selection.is_empty());
    Ok(())
}

#[test]
fn a_left_dock_collapses_the_browser_and_restores_it() -> Result<(), String> {
    let assistant = PanelId::Assistant;
    let mut h = large();
    h.open(assistant, DockLeft);
    assert!(h.app.panels.browser.collapsed);
    assert!(!h.app.panels.inspector.collapsed);
    h.app.close_panel(assistant);
    h.idle(3);
    assert!(!h.app.panels.browser.collapsed);

    // The user's own toggle wins, and the browser opens beside the dock.
    h.open(assistant, DockLeft);
    h.click("browser.toggle")?;
    assert!(!h.app.panels.browser.collapsed);
    let dock = h.rect(assistant).ok_or("the Assistant is not docked")?;
    assert!(card(&h, Browser)?.left() >= dock.right() - 1.0);
    h.click("browser.toggle")?;
    h.app.close_panel(assistant);
    h.idle(3);
    assert!(h.app.panels.browser.collapsed);

    // A docked Browser is not folded by the Assistant docking beside it.
    for side in [DockLeft, DockRight] {
        let mut h = large();
        h.app.set_panel_placement(Browser, side);
        h.open(assistant, DockLeft);
        assert!(!h.app.panels.browser.collapsed, "{side:?}");
        h.app.close_panel(assistant);
        h.idle(3);
        assert!(!h.app.panels.browser.collapsed, "{side:?}");
    }

    // Narrowing leaves docked ones expanded.
    let mut h = large();
    h.app.set_panel_placement(Browser, DockLeft);
    h.app.set_panel_placement(Inspector, DockRight);
    h.size = Vec2::new(640.0, 740.0);
    h.idle(5);
    assert!(SIDES.iter().all(|&id| !h.app.panels.get(id).collapsed));
    Ok(())
}

#[test]
fn other_floating_panels_keep_clear_of_both_tabs() -> Result<(), String> {
    let mut failures = Vec::new();
    let mut checked = 0_usize;
    for (width, height, font) in [(1440.0_f32, 900.0_f32, 13.0_f32), (640.0, 740.0, 20.0)] {
        for id in WORKSPACE {
            let mut h = tabs(width, height, font);
            h.open(id, Floating);
            h.idle(5);
            let Some(panel) = h.rect(id) else { continue };
            checked += 1;
            for side in SIDES {
                let tab = card(&h, side)?;
                if panel.intersect(tab).is_positive() {
                    failures.push(format!(
                        "{font} pt {width}x{height}: {id:?} {panel:?} covers {side:?} {tab:?}"
                    ));
                }
            }
        }
    }
    // Without drawn panels the check above proves nothing.
    assert!(checked >= 10, "only {checked} floating panels were drawn");
    assert!(failures.is_empty(), "{failures:?}");
    Ok(())
}

#[test]
fn close_pin_and_other_places_are_refused() {
    let mut h = large();
    for id in SIDES {
        h.app.close_panel(id);
        h.app.toggle_panel(id);
        assert!(h.app.pin_panel(id).is_err(), "{id:?}");
        for placement in [FullTab, Window, DockBottom] {
            h.app.set_panel_placement(id, placement);
        }
        h.idle(3);
        assert!(h.app.panels.is_expanded(id, true), "{id:?}");
        assert_eq!(h.app.panels.get(id).placement, Floating, "{id:?}");
        let p = dock_support::prefix(id);
        for control in [
            "close",
            "pin",
            "placement.tab",
            "placement.bottom",
            "placement.window",
        ] {
            assert!(!h.has(&format!("{p}.{control}")), "{p}.{control}");
        }
    }
}

#[test]
fn inspector_drafts_survive_docking() -> Result<(), String> {
    let mut h = large();
    h.app
        .select_hit(lunarschem_ui_egui::HitTarget::Instance(0), false);
    h.idle(5);
    h.app
        .inspector_prop_drafts
        .insert("value".to_owned(), "half typed".to_owned());
    h.click("inspector.prop.new_key")?;
    h.frame(vec![Event::Text("abc".to_owned())]);
    for placement in [DockRight, DockLeft, Floating] {
        h.click(&format!("inspector.placement.{}", placement.slug()))?;
        assert_eq!(h.app.panels.inspector.placement, placement);
        assert_eq!(h.app.inspector_new_key, "abc", "{placement:?}");
        assert_eq!(
            h.app.inspector_prop_drafts.get("value").map(String::as_str),
            Some("half typed"),
            "{placement:?}"
        );
    }
    Ok(())
}

/// A click on another part takes the field away before it loses the focus.
#[test]
fn a_value_typed_in_the_inspector_is_kept_when_another_part_is_clicked() -> Result<(), String> {
    const R1: usize = 1;
    const C1: usize = 2;
    let mut h = large();
    let part = |h: &Harness, at: usize| {
        let sch = h.app.session.document.as_schematic();
        sch.and_then(|sch| sch.instances.get(at)).cloned()
    };
    let value = |h: &Harness, at: usize| {
        let part = part(h, at);
        part.and_then(|p| p.props.get("value").map(str::to_owned))
    };
    let click = |h: &mut Harness, at: usize| {
        let at = part(h, at).ok_or("no such part")?.pos;
        let at = h.app.camera.world_to_screen(at);
        let at = Pos2::new(at.x as f32, at.y as f32);
        h.frame(vec![Event::PointerMoved(at)]);
        h.button(at, true);
        h.button(at, false);
        h.idle(3);
        Ok::<_, String>(())
    };
    let next = value(&h, C1);
    click(&mut h, R1)?;
    h.click("inspector.prop.value")?;
    h.frame(vec![Event::Text("7".to_owned())]);
    let typed = h.app.inspector_prop_drafts.get("value").cloned();
    assert_ne!(typed, value(&h, R1));
    click(&mut h, C1)?;
    assert!(h.app.session.selection.instances.contains(&C1));
    assert_eq!(value(&h, R1), typed);
    assert_eq!(value(&h, C1), next);

    h.app.undo()?;
    click(&mut h, R1)?;
    assert_ne!(value(&h, R1), typed);
    Ok(())
}
