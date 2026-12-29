// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for M8 Phase 4: Simulate ribbon, Quick-Sim
//! drawer, async `RunSimulation` / `CancelSimulation`, Docked/Floating/FullPage
//! Waveform Viewer, Bode Mag+Phase, dual A/B cursors, SVG/PNG export, `Probe [P]`
//! canvas probing, DC OP badges on `LayerRole::SimAnnotation`, and guarded live `ngspice`.

use std::error::Error;
use std::sync::Arc;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use lunarschem_core::LayerRole;
use lunarschem_sim::{
    AnalysisMode, NativeNgspiceBackend, SimBackend, SimError, SimOutput, SimRequest,
    parse_raw_bytes,
};
use lunarschem_ui_egui::{
    ActiveTool, AppView, BodeDisplayMode, HomeSection, LiveResults, LunarSchemUi, PlatformRequest,
    Severity, SimDelivery, SimRunStatus, WaveformThemeChoice, WaveformViewMode, WebBridgeHealth,
    WebSimBackendMode, builtin_samples,
};
use lunarwave::{PlotTheme, render_plot_png, render_plot_svg};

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

fn click_at(ui_state: &mut LunarSchemUi, ctx: &egui::Context, pos: Pos2, shift: bool) {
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

fn alt_click_at(ui_state: &mut LunarSchemUi, ctx: &egui::Context, pos: Pos2) {
    let mut press = default_input(1280.0, 800.0);
    press.modifiers = Modifiers::ALT;
    press.events.push(Event::PointerMoved(pos));
    press.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::ALT,
    });
    run_frame(ui_state, ctx, press);

    let mut release = default_input(1280.0, 800.0);
    release.modifiers = Modifiers::ALT;
    release.events.push(Event::PointerMoved(pos));
    release.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::ALT,
    });
    run_frame(ui_state, ctx, release);
}

