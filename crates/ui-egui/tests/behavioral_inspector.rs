// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for the Behavioral Block Inspector section.

use egui::{Pos2, RawInput, Rect};
use lunarschem_ui_egui::LunarSchemUi;
use serde_json::{Value, json};

fn default_input(width: f32, height: f32) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(width, height))),
        ..RawInput::default()
    }
}

fn run_frame(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    input: RawInput,
) -> egui::FullOutput {
    ctx.run(input, |ctx| {
        ui_state.ui(ctx);
    })
}

#[test]
fn behavioral_inspector_validates_live_func_and_applies_presets_with_undo()
-> Result<(), Box<dyn std::error::Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.view = lunarschem_ui_egui::AppView::Workspace;

    let placed = app
        .session
        .execute(
            "sim.behavioral.place",
            &json!({
                "pos": [80.0, 40.0],
                "preset": "dc_offset",
                "name": "B99"
            }),
        )
        .map_err(|e| e.to_string())?;
    let idx = placed["index"]
        .as_u64()
        .ok_or("missing placed instance index")?;
    app.session
        .execute("sel.set", &json!({ "instances": [idx], "mode": "replace" }))
        .map_err(|e| e.to_string())?;

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    assert!(
        app.last_layout
            .registered_controls
            .contains("inspector.behavioral.card"),
        "expected behavioral inspector card in layout: {:?}",
        app.last_layout.registered_controls
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("inspector.behavioral.status")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("inspector.behavioral.preset")
    );

    // Edit `func` to an invalid expression; Inspector should stay stable and show diagnostics.
    app.set_property(
        json!({ "kind": "instance", "index": idx }),
        "func",
        "V = (V(in)",
    )?;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Apply a valid preset expression via command and verify undo restores the prior expression.
    let target_func = "V=3.3 * (0.5 + 0.5 * tanh(1000 * (V(inp) - V(inm))))";
    app.set_property(
        json!({ "kind": "instance", "index": idx }),
        "func",
        target_func,
    )?;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert_eq!(
        app.inspector_prop_drafts.get("func").map(String::as_str),
        Some(target_func)
    );

    app.session.execute("edit.undo", &Value::Null)?;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert_eq!(
        app.inspector_prop_drafts.get("func").map(String::as_str),
        Some("V = (V(in)")
    );
    Ok(())
}
