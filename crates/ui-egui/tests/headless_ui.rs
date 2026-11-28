// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` verification tests for [`FerroSchemUi`] (ADR 0004/0005).

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use ferroschem_core::{Point, Rotation};
use ferroschem_render::{LayerPalette, PalettePreset};
use ferroschem_ui_egui::{AppView, FerroSchemUi, UiThemeId, builtin_samples};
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
        "ribbon.tab.view",
        "ribbon.tab.inspect",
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

    app.browser_collapsed = true;
    app.inspector_collapsed = true;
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

    // Shift+Click C1 at (120, 20) -> adds instance 2 to selection.
    let c1_s = app.camera.world_to_screen(Point::new(120.0, 20.0));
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

    // Marquee drag from (-80, -60) to (180, 100) selects enclosed instances & wires.
    let p0 = app.camera.world_to_screen(Point::new(-80.0, -60.0));
    let p1 = app.camera.world_to_screen(Point::new(180.0, 100.0));
    let start = Pos2::new(p0.x as f32, p0.y as f32);
    let mid = Pos2::new((start.x + p1.x as f32) * 0.5, (start.y + p1.y as f32) * 0.5);
    let end = Pos2::new(p1.x as f32, p1.y as f32);

    let mut press = default_input(1280.0, 800.0);
    press.events.push(Event::PointerMoved(start));
    press.events.push(Event::PointerButton {
        pos: start,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, press);

    let mut drag = default_input(1280.0, 800.0);
    drag.events.push(Event::PointerMoved(mid));
    run_frame(&mut app, &ctx, drag);

    let mut release = default_input(1280.0, 800.0);
    release.events.push(Event::PointerMoved(end));
    release.events.push(Event::PointerButton {
        pos: end,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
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
        Some(4)
    );

    // Non-destructive scrub to index 0 restores R1 without discarding steps 1 & 2.
    app.scrub_history(0);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert_eq!(app.session.history().cursor(), 0);
    assert_eq!(app.session.history().len(), 3);
    assert_eq!(
        app.session
            .document
            .as_schematic()
            .map(|s| s.instances.len()),
        Some(5)
    );

    app.scrub_history(2);
    assert_eq!(
        app.session
            .document
            .as_schematic()
            .map(|s| s.instances.len()),
        Some(4)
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

    app.generate_spice_preview();
    app.set_property(json!({ "kind": "instance", "index": 1 }), "value", "47k")?;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let spice_47k = app.spice_preview.as_deref().ok_or("missing spice")?;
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
    let spice_10k = app.spice_preview.as_deref().ok_or("missing spice")?;
    assert!(spice_10k.contains("R1 VIN VOUT 10k m=1"));

    // Redo restores 47k.
    app.redo()?;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let spice_redo = app.spice_preview.as_deref().ok_or("missing spice")?;
    assert!(spice_redo.contains("R1 VIN VOUT 47k m=1"));
    Ok(())
}

#[test]
fn command_palette_opens_filters_and_dispatches_commands() -> Result<(), &'static str> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Press `S` to open Search commands palette.
    let mut open_input = default_input(1280.0, 800.0);
    open_input.events.push(Event::Key {
        key: Key::S,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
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
    assert!(app.show_spice_preview);
    Ok(())
}