fn drag_between(ui_state: &mut LunarSchemUi, ctx: &egui::Context, from: Pos2, to: Pos2) {
    let mid = Pos2::new((from.x + to.x) * 0.5, (from.y + to.y) * 0.5);
    let mut press = default_input(1280.0, 800.0);
    press.events.push(Event::PointerMoved(from));
    press.events.push(Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, press);

    let mut drag_mid = default_input(1280.0, 800.0);
    drag_mid.events.push(Event::PointerMoved(mid));
    run_frame(ui_state, ctx, drag_mid);

    let mut drag_end = default_input(1280.0, 800.0);
    drag_end.events.push(Event::PointerMoved(to));
    run_frame(ui_state, ctx, drag_end);

    let mut release = default_input(1280.0, 800.0);
    release.events.push(Event::PointerMoved(to));
    release.events.push(Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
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
    let mut app = LunarSchemUi::new();
    app.toolbar_menu.open = Some(lunarschem_ui_egui::ToolMenu::Simulate);
    app.open_panel(lunarschem_ui_egui::PanelId::SimSetup);
    app.sim_ui.mode = AnalysisMode::Tran;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    assert!(app.last_layout.sim_drawer_rect.is_some());
    assert!(
        app.last_layout
            .registered_controls
            .contains("toolbar.menu.simulate")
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
    let first = *run_id;

    // F5 again starts anew, and ends the run before it.
    press_key(&mut app, &ctx, Key::F5);
    let reqs = app.drain_platform_requests();
    let [
        PlatformRequest::CancelSimulation { run_id: ended, .. },
        PlatformRequest::RunSimulation { run_id, .. },
    ] = reqs.as_slice()
    else {
        return Err(format!("expected a cancel and a run, got {reqs:?}").into());
    };
    assert_eq!(*ended, first);
    let run_id = *run_id;

    // Cancel running sim -> emits CancelSimulation and returns to Idle.
    app.cancel_running_sim();
    assert!(matches!(app.sim_ui.status, SimRunStatus::Idle));
    let cancel_reqs = app.drain_platform_requests();
    assert!(matches!(
        cancel_reqs.as_slice(),
        [PlatformRequest::CancelSimulation { run_id: rid, .. }] if *rid == run_id
    ));
    Ok(())
}

/// Found on Windows with 0.0.1: Stop took the waveform drawn so far away again.
#[test]
fn stop_keeps_what_the_run_had_computed() -> Result<(), Box<dyn Error>> {
    let mut app = LunarSchemUi::new();
    let start = |app: &mut LunarSchemUi| -> Result<(u64, u64), Box<dyn Error>> {
        app.trigger_run_sim();
        app.drain_platform_requests()
            .iter()
            .find_map(|r| match r {
                PlatformRequest::RunSimulation { run_id, tab_id, .. } => Some((*run_id, *tab_id)),
                _ => None,
            })
            .ok_or_else(|| "no run".into())
    };
    let so_far = LiveResults {
        dataset: Arc::new(parse_raw_bytes(&sample_tran_raw())?),
        points: 4000,
        every: 2,
    };
    // Stopped before anything was computed.
    start(&mut app)?;
    app.cancel_running_sim();
    assert_eq!(app.sim_ui.status, SimRunStatus::Idle);
    assert!(app.session.sim_dataset().is_none());

    let (run_id, tab_id) = start(&mut app)?;
    app.deliver_sim_preview(run_id, tab_id, so_far.clone());
    app.cancel_running_sim();
    let SimRunStatus::Stopped { summary } = &app.sim_ui.status else {
        return Err(format!("{:?}", app.sim_ui.status).into());
    };
    assert!(summary.contains("4000 points") && summary.contains("One in 2"));
    let kept = app.session.sim_dataset().ok_or("nothing kept")?;
    assert_eq!(kept.plots.len(), so_far.dataset.plots.len());
    assert!(!app.session.is_sim_stale());
    // The simulator is asked for the rest, which takes the place of the part, under the same zoom.
    assert!(app.drain_platform_requests().iter().any(|r| matches!(
        r,
        PlatformRequest::CancelSimulation { run_id: ended, keep: true } if *ended == run_id
    )));
    app.waveform_ui.x_range = Some((1e-6, 2e-6));
    let all = LiveResults {
        points: 4100,
        every: 1,
        ..so_far.clone()
    };
    app.deliver_stopped_results(run_id, tab_id, all.clone());
    let note = app.stopped_note().ok_or("no note")?;
    assert!(
        note.contains("4100 points") && !note.contains("One in"),
        "{note}"
    );
    assert_eq!(app.waveform_ui.x_range, Some((1e-6, 2e-6)));
    // A late answer of that run changes nothing.
    app.deliver_sim_result(run_id, tab_id, Err("killed".to_owned()));
    assert!(matches!(app.sim_ui.status, SimRunStatus::Stopped { .. }));

    // Neither does the rest of it once other results are on show, which have no note.
    app.session.execute(
        "sim.load_raw",
        &serde_json::json!({ "raw_base64": lunarschem_engine::base64::encode(&sample_tran_raw()) }),
    )?;
    let shown = app.session.sim_dataset_shared();
    app.deliver_stopped_results(run_id, tab_id, all);
    assert!(app.stopped_note().is_none());
    assert_eq!(
        shown.map(|d| Arc::as_ptr(&d)),
        app.session.sim_dataset_shared().map(|d| Arc::as_ptr(&d))
    );

    // A run that reaches its time limit fails, and its points stay all the same.
    let (run_id, tab_id) = start(&mut app)?;
    app.deliver_stopped_results(run_id, tab_id, so_far.clone());
    app.deliver_sim_result(run_id, tab_id, Err("time limit".to_owned()));
    assert!(matches!(app.sim_ui.status, SimRunStatus::Failed { .. }));
    let note = app.stopped_note().ok_or("no note at the limit")?;
    assert!(
        note.contains("by the time limit") && note.contains("4000 points"),
        "{note}"
    );

    // Another run gives way to F5, and a new document does not get the results of the old one.
    let (run_id, tab_id) = start(&mut app)?;
    app.deliver_sim_preview(run_id, tab_id, so_far);
    app.session
        .execute("doc.new", &serde_json::json!({ "kind": "schematic" }))?;
    app.cancel_running_sim();
    assert!(!matches!(app.sim_ui.status, SimRunStatus::Stopped { .. }));
    Ok(())
}

#[derive(Debug)]
struct FakeSimulator;

impl SimBackend for FakeSimulator {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn run(&self, _: &SimRequest) -> Result<SimOutput, SimError> {
        Ok(SimOutput {
            raw_bytes: sample_tran_raw(),
            log: String::new(),
            exit_code: 0,
            duration_ms: 7,
            simulator_version: None,
            digital_vcd: None,
        })
    }
}

/// Issue 24: a simulation that another program asked for shows as running, and Stop ends it.
#[test]
fn a_simulation_for_another_program_shows_in_the_window() -> Result<(), Box<dyn Error>> {
    let mut app = LunarSchemUi::new();
    app.session.set_sim_backend(Some(Box::new(FakeSimulator)));
    let tab = app.active_tab_id();
    let params = serde_json::json!({ "analysis": "op" });
    let start = |app: &mut LunarSchemUi| -> Result<_, Box<dyn Error>> {
        let run = app.session.prepare_long("sim.run", &params);
        let run = run.ok_or("no long run")??;
        Ok((app.begin_outside_run("sim.run"), run))
    };

    let (id, run) = start(&mut app)?;
    assert!(matches!(app.sim_ui.status, SimRunStatus::Running { .. }));
    app.finish_outside_run(tab, id, run.run())?;
    assert!(matches!(
        app.sim_ui.status,
        SimRunStatus::Completed {
            duration_ms: Some(7),
            ..
        }
    ));
    assert!(app.session.sim_dataset().is_some());

    let (id, run) = start(&mut app)?;
    app.cancel_running_sim();
    assert!(
        app.drain_platform_requests().iter().any(
            |r| matches!(r, PlatformRequest::CancelSimulation { run_id, .. } if *run_id == id)
        )
    );
    let _ = app.finish_outside_run(tab, id, run.run());
    assert!(matches!(app.sim_ui.status, SimRunStatus::Idle));
    Ok(())
}

#[test]
fn a_run_that_broke_off_shows_its_results_and_says_so() -> Result<(), Box<dyn Error>> {
    let mut app = LunarSchemUi::new();
    app.trigger_run_sim();
    let reqs = app.drain_platform_requests();
    let Some(&PlatformRequest::RunSimulation { run_id, tab_id, .. }) = reqs.first() else {
        return Err(format!("expected RunSimulation, got {reqs:?}").into());
    };
    app.deliver_sim_result(
        run_id,
        tab_id,
        Ok(SimDelivery {
            raw_bytes: sample_tran_raw(),
            log: "doAnalyses: TRAN:  Timestep too small; time = 2e-08\n".to_owned(),
            simulator_version: Some("47".to_owned()),
            duration_ms: Some(12),
            digital_vcd: None,
        }),
    );
    let SimRunStatus::Failed { message } = &app.sim_ui.status else {
        return Err(format!("the run counts as done: {:?}", app.sim_ui.status).into());
    };
    assert!(message.contains("Timestep too small"), "{message}");
    assert!(app.session.sim_dataset().is_some(), "the part that ran");
    assert_eq!(app.waveform_mode(), WaveformViewMode::SplitRight);
    Ok(())
}

#[test]
fn waveform_viewer_switches_docked_floating_fullpage_and_adjusts_layout_rects()
-> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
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
            digital_vcd: None,
        }),
    );

    // Multi-point dataset auto-opens SplitRight, collapses Inspector, and reduces canvas width,
    // and the Select tool turns into Probe so nets can be clicked straight away (issue #21).
    assert_eq!(app.active_tool, ActiveTool::Probe);
    assert_eq!(app.waveform_mode(), WaveformViewMode::SplitRight);
    assert!(app.panels.inspector.collapsed);
    let out_split = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_split.shapes.is_empty());
    let split_wave = app
        .last_layout
        .waveform_rect
        .ok_or("missing split-right waveform rect")?;
    let canvas_split = app
        .last_layout
        .canvas_rect
        .ok_or("missing split-right canvas rect")?;
    assert!(split_wave.width() > 260.0);
    assert!(canvas_split.width() < canvas_before.width());

    // Switch to SplitBottom -> restores Inspector and reduces schematic canvas height.
    app.set_waveform_mode(WaveformViewMode::SplitBottom);
    assert!(!app.panels.inspector.collapsed);
    let out_bot = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_bot.shapes.is_empty());
    let bot_wave = app
        .last_layout
        .waveform_rect
        .ok_or("missing split-bottom waveform rect")?;
    let canvas_bot = app
        .last_layout
        .canvas_rect
        .ok_or("missing split-bottom canvas rect")?;
    assert!(bot_wave.height() > 140.0);
    assert!(canvas_bot.height() < canvas_before.height());

    // Switch to Floating -> renders Window at Foreground without shrinking canvas.
    app.set_waveform_mode(WaveformViewMode::Floating);
    let out_float = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_float.shapes.is_empty());
    assert!(app.last_layout.waveform_rect.is_some());

    // Switch to FullPage -> replaces schematic canvas below Top App Bar.
    app.set_waveform_mode(WaveformViewMode::FullPage);
    let out_full = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_full.shapes.is_empty());
    let full_wave = app
        .last_layout
        .waveform_rect
        .ok_or("missing full waveform rect")?;
    assert!(full_wave.height() > 650.0);
    assert!(app.last_layout.canvas_rect.is_none());

    // Close -> restores full schematic canvas.
    app.set_waveform_mode(WaveformViewMode::Closed);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.last_layout.waveform_rect.is_none());
    assert!(app.last_layout.canvas_rect.is_some());

    // A run that ends while another tool is in use leaves that tool alone.
    app.set_tool(ActiveTool::Wire);
    app.trigger_run_sim();
    let reqs = app.drain_platform_requests();
    let Some(&PlatformRequest::RunSimulation { run_id, tab_id, .. }) = reqs.first() else {
        return Err(format!("expected RunSimulation, got {reqs:?}").into());
    };
    app.deliver_sim_result(
        run_id,
        tab_id,
        Ok(SimDelivery {
            raw_bytes: sample_tran_raw(),
            log: "ngspice ok".to_owned(),
            simulator_version: Some("47".to_owned()),
            duration_ms: Some(12),
            digital_vcd: None,
        }),
    );
    assert_eq!(app.active_tool, ActiveTool::Wire);
    Ok(())
}

