// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for the searchable Component Picker (`[A]`).

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use lunarschem_core::Point;
use lunarschem_ui_egui::{ActiveTool, AppView, LunarSchemUi, PickerFilter, PlatformRequest};

fn run_frame(
    ui_state: &mut LunarSchemUi,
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

fn click_at(ui_state: &mut LunarSchemUi, ctx: &egui::Context, pos: Pos2) {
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

#[test]
fn component_picker_opens_with_a_closes_with_esc_and_preserves_i_place_shortcut() {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    press_key(&mut app, &ctx, Key::A);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.component_picker.open);
    assert!(app.last_layout.component_picker_rect.is_some());
    assert!(
        app.last_layout
            .registered_controls
            .contains("picker.search")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("picker.preview")
    );

    press_key(&mut app, &ctx, Key::Escape);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!app.component_picker.open);
    assert_eq!(app.view, AppView::Workspace);
    assert_eq!(app.active_tool, ActiveTool::Select);

    // `I` continues to enter ActiveTool::Place directly without opening the modal.
    press_key(&mut app, &ctx, Key::I);
    assert_eq!(app.active_tool, ActiveTool::Place);
    assert!(!app.component_picker.open);
}

#[test]
fn component_picker_searches_favorites_previews_overrides_params_and_places()
-> Result<(), Box<dyn std::error::Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    app.open_component_picker();
    app.component_picker.query = "opamp".to_owned();
    let _ = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let out_opamp = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_opamp.shapes.is_empty());
    assert_eq!(
        app.component_picker.selected_id.as_deref(),
        Some("devices/opamp_ideal.sym")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("picker.item.devices/opamp_ideal.sym")
    );

    // Star favorite and filter by Favorites.
    let fav_rect = app
        .last_layout
        .control_rects
        .get("picker.fav.devices/opamp_ideal.sym")
        .copied()
        .ok_or("missing fav button rect")?;
    click_at(&mut app, &ctx, fav_rect.center());
    assert!(
        app.component_picker
            .favorites
            .contains("devices/opamp_ideal.sym")
    );

    app.component_picker.query.clear();
    app.component_picker.filter = PickerFilter::Favorites;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .registered_controls
            .contains("picker.item.devices/opamp_ideal.sym")
    );
    assert!(
        !app.last_layout
            .registered_controls
            .contains("picker.item.devices/res.sym")
    );

    // Click Import Library button -> emits PlatformRequest::ImportLibraryFolder.
    let import_rect = app
        .last_layout
        .control_rects
        .get("picker.import_library")
        .copied()
        .ok_or("missing import_library rect")?;
    click_at(&mut app, &ctx, import_rect.center());
    assert!(
        app.drain_platform_requests()
            .into_iter()
            .any(|r| matches!(r, PlatformRequest::ImportLibraryFolder))
    );

    // Search `res`, override pre-placement `value` -> `4.7k`, click Place, and place on canvas.
    app.component_picker.filter = PickerFilter::All;
    app.component_picker.query = "res".to_owned();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert_eq!(
        app.component_picker.selected_id.as_deref(),
        Some("devices/res.sym")
    );
    app.component_picker
        .param_drafts
        .insert("value".to_owned(), "4.7k".to_owned());

    let place_rect = app
        .last_layout
        .control_rects
        .get("picker.place")
        .copied()
        .ok_or("missing picker.place rect")?;
    click_at(&mut app, &ctx, place_rect.center());
    assert!(!app.component_picker.open);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert_eq!(app.active_tool, ActiveTool::Place);
    assert_eq!(app.place_tool.symbol, "devices/res.sym");
    assert_eq!(
        app.place_tool
            .prop_overrides
            .get("value")
            .map(String::as_str),
        Some("4.7k")
    );
    assert_eq!(
        app.component_picker.recent.first().map(String::as_str),
        Some("devices/res.sym")
    );

    let pos_s = app.camera.world_to_screen(Point::new(200.0, 40.0));
    click_at(&mut app, &ctx, Pos2::new(pos_s.x as f32, pos_s.y as f32));

    let sch = app
        .session
        .document
        .as_schematic()
        .ok_or("expected schematic")?;
    let placed = sch.instances.last().ok_or("expected placed resistor")?;
    assert_eq!(placed.symbol, "devices/res.sym");
    assert_eq!(placed.instance_name(), Some("R2"));
    assert_eq!(placed.props.get("value"), Some("4.7k"));
    Ok(())
}

/// `nfet_01v8` kept the `nfet3_01v8` that was chosen after fewer letters, and Enter placed that.
#[test]
fn typing_a_name_selects_the_part_of_that_name() {
    let mut ui = LunarSchemUi::new();
    let ctx = egui::Context::default();
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    press_key(&mut ui, &ctx, Key::A);
    let mut selected = |query: &str| {
        ui.component_picker.query = query.to_owned();
        for _ in 0..2 {
            run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
        }
        press_key(&mut ui, &ctx, Key::ArrowDown);
        ui.component_picker.query = "nmos".to_owned();
        run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
        ui.component_picker.selected_id.clone().unwrap_or_default()
    };
    for start in ["m", "nm"] {
        let id = selected(start);
        assert!(id.contains("nmos.sym"), "{start}, then nmos: {id}");
    }
}

/// A label that was mirrored made every part placed after it come out mirrored too.
#[test]
fn another_part_starts_upright() {
    let mut ui = LunarSchemUi::new();
    let plain = std::collections::BTreeMap::new();
    ui.activate_component_placement("devices/lab_pin.sym", &plain);
    ui.flip_active_op_or_selection("h");
    ui.activate_component_placement("devices/lab_pin.sym", &plain);
    assert!(ui.place_tool.flip, "the same part again");
    ui.activate_component_placement("devices/capa.sym", &plain);
    assert!(!ui.place_tool.flip);
    assert_eq!(ui.place_tool.rot.quarter_turns(), 0);
}
