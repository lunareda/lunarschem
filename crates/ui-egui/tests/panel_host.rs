// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for the shared floating panel host, run against every
//! migrated panel.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use ferroschem_ui_egui::components::panel::spec;
use ferroschem_ui_egui::{
    FerroSchemUi, NetlistExportFormat, PanelId, PanelPlacement, RibbonTab, ScriptLang,
};

const W: f32 = 1280.0;
const H: f32 = 800.0;

struct Panel {
    id: PanelId,
    prefix: &'static str,
    open: fn(&mut FerroSchemUi),
    rect: fn(&FerroSchemUi) -> Option<Rect>,
}

const PANELS: [Panel; 7] = [
    Panel {
        id: PanelId::ScriptConsole,
        prefix: "script_console",
        open: FerroSchemUi::open_script_console,
        rect: |app| app.last_layout.script_console_rect,
    },
    Panel {
        id: PanelId::Netlist,
        prefix: "netlist_preview",
        open: |app| app.open_netlist_preview(NetlistExportFormat::Spice),
        rect: |app| app.last_layout.netlist_preview_rect,
    },
    Panel {
        id: PanelId::Waveforms,
        prefix: "waveform",
        open: |app| app.set_waveform_mode(ferroschem_ui_egui::WaveformViewMode::Floating),
        rect: |app| app.last_layout.waveform_rect,
    },
    Panel {
        id: PanelId::Erc,
        prefix: "erc",
        open: |app| app.open_panel(PanelId::Erc),
        rect: |app| app.last_layout.panel_rects.get("erc").copied(),
    },
    Panel {
        id: PanelId::FindReplace,
        prefix: "find",
        open: |app| app.open_panel(PanelId::FindReplace),
        rect: |app| app.last_layout.panel_rects.get("find").copied(),
    },
    Panel {
        id: PanelId::SimSetup,
        prefix: "sim.drawer",
        open: |app| app.open_panel(PanelId::SimSetup),
        rect: |app| app.last_layout.sim_drawer_rect,
    },
    Panel {
        id: PanelId::Assistant,
        prefix: "ai.panel",
        open: |app| {
            app.set_show_ai_features(true);
            app.open_panel(PanelId::Assistant);
        },
        rect: |app| app.last_layout.assistant_panel_rect,
    },
];

struct Harness {
    ctx: egui::Context,
    app: FerroSchemUi,
    size: Vec2,
}

impl Harness {
    fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            app: FerroSchemUi::new(),
            size: Vec2::new(W, H),
        }
    }

    fn frame(&mut self, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        let _ = self.ctx.run(input, |ctx| app.ui(ctx));
    }

    fn idle(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame(Vec::new());
        }
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn click(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        self.button(pos, true);
        self.button(pos, false);
    }

    /// Drag over 30 frames, as a real pointer does.
    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.frame(vec![Event::PointerMoved(from)]);
        self.button(from, true);
        for step in 1..=30_u8 {
            let pos = from.lerp(to, f32::from(step) / 30.0);
            self.frame(vec![Event::PointerMoved(pos)]);
        }
        self.button(to, false);
        self.idle(2);
    }

    fn control(&self, id: &str) -> Result<Rect, String> {
        self.app
            .last_layout
            .control_rects
            .get(id)
            .copied()
            .ok_or_else(|| format!("missing control `{id}`"))
    }

    fn rect(&self, panel: &Panel) -> Result<Rect, String> {
        (panel.rect)(&self.app).ok_or_else(|| format!("{}: not drawn", panel.prefix))
    }

    fn press_control(&mut self, panel: &Panel, name: &str) -> Result<(), String> {
        let pos = self.control(&format!("{}.{name}", panel.prefix))?.center();
        self.click(pos);
        // Long enough that a following click is not counted as a double-click.
        self.idle(30);
        Ok(())
    }

    fn drag_title(&mut self, panel: &Panel, delta: Vec2) -> Result<(), String> {
        let from = self.control(&format!("{}.title", panel.prefix))?.center();
        self.drag(from, from + delta);
        self.idle(30);
        Ok(())
    }

    fn opened(panel: &Panel) -> Self {
        let mut harness = Self::new();
        (panel.open)(&mut harness.app);
        harness.idle(30);
        harness
    }
}

