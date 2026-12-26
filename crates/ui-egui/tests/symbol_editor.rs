// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for the Symbol Editor, drawing tools,
//! Symbol Inspector, Make Symbol workflows, and live cross-tab symbol sync.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use lunarschem_core::{Document, Point, SymbolResolver};
use lunarschem_ui_egui::{ActiveTool, AppView, LunarSchemUi};
use serde_json::json;

fn default_input(width: f32, height: f32) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(width, height))),
        ..RawInput::default()
    }
}

fn run_frame(ui_state: &mut LunarSchemUi, ctx: &egui::Context, input: RawInput) {
    let _ = ctx.run(input, |ctx| {
        ui_state.ui(ctx);
    });
}

fn click_screen(ui_state: &mut LunarSchemUi, ctx: &egui::Context, pos: Pos2) {
    let mut press = default_input(1280.0, 800.0);
    press.events.push(Event::PointerMoved(pos));
    press.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, press);

    let mut release = default_input(1280.0, 800.0);
    release.events.push(Event::PointerMoved(pos));
    release.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, release);
}

fn press_key(ui_state: &mut LunarSchemUi, ctx: &egui::Context, key: Key) {
    let mut input = default_input(1280.0, 800.0);
    input.events.push(Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, input);
}

fn click_world(ui_state: &mut LunarSchemUi, ctx: &egui::Context, world: Point) {
    let sp = ui_state.camera.world_to_screen(world);
    click_screen(ui_state, ctx, Pos2::new(sp.x as f32, sp.y as f32));
}