#[test]
fn ac_bode_dual_pane_cursors_measurements_and_svg_png_export() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.deliver_raw_import("rc_ac.raw", &sample_ac_bode_raw());
    app.waveform_ui.cursors_enabled = true;
    app.waveform_ui.show_sidebar = true;

    let out = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out.shapes.is_empty());

    let ds = app.session.sim_dataset().ok_or("missing ac dataset")?;
    let plot = &ds.plots[0];
    let overlay_spec = lunarschem_ui_egui::waveform::paint::build_active_plot_spec(
        ds,
        &app.waveform_ui,
        1024,
        640,
        PlotTheme::Dark,
    )
    .ok_or("missing overlay bode spec")?;
    // Default BodeDisplayMode::Overlay puts Mag (left dB) + Phase (right deg) in 1 pane.
    assert_eq!(overlay_spec.panes.len(), 1);
    assert_eq!(overlay_spec.panes[0].y_unit_override.as_deref(), Some("dB"));
    assert_eq!(
        overlay_spec.panes[0].right_y_unit_override.as_deref(),
        Some("deg")
    );
    assert!(overlay_spec.cursors.is_some());

    // Stacked mode splits into 2 panes (Mag + Phase).
    app.waveform_ui.panes[0].bode_mode = BodeDisplayMode::Stacked;
    let spec = lunarschem_ui_egui::waveform::paint::build_active_plot_spec(
        ds,
        &app.waveform_ui,
        1024,
        640,
        PlotTheme::Dark,
    )
    .ok_or("missing stacked bode spec")?;
    assert_eq!(spec.panes.len(), 2);
    assert_eq!(spec.panes[0].y_unit_override.as_deref(), Some("dB"));
    assert_eq!(spec.panes[1].y_unit_override.as_deref(), Some("deg"));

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
    let mut app = LunarSchemUi::new();
    let divider = builtin_samples()
        .iter()
        .find(|s| s.id == "divider_lsch")
        .ok_or("missing divider sample")?;
    app.load_sample(divider);
    app.deliver_raw_import("divider.raw", &sample_tran_raw());
    app.set_waveform_mode(WaveformViewMode::Closed);
    app.waveform_ui.panes.clear();

    // Activate Probe tool via P shortcut.
    press_key(&mut app, &ctx, Key::P);
    assert_eq!(app.active_tool, ActiveTool::Probe);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let net_screen_pos = |app: &LunarSchemUi, net_name: &str| -> Result<Pos2, Box<dyn Error>> {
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
            lunarschem_core::Point::new((wire.a.x + wire.b.x) * 0.5, (wire.a.y + wire.b.y) * 0.5);
        let sp = app.camera.world_to_screen(mid_world);
        Ok(Pos2::new(sp.x as f32, sp.y as f32))
    };

    let vmid_sp = net_screen_pos(&app, "VMID")?;
    click_at(&mut app, &ctx, vmid_sp, false);
    assert_eq!(app.selected_net.as_deref(), Some("VMID"));
    assert_eq!(app.waveform_mode(), WaveformViewMode::SplitRight);

    // Recompute VIN screen coordinates after SplitRight refits the canvas camera.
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
    let mut app = LunarSchemUi::new();
    let divider = builtin_samples()
        .iter()
        .find(|s| s.id == "divider_lsch")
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
    let mut app = LunarSchemUi::new();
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
        spiceinit,
        ..
    } = &reqs[0]
    else {
        return Err(format!("expected RunSimulation, got {:?}", reqs[0]).into());
    };

    let output = backend.run(&SimRequest {
        deck: deck.clone(),
        timeout_ms: *timeout_ms,
        working_dir: working_dir.clone(),
        extra_files: Vec::new(),
        cosim: Default::default(),
        spiceinit: spiceinit.clone(),
    })?;

    app.deliver_sim_result(
        *run_id,
        *tab_id,
        Ok(SimDelivery {
            raw_bytes: output.raw_bytes,
            log: output.log,
            simulator_version: output.simulator_version,
            duration_ms: Some(output.duration_ms),
            digital_vcd: None,
        }),
    );

    assert_eq!(app.waveform_mode(), WaveformViewMode::SplitRight);
    let out = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out.shapes.is_empty());

    app.set_waveform_mode(WaveformViewMode::FullPage);
    let out_full = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_full.shapes.is_empty());
    Ok(())
}

#[test]
fn split_right_and_floating_do_not_shrink_on_click_or_repeated_frames() -> Result<(), Box<dyn Error>>
{
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.deliver_raw_import("rc_tran.raw", &sample_tran_raw());
    app.waveform_ui.cursors_enabled = true;

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let r0 = app
        .last_layout
        .waveform_rect
        .ok_or("missing split-right rect")?;
    for _ in 0..4 {
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    }
    let r1 = app
        .last_layout
        .waveform_rect
        .ok_or("missing split-right rect after frames")?;
    assert!((r1.width() - r0.width()).abs() < 2.0);
    assert!((r1.height() - r0.height()).abs() < 2.0);

    // Floating window must not shrink when clicking inside or near its bottom-right border.
    app.set_waveform_mode(WaveformViewMode::Floating);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let f0 = app
        .last_layout
        .waveform_rect
        .ok_or("missing floating rect")?;
    click_at(
        &mut app,
        &ctx,
        Pos2::new(f0.right() - 4.0, f0.bottom() - 4.0),
        false,
    );
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let f1 = app
        .last_layout
        .waveform_rect
        .ok_or("missing floating rect after click")?;
    assert!(f1.width() >= f0.width() - 2.0);
    assert!(f1.height() >= f0.height() - 2.0);
    Ok(())
}

#[test]
fn waveforms_tab_group_prefer_tab_probing_op_table_and_zoom_pane_controls()
-> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.deliver_raw_import("rc_tran.raw", &sample_tran_raw());
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    // Results alone open no top bar tab.
    assert!(
        !app.last_layout
            .registered_controls
            .contains("top.tab.waveforms")
    );

    // Enter FullPage tab, then return to schematic -> prefer_tab_probing keeps schematic open on probe.
    app.set_waveform_mode(WaveformViewMode::FullPage);
    assert!(app.waveform_ui.show_sidebar);
    app.set_waveform_mode(WaveformViewMode::Closed);
    assert!(app.waveform_ui.prefer_tab_probing);

    app.probe_net("VMID", false);
    assert_eq!(app.waveform_mode(), WaveformViewMode::Closed);
    assert_eq!(app.waveform_ui.unread_probes, 1);
    assert!(app.probe_notice().is_some());

    app.set_waveform_mode(WaveformViewMode::FullPage);
    assert_eq!(app.waveform_ui.unread_probes, 0);

    // Zoom undo + pane reorder/delete + HighContrastDark theme + trace expression.
    app.waveform_ui.push_zoom_snapshot();
    app.waveform_ui.x_range = Some((0.0, 1e-3));
    assert!(app.waveform_ui.undo_zoom());
    assert_eq!(app.waveform_ui.x_range, None);

    app.waveform_ui.add_pane_for("v(vin) - v(vout)");
    assert_eq!(app.waveform_ui.panes.len(), 2);
    app.waveform_ui.move_pane(1, -1);
    assert_eq!(app.waveform_ui.panes[0].traces[0].expr, "v(vin) - v(vout)");
    app.waveform_ui.delete_pane(0);
    assert_eq!(app.waveform_ui.panes.len(), 1);
    app.waveform_ui.theme_choice = WaveformThemeChoice::HighContrastDark;
    let out_theme = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_theme.shapes.is_empty());

    // Single-point DC .op dataset renders table view and toggles Plot Lines cleanly.
    app.deliver_raw_import("op.raw", &sample_op_divider_raw());
    let out_op = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_op.shapes.is_empty());
    assert!(
        app.last_layout
            .registered_controls
            .contains("waveform.op.plot_lines")
    );
    app.waveform_ui.op_show_as_plot = true;
    let out_op_lines = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_op_lines.shapes.is_empty());
    Ok(())
}

