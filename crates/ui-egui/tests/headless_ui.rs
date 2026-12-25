// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` verification tests for [`FerroSchemUi`] (ADR 0004/0005).

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use ferroschem_core::{Point, Rotation};
use ferroschem_render::{LayerPalette, PalettePreset};
use ferroschem_ui_egui::{
    AppView, FerroSchemUi, NetlistExportFormat, PanelId, UiThemeId, builtin_samples,
};
use serde_json::json;

fn run_frame(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    input: RawInput,
) -> egui::FullOutput {
    ctx.run(input, |ctx| {
        ui_state.ui(ctx);
    })
}

fn default_input(width: f32, height: f32) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(width, height))),
        ..RawInput::default()
    }
}

fn click_at(ui_state: &mut FerroSchemUi, ctx: &egui::Context, pos: Pos2, modifiers: Modifiers) {
    let mut press = default_input(1280.0, 800.0);
    press.modifiers = modifiers;
    press.events.push(Event::PointerMoved(pos));
    press.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers,
    });
    run_frame(ui_state, ctx, press);

    let mut release = default_input(1280.0, 800.0);
    release.modifiers = modifiers;
    release.events.push(Event::PointerMoved(pos));
    release.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers,
    });
    run_frame(ui_state, ctx, release);
}

#[test]
fn home_view_renders_and_opens_builtin_sample_into_workspace() {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new_on_home();

    let output = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!output.shapes.is_empty());
    assert!(app.last_layout.registered_controls.contains("home.back"));
    assert!(
        app.last_layout
            .registered_controls
            .contains("home.new_schematic")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("home.sample.rc_lowpass")
    );

    let sample = builtin_samples().get(1).copied();
    assert!(sample.is_some());
    if let Some(s) = sample {
        app.load_sample(&s);
        app.view = AppView::Workspace;
    }
    let ws_out = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!ws_out.shapes.is_empty());
    assert_eq!(app.session.document_name.as_deref(), Some("divider.fsch"));
}

#[test]
fn workspace_shell_registers_controls_and_emits_non_empty_shapes() {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    let output = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    assert!(!output.shapes.is_empty());
    for required in [
        "top.home",
        "top.undo",
        "top.redo",
        "top.tab.active",
        "top.theme",
        "toolbar.menu.view",
        "toolbar.menu.inspect",
        "toolbar.customise",
        "ribbon.search_commands",
        "browser.toggle",
        "inspector.toggle",
        "nav.fit",
        "nav.grid",
        "history.first",
        "history.last",
        "canvas.viewport",
    ] {
        assert!(
            app.last_layout.registered_controls.contains(required),
            "missing expected control `{required}`"
        );
    }
}

#[test]
fn toggling_floating_browser_and_inspector_never_resizes_canvas() {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let rect_open = app.last_layout.canvas_rect;
    let unoccluded_open = app.last_layout.unoccluded_rect;

    app.panels.set_collapsed(PanelId::Browser, true);
    app.panels.set_collapsed(PanelId::Inspector, true);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let rect_collapsed = app.last_layout.canvas_rect;
    let unoccluded_collapsed = app.last_layout.unoccluded_rect;

    assert_eq!(rect_open, rect_collapsed);
    assert!(
        unoccluded_collapsed.map(|v| v.width) > unoccluded_open.map(|v| v.width),
        "collapsing floating cards should widen the unoccluded viewport without shifting canvas_rect"
    );
}

#[test]
fn fit_frames_design_inside_unoccluded_canvas_rect() -> Result<(), &'static str> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    app.fit_to_view();

    let vp = app
        .last_layout
        .unoccluded_rect
        .ok_or("expected unoccluded rect")?;
    let bounds = app.current_scene().bounds.ok_or("expected sample bounds")?;
    let visible = app
        .camera
        .visible_world_bounds(vp)
        .ok_or("expected visible world")?;

    assert!(visible.contains(bounds.min));
    assert!(visible.contains(bounds.max));
    Ok(())
}