#[test]
fn new_blank_symbol_opens_edit_ribbon_and_draws_pins_and_all_primitives() -> Result<(), String> {
    let mut ui = LunarSchemUi::new_on_home();
    let ctx = egui::Context::default();

    // Render Home first to verify `home.new_symbol` is registered.
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    assert!(
        ui.last_layout
            .registered_controls
            .contains("home.new_symbol")
    );

    let sym_tab = ui.open_new_symbol_tab();
    assert_eq!(ui.active_tab_id(), sym_tab);
    assert_eq!(ui.view, AppView::Workspace);
    assert!(ui.session.document.as_symbol().is_some());
    assert_eq!(ui.session.document_name.as_deref(), Some("Untitled.lsym"));

    // Run one workspace frame so canvas layout, camera, and Edit ribbon populate.
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    assert!(
        ui.last_layout
            .registered_controls
            .contains("ribbon.tool.draw_pin")
    );
    assert!(
        ui.last_layout
            .registered_controls
            .contains("ribbon.tool.draw_line")
    );
    assert!(
        ui.last_layout
            .registered_controls
            .contains("ribbon.tool.draw_rect")
    );
    assert!(
        ui.last_layout
            .registered_controls
            .contains("ribbon.tool.draw_arc")
    );
    assert!(
        ui.last_layout
            .registered_controls
            .contains("ribbon.tool.draw_polygon")
    );
    assert!(
        ui.last_layout
            .registered_controls
            .contains("ribbon.tool.draw_text")
    );

    // 1. Activate DrawPin via `P` shortcut and place two pins interactively.
    press_key(&mut ui, &ctx, Key::P);
    assert_eq!(ui.active_tool, ActiveTool::DrawPin);
    click_world(&mut ui, &ctx, Point::new(-60.0, 0.0));
    click_world(&mut ui, &ctx, Point::new(60.0, 0.0));

    // 2. Draw Line, Rect, Arc, Polygon, and Text interactively on the canvas.
    ui.set_tool(ActiveTool::DrawLine);
    click_world(&mut ui, &ctx, Point::new(-40.0, -20.0));
    click_world(&mut ui, &ctx, Point::new(40.0, -20.0));

    ui.set_tool(ActiveTool::DrawRect);
    click_world(&mut ui, &ctx, Point::new(-40.0, -30.0));
    click_world(&mut ui, &ctx, Point::new(40.0, 30.0));

    ui.set_tool(ActiveTool::DrawArc);
    ui.symbol_draw.arc_sweep_deg = 180.0;
    click_world(&mut ui, &ctx, Point::new(0.0, 0.0));
    click_world(&mut ui, &ctx, Point::new(20.0, 0.0));

    ui.set_tool(ActiveTool::DrawPolygon);
    click_world(&mut ui, &ctx, Point::new(-20.0, 10.0));
    click_world(&mut ui, &ctx, Point::new(20.0, 10.0));
    // Enter in a dialog is not for the polygon behind it.
    ui.preferences_open = true;
    press_key(&mut ui, &ctx, Key::Enter);
    ui.preferences_open = false;
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    assert_eq!(ui.symbol_draw.polygon_points.len(), 2);
    click_world(&mut ui, &ctx, Point::new(0.0, 40.0));
    press_key(&mut ui, &ctx, Key::Enter);

    ui.set_tool(ActiveTool::DrawText);
    ui.symbol_draw.text_draft = "@name".to_owned();
    click_world(&mut ui, &ctx, Point::new(0.0, -50.0));

    let sym = ui
        .session
        .document
        .as_symbol()
        .ok_or_else(|| "expected active symbol".to_owned())?;
    assert_eq!(sym.pins.len(), 2);
    assert_eq!(sym.pins[0].name, "P1");
    assert_eq!(sym.pins[1].name, "P2");
    assert_eq!(sym.graphics.lines.len(), 1);
    assert_eq!(sym.graphics.rects.len(), 1);
    assert_eq!(sym.graphics.arcs.len(), 1);
    assert_eq!(sym.graphics.polygons.len(), 1);
    assert_eq!(sym.graphics.texts.len(), 1);

    // Render Browser & Select Rect via Inspector -> move & delete -> undo/redo.
    ui.set_tool(ActiveTool::Select);
    ui.clear_selection();
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    assert!(ui.last_layout.registered_controls.contains("browser.pin.0"));
    assert!(
        ui.last_layout
            .registered_controls
            .contains("browser.shape.rect.0")
    );

    ui.session
        .execute("sel.set", &json!({ "rects": [0], "mode": "replace" }))
        .map_err(|e| e.to_string())?;
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    assert!(
        ui.last_layout
            .registered_controls
            .contains("inspector.gfx.apply")
    );

    ui.commit_move_selection(10.0, -10.0);
    let moved_sym = ui
        .session
        .document
        .as_symbol()
        .ok_or_else(|| "expected symbol".to_owned())?;
    assert!((moved_sym.graphics.rects[0].a.x - (-30.0)).abs() < 1e-6);

    ui.delete_selection()?;
    assert_eq!(
        ui.session
            .document
            .as_symbol()
            .map_or(0, |s| s.graphics.rects.len()),
        0
    );
    ui.undo()?;
    assert_eq!(
        ui.session
            .document
            .as_symbol()
            .map_or(0, |s| s.graphics.rects.len()),
        1
    );
    ui.redo()?;
    assert_eq!(
        ui.session
            .document
            .as_symbol()
            .map_or(0, |s| s.graphics.rects.len()),
        0
    );
    Ok(())
}