#[test]
fn every_panel_moves_collapses_and_remembers_both_positions() -> Result<(), String> {
    for panel in &PANELS {
        let name = panel.prefix;
        let mut h = Harness::opened(panel);

        let start = h.rect(panel)?;
        h.drag_title(panel, Vec2::new(60.0, -40.0))?;
        let moved = h.rect(panel)?;
        assert!(
            (moved.min - start.min).length() > 30.0,
            "{name}: drag did not move it: {start:?} -> {moved:?}"
        );

        h.press_control(panel, "collapse")?;
        assert!(h.app.panels.get(panel.id).collapsed, "{name}");
        h.press_control(panel, "expand")?;
        let restored = h.rect(panel)?;
        assert!(
            (restored.min - moved.min).length() < 2.0,
            "{name}: position lost: {moved:?} -> {restored:?}"
        );

        // Moving and clicking must not be mistaken for a resize.
        assert_eq!(h.app.panels.get(panel.id).floating_size, None, "{name}");

        h.press_control(panel, "collapse")?;
        h.drag_title(panel, Vec2::new(-90.0, 120.0))?;
        let card = h.rect(panel)?;
        h.press_control(panel, "expand")?;
        h.drag_title(panel, Vec2::new(50.0, 30.0))?;
        h.press_control(panel, "collapse")?;
        let card_again = h.rect(panel)?;
        assert!(
            (card_again.min - card.min).length() < 2.0,
            "{name}: card position lost: {card:?} -> {card_again:?}"
        );
    }
    Ok(())
}

#[test]
fn double_click_on_title_toggles_collapse() -> Result<(), String> {
    for panel in &PANELS {
        let mut h = Harness::opened(panel);
        for collapsed in [true, false] {
            let pos = h.control(&format!("{}.title", panel.prefix))?.center();
            h.click(pos);
            h.click(pos);
            h.idle(30);
            assert_eq!(
                h.app.panels.get(panel.id).collapsed,
                collapsed,
                "{}",
                panel.prefix
            );
        }
    }
    Ok(())
}

#[test]
fn dragging_edges_resizes_and_the_size_stays_put() -> Result<(), String> {
    for panel in &PANELS {
        let name = panel.prefix;
        let mut h = Harness::opened(panel);
        let start = h.rect(panel)?;
        h.idle(10);
        assert_eq!(
            h.rect(panel)?.size(),
            start.size(),
            "{name}: grows when idle"
        );

        let edge = Pos2::new(start.right() - 0.5, start.center().y);
        h.drag(edge, edge + Vec2::new(80.0, 0.0));
        let wider = h.rect(panel)?;
        let gained = wider.width() - start.width();
        assert!((60.0..=100.0).contains(&gained), "{name}: gained {gained}");
        for _ in 0..10 {
            h.idle(1);
            assert_eq!(h.rect(panel)?.size(), wider.size(), "{name}: unstable");
        }

        // Narrower and shorter again: content must follow the window.
        let edge = Pos2::new(wider.right() - 0.5, wider.center().y);
        h.drag(edge, edge - Vec2::new(120.0, 0.0));
        let narrower = h.rect(panel)?;
        assert!(
            wider.width() - narrower.width() > 100.0,
            "{name}: {wider:?} -> {narrower:?}"
        );
        let edge = Pos2::new(narrower.center().x, narrower.bottom() - 0.5);
        h.drag(edge, edge - Vec2::new(0.0, 60.0));
        let shorter = h.rect(panel)?;
        assert!(
            narrower.height() - shorter.height() > 40.0,
            "{name}: {narrower:?} -> {shorter:?}"
        );

        // A left-edge resize moves the window, so the position is remembered.
        let edge = Pos2::new(shorter.left() + 0.5, shorter.center().y);
        h.drag(edge, edge - Vec2::new(40.0, 0.0));
        let pos = h.app.panels.get(panel.id).floating_pos;
        assert_eq!(pos, Some(h.rect(panel)?.min), "{name}");
    }
    Ok(())
}

#[test]
fn shrinking_the_canvas_keeps_panels_inside_it() -> Result<(), String> {
    for panel in &PANELS {
        let mut h = Harness::opened(panel);
        h.drag_title(panel, Vec2::new(400.0, 300.0))?;
        for collapsed in [false, true] {
            h.size = Vec2::new(W, H);
            h.idle(3);
            h.app.panels.set_collapsed(panel.id, collapsed);
            h.idle(3);
            h.size = Vec2::new(640.0, 740.0);
            h.idle(5);
            let canvas = h.app.last_layout.canvas_rect.ok_or("missing canvas")?;
            let rect = h.rect(panel)?;
            assert!(
                canvas.contains_rect(rect.shrink(1.0)),
                "{} collapsed={collapsed}: {rect:?} outside {canvas:?}",
                panel.prefix
            );
        }
    }
    Ok(())
}