#[test]
fn shift_click_and_marquee_box_select_multiple_objects_without_stealing_focus()
-> Result<(), &'static str> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();

    // Warm-up frame so layout and camera fit settle.
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Click R1 at (40, -40) -> single selection, zero keyboard focus stolen.
    let r1_s = app.camera.world_to_screen(Point::new(40.0, -40.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(r1_s.x as f32, r1_s.y as f32),
        Modifiers::NONE,
    );
    assert_eq!(
        app.session
            .selection
            .instances
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![1]
    );
    assert_eq!(ctx.memory(|m| m.focused()), None);

    // Shift+Click C1 at (180, 20) -> adds instance 2 to selection.
    let c1_s = app.camera.world_to_screen(Point::new(180.0, 20.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(c1_s.x as f32, c1_s.y as f32),
        Modifiers::SHIFT,
    );
    assert_eq!(
        app.session
            .selection
            .instances
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(ctx.memory(|m| m.focused()), None);

    // Plain Left-drag on empty canvas pans smoothly instead of boxing.
    let offset_before_pan = app.camera.offset;
    let empty_a = Pos2::new(640.0, 520.0);
    let empty_b = Pos2::new(680.0, 540.0);
    let empty_c = Pos2::new(720.0, 560.0);

    let mut pan_press = default_input(1280.0, 800.0);
    pan_press.events.push(Event::PointerMoved(empty_a));
    pan_press.events.push(Event::PointerButton {
        pos: empty_a,
        button: PointerButton::Secondary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, pan_press);

    let mut pan_drag = default_input(1280.0, 800.0);
    pan_drag.events.push(Event::PointerMoved(empty_b));
    run_frame(&mut app, &ctx, pan_drag);

    let mut pan_release = default_input(1280.0, 800.0);
    pan_release.events.push(Event::PointerMoved(empty_c));
    pan_release.events.push(Event::PointerButton {
        pos: empty_c,
        button: PointerButton::Secondary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, pan_release);
    assert!(
        (app.camera.offset.x - offset_before_pan.x).abs() > 1.0
            || (app.camera.offset.y - offset_before_pan.y).abs() > 1.0,
        "right-drag on background should pan the camera in Classic CAD default"
    );

    // Shift + Marquee drag from (-80, -60) to (180, 100) selects enclosed instances & wires.
    let p0 = app.camera.world_to_screen(Point::new(-80.0, -60.0));
    let p1 = app.camera.world_to_screen(Point::new(240.0, 100.0));
    let start = Pos2::new(p0.x as f32, p0.y as f32);
    let mid = Pos2::new((start.x + p1.x as f32) * 0.5, (start.y + p1.y as f32) * 0.5);
    let end = Pos2::new(p1.x as f32, p1.y as f32);

    let mut press = default_input(1280.0, 800.0);
    press.modifiers = Modifiers::SHIFT;
    press.events.push(Event::PointerMoved(start));
    press.events.push(Event::PointerButton {
        pos: start,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::SHIFT,
    });
    run_frame(&mut app, &ctx, press);

    let mut drag = default_input(1280.0, 800.0);
    drag.modifiers = Modifiers::SHIFT;
    drag.events.push(Event::PointerMoved(mid));
    run_frame(&mut app, &ctx, drag);

    let mut release = default_input(1280.0, 800.0);
    release.modifiers = Modifiers::SHIFT;
    release.events.push(Event::PointerMoved(end));
    release.events.push(Event::PointerButton {
        pos: end,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::SHIFT,
    });
    run_frame(&mut app, &ctx, release);

    assert!(app.session.selection.instances.len() >= 2);
    assert!(!app.session.selection.wires.is_empty());
    assert_eq!(ctx.memory(|m| m.focused()), None);
    Ok(())
}

#[test]
fn theme_and_canvas_palette_switch_independently() {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();

    app.set_theme(UiThemeId::FerroLight);
    app.set_palette(PalettePreset::DarkIc);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!ctx.style().visuals.dark_mode);
    assert_eq!(
        app.current_scene().background,
        LayerPalette::from_preset(PalettePreset::DarkIc).background
    );

    app.set_theme(UiThemeId::Gruvbox);
    app.set_palette(PalettePreset::Paper);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(ctx.style().visuals.dark_mode);
    assert_eq!(
        app.current_scene().background,
        LayerPalette::from_preset(PalettePreset::Paper).background
    );
}

#[test]
fn history_scrubber_navigates_edits_non_destructively() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let initial_count = app
        .session
        .document
        .as_schematic()
        .map(|s| s.instances.len())
        .ok_or("expected schematic")?;

    let r1_s = app.camera.world_to_screen(Point::new(40.0, -40.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(r1_s.x as f32, r1_s.y as f32),
        Modifiers::NONE,
    );

    app.rotate_selected_instances(1)?;
    app.delete_selection()?;
    assert_eq!(app.session.history().len(), 3);
    assert_eq!(app.session.history().cursor(), 2);
    assert_eq!(
        app.session
            .document
            .as_schematic()
            .map(|s| s.instances.len()),
        Some(initial_count - 1)
    );

    // Non-destructive scrub to index 0 restores R1 without discarding steps 1 & 2,
    // and preserves the user's current camera zoom and pan offset.
    app.zoom_center(2.0);
    app.camera.pan_by_screen(Point::new(45.0, -30.0));
    let zoom_before_scrub = app.camera.zoom;
    let offset_before_scrub = app.camera.offset;
    app.scrub_history(0);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!((app.camera.zoom - zoom_before_scrub).abs() < 1e-6);
    assert!((app.camera.offset.x - offset_before_scrub.x).abs() < 1e-6);
    assert!((app.camera.offset.y - offset_before_scrub.y).abs() < 1e-6);
    assert_eq!(app.session.history().cursor(), 0);
    assert_eq!(app.session.history().len(), 3);
    assert_eq!(
        app.session
            .document
            .as_schematic()
            .map(|s| s.instances.len()),
        Some(initial_count)
    );

    app.scrub_history(2);
    assert_eq!(
        app.session
            .document
            .as_schematic()
            .map(|s| s.instances.len()),
        Some(initial_count - 1)
    );
    Ok(())
}

#[test]
fn ai_controls_absent_when_show_ai_features_is_false() {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    assert!(!app.show_ai_features);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        !app.last_layout
            .registered_controls
            .contains("top.ai_assistant")
    );

    app.show_ai_features = true;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .registered_controls
            .contains("top.ai_assistant")
    );
}

#[test]
fn inspector_edit_undo_redo_refresh_connectivity_and_spice_preview() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let conn = app
        .connectivity
        .as_ref()
        .ok_or("expected cached connectivity for rc_lowpass.sch")?;
    assert!(!conn.has_shorts);
    let names: Vec<&str> = conn.nets.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, vec!["0", "VIN", "VOUT"]);

    // Select R1 (instance 1), open SPICE preview, edit R1 value -> 47k, and verify live SPICE update.
    let r1_s = app.camera.world_to_screen(Point::new(40.0, -40.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(r1_s.x as f32, r1_s.y as f32),
        Modifiers::NONE,
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("inspector.action.rotate")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("inspector.prop.value")
    );

    app.open_netlist_preview(NetlistExportFormat::Spice);
    app.set_property(json!({ "kind": "instance", "index": 1 }), "value", "47k")?;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let spice_47k = app.netlist_preview.text.as_deref().ok_or("missing spice")?;
    assert!(spice_47k.contains("R1 VIN VOUT 47k m=1"));

    // Rotating R1 updates its orientation and refreshes connectivity live.
    app.rotate_selected_instances(1)?;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert_eq!(
        app.session
            .document
            .as_schematic()
            .and_then(|s| s.instances.get(1))
            .map(|i| i.rot),
        Some(Rotation::Deg0)
    );

    // Undo rotation and value change -> SPICE reverts to 10k automatically on next frame.
    app.undo()?;
    app.undo()?;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let spice_10k = app.netlist_preview.text.as_deref().ok_or("missing spice")?;
    assert!(spice_10k.contains("R1 VIN VOUT 10k m=1"));

    // Redo restores 47k.
    app.redo()?;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let spice_redo = app.netlist_preview.text.as_deref().ok_or("missing spice")?;
    assert!(spice_redo.contains("R1 VIN VOUT 47k m=1"));
    Ok(())
}

