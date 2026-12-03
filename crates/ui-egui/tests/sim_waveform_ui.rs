// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for M8 Phase 4: Simulate ribbon, Quick-Sim
//! drawer, async `RunSimulation` / `CancelSimulation`, Docked/Floating/FullPage
//! Waveform Viewer, Bode Mag+Phase, dual A/B cursors, SVG/PNG export, `Probe [P]`
//! canvas probing, DC OP badges on `LayerRole::SimAnnotation`, and guarded live `ngspice`.

use std::error::Error;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use ferroschem_core::LayerRole;
use ferroschem_sim::{AnalysisMode, NativeNgspiceBackend, SimBackend, SimRequest};
use ferroschem_ui_egui::{
    ActiveTool, FerroSchemUi, PlatformRequest, RibbonTab, SimDelivery, SimRunStatus,
    WaveformViewMode, builtin_samples,
};
use ferroschem_waveform::{PlotTheme, render_plot_png, render_plot_svg};

fn default_input(width: f32, height: f32) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(width, height))),
        ..RawInput::default()
    }
}

fn run_frame(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    input: RawInput,
) -> egui::FullOutput {
    ctx.run(input, |ctx| {
        ui_state.ui(ctx);
    })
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

fn click_at(ui_state: &mut FerroSchemUi, ctx: &egui::Context, pos: Pos2, shift: bool) {
    let modifiers = if shift {
        Modifiers::SHIFT
    } else {
        Modifiers::NONE
    };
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

fn sample_tran_raw() -> Vec<u8> {
    b"Title: rc_tran
Date: today
Plotname: Transient Analysis
Flags: real
No. Variables: 4
No. Points: 4
Variables:
\t0\ttime\ttime
\t1\tv(vin)\tvoltage
\t2\tv(vout)\tvoltage
\t3\tv(vmid)\tvoltage
Values:
0\t0.0
\t0.0
\t0.0
\t0.0
1\t1.0e-3
\t5.0
\t3.16
\t1.67
2\t2.0e-3
\t5.0
\t4.32
\t1.67
3\t3.0e-3
\t5.0
\t4.75
\t1.67
"
    .to_vec()
}

fn sample_ac_bode_raw() -> Vec<u8> {
    b"Title: rc_ac
Date: today
Plotname: AC Analysis
Flags: complex
No. Variables: 2
No. Points: 4
Variables:
\t0\tfrequency\tfrequency
\t1\tv(vout)\tvoltage
Values:
0\t1.0e1,0.0
\t1.0,0.0
1\t1.0e3,0.0
\t0.5,-0.5
2\t1.0e5,0.0
\t0.01,-0.1
3\t1.0e6,0.0
\t0.001,-0.01
"
    .to_vec()
}

fn sample_op_divider_raw() -> Vec<u8> {
    b"Title: divider_op
Date: today
Plotname: Operating Point
Flags: real
No. Variables: 3
No. Points: 1
Variables:
\t0\tv(vin)\tvoltage
\t1\tv(vmid)\tvoltage
\t2\tv(#net99)\tvoltage
Values:
0\t5.0
\t1.6666667
\t2.5
"
    .to_vec()
}

#[test]
fn simulate_ribbon_drawer_and_f5_run_cancel_flow() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    app.ribbon_tab = RibbonTab::Simulate;
    app.sim_ui.drawer_open = true;
    app.sim_ui.mode = AnalysisMode::Tran;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    assert!(app.last_layout.sim_drawer_rect.is_some());
    assert!(
        app.last_layout
            .registered_controls
            .contains("ribbon.tab.simulate")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("ribbon.sim.run")
    );
    assert!(app.last_layout.registered_controls.contains("sim.run"));

    // Press F5 -> emits PlatformRequest::RunSimulation with prepared SPICE deck.
    press_key(&mut app, &ctx, Key::F5);
    assert!(matches!(app.sim_ui.status, SimRunStatus::Running { .. }));
    let reqs = app.drain_platform_requests();
    assert_eq!(reqs.len(), 1);
    let PlatformRequest::RunSimulation { run_id, deck, .. } = &reqs[0] else {
        return Err(format!("expected RunSimulation, got {:?}", reqs[0]).into());
    };
    assert!(deck.contains(".tran"));
    let run_id = *run_id;

    // Cancel running sim -> emits CancelSimulation and returns to Idle.
    app.cancel_running_sim();
    assert!(matches!(app.sim_ui.status, SimRunStatus::Idle));
    let cancel_reqs = app.drain_platform_requests();
    assert!(matches!(
        cancel_reqs.as_slice(),
        [PlatformRequest::CancelSimulation { run_id: rid }] if *rid == run_id
    ));
    Ok(())
}

#[test]
fn waveform_viewer_switches_docked_floating_fullpage_and_adjusts_layout_rects()
-> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let canvas_before = app.last_layout.canvas_rect.ok_or("missing canvas rect")?;

    app.trigger_run_sim();
    let reqs = app.drain_platform_requests();
    let PlatformRequest::RunSimulation { run_id, tab_id, .. } = reqs[0] else {
        return Err(format!("expected RunSimulation, got {:?}", reqs[0]).into());
    };

    app.deliver_sim_result(
        run_id,
        tab_id,
        Ok(SimDelivery {
            raw_bytes: sample_tran_raw(),
            log: "ngspice ok".to_owned(),
            simulator_version: Some("47".to_owned()),
            duration_ms: Some(12),
        }),
    );

    // Multi-point dataset auto-opens DockedBottom and reduces schematic canvas height.
    assert_eq!(app.waveform_ui.mode, WaveformViewMode::DockedBottom);
    let out_docked = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_docked.shapes.is_empty());
    let docked_wave = app
        .last_layout
        .waveform_rect
        .ok_or("missing docked waveform rect")?;
    let canvas_docked = app
        .last_layout
        .canvas_rect
        .ok_or("missing docked canvas rect")?;
    assert!(docked_wave.height() > 140.0);
    assert!(canvas_docked.height() < canvas_before.height());

    // Switch to Floating -> renders Window without shrinking canvas.
    app.waveform_ui.mode = WaveformViewMode::Floating;
    let out_float = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_float.shapes.is_empty());
    assert!(app.last_layout.waveform_rect.is_some());

    // Switch to FullPage -> replaces schematic canvas below Top App Bar.
    app.waveform_ui.mode = WaveformViewMode::FullPage;
    let out_full = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_full.shapes.is_empty());
    let full_wave = app
        .last_layout
        .waveform_rect
        .ok_or("missing full waveform rect")?;
    assert!(full_wave.height() > 650.0);
    assert!(app.last_layout.canvas_rect.is_none());

    // Close -> restores full schematic canvas.
    app.waveform_ui.mode = WaveformViewMode::Closed;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.last_layout.waveform_rect.is_none());
    assert!(app.last_layout.canvas_rect.is_some());
    Ok(())
}