#[test]
fn headers_do_not_overlap_at_minimum_width_with_the_largest_font() -> Result<(), String> {
    for panel in &PANELS {
        let mut h = Harness::new();
        h.app.set_ui_font_size(20.0);
        (panel.open)(&mut h.app);
        h.idle(30);
        let start = h.rect(panel)?;
        let edge = Pos2::new(start.right() - 0.5, start.center().y);
        h.drag(edge, Pos2::new(start.left(), edge.y));
        for collapsed in [false, true] {
            h.app.panels.set_collapsed(panel.id, collapsed);
            h.idle(30);
            let window = h.rect(panel)?;
            let mut names = vec!["title", "collapse", "close"];
            if collapsed {
                names.push("lead");
            } else {
                names.extend(["placement.right", "placement.bottom", "placement.float"]);
                if spec(panel.id).allowed.contains(&PanelPlacement::FullTab) {
                    names.push("placement.tab");
                }
            }
            if panel.id == PanelId::Netlist && !collapsed {
                names.extend(["export", "copy"]);
            }
            let rects = names
                .iter()
                .map(|n| h.control(&format!("{}.{n}", panel.prefix)))
                .collect::<Result<Vec<_>, _>>()?;
            for (i, a) in rects.iter().enumerate() {
                assert!(
                    window.contains_rect(a.shrink(1.0)),
                    "{}.{} {a:?} outside {window:?}",
                    panel.prefix,
                    names[i]
                );
                for (j, b) in rects.iter().enumerate().skip(i + 1) {
                    assert!(
                        !a.shrink(0.5).intersects(b.shrink(0.5)),
                        "{}: {} overlaps {}",
                        panel.prefix,
                        names[i],
                        names[j]
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn netlist_follows_the_active_document_and_hides_behind_a_symbol() -> Result<(), String> {
    let netlist = &PANELS[1];
    let mut h = Harness::opened(netlist);
    let first = h.app.netlist_preview.text.clone().ok_or("no netlist")?;
    assert!(first.contains("R1"), "{first}");

    h.app.open_new_tab();
    h.idle(2);
    assert!(h.app.panels.netlist.open);
    let blank = h.app.netlist_preview.text.clone().ok_or("no netlist")?;
    assert!(!blank.contains("R1"), "old netlist shown:\n{blank}");

    assert!(h.app.switch_tab(0));
    h.idle(2);
    assert_eq!(h.app.netlist_preview.text.as_deref(), Some(first.as_str()));

    // A tab whose text is out of date is regenerated on switch.
    assert!(h.app.switch_tab(1));
    h.app.netlist_preview.text = Some("stale".to_owned());
    assert!(h.app.switch_tab(0));
    assert!(h.app.switch_tab(1));
    assert_eq!(h.app.netlist_preview.text.as_deref(), Some(blank.as_str()));

    h.app.load_document_text(
        "part.sym",
        "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1\"}\n",
    )?;
    h.idle(2);
    assert!(h.app.panels.netlist.open);
    assert!(h.app.last_layout.netlist_preview_rect.is_none());

    h.app.new_schematic();
    h.idle(2);
    assert!(h.app.last_layout.netlist_preview_rect.is_some());
    Ok(())
}

fn close_to(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn title_drags_move_windows_and_cards_by_the_pointer_distance() -> Result<(), String> {
    let mut failures = Vec::new();
    for panel in &PANELS {
        for collapsed in [false, true] {
            let mut h = Harness::opened(panel);
            h.app.panels.set_collapsed(panel.id, collapsed);
            h.idle(30);
            for delta in [Vec2::new(-100.0, 40.0), Vec2::new(60.0, -30.0)] {
                let before = h.rect(panel)?;
                h.drag_title(panel, delta)?;
                let moved = h.rect(panel)?.min - before.min;
                if !(close_to(moved.x, delta.x, 2.0) && close_to(moved.y, delta.y, 2.0)) {
                    failures.push(format!(
                        "{} collapsed={collapsed}: asked {delta:?}, moved {moved:?}",
                        panel.prefix
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

#[test]
fn edge_drags_resize_by_the_pointer_distance() -> Result<(), String> {
    let mut failures = Vec::new();
    for panel in &PANELS {
        // Start offsets of 3 px test the grab zone just outside the window.
        for outside in [-0.5_f32, 3.0] {
            let mut h = Harness::opened(panel);
            for delta in [80.0_f32, -60.0] {
                let before = h.rect(panel)?;
                let edge = Pos2::new(before.right() + outside, before.center().y);
                h.drag(edge, edge + Vec2::new(delta, 0.0));
                h.idle(10);
                let gained = h.rect(panel)?.width() - before.width();
                if !close_to(
                    gained,
                    delta + outside.max(0.0) * f32::from(delta > 0.0),
                    4.0,
                ) {
                    failures.push(format!(
                        "{} right edge {outside}: asked {delta}, gained {gained}",
                        panel.prefix
                    ));
                }
            }
            let before = h.rect(panel)?;
            let edge = Pos2::new(before.left() - outside, before.center().y);
            h.drag(edge, edge - Vec2::new(40.0, 0.0));
            h.idle(10);
            let after = h.rect(panel)?;
            if !(close_to(before.left() - after.left(), 40.0, 4.0)
                && close_to(after.right(), before.right(), 2.0))
            {
                failures.push(format!(
                    "{} left edge {outside}: {before:?} -> {after:?}",
                    panel.prefix
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

#[test]
fn every_body_control_stays_inside_a_minimum_size_panel() -> Result<(), String> {
    let mut failures = Vec::new();
    for panel in &PANELS {
        for font in [13.0, 15.0, 20.0] {
            let mut h = Harness::new();
            h.app.set_ui_font_size(font);
            (panel.open)(&mut h.app);
            // Smaller than any minimum, so the host clamps it up.
            h.app.panels.get_mut(panel.id).floating_size = Some(Vec2::ZERO);
            h.idle(30);
            let window = h.rect(panel)?;
            let prefix = format!("{}.", panel.prefix);
            for (id, rect) in &h.app.last_layout.control_rects {
                // Top-bar tabs share the prefix but are not part of the panel.
                if id.starts_with(&prefix)
                    && !id.contains(".top_tab")
                    && !(rect.is_positive() && window.contains_rect(rect.shrink(0.5)))
                {
                    failures.push(format!("{font}pt {id} {rect:?} outside {window:?}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

#[test]
fn pressing_another_window_never_pins_a_panel() -> Result<(), String> {
    let [console, netlist, ..] = &PANELS;
    let mut h = Harness::opened(netlist);
    (console.open)(&mut h.app);
    h.idle(30);
    // Bring the console up over the netlist, then drag it around there.
    for delta in [Vec2::new(0.0, -200.0), Vec2::new(40.0, -20.0)] {
        h.drag_title(console, delta)?;
    }
    assert!(h.rect(console)?.intersects(h.rect(netlist)?));
    let state = h.app.panels.netlist;
    assert_eq!((state.floating_pos, state.floating_size), (None, None));

    // Dragging the console's right edge where it overlaps the netlist, too.
    let rect = h.rect(console)?;
    let edge = Pos2::new(rect.right() - 0.5, rect.center().y);
    h.drag(edge, edge - Vec2::new(60.0, 0.0));
    let state = h.app.panels.netlist;
    assert_eq!((state.floating_pos, state.floating_size), (None, None));
    Ok(())
}

#[test]
fn a_drag_ends_when_the_panel_is_closed_under_the_pointer() -> Result<(), String> {
    let netlist = &PANELS[1];
    let mut h = Harness::opened(netlist);
    let from = h.control("netlist_preview.title")?.center();
    h.frame(vec![Event::PointerMoved(from)]);
    h.button(from, true);
    h.app.panels.close(PanelId::Netlist);
    h.idle(1);
    (netlist.open)(&mut h.app);
    h.frame(vec![Event::PointerMoved(from + Vec2::new(80.0, 80.0))]);
    h.idle(3);
    assert_eq!(h.app.panels.netlist.floating_pos, None);
    Ok(())
}

#[test]
fn double_click_collapse_releases_the_console_editor() -> Result<(), String> {
    let console = &PANELS[0];
    let mut h = Harness::opened(console);
    assert!(h.app.script_console.editor_has_focus);
    let pos = h.control("script_console.title")?.center();
    h.click(pos);
    h.click(pos);
    h.idle(2);
    assert!(h.app.panels.script_console.collapsed);
    assert!(!h.app.script_console.editor_has_focus);
    Ok(())
}

#[test]
fn escape_leaves_a_netlist_hidden_behind_a_symbol_alone() -> Result<(), String> {
    let mut h = Harness::opened(&PANELS[1]);
    h.app.load_document_text(
        "part.sym",
        "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1\"}\n",
    )?;
    h.idle(2);
    h.frame(vec![Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    assert!(h.app.panels.netlist.open);
    Ok(())
}

#[test]
fn netlist_on_a_symbol_is_disabled_in_the_ribbon_and_silent_from_the_palette() -> Result<(), String>
{
    let mut h = Harness::new();
    h.app.load_document_text(
        "part.sym",
        "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1\"}\n",
    )?;
    h.app.ribbon_tab = RibbonTab::Inspect;
    h.idle(5);
    let button = h.control("ribbon.inspect.netlist")?;
    h.click(button.center());
    assert!(!h.app.panels.netlist.open);

    h.app.execute_palette_command("netlist.spice");
    h.idle(2);
    assert_eq!(h.app.last_command_error, None);
    assert!(h.app.last_layout.netlist_preview_rect.is_none());
    Ok(())
}

const CHILD: &str = "v {xschem version=3.4.8}\nC {res.sym} 0 0 0 0 {name=Rchild value=1k}\n";

/// A top sheet whose `x1` instance descends into a sheet containing `Rchild`.
fn hierarchy() -> Result<Harness, String> {
    let mut h = Harness::new();
    h.app.register_schematic_text("child.sch", CHILD)?;
    h.app.register_symbol_text(
        "child.sym",
        "v {xschem version=3.4.8}\nK {type=subcircuit template=\"name=x1\"}\n",
    )?;
    h.app.load_document_text(
        "top.sch",
        "v {xschem version=3.4.8}\nC {child.sym} 0 0 0 0 {name=x1}\n",
    )?;
    h.app.open_netlist_preview(NetlistExportFormat::Spice);
    h.idle(3);
    Ok(h)
}

fn netlist_text(h: &Harness) -> Result<String, String> {
    h.app
        .netlist_preview
        .text
        .clone()
        .ok_or("no netlist".to_owned())
}

#[test]
fn netlist_refreshes_on_descend_and_ascend() -> Result<(), String> {
    let mut h = hierarchy()?;
    let top = netlist_text(&h)?;
    h.app.descend_hierarchy("x1")?;
    h.idle(2);
    let child = netlist_text(&h)?;
    assert!(h.app.panels.netlist.open);
    assert_ne!(child, top);
    assert!(child.contains("Rchild"), "{child}");
    h.app.ascend_hierarchy()?;
    h.idle(2);
    assert_eq!(netlist_text(&h)?, top);
    Ok(())
}

#[test]
fn a_script_cannot_leave_the_netlist_on_the_wrong_sheet() -> Result<(), String> {
    let mut h = hierarchy()?;
    let top = netlist_text(&h)?;
    h.app.open_script_console();
    h.app.script_console.load_code(
        ScriptLang::Lua,
        "ferroschem.exec('hier.descend', { instance = 'x1' })",
    );
    h.app.run_script_console();
    h.idle(2);
    let entry = h.app.script_console.log.back().ok_or("no log")?;
    assert!(
        entry
            .lines
            .iter()
            .any(|l| l.contains("not allowed inside scripts")),
        "{entry:?}"
    );
    assert_eq!(h.app.session.hier_path(), "");
    assert_eq!(netlist_text(&h)?, top);
    Ok(())
}

#[test]
fn collapsed_cards_hold_their_content_without_overlap() -> Result<(), String> {
    let mut failures = Vec::new();
    for panel in &PANELS {
        for font in [13.0, 15.0, 20.0] {
            let mut h = Harness::new();
            h.app.set_ui_font_size(font);
            (panel.open)(&mut h.app);
            h.idle(5);
            h.app.panels.set_collapsed(panel.id, true);
            h.idle(30);
            let card = h.rect(panel)?;
            let names = ["title", "lead", "expand", "close"];
            let rects = names
                .iter()
                .map(|n| h.control(&format!("{}.{n}", panel.prefix)))
                .collect::<Result<Vec<_>, _>>()?;
            for (i, a) in rects.iter().enumerate() {
                if !(a.is_positive() && card.contains_rect(a.shrink(0.5))) {
                    failures.push(format!(
                        "{font}pt {}.{} {a:?} outside {card:?}",
                        panel.prefix, names[i]
                    ));
                }
                for (j, b) in rects.iter().enumerate().skip(i + 1) {
                    if a.shrink(0.5).intersects(b.shrink(0.5)) {
                        failures.push(format!(
                            "{font}pt {}: {} overlaps {}",
                            panel.prefix, names[i], names[j]
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}