#[test]
fn empty_pane_ribbon_bounds_and_auto_fit_on_simulate() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.deliver_raw_import("rc_tran.raw", &sample_tran_raw());
    app.toolbar_menu.open = Some(lunarschem_ui_egui::ToolMenu::Simulate);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // 1. `+ Pane` adds an empty pane, selects it, renders cleanly, and accepts the next trace click.
    let initial_pane0_len = app.waveform_ui.panes[0].traces.len();
    let new_idx = app.waveform_ui.add_empty_pane();
    assert_eq!(new_idx, 1);
    assert_eq!(app.waveform_ui.active_pane_idx, Some(1));
    assert!(app.waveform_ui.panes[1].traces.is_empty());
    let out_empty = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out_empty.shapes.is_empty());

    app.waveform_ui.toggle_trace("v(vout)", false);
    assert_eq!(app.waveform_ui.panes[0].traces.len(), initial_pane0_len);
    assert_eq!(app.waveform_ui.panes[1].traces.len(), 1);
    assert_eq!(app.waveform_ui.panes[1].traces[0].expr, "v(vout)");

    // 2. Floating Simulate ribbon stays strictly inside schematic canvas in SplitRight (no overlap),
    // and LunarWave toolbar renders cleanly even at narrower widths.
    let canvas_rect = app.last_layout.canvas_rect.ok_or("missing canvas rect")?;
    let ribbon_rect = app.last_layout.ribbon_rect.ok_or("missing ribbon rect")?;
    assert!(
        ribbon_rect.right() <= canvas_rect.right() + 1.0,
        "floating ribbon ({}) overflowed canvas ({})",
        ribbon_rect.right(),
        canvas_rect.right()
    );
    app.set_waveform_mode(WaveformViewMode::Floating);
    let out_narrow = run_frame(&mut app, &ctx, default_input(800.0, 600.0));
    assert!(!out_narrow.shapes.is_empty());
    app.set_waveform_mode(WaveformViewMode::SplitRight);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // 3. `auto_fit_on_sim`: refits zoomed camera on Run when true; preserves manual zoom when false.
    let baseline_zoom = app.camera.zoom;
    app.zoom_center(4.0);
    assert!(app.camera.zoom > baseline_zoom * 2.0);
    app.trigger_run_sim();
    let _ = app.drain_platform_requests();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        (app.camera.zoom - baseline_zoom).abs() < baseline_zoom * 0.25,
        "expected camera zoom {} to refit near {}",
        app.camera.zoom,
        baseline_zoom
    );

    app.auto_fit_on_sim = false;
    app.zoom_center(3.0);
    let manual_zoom = app.camera.zoom;
    app.trigger_run_sim();
    let _ = app.drain_platform_requests();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!((app.camera.zoom - manual_zoom).abs() < 1e-6);
    Ok(())
}

#[test]
fn probe_tool_current_clamp_differential_drag_and_alt_power_live_ngspice()
-> Result<(), Box<dyn Error>> {
    let backend = NativeNgspiceBackend::default();
    if backend.probe_version().is_err() {
        return Ok(());
    }

    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let rc = builtin_samples()
        .iter()
        .find(|s| s.id == "rc_lowpass")
        .ok_or("missing rc_lowpass sample")?;
    app.load_sample(rc);
    app.sim_ui.mode = AnalysisMode::Tran;
    app.sim_ui.tran_step = "100n".to_owned();
    app.sim_ui.tran_stop = "10u".to_owned();
    assert!(app.sim_ui.save_currents);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    app.trigger_run_sim();
    let reqs = app.drain_platform_requests();
    let PlatformRequest::RunSimulation {
        run_id,
        tab_id,
        deck,
        timeout_ms,
        working_dir,
        spiceinit,
        ..
    } = &reqs[0]
    else {
        return Err(format!("expected RunSimulation, got {:?}", reqs[0]).into());
    };
    assert!(deck.contains(".option savecurrents"));

    let output = backend.run(&SimRequest {
        deck: deck.clone(),
        timeout_ms: *timeout_ms,
        working_dir: working_dir.clone(),
        extra_files: Vec::new(),
        cosim: Default::default(),
        spiceinit: spiceinit.clone(),
    })?;
    app.deliver_sim_result(
        *run_id,
        *tab_id,
        Ok(SimDelivery {
            raw_bytes: output.raw_bytes,
            log: output.log,
            simulator_version: output.simulator_version,
            duration_ms: Some(output.duration_ms),
            digital_vcd: None,
        }),
    );

    // Activate Probe tool and run frames so SplitRight camera settles before computing screen points.
    press_key(&mut app, &ctx, Key::P);
    assert_eq!(app.active_tool, ActiveTool::Probe);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Find R1 center in screen space, plus midpoints of VIN and VOUT wires.
    let (r1_sp, vin_sp, vout_sp) = {
        let conn = app.connectivity.as_ref().ok_or("missing connectivity")?;
        let sch = app
            .session
            .document
            .as_schematic()
            .ok_or("missing schematic")?;
        let r1 = sch
            .instances
            .iter()
            .find(|i| i.props.get("name").is_some_and(|n| n == "R1"))
            .ok_or("missing R1")?;
        let r1_screen = app.camera.world_to_screen(r1.pos);

        let wire_screen = |net_name: &str| -> Result<Pos2, Box<dyn Error>> {
            let wire_idx = conn
                .wire_to_net
                .iter()
                .find(|(_, net)| net.as_str() == net_name)
                .and_then(|(idx, _)| idx.parse::<usize>().ok())
                .ok_or_else(|| format!("missing wire for {net_name}"))?;
            let w = &sch.wires[wire_idx];
            let mid = lunarschem_core::Point::new((w.a.x + w.b.x) * 0.5, (w.a.y + w.b.y) * 0.5);
            let sp = app.camera.world_to_screen(mid);
            Ok(Pos2::new(sp.x as f32, sp.y as f32))
        };

        (
            Pos2::new(r1_screen.x as f32, r1_screen.y as f32),
            wire_screen("VIN")?,
            wire_screen("VOUT")?,
        )
    };

    // 1. Hover + Click on R1 body -> Current clamp probe `i(R1)`.
    let mut hover_r1 = default_input(1280.0, 800.0);
    hover_r1.events.push(Event::PointerMoved(r1_sp));
    let out_hover_i = run_frame(&mut app, &ctx, hover_r1);
    assert!(!out_hover_i.shapes.is_empty());

    click_at(&mut app, &ctx, r1_sp, false);
    assert!(
        app.waveform_ui.contains_trace("i(R1)"),
        "expected i(R1) trace after clicking R1; panes: {:?}",
        app.waveform_ui.panes
    );
    assert!(app.last_error().is_none());

    // 2. Drag from wire VIN -> wire VOUT -> Differential voltage probe `v(VIN) - v(VOUT)`.
    drag_between(&mut app, &ctx, vin_sp, vout_sp);
    assert!(
        app.waveform_ui.contains_trace("v(VIN) - v(VOUT)"),
        "expected differential trace after drag; panes: {:?}",
        app.waveform_ui.panes
    );
    assert!(app.last_error().is_none());

    // 3. Alt+Hover + Alt+Click on R1 body -> Instantaneous power probe `(v(VIN) - v(VOUT)) * i(R1)`.
    let mut hover_pwr = default_input(1280.0, 800.0);
    hover_pwr.modifiers = Modifiers::ALT;
    hover_pwr.events.push(Event::PointerMoved(r1_sp));
    let out_hover_p = run_frame(&mut app, &ctx, hover_pwr);
    assert!(!out_hover_p.shapes.is_empty());

    alt_click_at(&mut app, &ctx, r1_sp);
    let ds = app.session.sim_dataset().ok_or("missing dataset")?;
    let pwr_trace = app
        .waveform_ui
        .panes
        .iter()
        .flat_map(|p| p.traces.iter())
        .find(|t| t.label.as_deref() == Some("P(R1)"))
        .ok_or("missing P(R1) trace")?;
    let eval_sig = lunarwave::resolve_trace_signal(&ds.plots[0], &pwr_trace.expr)?;
    assert_eq!(eval_sig.unit, "W");
    Ok(())
}

