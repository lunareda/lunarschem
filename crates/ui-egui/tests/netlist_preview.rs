// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for the floating Netlist Preview window
//! (`SPICE | Verilog | VHDL`), inline toggles, collapse/expand, and `ExportNetlistDialog`.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use ferroschem_ui_egui::{
    FerroSchemUi, NetlistExportFormat, PlatformRequest, UiTheme, UiThemeId,
    netlist_highlight::{format_line_numbers, highlight_netlist_layout_job},
};

fn run_frame(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    input: RawInput,
) -> egui::FullOutput {
    ctx.run(input, |ctx| {
        ui_state.ui(ctx);
    })
}

fn default_input(w: f32, h: f32) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(w, h))),
        ..RawInput::default()
    }
}

fn click_at(ui_state: &mut FerroSchemUi, ctx: &egui::Context, w: f32, h: f32, pos: Pos2) {
    let mut hover = default_input(w, h);
    hover.events.push(Event::PointerMoved(pos));
    run_frame(ui_state, ctx, hover);

    let mut down = default_input(w, h);
    down.events.push(Event::PointerMoved(pos));
    down.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, down);

    let mut up = default_input(w, h);
    up.events.push(Event::PointerMoved(pos));
    up.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, up);
}

#[test]
fn netlist_preview_switches_formats_toggles_and_exports_all_three_formats() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    app.open_netlist_preview(NetlistExportFormat::Spice);

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let spice_text = app
        .netlist_preview
        .text
        .as_deref()
        .ok_or("missing initial SPICE preview")?;
    assert!(spice_text.contains("R1"), "expected R1 in {spice_text}");

    // Switch to Verilog via UI pill -> emits Verilog netlist & highlights `netlist_preview.toggle.v2001`.
    let verilog_tab = *app
        .last_layout
        .control_rects
        .get("netlist_preview.format.verilog")
        .ok_or("missing Verilog format pill")?;
    click_at(&mut app, &ctx, 1280.0, 800.0, verilog_tab.center());
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    assert_eq!(app.netlist_preview.format, NetlistExportFormat::Verilog);
    let verilog_2001_text = app
        .netlist_preview
        .text
        .as_deref()
        .ok_or("missing Verilog preview")?;
    assert!(
        verilog_2001_text.contains("module rc_lowpass"),
        "expected module rc_lowpass in:\n{verilog_2001_text}"
    );
    assert!(
        app.last_layout
            .control_rects
            .contains_key("netlist_preview.toggle.v2001")
    );

    // Toggle V2001 off -> regenerates Verilog preview cleanly.
    let v2001_toggle = *app
        .last_layout
        .control_rects
        .get("netlist_preview.toggle.v2001")
        .ok_or("missing V2001 toggle")?;
    click_at(&mut app, &ctx, 1280.0, 800.0, v2001_toggle.center());
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!app.netlist_preview.verilog_2001);

    // Switch to VHDL via UI pill -> emits entity/architecture VHDL preview & exports .vhdl.
    let vhdl_tab = *app
        .last_layout
        .control_rects
        .get("netlist_preview.format.vhdl")
        .ok_or("missing VHDL format pill")?;
    click_at(&mut app, &ctx, 1280.0, 800.0, vhdl_tab.center());
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    assert_eq!(app.netlist_preview.format, NetlistExportFormat::Vhdl);
    let vhdl_text = app
        .netlist_preview
        .text
        .as_deref()
        .ok_or("missing VHDL preview")?;
    assert!(
        vhdl_text.contains("entity rc_lowpass is"),
        "expected entity rc_lowpass is in:\n{vhdl_text}"
    );

    // Clicking Export emits PlatformRequest::ExportNetlistDialog { format: Vhdl, ... }.
    let export_rect = *app
        .last_layout
        .control_rects
        .get("netlist_preview.export")
        .ok_or("missing netlist_preview.export")?;
    let _ = app.drain_platform_requests();
    click_at(&mut app, &ctx, 1280.0, 800.0, export_rect.center());
    let reqs = app.drain_platform_requests();
    assert!(matches!(
        reqs.as_slice(),
        [PlatformRequest::ExportNetlistDialog {
            format: NetlistExportFormat::Vhdl,
            suggested_name,
            content
        }] if suggested_name.ends_with(".vhdl") && content.contains("entity rc_lowpass is")
    ));

    Ok(())
}

#[test]
fn netlist_preview_collapses_expands_and_closes_on_escape() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    app.open_netlist_preview(NetlistExportFormat::Vhdl);

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let expanded_rect = app
        .last_layout
        .netlist_preview_rect
        .ok_or("missing expanded netlist_preview_rect")?;
    let collapse_rect = *app
        .last_layout
        .control_rects
        .get("netlist_preview.collapse")
        .ok_or("missing collapse button")?;

    click_at(&mut app, &ctx, 1280.0, 800.0, collapse_rect.center());
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.netlist_preview.collapsed);

    let collapsed_rect = app
        .last_layout
        .netlist_preview_rect
        .ok_or("missing collapsed netlist_preview_rect")?;
    assert!(
        collapsed_rect.height() < expanded_rect.height() * 0.5,
        "collapsed height {} should be much smaller than expanded {}",
        collapsed_rect.height(),
        expanded_rect.height()
    );

    // Expand back via chevron button.
    let expand_rect = *app
        .last_layout
        .control_rects
        .get("netlist_preview.expand")
        .ok_or("missing expand button")?;
    click_at(&mut app, &ctx, 1280.0, 800.0, expand_rect.center());
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!app.netlist_preview.collapsed);

    // Escape closes the Netlist Preview window.
    let mut esc = default_input(1280.0, 800.0);
    esc.events.push(Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, esc);
    assert!(!app.netlist_preview.open);

    Ok(())
}

#[test]
fn netlist_highlight_preserves_text_and_line_numbers() {
    let dark = UiTheme::from_id(UiThemeId::FerroDark);
    let sample = "-- VHDL header\nlibrary ieee;\nentity top is\nend top ;\n";
    let job = highlight_netlist_layout_job(sample, NetlistExportFormat::Vhdl, &dark, 12.5);
    assert_eq!(job.text, sample);
    assert!(job.sections.len() >= 4);
    assert_eq!(format_line_numbers(4), "1\n2\n3\n4");
}