#[test]
fn ac_bode_dual_pane_cursors_measurements_and_svg_png_export() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    app.deliver_raw_import("rc_ac.raw", &sample_ac_bode_raw());
    app.waveform_ui.cursors_enabled = true;
    app.waveform_ui.show_measurements = true;

    let out = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out.shapes.is_empty());

    let ds = app.session.sim_dataset().ok_or("missing ac dataset")?;
    let plot = &ds.plots[0];
    let spec = ferroschem_ui_egui::waveform_paint::build_active_plot_spec(
        plot,
        &app.waveform_ui,
        1024,
        640,
        PlotTheme::Dark,
    )
    .ok_or("missing bode plot spec")?;
    // Complex AC signal splits automatically into Magnitude (dB) + Phase (deg) panes.
    assert_eq!(spec.panes.len(), 2);
    assert_eq!(spec.panes[0].y_unit_override.as_deref(), Some("dB"));
    assert_eq!(spec.panes[1].y_unit_override.as_deref(), Some("deg"));
    assert!(spec.cursors.is_some());

    let svg = render_plot_svg(plot, &spec)?;
    assert!(svg.contains("<svg"));
    let png = render_plot_png(plot, &spec)?;
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

    app.queue_export_plot_image("bode.svg".to_owned(), "image/svg+xml", svg.into_bytes());
    app.queue_export_plot_image("bode.png".to_owned(), "image/png", png);
    let reqs = app.drain_platform_requests();
    assert_eq!(reqs.len(), 2);
    assert!(matches!(
        &reqs[0],
        PlatformRequest::ExportPlotImage { mime, .. } if mime == "image/svg+xml"
    ));
    assert!(matches!(
        &reqs[1],
        PlatformRequest::ExportPlotImage { mime, .. } if mime == "image/png"
    ));
    Ok(())
}