#[test]
fn web_sim_backend_controls_hidden_on_desktop_and_wired_on_web() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    assert!(app.web_sim.is_none());

    // Desktop Home Preferences + Setup & Log drawer must not register Web-only backend controls.
    app.view = AppView::Home;
    app.home_section = HomeSection::Preferences;
    app.set_prefs_category(lunarschem_ui_egui::PrefsCategory::Simulation);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        !app.last_layout
            .registered_controls
            .contains("prefs.sim.backend.in_browser_wasm")
    );

    app.view = AppView::Workspace;
    app.toolbar_menu.open = Some(lunarschem_ui_egui::ToolMenu::Simulate);
    app.open_panel(lunarschem_ui_egui::PanelId::SimSetup);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        !app.last_layout
            .registered_controls
            .contains("sim.backend.in_browser_wasm")
    );

    // Enable Web simulation config -> both Preferences and Setup & Log expose backend controls.
    app.enable_web_sim();
    app.view = AppView::Home;
    app.home_section = HomeSection::Preferences;
    app.set_prefs_category(lunarschem_ui_egui::PrefsCategory::Simulation);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .registered_controls
            .contains("prefs.sim.backend.in_browser_wasm")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("prefs.sim.backend.local_bridge")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("prefs.sim.backend.raw_only")
    );

    // Switch to LocalBridge with an ephemeral bearer token and verify Debug redaction.
    if let Some(cfg) = app.web_sim.as_mut() {
        cfg.mode = WebSimBackendMode::LocalBridge;
        cfg.bridge_token = "super-secret-bridge-token".to_owned();
    }
    let dbg_str = format!("{:?}", app.web_sim);
    assert!(!dbg_str.contains("super-secret-bridge-token"));
    assert!(dbg_str.contains("[REDACTED]"));

    app.view = AppView::Workspace;
    app.open_panel(lunarschem_ui_egui::PanelId::SimSetup);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .registered_controls
            .contains("sim.bridge_url")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("sim.bridge_token")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("sim.bridge_test")
    );

    // Trigger Test Health -> emits PlatformRequest::TestSimBridge and delivers Connected health.
    app.request_test_sim_bridge();
    assert_eq!(
        app.web_sim.as_ref().map(|c| &c.bridge_health),
        Some(&WebBridgeHealth::Checking)
    );
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::TestSimBridge {
            url: "http://127.0.0.1:17410".to_owned(),
        }]
    );
    app.deliver_sim_bridge_health(Ok("ngspice-47".to_owned()));
    assert_eq!(
        app.web_sim.as_ref().map(|c| &c.bridge_health),
        Some(&WebBridgeHealth::Connected {
            version: "ngspice-47".to_owned()
        })
    );

    // The help beside it, and on the Tools page, is the web app's, at the user's own address.
    app.docs.set_address("http://127.0.0.1:4321")?;
    app.view = AppView::Home;
    for (category, link, page) in [
        (
            lunarschem_ui_egui::PrefsCategory::Simulation,
            "prefs.sim.bridge_docs",
            "/toolchains/web/#start-the-bridge",
        ),
        (
            lunarschem_ui_egui::PrefsCategory::Tools,
            "prefs.docs",
            "/toolchains/web/",
        ),
    ] {
        app.set_prefs_category(category);
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        let rects = &app.last_layout.control_rects;
        let pos = rects.get(link).ok_or(link)?.center();
        let mut opened = Vec::new();
        for pressed in [true, false] {
            let mut input = default_input(1280.0, 800.0);
            input.events.push(Event::PointerMoved(pos));
            input.events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            let commands = run_frame(&mut app, &ctx, input).platform_output.commands;
            opened.extend(commands.into_iter().filter_map(|command| match command {
                egui::OutputCommand::OpenUrl(open) => Some(open.url),
                _ => None,
            }));
        }
        assert_eq!(opened, [format!("http://127.0.0.1:4321{page}")]);
    }
    Ok(())
}

fn press_key_with_modifiers(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    key: Key,
    modifiers: Modifiers,
) {
    let mut input = default_input(1280.0, 800.0);
    input.modifiers = modifiers;
    input.events.push(Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    });
    run_frame(ui_state, ctx, input);
}

#[test]
fn shift_w_toggles_waveforms_tab_without_activating_wire() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.deliver_raw_import("rc_tran.raw", &sample_tran_raw());
    app.set_waveform_mode(WaveformViewMode::SplitRight);
    app.active_tool = ActiveTool::Select;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    press_key_with_modifiers(&mut app, &ctx, Key::W, Modifiers::SHIFT);
    assert_eq!(
        app.active_tool,
        ActiveTool::Select,
        "Shift+W must not activate Wire tool"
    );
    assert_eq!(
        app.waveform_mode(),
        WaveformViewMode::FullPage,
        "Shift+W must open FullPage Waveforms view"
    );

    press_key_with_modifiers(&mut app, &ctx, Key::W, Modifiers::SHIFT);
    assert_eq!(app.active_tool, ActiveTool::Select);
    assert_ne!(
        app.waveform_mode(),
        WaveformViewMode::FullPage,
        "Second Shift+W must toggle back from FullPage"
    );
    Ok(())
}