#[test]
fn make_symbol_classic_power_tb_and_live_cross_tab_sync_work() -> Result<(), String> {
    let mut ui = LunarSchemUi::new_on_home();
    let ctx = egui::Context::default();

    // Build a block schematic `amp.lsch` with IN, OUT, VDD, VSS ports.
    ui.session
        .execute(
            "doc.new",
            &json!({ "kind": "schematic", "name": "amp.lsch" }),
        )
        .map_err(|e| e.to_string())?;
    ui.view = AppView::Workspace;
    for (sym, name, y) in [
        ("ipin.sym", "IN", -20.0),
        ("ipin.sym", "VDD", -60.0),
        ("opin.sym", "OUT", 0.0),
        ("ipin.sym", "VSS", 60.0),
    ] {
        ui.session
            .execute(
                "sch.instance.place",
                &json!({ "symbol": sym, "pos": [0.0, y], "props": { "lab": name }, "snap": false }),
            )
            .map_err(|e| e.to_string())?;
    }

    // 1. Classic Make Symbol opens `amp.lsym` tab.
    let classic_tab = ui.make_symbol_from_active_schematic("classic")?;
    assert_eq!(ui.active_tab_id(), classic_tab);
    assert_eq!(ui.session.document_name.as_deref(), Some("amp.lsym"));
    {
        let sym = ui
            .session
            .document
            .as_symbol()
            .ok_or_else(|| "expected symbol tab".to_owned())?;
        assert_eq!(sym.pins.len(), 4);
    }

    // Add metadata on the generated symbol and render overview inspector controls.
    ui.session
        .execute(
            "sch.prop.set",
            &json!({ "target": { "kind": "document" }, "key": "type", "value": "subcircuit" }),
        )
        .map_err(|e| e.to_string())?;
    ui.session
        .execute(
            "doc.netlist_block.set",
            &json!({ "key": "extra", "value": ".param gm=1m" }),
        )
        .map_err(|e| e.to_string())?;
    ui.session
        .execute("sym.pin.reorder", &json!({ "from": 0, "to": 1 }))
        .map_err(|e| e.to_string())?;
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    assert!(
        ui.last_layout
            .registered_controls
            .contains("inspector.sym.type")
    );
    assert!(
        ui.last_layout
            .registered_controls
            .contains("inspector.sym.pin_up.1")
    );

    // 2. Live cross-tab sync: open a parent top-level schematic placing `amp.lsym`, then edit `amp.lsym`.
    let parent_tab = ui.open_new_tab();
    assert_ne!(parent_tab, classic_tab);
    ui.session
        .execute(
            "sch.instance.place",
            &json!({ "symbol": "amp.lsym", "pos": [0.0, 0.0], "snap": false }),
        )
        .map_err(|e| e.to_string())?;
    assert_eq!(
        ui.session
            .resolver()
            .resolve_symbol("amp.lsym")
            .map_or(0, |s| s.pins.len()),
        4
    );

    // Click `Edit Symbol` on the placed instance -> jumps back to existing `amp.lsym` tab!
    ui.session
        .execute("sel.set", &json!({ "instances": [0], "mode": "replace" }))
        .map_err(|e| e.to_string())?;
    let focused_tab = ui.open_selected_instance_symbol()?;
    assert_eq!(focused_tab, classic_tab);
    assert!(matches!(ui.session.document, Document::Symbol(_)));

    // Add a 5th pin `BIAS` in the Symbol tab -> frame syncs it back into parent tab's library immediately.
    ui.session
        .execute(
            "sym.pin.add",
            &json!({ "name": "BIAS", "dir": "in", "pos": [-150.0, 80.0], "snap": false }),
        )
        .map_err(|e| e.to_string())?;
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));

    let parent_idx = ui
        .tab_summaries()
        .iter()
        .find(|t| t.id == parent_tab)
        .map(|t| t.index)
        .ok_or_else(|| "parent tab missing".to_owned())?;
    assert!(ui.switch_tab(parent_idx));
    assert_eq!(
        ui.session
            .resolver()
            .resolve_symbol("amp.lsym")
            .map_or(0, |s| s.pins.len()),
        5
    );

    // 3. Power Top/Bottom mode preserves `type=subcircuit` on existing `amp.lsym` while placing VDD/VSS top/bottom.
    let sch_idx = 0;
    assert!(ui.switch_tab(sch_idx));
    ui.make_symbol_from_active_schematic("power_tb")?;
    let tb_sym = ui
        .session
        .document
        .as_symbol()
        .ok_or_else(|| "expected power_tb symbol".to_owned())?;
    assert_eq!(tb_sym.props.get("type"), Some("subcircuit"));
    let vdd = tb_sym
        .pins
        .iter()
        .find(|p| p.name == "VDD")
        .ok_or_else(|| "missing VDD".to_owned())?;
    let vss = tb_sym
        .pins
        .iter()
        .find(|p| p.name == "VSS")
        .ok_or_else(|| "missing VSS".to_owned())?;
    assert!(vdd.pos.y < vss.pos.y);
    Ok(())
}