#[test]
fn command_palette_opens_filters_and_dispatches_commands() -> Result<(), &'static str> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Press `Cmd/Ctrl+K` to open Search commands palette.
    let mut open_input = default_input(1280.0, 800.0);
    open_input.events.push(Event::Key {
        key: Key::K,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    });
    run_frame(&mut app, &ctx, open_input);
    assert!(app.command_palette_open);
    assert!(
        app.last_layout
            .registered_controls
            .contains("palette.input")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("palette.item.netlist.spice")
    );

    app.command_palette_query = "spice".to_owned();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .registered_controls
            .contains("palette.item.netlist.spice")
    );
    assert!(
        !app.last_layout
            .registered_controls
            .contains("palette.item.edit.undo")
    );

    app.execute_palette_command("netlist.spice");
    assert!(app.panels.netlist.open);
    Ok(())
}

fn press_key(ui_state: &mut FerroSchemUi, ctx: &egui::Context, key: Key) {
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

#[test]
fn wire_tool_routes_manhattan_wire_flips_elbow_and_updates_connectivity()
-> Result<(), Box<dyn std::error::Error>> {
    use ferroschem_ui_egui::{ActiveTool, WireElbowMode};

    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let initial_wires = app
        .session
        .document
        .as_schematic()
        .map_or(0, |s| s.wires.len());

    // Press `W` to enter Wire tool -> switches ribbon to Edit tab.
    press_key(&mut app, &ctx, Key::W);
    assert_eq!(app.active_tool, ActiveTool::Wire);
    assert!(
        app.last_layout
            .registered_controls
            .contains("ribbon.tool.wire")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("ribbon.wire.elbow")
    );

    // Click start at (-20, -100) and end at (60, -60) -> HorizontalFirst adds 2 segments.
    let p0 = app.camera.world_to_screen(Point::new(-20.0, -100.0));
    let p1 = app.camera.world_to_screen(Point::new(60.0, -60.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(p0.x as f32, p0.y as f32),
        Modifiers::NONE,
    );
    click_at(
        &mut app,
        &ctx,
        Pos2::new(p1.x as f32, p1.y as f32),
        Modifiers::NONE,
    );

    let after_first = app
        .session
        .document
        .as_schematic()
        .map_or(0, |s| s.wires.len());
    assert_eq!(after_first, initial_wires + 2);

    // Press `Space` to flip elbow mode to VerticalFirst, then click next chained point.
    press_key(&mut app, &ctx, Key::Space);
    assert_eq!(app.wire_draw.elbow, WireElbowMode::VerticalFirst);
    let p2 = app.camera.world_to_screen(Point::new(100.0, -20.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(p2.x as f32, p2.y as f32),
        Modifiers::NONE,
    );

    // Press `Esc` once to cancel active wire chain, twice to return to Select tool.
    press_key(&mut app, &ctx, Key::Escape);
    assert!(app.wire_draw.start.is_none());
    assert_eq!(app.active_tool, ActiveTool::Wire);
    press_key(&mut app, &ctx, Key::Escape);
    assert_eq!(app.active_tool, ActiveTool::Select);

    // Undo removes chained segments cleanly.
    app.undo()?;
    app.undo()?;
    assert_eq!(
        app.session.document.as_schematic().map(|s| s.wires.len()),
        Some(initial_wires)
    );
    Ok(())
}

#[test]
fn place_tool_pre_rotates_places_auto_named_instance_and_renders_png()
-> Result<(), Box<dyn std::error::Error>> {
    use ferroschem_ui_egui::ActiveTool;

    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let initial_count = app
        .session
        .document
        .as_schematic()
        .map(|s| s.instances.len())
        .ok_or("expected schematic")?;

    // Press `I` to enter Place tool, ensure resistor symbol selected, press `R` to pre-rotate.
    press_key(&mut app, &ctx, Key::I);
    assert_eq!(app.active_tool, ActiveTool::Place);
    app.toolbar_menu.open = Some(ferroschem_ui_egui::ToolMenu::Edit);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .registered_controls
            .contains("ribbon.tool.place")
    );
    app.toolbar_menu.open = None;
    app.place_tool.symbol = "res.sym".to_owned();
    press_key(&mut app, &ctx, Key::Space);
    assert_eq!(app.place_tool.rot, Rotation::Deg90);

    // Click at (200, 40) to place R2 rotated 90°.
    let pos_s = app.camera.world_to_screen(Point::new(200.0, 40.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(pos_s.x as f32, pos_s.y as f32),
        Modifiers::NONE,
    );

    let sch = app
        .session
        .document
        .as_schematic()
        .ok_or("expected schematic")?;
    assert_eq!(sch.instances.len(), initial_count + 1);
    let placed = sch.instances.last().ok_or("expected placed instance")?;
    assert_eq!(placed.instance_name(), Some("R2"));
    assert_eq!(placed.rot, Rotation::Deg90);

    // Tier 1 offscreen PNG verification of the edited schematic.
    let png_res = app.session.execute(
        "view.render",
        &json!({ "format": "png", "width": 320, "height": 240 }),
    )?;
    let b64 = png_res
        .get("png_base64")
        .and_then(|v| v.as_str())
        .ok_or("missing png_base64")?;
    let raw_png = ferroschem_engine::base64::decode(b64)?;
    assert!(raw_png.starts_with(b"\x89PNG\r\n\x1a\n"));

    app.undo()?;
    assert_eq!(
        app.session
            .document
            .as_schematic()
            .map(|s| s.instances.len()),
        Some(initial_count)
    );
    Ok(())
}

#[test]
fn drag_move_selected_instance_commits_single_undo_step() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Click R1 at (40, -40) to select instance 1.
    let r1_start_world = Point::new(40.0, -40.0);
    let r1_s = app.camera.world_to_screen(r1_start_world);
    let p_start = Pos2::new(r1_s.x as f32, r1_s.y as f32);
    click_at(&mut app, &ctx, p_start, Modifiers::NONE);
    assert_eq!(
        app.session
            .selection
            .instances
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![1]
    );
    let hist_before = app.session.history().len();

    // Drag R1 from (40, -40) to (80, -20) -> commits a single `edit.move` step on release.
    let r1_end_s = app.camera.world_to_screen(Point::new(80.0, -20.0));
    let p_end = Pos2::new(r1_end_s.x as f32, r1_end_s.y as f32);
    let p_mid = Pos2::new((p_start.x + p_end.x) * 0.5, (p_start.y + p_end.y) * 0.5);

    let mut press = default_input(1280.0, 800.0);
    press.events.push(Event::PointerMoved(p_start));
    press.events.push(Event::PointerButton {
        pos: p_start,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, press);

    let mut drag = default_input(1280.0, 800.0);
    drag.events.push(Event::PointerMoved(p_mid));
    run_frame(&mut app, &ctx, drag);

    let mut release = default_input(1280.0, 800.0);
    release.events.push(Event::PointerMoved(p_end));
    release.events.push(Event::PointerButton {
        pos: p_end,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, release);

    assert_eq!(app.session.history().len(), hist_before + 1);
    let moved_pos = app
        .session
        .document
        .as_schematic()
        .and_then(|s| s.instances.get(1))
        .map(|i| i.pos);
    assert_eq!(moved_pos, Some(Point::new(80.0, -20.0)));

    app.undo()?;
    let restored_pos = app
        .session
        .document
        .as_schematic()
        .and_then(|s| s.instances.get(1))
        .map(|i| i.pos);
    assert_eq!(restored_pos, Some(r1_start_world));
    Ok(())
}

#[test]
fn clicks_small_wire_adjacent_to_resistor_pin_without_selecting_resistor() {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    // Let floating `Area` panels settle to their actual widths before clicking.
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Short wire above C1: N 180 -40 180 -10 -> click (180, -25) must hit wire 2, not C1.
    let w2_s = app.camera.world_to_screen(Point::new(180.0, -25.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(w2_s.x as f32, w2_s.y as f32),
        Modifiers::NONE,
    );
    assert!(app.session.selection.instances.is_empty());
    assert_eq!(
        app.session
            .selection
            .wires
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![2]
    );

    // Wire N -60 -40 10 -40 adjacent to R1's left pin (10, -40) -> click (2, -40) hits wire 0.
    let w0_s = app.camera.world_to_screen(Point::new(2.0, -40.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(w0_s.x as f32, w0_s.y as f32),
        Modifiers::NONE,
    );
    assert!(app.session.selection.instances.is_empty());
    assert_eq!(
        app.session
            .selection
            .wires
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![0]
    );

    // Clicking inside R1's body at (40, -40) selects R1 (instance 1).
    let r1_s = app.camera.world_to_screen(Point::new(40.0, -40.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(r1_s.x as f32, r1_s.y as f32),
        Modifiers::NONE,
    );
    assert_eq!(
        app.session
            .selection
            .instances
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![1]
    );
    assert!(app.session.selection.wires.is_empty());
}

#[test]
fn esc_in_workspace_never_exits_to_home_and_history_bar_height_is_unclipped() {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let top_h = app.last_layout.top_bar_rect.map_or(0.0, |r| r.height());
    let hist_h = app.last_layout.history_bar_rect.map_or(0.0, |r| r.height());
    assert!(top_h >= 36.0, "expected >=36px top bar, got {top_h}");
    assert!(hist_h >= 36.0, "expected >=36px history bar, got {hist_h}");

    // Press B to verify Box Select tool shortcut and ribbon control.
    press_key(&mut app, &ctx, Key::B);
    assert_eq!(app.active_tool, ferroschem_ui_egui::ActiveTool::BoxSelect);
    assert!(
        app.last_layout
            .registered_controls
            .contains("ribbon.tool.box_select")
    );

    // Esc peels back active tool -> stays in Workspace even on repeated Esc presses.
    press_key(&mut app, &ctx, Key::Escape);
    assert_eq!(app.active_tool, ferroschem_ui_egui::ActiveTool::Select);
    assert_eq!(app.view, ferroschem_ui_egui::AppView::Workspace);

    press_key(&mut app, &ctx, Key::Escape);
    assert_eq!(app.view, ferroschem_ui_egui::AppView::Workspace);
}

#[test]
fn wire_tool_magnetically_snaps_to_pins_auto_finishes_chain_and_adjusts_grid() {
    use ferroschem_ui_egui::ActiveTool;

    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Default pin grid is 10.0, `[` steps finer to 5.0, `]` steps coarser to 10.0 then 20.0.
    assert_eq!(app.grid_spacing, 10.0);
    press_key(&mut app, &ctx, Key::OpenBracket);
    assert_eq!(app.grid_spacing, 5.0);
    press_key(&mut app, &ctx, Key::CloseBracket);
    assert_eq!(app.grid_spacing, 10.0);
    press_key(&mut app, &ctx, Key::CloseBracket);
    assert_eq!(app.grid_spacing, 20.0);

    // Enter Wire tool -> verify Edit grid controls and bottom nav spacing chip register.
    press_key(&mut app, &ctx, Key::W);
    assert_eq!(app.active_tool, ActiveTool::Wire);
    app.toolbar_menu.open = Some(ferroschem_ui_egui::ToolMenu::View);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .registered_controls
            .contains("ribbon.grid.spacing")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("nav.grid.spacing")
    );
    // Close the menu: it hangs from the centred card, over the canvas.
    app.toolbar_menu.open = None;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Even on coarse grid (20.0), clicking near R1's right pin (70, -40) snaps magnetically to
    // exact (70, -40) and clicking near C1's bottom pin (180, 50) snaps to exact (180, 50) and
    // auto-finishes the wire chain cleanly.
    let wires_before = app
        .session
        .document
        .as_schematic()
        .map_or(0, |s| s.wires.len());
    let start_s = app.camera.world_to_screen(Point::new(71.5, -39.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(start_s.x as f32, start_s.y as f32),
        Modifiers::NONE,
    );
    assert_eq!(app.wire_draw.start, Some(Point::new(70.0, -40.0)));

    let end_s = app.camera.world_to_screen(Point::new(181.0, 51.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(end_s.x as f32, end_s.y as f32),
        Modifiers::NONE,
    );

    assert!(app.wire_draw.start.is_none());
    assert_eq!(app.active_tool, ActiveTool::Wire);
    let sch = app.session.document.as_schematic();
    assert!(sch.is_some_and(|s| s.wires.len() > wires_before));
    assert!(sch.is_some_and(|s| {
        s.wires.iter().any(|w| {
            (w.a == Point::new(70.0, -40.0) || w.b == Point::new(70.0, -40.0))
                || (w.a == Point::new(180.0, 50.0) || w.b == Point::new(180.0, 50.0))
        })
    }));
}

fn drag_pointer(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    button: PointerButton,
    start: Pos2,
    end: Pos2,
    modifiers: Modifiers,
) {
    let mid = Pos2::new((start.x + end.x) * 0.5, (start.y + end.y) * 0.5);

    let mut press = default_input(1280.0, 800.0);
    press.modifiers = modifiers;
    press.events.push(Event::PointerMoved(start));
    press.events.push(Event::PointerButton {
        pos: start,
        button,
        pressed: true,
        modifiers,
    });
    run_frame(ui_state, ctx, press);

    let mut drag = default_input(1280.0, 800.0);
    drag.modifiers = modifiers;
    drag.events.push(Event::PointerMoved(mid));
    run_frame(ui_state, ctx, drag);

    let mut release = default_input(1280.0, 800.0);
    release.modifiers = modifiers;
    release.events.push(Event::PointerMoved(end));
    release.events.push(Event::PointerButton {
        pos: end,
        button,
        pressed: false,
        modifiers,
    });
    run_frame(ui_state, ctx, release);
}

#[test]
fn navigation_presets_drive_secondary_middle_marquee_and_scroll_pan() {
    use ferroschem_ui_egui::{ActiveTool, HomeSection, NavigationPreset};

    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let box_a_s = app.camera.world_to_screen(Point::new(-80.0, -60.0));
    let box_b_s = app.camera.world_to_screen(Point::new(240.0, 100.0));
    let box_a = Pos2::new(box_a_s.x as f32, box_a_s.y as f32);
    let box_b = Pos2::new(box_b_s.x as f32, box_b_s.y as f32);

    // 1. Default preset is Classic CAD (Left-drag box-selects, Right/Middle/Space-drag pans).
    assert_eq!(app.navigation.preset, NavigationPreset::ClassicCad);

    // Switch to Pan-First (Trackpad) and verify Secondary/Middle-drag marquee select.
    app.navigation
        .apply_preset(NavigationPreset::PanFirstTrackpad);
    drag_pointer(
        &mut app,
        &ctx,
        PointerButton::Secondary,
        box_a,
        box_b,
        Modifiers::NONE,
    );
    assert!(app.session.selection.instances.len() >= 2);
    assert!(!app.session.selection.wires.is_empty());

    // Middle-drag also marquee selects in Trackpad preset.
    app.clear_selection();
    drag_pointer(
        &mut app,
        &ctx,
        PointerButton::Middle,
        box_a,
        box_b,
        Modifiers::NONE,
    );
    assert!(app.session.selection.instances.len() >= 2);

    // In Wire tool, Secondary-drag pans smoothly instead of cancelling, while short right-click cancels.
    press_key(&mut app, &ctx, Key::W);
    assert_eq!(app.active_tool, ActiveTool::Wire);
    let offset_before_wire_pan = app.camera.offset;
    drag_pointer(
        &mut app,
        &ctx,
        PointerButton::Secondary,
        Pos2::new(640.0, 520.0),
        Pos2::new(720.0, 560.0),
        Modifiers::NONE,
    );
    assert!(
        (app.camera.offset.x - offset_before_wire_pan.x).abs() > 1.0,
        "secondary drag should pan in Wire tool"
    );
    assert_eq!(app.active_tool, ActiveTool::Wire);

    let mut rc_press = default_input(1280.0, 800.0);
    rc_press
        .events
        .push(Event::PointerMoved(Pos2::new(640.0, 520.0)));
    rc_press.events.push(Event::PointerButton {
        pos: Pos2::new(640.0, 520.0),
        button: PointerButton::Secondary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, rc_press);
    let mut rc_release = default_input(1280.0, 800.0);
    rc_release
        .events
        .push(Event::PointerMoved(Pos2::new(640.0, 520.0)));
    rc_release.events.push(Event::PointerButton {
        pos: Pos2::new(640.0, 520.0),
        button: PointerButton::Secondary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, rc_release);
    assert_eq!(app.active_tool, ActiveTool::Select);

    // 2. Pan-First (Mouse): Secondary-drag pans; Middle-drag marquee selects.
    app.navigation.apply_preset(NavigationPreset::PanFirstMouse);
    app.clear_selection();
    let before_mouse_pan = app.camera.offset;
    drag_pointer(
        &mut app,
        &ctx,
        PointerButton::Secondary,
        Pos2::new(640.0, 520.0),
        Pos2::new(700.0, 550.0),
        Modifiers::NONE,
    );
    assert!((app.camera.offset.x - before_mouse_pan.x).abs() > 1.0);
    assert!(app.session.selection.is_empty());

    let box_a_s = app.camera.world_to_screen(Point::new(-80.0, -60.0));
    let box_b_s = app.camera.world_to_screen(Point::new(210.0, 100.0));
    drag_pointer(
        &mut app,
        &ctx,
        PointerButton::Middle,
        Pos2::new(box_a_s.x as f32, box_a_s.y as f32),
        Pos2::new(box_b_s.x as f32, box_b_s.y as f32),
        Modifiers::NONE,
    );
    assert!(app.session.selection.instances.len() >= 2);

    // 3. Classic CAD: Left-drag on empty canvas marquee selects; Middle-drag pans.
    app.navigation.apply_preset(NavigationPreset::ClassicCad);
    app.clear_selection();
    let box_a_s = app.camera.world_to_screen(Point::new(-80.0, -80.0));
    let box_b_s = app.camera.world_to_screen(Point::new(210.0, 100.0));
    drag_pointer(
        &mut app,
        &ctx,
        PointerButton::Primary,
        Pos2::new(box_a_s.x as f32, box_a_s.y as f32),
        Pos2::new(box_b_s.x as f32, box_b_s.y as f32),
        Modifiers::NONE,
    );
    assert!(app.session.selection.instances.len() >= 2);

    let before_mid_pan = app.camera.offset;
    drag_pointer(
        &mut app,
        &ctx,
        PointerButton::Middle,
        Pos2::new(640.0, 520.0),
        Pos2::new(710.0, 550.0),
        Modifiers::NONE,
    );
    assert!((app.camera.offset.x - before_mid_pan.x).abs() > 1.0);

    // 4. `scroll_zooms = false`: plain scroll pans in 2D, while Cmd/Ctrl + scroll zooms.
    app.navigation.scroll_zooms = false;
    let offset_before_scroll = app.camera.offset;
    let zoom_before_scroll = app.camera.zoom;
    let mut scroll_pan = default_input(1280.0, 800.0);
    scroll_pan
        .events
        .push(Event::PointerMoved(Pos2::new(640.0, 520.0)));
    scroll_pan.events.push(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::Vec2::new(30.0, -20.0),
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, scroll_pan);
    assert!(
        (app.camera.offset.x - offset_before_scroll.x).abs() > 1.0
            && (app.camera.offset.y - offset_before_scroll.y).abs() > 1.0
    );
    assert!((app.camera.zoom - zoom_before_scroll).abs() < 1e-6);

    let mut scroll_zoom = default_input(1280.0, 800.0);
    scroll_zoom.modifiers = Modifiers::COMMAND;
    scroll_zoom
        .events
        .push(Event::PointerMoved(Pos2::new(640.0, 520.0)));
    scroll_zoom.events.push(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::Vec2::new(0.0, 40.0),
        modifiers: Modifiers::COMMAND,
    });
    run_frame(&mut app, &ctx, scroll_zoom);
    assert!(app.camera.zoom > zoom_before_scroll);

    // 5. Home -> Preferences (Navigation category) registers all navigation controls.
    app.view = AppView::Home;
    app.home_section = HomeSection::Preferences;
    app.set_prefs_category(ferroschem_ui_egui::PrefsCategory::Navigation);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    for control in [
        "prefs.nav.pan_first_trackpad",
        "prefs.nav.pan_first_mouse",
        "prefs.nav.classic_cad",
        "prefs.nav.scroll_zooms",
    ] {
        assert!(
            app.last_layout.registered_controls.contains(control),
            "missing preference control {control}"
        );
    }
}

#[test]
fn drag_move_renders_symbol_body_and_pin_markers_live() {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Select R1 at (40, -40) and measure baseline stationary frame shape count.
    let r1_s = app.camera.world_to_screen(Point::new(40.0, -40.0));
    let p_start = Pos2::new(r1_s.x as f32, r1_s.y as f32);
    click_at(&mut app, &ctx, p_start, Modifiers::NONE);
    let base_output = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let base_shapes = base_output.shapes.len();

    // Begin dragging R1 and capture shapes mid-drag before release.
    let mut press = default_input(1280.0, 800.0);
    press.events.push(Event::PointerMoved(p_start));
    press.events.push(Event::PointerButton {
        pos: p_start,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, press);

    let r1_mid_s = app.camera.world_to_screen(Point::new(70.0, -40.0));
    let p_mid = Pos2::new(r1_mid_s.x as f32, r1_mid_s.y as f32);
    let mut drag = default_input(1280.0, 800.0);
    drag.events.push(Event::PointerMoved(p_mid));
    let mid_output = run_frame(&mut app, &ctx, drag);

    // Resistor body (`res.sym` has 13 lines) + 2 pin markers + outline box adds >10 shapes mid-drag.
    assert!(
        mid_output.shapes.len() >= base_shapes + 10,
        "expected full ghost symbol + pin markers mid-drag (base={base_shapes}, mid={})",
        mid_output.shapes.len()
    );

    let mut release = default_input(1280.0, 800.0);
    release.events.push(Event::PointerMoved(p_mid));
    release.events.push(Event::PointerButton {
        pos: p_mid,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, release);

    let moved = app
        .session
        .document
        .as_schematic()
        .and_then(|s| s.instances.get(1))
        .map(|i| i.pos);
    assert_eq!(moved, Some(Point::new(70.0, -40.0)));
}

#[test]
fn history_navigation_clears_transient_state_and_stale_popups() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let r1_s = app.camera.world_to_screen(Point::new(40.0, -40.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(r1_s.x as f32, r1_s.y as f32),
        Modifiers::NONE,
    );
    app.rotate_selected_instances(1)?;
    app.open_component_dialog(1);
    app.wire_draw.start = Some(Point::new(0.0, 0.0));
    app.selected_label = Some((1, 0));
    assert!(app.component_dialog.is_some());

    app.undo()?;
    assert!(app.component_dialog.is_none());
    assert!(app.wire_draw.start.is_none());
    assert!(app.selected_label.is_none());

    app.open_directive_dialog(None);
    app.scrub_history(1);
    assert!(app.directive_dialog.is_none());
    Ok(())
}

#[test]
fn history_panel_supports_diffs_bookmarks_restore_and_branch_recovery() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let r1_s = app.camera.world_to_screen(Point::new(40.0, -40.0));
    click_at(
        &mut app,
        &ctx,
        Pos2::new(r1_s.x as f32, r1_s.y as f32),
        Modifiers::NONE,
    );
    app.rotate_selected_instances(1)?;
    app.delete_selection()?;
    assert_eq!(app.session.history().len(), 3);

    app.open_panel(ferroschem_ui_egui::PanelId::History);
    app.scrub_history(0);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    for control in [
        "history.panel.search",
        "history.panel.jump_latest",
        "history.panel.restore_current",
        "history.past_pill",
        "history.slider",
    ] {
        assert!(
            app.last_layout.registered_controls.contains(control),
            "missing history control `{control}`"
        );
    }

    // Bookmarking preserves saved state; restoring step 0 appends at the tip without losing steps.
    assert!(!app.is_active_dirty());
    app.bookmark_history_snapshot(0, Some("Initial"))?;
    assert!(!app.is_active_dirty());
    app.restore_history_snapshot(0)?;
    assert_eq!(app.session.history().len(), 4);

    // Branch from step 0 -> archives steps 1..=3 -> recover branch restores them.
    app.scrub_history(0);
    click_at(
        &mut app,
        &ctx,
        Pos2::new(r1_s.x as f32, r1_s.y as f32),
        Modifiers::NONE,
    );
    app.rotate_selected_instances(1)?;
    assert_eq!(app.session.history().len(), 2);
    assert!(app.session.history().archived_branch().is_some());

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .registered_controls
            .contains("history.panel.restore_branch")
    );
    app.restore_archived_history_branch()?;
    assert_eq!(app.session.history().len(), 4);
    Ok(())
}

/// A long canvas menu opened right after a short one used to keep the short
/// one's height and scroll its rows out of sight.
#[test]
fn a_long_canvas_menu_after_a_short_one_shows_every_row() -> Result<(), &'static str> {
    use ferroschem_ui_egui::canvas::{CanvasMenuRequest, CanvasMenuTarget};

    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let sch = app.session.document.as_schematic().ok_or("no schematic")?;
    if sch.wires.is_empty() || sch.instances.is_empty() {
        return Err("the start schematic needs a wire and an instance");
    }
    let open = |app: &mut FerroSchemUi, target| {
        app.canvas_menu = Some(CanvasMenuRequest {
            pos: Pos2::new(500.0, 200.0),
            on_item: true,
            target,
        });
        for _ in 0..3 {
            run_frame(app, &ctx, default_input(1280.0, 800.0));
        }
    };
    open(&mut app, CanvasMenuTarget::Wire(0));
    app.canvas_menu = None;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    app.session.selection.instances = [0].into_iter().collect();
    open(&mut app, CanvasMenuTarget::Instance(0));

    let rects = &app.last_layout.control_rects;
    let menu = rects.get("canvas_menu").copied().ok_or("no menu rect")?;
    let rows: Vec<_> = rects
        .iter()
        .filter(|(k, _)| k.starts_with("canvas_menu."))
        .collect();
    assert!(rows.len() > 6, "the instance menu should be long");
    for (key, rect) in rows {
        assert!(
            rect.bottom() <= menu.bottom() + 0.5,
            "{key} is scrolled out of the menu"
        );
    }
    Ok(())
}