#[test]
fn split_right_divider_drag_resizes_panel_without_panning_schematic() -> Result<(), Box<dyn Error>>
{
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.deliver_raw_import("rc_tran.raw", &sample_tran_raw());
    app.set_waveform_mode(WaveformViewMode::SplitRight);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let r0 = app
        .last_layout
        .waveform_rect
        .ok_or("missing SplitRight waveform_rect")?;
    // Clear viewport-resize auto-refit (via a no-op zoom_center) to verify dragging the divider never pans the canvas.
    app.zoom_center(1.0);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let initial_offset_x = app.camera.offset.x;

    // Drag leftward right at the SplitRight left divider edge to widen LunarWave.
    drag_between(
        &mut app,
        &ctx,
        Pos2::new(r0.left(), 400.0),
        Pos2::new(r0.left() - 120.0, 400.0),
    );
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let r1 = app
        .last_layout
        .waveform_rect
        .ok_or("missing resized SplitRight waveform_rect")?;
    assert!(
        r1.width() >= r0.width() + 60.0,
        "dragging SplitRight seam must widen waveform panel: before={}, after={}",
        r0.width(),
        r1.width()
    );
    assert!(
        (app.camera.offset.x - initial_offset_x).abs() < 1.0,
        "dragging SplitRight seam must not pan schematic camera: before={}, after={}",
        initial_offset_x,
        app.camera.offset.x
    );
    Ok(())
}

#[test]
fn setup_drawer_log_and_deck_tabs_are_mutually_exclusive() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.view = AppView::Workspace;
    app.open_panel(lunarschem_ui_egui::PanelId::SimSetup);
    app.sim_ui.last_prepared_deck = Some("* test deck\n.op\n.end\n".to_owned());
    // Any id will do: the run is delivered by hand.
    let run_id = 1;
    app.sim_ui.active_run_id = Some(run_id);
    let tab_id = app.active_tab_id();
    app.deliver_sim_result(
        run_id,
        tab_id,
        Ok(SimDelivery {
            raw_bytes: sample_tran_raw(),
            log: "ngspice simulated log line\n".to_owned(),
            simulator_version: Some("ngspice-47".to_owned()),
            duration_ms: Some(12),
            digital_vcd: None,
        }),
    );

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.sim_ui.show_log_preview);
    assert!(!app.sim_ui.show_deck_preview);

    let deck_tab = app
        .last_layout
        .control_rects
        .get("sim.drawer.tab.deck")
        .copied()
        .ok_or("missing sim.drawer.tab.deck")?;
    click_at(&mut app, &ctx, deck_tab.center(), false);
    assert!(
        app.sim_ui.show_deck_preview && !app.sim_ui.show_log_preview,
        "selecting Prepared Deck must hide ngspice Log"
    );

    let log_tab = app
        .last_layout
        .control_rects
        .get("sim.drawer.tab.log")
        .copied()
        .ok_or("missing sim.drawer.tab.log")?;
    click_at(&mut app, &ctx, log_tab.center(), false);
    assert!(
        app.sim_ui.show_log_preview && !app.sim_ui.show_deck_preview,
        "selecting ngspice Log must hide Prepared Deck"
    );
    Ok(())
}

#[test]
fn raw_only_error_clears_on_backend_switch_and_never_overlaps_probe_toast()
-> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.enable_web_sim();
    if let Some(cfg) = app.web_sim.as_mut() {
        cfg.mode = WebSimBackendMode::RawOnly;
    }
    app.view = AppView::Workspace;
    app.open_panel(lunarschem_ui_egui::PanelId::SimSetup);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Trigger Run in RawOnly mode -> host fails the dispatched run with the RawOnly error.
    press_key(&mut app, &ctx, Key::F5);
    let reqs = app.drain_platform_requests();
    let Some(PlatformRequest::RunSimulation { run_id, tab_id, .. }) = reqs.into_iter().next()
    else {
        return Err("F5 run must enqueue PlatformRequest::RunSimulation".into());
    };
    app.deliver_sim_result(
        run_id,
        tab_id,
        Err("Simulation execution is disabled in `.raw File Import Only` mode.".to_owned()),
    );
    assert!(
        app.last_error().is_some(),
        "RawOnly F5 run must surface error toast"
    );

    // Show simultaneous probe toast and let anchored Areas settle across 2 frames.
    app.toasts.push_in(
        app.active_tab_id(),
        "probe",
        Severity::Info,
        "Probed v(VOUT) in Waveforms tab",
    );
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let err_rect = app
        .last_layout
        .error_toast_rect
        .ok_or("missing error_toast_rect")?;
    let probe_rect = app
        .last_layout
        .control_rects
        .get("toast.probe")
        .copied()
        .ok_or("missing toast.probe rect")?;
    // The newest message is nearest the bottom, and the two do not overlap.
    assert!(
        err_rect.top() > 500.0
            && !err_rect.intersects(probe_rect)
            && err_rect.bottom() <= probe_rect.top(),
        "newer probe toast ({probe_rect:?}) must stack below the older error toast ({err_rect:?})"
    );

    // Switching back to In-Browser clears stale RawOnly error immediately.
    let wasm_btn = app
        .last_layout
        .control_rects
        .get("sim.backend.in_browser_wasm")
        .copied()
        .ok_or("missing sim.backend.in_browser_wasm")?;
    click_at(&mut app, &ctx, wasm_btn.center(), false);
    assert_eq!(
        app.web_sim.as_ref().map(|c| c.mode),
        Some(WebSimBackendMode::InBrowserWasm),
        "clicking In-Browser button ({wasm_btn:?}) must switch mode"
    );
    assert!(
        app.last_error().is_none(),
        "switching backend away from RawOnly must clear stale error toast (err={:?})",
        app.last_error()
    );
    Ok(())
}

#[test]
fn narrow_split_right_stacks_signals_drawer_below_full_width_plot() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.deliver_raw_import("rc_tran.raw", &sample_tran_raw());
    app.set_waveform_mode(WaveformViewMode::SplitRight);
    app.waveform_ui.show_sidebar = true;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let split_rect = app
        .last_layout
        .waveform_rect
        .ok_or("missing SplitRight waveform_rect")?;
    assert!(split_rect.width() <= 520.0);

    let plot_rect = app
        .last_layout
        .control_rects
        .get("waveform.plot")
        .copied()
        .ok_or("missing waveform.plot rect")?;
    let drawer_rect = app
        .last_layout
        .control_rects
        .get("waveform.side_drawer")
        .copied()
        .ok_or("missing waveform.side_drawer rect")?;

    assert!(
        plot_rect.width() >= 400.0,
        "narrow SplitRight must preserve full-width plot (got {})",
        plot_rect.width()
    );
    assert!(
        plot_rect.bottom() <= drawer_rect.top() + 2.0,
        "Signals/Stats drawer ({drawer_rect:?}) must stack below plot ({plot_rect:?}) on narrow split"
    );
    Ok(())
}