#[test]
fn probe_tool_clicks_wire_on_divider_and_shift_adds_stacked_pane() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    let divider = builtin_samples()
        .iter()
        .find(|s| s.id == "divider_fsch")
        .ok_or("missing divider sample")?;
    app.load_sample(divider);
    app.deliver_raw_import("divider.raw", &sample_tran_raw());
    app.waveform_ui.mode = WaveformViewMode::Closed;
    app.waveform_ui.panes.clear();

    // Activate Probe tool via P shortcut.
    press_key(&mut app, &ctx, Key::P);
    assert_eq!(app.active_tool, ActiveTool::Probe);
    assert_eq!(app.ribbon_tab, RibbonTab::Simulate);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let net_screen_pos = |app: &FerroSchemUi, net_name: &str| -> Result<Pos2, Box<dyn Error>> {
        let conn = app.connectivity.as_ref().ok_or("missing connectivity")?;
        let sch = app
            .session
            .document
            .as_schematic()
            .ok_or("missing schematic")?;
        let wire_idx = conn
            .wire_to_net
            .iter()
            .find(|(_, net)| net.as_str() == net_name)
            .and_then(|(idx, _)| idx.parse::<usize>().ok())
            .ok_or("missing net wire")?;
        let wire = &sch.wires[wire_idx];
        let mid_world =
            ferroschem_core::Point::new((wire.a.x + wire.b.x) * 0.5, (wire.a.y + wire.b.y) * 0.5);
        let sp = app.camera.world_to_screen(mid_world);
        Ok(Pos2::new(sp.x as f32, sp.y as f32))
    };

    let vmid_sp = net_screen_pos(&app, "VMID")?;
    click_at(&mut app, &ctx, vmid_sp, false);
    assert_eq!(app.selected_net.as_deref(), Some("VMID"));
    assert_eq!(app.waveform_ui.mode, WaveformViewMode::DockedBottom);

    // Recompute VIN screen coordinates after DockedBottom refits the canvas camera.
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let vin_sp = net_screen_pos(&app, "VIN")?;
    click_at(&mut app, &ctx, vin_sp, true);
    assert_eq!(app.selected_net.as_deref(), Some("VIN"));
    assert!(app.waveform_ui.contains_trace("v(vin)"));
    Ok(())
}

#[test]
fn dc_op_badges_render_si_labels_respect_layer_toggle_and_mark_stale_on_edit()
-> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    let divider = builtin_samples()
        .iter()
        .find(|s| s.id == "divider_fsch")
        .ok_or("missing divider sample")?;
    app.load_sample(divider);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    app.deliver_raw_import("divider_op.raw", &sample_op_divider_raw());
    let badges = app.compute_op_badges();
    assert!(
        badges.iter().any(|b| b.net == "VIN" && b.label == "5V"),
        "badges: {badges:?}"
    );
    assert!(
        badges.iter().any(|b| b.net == "VMID" && b.label == "1.67V"),
        "badges: {badges:?}"
    );
    // Unnamed nodes are hidden unless show_unnamed_op_badges is enabled.
    assert!(!badges.iter().any(|b| b.is_unnamed));

    // Render with SimAnnotation visible vs hidden.
    let out_vis = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    app.hidden_layers.push(LayerRole::SimAnnotation);
    let out_hid = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(out_vis.shapes.len() > out_hid.shapes.len());

    // Edit schematic -> OP badges become stale and prefix `~`.
    app.session.execute(
        "sch.wire.add",
        &serde_json::json!({ "a": [200.0, 0.0], "b": [240.0, 0.0] }),
    )?;
    app.sync_from_revision();
    let stale_badges = app.compute_op_badges();
    assert!(
        stale_badges
            .iter()
            .all(|b| b.stale && b.label.starts_with('~'))
    );
    Ok(())
}

#[test]
fn live_ngspice_end_to_end_into_waveform_viewer_and_op_badges() -> Result<(), Box<dyn Error>> {
    let backend = NativeNgspiceBackend::default();
    if backend.probe_version().is_err() {
        return Ok(());
    }

    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    let rc = builtin_samples()
        .iter()
        .find(|s| s.id == "rc_lowpass")
        .ok_or("missing rc_lowpass sample")?;
    app.load_sample(rc);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    app.trigger_run_sim();
    let reqs = app.drain_platform_requests();
    let PlatformRequest::RunSimulation {
        run_id,
        tab_id,
        deck,
        timeout_ms,
        working_dir,
    } = &reqs[0]
    else {
        return Err(format!("expected RunSimulation, got {:?}", reqs[0]).into());
    };

    let output = backend.run(&SimRequest {
        deck: deck.clone(),
        timeout_ms: *timeout_ms,
        working_dir: working_dir.clone(),
    })?;

    app.deliver_sim_result(
        *run_id,
        *tab_id,
        Ok(SimDelivery {
            raw_bytes: output.raw_bytes,
            log: output.log,
            simulator_version: output.simulator_version,
            duration_ms: Some(output.duration_ms),
        }),
    );

    assert_eq!(app.waveform_ui.mode, WaveformViewMode::DockedBottom);
    let out = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out.shapes.is_empty());

    app.waveform_ui.mode = WaveformViewMode::FullPage;
    let out_full = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_full.shapes.is_empty());
    Ok(())
}