#[test]
fn shortcut_s_opens_directive_dialog_places_code_shown_and_resets_override()
-> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.sim_ui.mode = lunarschem_sim::AnalysisMode::Tran;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Press S to open the Simulation Command / SPICE Directive popup.
    let mut s_input = default_input(1280.0, 800.0);
    s_input.events.push(egui::Event::Key {
        key: egui::Key::S,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, s_input);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.directive_dialog.is_some());

    // Click Save to Schematic -> updates/places code_shown and resets override to Auto.
    let save_btn = app
        .last_layout
        .control_rects
        .get("modal.directive.save")
        .copied()
        .ok_or("missing modal.directive.save")?;
    click_at(&mut app, &ctx, save_btn.center(), false);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.directive_dialog.is_none());
    assert_eq!(app.sim_ui.mode, lunarschem_sim::AnalysisMode::Auto);

    // Re-open with `.` and dismiss cleanly with Esc.
    let mut dot_input = default_input(1280.0, 800.0);
    dot_input.events.push(egui::Event::Key {
        key: egui::Key::Period,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, dot_input);
    assert!(app.directive_dialog.is_some());
    let mut esc_input = default_input(1280.0, 800.0);
    esc_input.events.push(egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, esc_input);
    assert!(app.directive_dialog.is_none());
    Ok(())
}

#[test]
fn source_popup_edits_vsource_and_commits_single_undo() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let cmos = lunarschem_ui_egui::builtin_samples()
        .iter()
        .find(|s| s.id == "cmos_inverter")
        .copied()
        .ok_or("missing cmos_inverter sample")?;
    app.load_sample(&cmos);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Find Vin index in cmos_inverter.
    let vin_idx = app
        .session
        .document
        .as_schematic()
        .and_then(|s| {
            s.instances
                .iter()
                .position(|i| i.instance_name() == Some("Vin"))
        })
        .ok_or("missing Vin instance")?;

    let _ = app
        .session
        .execute("sel.set", &serde_json::json!({ "instances": [vin_idx] }));
    app.sync_from_revision();
    let before_cursor = app.session.history().cursor();

    app.open_source_dialog(vin_idx);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.source_dialog.is_some());

    // Click Sine 1kHz preset inside the Source Popup -> populates fields without closing yet.
    let preset_btn = app
        .last_layout
        .control_rects
        .get("inspector.vsource.preset.sine")
        .copied()
        .ok_or("missing inspector.vsource.preset.sine")?;
    click_at(&mut app, &ctx, preset_btn.center(), false);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.source_dialog.is_some());
    assert_eq!(app.session.history().cursor(), before_cursor);

    // Confirm with Enter -> applies the populated value and commits a single undo step.
    press_key(&mut app, &ctx, Key::Enter);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.source_dialog.is_none());
    assert_eq!(app.session.history().cursor(), before_cursor + 1);
    let val = app
        .session
        .document
        .as_schematic()
        .and_then(|s| s.instances.get(vin_idx))
        .and_then(|i| i.props.get("value"));
    assert_eq!(val, Some("sin(0 1 1k)"));
    Ok(())
}

/// The source popup of `Vin` in the inverter sample, with `value` set before it opens.
fn open_vin_popup(
    ctx: &egui::Context,
    value: &str,
) -> Result<(LunarSchemUi, usize), Box<dyn Error>> {
    let mut app = LunarSchemUi::new();
    let cmos = lunarschem_ui_egui::builtin_samples()
        .iter()
        .find(|s| s.id == "cmos_inverter")
        .copied()
        .ok_or("missing cmos_inverter sample")?;
    app.load_sample(&cmos);
    let vin = app
        .session
        .document
        .as_schematic()
        .and_then(|s| {
            s.instances
                .iter()
                .position(|i| i.instance_name() == Some("Vin"))
        })
        .ok_or("missing Vin instance")?;
    app.session.execute(
        "sch.prop.set",
        &serde_json::json!({
            "target": { "kind": "instance", "index": vin }, "key": "value", "value": value,
        }),
    )?;
    app.sync_from_revision();
    run_frame(&mut app, ctx, default_input(1280.0, 800.0));
    app.open_source_dialog(vin);
    run_frame(&mut app, ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, ctx, default_input(1280.0, 800.0));
    Ok((app, vin))
}

fn source_value(app: &LunarSchemUi, index: usize) -> Option<&str> {
    let sch = app.session.document.as_schematic()?;
    sch.instances.get(index)?.props.get("value")
}

/// Replace the text of the SPICE line, as with a click, Select All and Paste.
fn paste_source_line(
    app: &mut LunarSchemUi,
    ctx: &egui::Context,
    text: &str,
) -> Result<(), Box<dyn Error>> {
    let line = app.last_layout.control_rects.get("modal.source.line");
    let line = line.copied().ok_or("missing the SPICE line")?;
    click_at(app, ctx, line.center(), false);
    let mut input = default_input(1280.0, 800.0);
    input.events.push(egui::Event::Key {
        key: Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    });
    input.events.push(egui::Event::Paste(text.to_owned()));
    run_frame(app, ctx, input);
    Ok(())
}

#[test]
fn a_spice_line_pasted_into_the_source_popup_fills_the_form() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let (mut app, vin) = open_vin_popup(&ctx, "1")?;
    paste_source_line(&mut app, &ctx, "pulse(0 1.8 34n 0.1n)")?;
    // The form waits until the line is finished.
    let dialog = app.source_dialog.as_ref().ok_or("the popup closed")?;
    assert_ne!(dialog.spec.pulse.delay, "34n");
    press_key(&mut app, &ctx, Key::Tab);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let dialog = app.source_dialog.as_ref().ok_or("the popup closed")?;
    assert_eq!(dialog.spec.pulse.delay, "34n");

    // The line is applied as it was typed: no value that was left out is filled in.
    press_key(&mut app, &ctx, Key::Enter);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.source_dialog.is_none());
    assert_eq!(source_value(&app, vin), Some("pulse(0 1.8 34n 0.1n)"));
    Ok(())
}

#[test]
fn enter_in_the_spice_line_applies_what_the_form_cannot_show() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let (mut app, vin) = open_vin_popup(&ctx, "1")?;
    paste_source_line(&mut app, &ctx, "trnoise(1m 1u 0 0)")?;
    press_key(&mut app, &ctx, Key::Enter);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.source_dialog.is_none());
    assert_eq!(source_value(&app, vin), Some("trnoise(1m 1u 0 0)"));
    Ok(())
}

#[test]
fn the_source_popup_changes_a_value_only_when_it_was_edited() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let (mut app, vin) = open_vin_popup(&ctx, "PULSE(0 1.8 34n 0.1n)")?;
    press_key(&mut app, &ctx, Key::Enter);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.source_dialog.is_none());
    assert_eq!(source_value(&app, vin), Some("PULSE(0 1.8 34n 0.1n)"));

    // A preset after a typed line wins over it.
    let (mut app, vin) = open_vin_popup(&ctx, "1")?;
    paste_source_line(&mut app, &ctx, "3")?;
    let preset = app
        .last_layout
        .control_rects
        .get("inspector.vsource.preset.dc1v8");
    let preset = preset.copied().ok_or("missing the 1.8 V preset")?;
    click_at(&mut app, &ctx, preset.center(), false);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    press_key(&mut app, &ctx, Key::Enter);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert_eq!(source_value(&app, vin), Some("1.8"));
    Ok(())
}

#[test]
fn component_popup_edits_resistor_and_commits_single_undo() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.set_panel_collapsed(lunarschem_ui_egui::PanelId::Inspector, true);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let r1_idx = app
        .session
        .document
        .as_schematic()
        .and_then(|s| {
            s.instances
                .iter()
                .position(|i| i.instance_name() == Some("R1"))
        })
        .ok_or("missing R1 instance")?;

    // Single-click updates selection while collapsed Inspector stays collapsed.
    app.select_hit(lunarschem_ui_egui::HitTarget::Instance(r1_idx), false);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        !app.panels
            .is_expanded(lunarschem_ui_egui::PanelId::Inspector, true)
    );

    // Double-click opens generic Edit Component popup (not source/directive popups).
    app.open_properties_for_selection();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.component_dialog.is_some());
    assert!(app.source_dialog.is_none());
    assert!(app.directive_dialog.is_none());

    let before_cursor = app.session.history().cursor();
    if let Some(dialog) = &mut app.component_dialog {
        if let Some((_, val)) = dialog.rows.iter_mut().find(|(k, _)| k == "value") {
            *val = "47k".to_owned();
        }
        dialog.new_key = "tc1".to_owned();
        dialog.new_value = "100u".to_owned();
    }
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let ok_btn = app
        .last_layout
        .control_rects
        .get("modal.component.ok")
        .copied()
        .ok_or("missing modal.component.ok")?;
    click_at(&mut app, &ctx, ok_btn.center(), false);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    assert!(app.component_dialog.is_none());
    assert_eq!(app.session.history().cursor(), before_cursor + 1);
    let r1 = app
        .session
        .document
        .as_schematic()
        .and_then(|s| s.instances.get(r1_idx))
        .ok_or("missing R1 after edit")?;
    assert_eq!(r1.props.get("value"), Some("47k"));
    assert_eq!(r1.props.get("tc1"), Some("100u"));

    // One undo reverts both changes together.
    app.undo().map_err(|e| format!("undo failed: {e}"))?;
    let r1_undone = app
        .session
        .document
        .as_schematic()
        .and_then(|s| s.instances.get(r1_idx))
        .ok_or("missing R1 after undo")?;
    assert_eq!(r1_undone.props.get("value"), Some("10k"));
    assert_eq!(r1_undone.props.get("tc1"), None);

    // Re-open, remove a property (it asks first), then press Esc: closes cleanly
    // without mutating R1.
    app.select_hit(lunarschem_ui_egui::HitTarget::Instance(r1_idx), false);
    app.open_properties_for_selection();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.component_dialog.is_some());
    let has_value = |app: &LunarSchemUi| {
        app.component_dialog
            .as_ref()
            .is_some_and(|d| d.rows.iter().any(|(k, _)| k == "value"))
    };
    let control = |app: &LunarSchemUi, name: &str| {
        app.last_layout
            .control_rects
            .get(name)
            .copied()
            .ok_or(format!("missing {name}"))
    };
    let trash = control(&app, "modal.component.prop.remove.value")?;
    click_at(&mut app, &ctx, trash.center(), false);
    // The centred dialog grows by the question and settles a frame later.
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(has_value(&app), "one press on the trash must only ask");
    let confirm = control(&app, "modal.component.prop.remove_confirm.value")?;
    click_at(&mut app, &ctx, confirm.center(), false);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!has_value(&app));
    let before_esc = app.session.history().cursor();
    let mut esc_input = default_input(1280.0, 800.0);
    esc_input.events.push(egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, esc_input);
    assert!(app.component_dialog.is_none());
    let r1_after_esc = app
        .session
        .document
        .as_schematic()
        .and_then(|s| s.instances.get(r1_idx))
        .ok_or("missing R1 after esc")?;
    assert_eq!(r1_after_esc.props.get("value"), Some("10k"));
    assert_eq!(app.session.history().cursor(), before_esc);
    Ok(())
}

/// The simulator saves no current for a block with a sheet of its own, so clicking one with the
/// Probe tool (on after every run) only gave an error, and nothing could be descended into.
#[test]
fn probing_a_subcircuit_block_selects_it_for_descending() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let pin = |x: f64, name: &str| {
        let (l, r) = (x - 2.5, x + 2.5);
        format!("B 5 {l} -2.5 {r} 2.5 {{name={name} dir=inout}}\n")
    };
    let cell = format!(
        "v {{xschem version=3.4.8}}\nK {{type=subcircuit template=\"name=x1\"}}\n\
         L 4 -40 -40 40 -40 {{}}\nL 4 -40 40 40 40 {{}}\nL 4 -40 -40 -40 40 {{}}\n\
         L 4 40 -40 40 40 {{}}\n{}{}",
        pin(-60.0, "A"),
        pin(60.0, "B"),
    );
    for (command, name, text) in [
        ("lib.register_symbol", "cell.sym", cell.as_str()),
        (
            "lib.register_schematic",
            "cell.sch",
            "v {xschem version=3.4.8}\nN 0 0 40 0 {lab=A}\n",
        ),
        (
            "doc.load",
            "top.sch",
            "v {xschem version=3.4.8}\nC {cell.sym} 0 0 0 0 {name=x1}\n",
        ),
    ] {
        app.session
            .execute(command, &serde_json::json!({ "name": name, "text": text }))?;
    }
    app.fit_to_view();
    for _ in 0..4 {
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    }
    app.set_tool(ActiveTool::Probe);
    let at = app
        .camera
        .world_to_screen(lunarschem_core::Point::new(0.0, 0.0));
    click_at(&mut app, &ctx, Pos2::new(at.x as f32, at.y as f32), false);
    assert_eq!(app.session.selection.instances.len(), 1);
    assert_eq!(app.last_error(), None);

    app.descend_hierarchy("x1")?;
    assert!(!app.session.hier_path().is_empty());
    Ok(())
}

#[test]
fn directive_dialog_enter_saves_without_running_and_resolves_auto_tstep()
-> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.sim_ui.mode = AnalysisMode::Tran;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    press_key(&mut app, &ctx, Key::S);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let tran_btn = app
        .last_layout
        .control_rects
        .get("modal.directive.kind.tran")
        .copied()
        .ok_or("missing modal.directive.kind.tran")?;
    click_at(&mut app, &ctx, tran_btn.center(), false);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let dlg = app.directive_dialog.as_mut().ok_or("dialog did not open")?;
    dlg.spec.tran.stop = "20n".to_owned();
    dlg.spec.tran.step.clear();
    dlg.spec.tran.max_step.clear();
    dlg.spec.tran.start.clear();

    // Enter triggers the Primary action ("Save to Schematic"), not "Save & Run".
    press_key(&mut app, &ctx, Key::Enter);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.directive_dialog.is_none());
    assert!(matches!(app.sim_ui.status, SimRunStatus::Idle));
    assert!(
        !app.drain_platform_requests()
            .iter()
            .any(|r| matches!(r, PlatformRequest::RunSimulation { .. })),
        "Enter in directive dialog must save to schematic without running simulation"
    );
    let saved_values: Vec<String> = app
        .session
        .document
        .as_schematic()
        .map(|sch| {
            sch.instances
                .iter()
                .filter_map(|inst| inst.props.get("value").map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    assert!(
        saved_values.iter().any(|v| v.contains(".tran 20p 20n")),
        "auto TSTEP for 20n stop time must resolve to .tran 20p 20n, got: {saved_values:?}"
    );
    Ok(())
}
