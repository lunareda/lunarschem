// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` integration tests for M10A Phase 5B:
//! sequential multi-corner (PVT) runner (`Preset: tt/ff/ss` + `trigger_run_corners`),
//! corner toggle chips, `Color by corner`, `Overlay .raw...`, smart visual encoding
//! (1 trace vs 2+ traces), `Downsampled` streaming badge, and multi-corner Cursor HUD
//! + `Stats` drawer rendering.

use std::error::Error;
use std::io::Cursor;

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};
use lunarschem_sim::{AnalysisMode, DEFAULT_DOWNSAMPLE_MAX_POINTS};
use lunarschem_ui_egui::{
    AppView, BodeDisplayMode, LiveResults, LunarSchemUi, PlatformRequest, SimDelivery,
    SimRunStatus, WaveformTraceConfig, WaveformViewMode, builtin_samples,
};
use lunarwave::{LineStyle, PlotTheme};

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

fn collect_shape_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<(String, Pos2)>) {
    for clipped in shapes {
        collect_text_recursive(&clipped.shape, out);
    }
}

fn collect_text_recursive(shape: &Shape, out: &mut Vec<(String, Pos2)>) {
    match shape {
        Shape::Text(t) => {
            out.push((t.galley.text().to_owned(), t.pos));
        }
        Shape::Vec(children) => {
            for child in children {
                collect_text_recursive(child, out);
            }
        }
        _ => {}
    }
}

fn find_text_click_pos(
    shapes: &[egui::epaint::ClippedShape],
    label: &str,
) -> Result<Pos2, Box<dyn Error>> {
    let mut texts = Vec::new();
    collect_shape_texts(shapes, &mut texts);
    texts
        .iter()
        .find(|(t, _)| t == label)
        .map(|(_, pos)| Pos2::new(pos.x + 8.0, pos.y + 6.0))
        .ok_or_else(|| format!("missing rendered label `{label}`").into())
}

fn make_tran_raw(npts: usize, v_scale: f64, dt: f64) -> Vec<u8> {
    use std::fmt::Write as _;
    let mut out = format!(
        "Title: rc_tran\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 3\nNo. Points: {npts}\nVariables:\n\t0\ttime\ttime\n\t1\tv(vin)\tvoltage\n\t2\tv(vout)\tvoltage\nValues:\n"
    );
    for i in 0..npts {
        let t = (i as f64) * dt;
        let vin = 3.3;
        let vout = v_scale * (1.0 - (-t / 1.5e-3).exp());
        let _ = writeln!(out, "{i}\t{t:.6e}\n\t{vin:.6e}\n\t{vout:.6e}");
    }
    out.into_bytes()
}

fn make_ac_bode_raw(corner_fc: f64) -> Vec<u8> {
    use std::fmt::Write as _;
    let freqs = [10.0, 100.0, 1_000.0, 10_000.0, 100_000.0, 1_000_000.0];
    let mut out = format!(
        "Title: rc_ac\nDate: today\nPlotname: AC Analysis\nFlags: complex\nNo. Variables: 2\nNo. Points: {}\nVariables:\n\t0\tfrequency\tfrequency\tgrid=3\n\t1\tv(vout)\tvoltage\nValues:\n",
        freqs.len()
    );
    for (i, &f) in freqs.iter().enumerate() {
        let r = f / corner_fc;
        let denom = 1.0 + r * r;
        let re = 1.0 / denom;
        let im = -r / denom;
        let _ = writeln!(out, "{i}\t{f:.6e},0.0\n\t{re:.6e},{im:.6e}");
    }
    out.into_bytes()
}

fn encode_large_binary_tran_raw(npts: usize) -> Vec<u8> {
    let mut hdr = format!(
        "Title: Big Tran\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: {npts}\nVariables:\n\t0\ttime\ttime\n\t1\tv(out)\tvoltage\nBinary:\n"
    )
    .into_bytes();
    hdr.reserve(npts * 16);
    for i in 0..npts {
        let t = (i as f64) * 1e-7;
        let y = if i == npts / 2 { 5.0 } else { (t * 1e3).sin() };
        hdr.extend_from_slice(&t.to_le_bytes());
        hdr.extend_from_slice(&y.to_le_bytes());
    }
    hdr
}

#[test]
fn preset_pvt_and_trigger_run_corners_dispatch_sequentially_and_complete()
-> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let divider = builtin_samples()
        .iter()
        .find(|s| s.id == "divider_lsch")
        .ok_or("missing divider_lsch sample")?;
    app.load_sample(divider);
    app.view = AppView::Workspace;
    app.toolbar_menu.open = Some(lunarschem_ui_egui::ToolMenu::Simulate);
    app.open_panel(lunarschem_ui_egui::PanelId::SimSetup);
    app.sim_ui.show_corners_section = true;
    app.sim_ui.mode = AnalysisMode::Tran;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let out_drawer = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Click `Preset: tt/ff/ss` button in Quick-Sim Corners section.
    assert!(
        app.last_layout
            .registered_controls
            .contains("sim.corners.preset_pvt"),
        "missing sim.corners.preset_pvt"
    );
    let preset_pos = find_text_click_pos(&out_drawer.shapes, "Preset: tt/ff/ss")?;
    click_at(&mut app, &ctx, preset_pos);
    assert_eq!(app.sim_ui.corners.len(), 3);
    assert_eq!(app.sim_ui.corners[0].name, "tt");
    assert_eq!(app.sim_ui.corners[1].name, "ff");
    assert_eq!(app.sim_ui.corners[2].name, "ss");

    // Launch sequential multi-corner sweep.
    app.trigger_run_corners();

    // Step 1: only corner 1 (`tt`) is dispatched.
    let reqs1 = app.drain_platform_requests();
    assert_eq!(reqs1.len(), 1);
    let PlatformRequest::RunSimulation {
        run_id: r1,
        tab_id,
        deck: d1,
        ..
    } = &reqs1[0]
    else {
        return Err(format!("expected RunSimulation for tt, got {:?}", reqs1[0]).into());
    };
    assert!(d1.contains(".temp 27"));
    assert!(matches!(
        &app.sim_ui.status,
        SimRunStatus::Running { summary, .. } if summary.contains("1/3 (tt)")
    ));

    // Deliver tt -> automatically dispatches corner 2 (`ff`).
    app.deliver_sim_result(
        *r1,
        *tab_id,
        Ok(SimDelivery {
            raw_bytes: make_tran_raw(6, 3.3, 1e-3),
            log: "tt ok".to_owned(),
            simulator_version: Some("47".to_owned()),
            duration_ms: Some(10),
            digital_vcd: None,
        }),
    );
    {
        let ds1 = app
            .session
            .sim_dataset()
            .ok_or("missing dataset after tt")?;
        assert_eq!(ds1.plots.len(), 1);
        assert_eq!(ds1.plots[0].corner.as_deref(), Some("tt"));
        assert_eq!(app.waveform_ui.effective_overlay_plots(ds1), vec![0]);
    }
    let reqs2 = app.drain_platform_requests();
    assert_eq!(reqs2.len(), 1);
    let PlatformRequest::RunSimulation {
        run_id: r2,
        tab_id: t2,
        deck: d2,
        ..
    } = &reqs2[0]
    else {
        return Err("expected RunSimulation for ff".into());
    };
    assert!(d2.contains(".temp -40"));
    assert!(matches!(
        &app.sim_ui.status,
        SimRunStatus::Running { summary, .. } if summary.contains("2/3 (ff)")
    ));

    // Deliver ff -> progressive overlay [0, 1] and dispatches corner 3 (`ss`).
    app.deliver_sim_result(
        *r2,
        *t2,
        Ok(SimDelivery {
            raw_bytes: make_tran_raw(8, 3.6, 0.8e-3),
            log: "ff ok".to_owned(),
            simulator_version: Some("47".to_owned()),
            duration_ms: Some(11),
            digital_vcd: None,
        }),
    );
    {
        let ds2 = app
            .session
            .sim_dataset()
            .ok_or("missing dataset after ff")?;
        assert_eq!(ds2.plots.len(), 2);
        assert_eq!(ds2.plots[1].corner.as_deref(), Some("ff"));
        assert_eq!(app.waveform_ui.overlay_plot_indices, vec![0, 1]);
        assert_eq!(app.waveform_ui.effective_overlay_plots(ds2), vec![0, 1]);
    }
    let reqs3 = app.drain_platform_requests();
    assert_eq!(reqs3.len(), 1);
    let PlatformRequest::RunSimulation {
        run_id: r3,
        tab_id: t3,
        deck: d3,
        ..
    } = &reqs3[0]
    else {
        return Err("expected RunSimulation for ss".into());
    };
    assert!(d3.contains(".temp 125"));
    assert!(matches!(
        &app.sim_ui.status,
        SimRunStatus::Running { summary, .. } if summary.contains("3/3 (ss)")
    ));

    // Deliver ss -> all 3 corners overlaid and status transitions to Completed.
    app.deliver_sim_result(
        *r3,
        *t3,
        Ok(SimDelivery {
            raw_bytes: make_tran_raw(10, 2.8, 0.7e-3),
            log: "ss ok".to_owned(),
            simulator_version: Some("47".to_owned()),
            duration_ms: Some(12),
            digital_vcd: None,
        }),
    );
    assert!(app.drain_platform_requests().is_empty());
    assert!(matches!(
        &app.sim_ui.status,
        SimRunStatus::Completed { summary, .. } if summary.contains("3 corners")
    ));
    let ds3 = app
        .session
        .sim_dataset()
        .ok_or("missing dataset after ss")?;
    assert_eq!(ds3.plots.len(), 3);
    assert_eq!(ds3.plots[0].corner.as_deref(), Some("tt"));
    assert_eq!(ds3.plots[1].corner.as_deref(), Some("ff"));
    assert_eq!(ds3.plots[2].corner.as_deref(), Some("ss"));
    assert_eq!(app.waveform_ui.overlay_plot_indices, vec![0, 1, 2]);
    assert_eq!(app.waveform_ui.effective_overlay_plots(ds3), vec![0, 1, 2]);
    Ok(())
}

#[test]
fn corners_sent_side_by_side_load_in_their_order() -> Result<(), Box<dyn Error>> {
    let mut app = LunarSchemUi::new();
    let divider = builtin_samples()
        .iter()
        .find(|s| s.id == "divider_lsch")
        .ok_or("missing divider_lsch sample")?;
    app.load_sample(divider);
    app.sim_ui.mode = AnalysisMode::Tran;
    app.sim_ui.corners = lunarschem_sim::default_pvt_corners();
    app.set_parallel_runs(8);
    app.trigger_run_corners();

    let runs: Vec<(u64, u64)> = app
        .drain_platform_requests()
        .iter()
        .filter_map(|r| match r {
            PlatformRequest::RunSimulation { run_id, tab_id, .. } => Some((*run_id, *tab_id)),
            _ => None,
        })
        .collect();
    assert_eq!(runs.len(), 3);
    let answer = || {
        Ok(SimDelivery {
            raw_bytes: make_tran_raw(6, 3.3, 1e-3),
            ..SimDelivery::default()
        })
    };
    // The last two finish first: nothing is loaded before the first one.
    for (run_id, tab_id) in [runs[2], runs[1]] {
        app.deliver_sim_result(run_id, tab_id, answer());
    }
    assert!(app.session.sim_dataset().is_none());
    // The first one, with nothing under it yet, is drawn as it runs.
    app.deliver_sim_preview(
        runs[0].0,
        runs[0].1,
        LiveResults {
            dataset: std::sync::Arc::default(),
            points: 0,
            every: 1,
        },
    );
    assert!(app.sim_ui.preview.is_some());
    // A frame that draws it.
    let ctx = egui::Context::default();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    app.deliver_sim_result(runs[0].0, runs[0].1, answer());

    let ds = app.session.sim_dataset().ok_or("no results")?;
    let corners: Vec<_> = ds
        .plots
        .iter()
        .filter_map(|p| p.corner.as_deref())
        .collect();
    assert_eq!(corners, ["tt", "ff", "ss"]);
    // All of them are ticked, though the first was drawn while it ran.
    assert_eq!(app.waveform_ui.effective_overlay_plots(ds), vec![0, 1, 2]);
    assert!(app.drain_platform_requests().is_empty());

    // Stop ends every run that was sent.
    app.trigger_run_corners();
    app.drain_platform_requests();
    app.cancel_running_sim();
    let stopped = app.drain_platform_requests();
    assert_eq!(stopped.len(), 3);
    Ok(())
}

#[test]
fn corner_toggle_chips_color_by_corner_and_overlay_raw_button_work() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.deliver_raw_import_with_options(
        "tt.raw",
        &make_tran_raw(6, 3.3, 1e-3),
        false,
        Some("tt".to_owned()),
    );
    app.deliver_raw_import_with_options(
        "ff.raw",
        &make_tran_raw(8, 3.6, 0.8e-3),
        true,
        Some("ff".to_owned()),
    );
    app.set_waveform_mode(WaveformViewMode::FullPage);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    assert!(
        app.last_layout
            .control_rects
            .contains_key("waveform.corner.0")
    );
    let corner1_rect = app
        .last_layout
        .control_rects
        .get("waveform.corner.1")
        .copied()
        .ok_or("missing waveform.corner.1")?;
    let color_btn = app
        .last_layout
        .control_rects
        .get("waveform.color_by_corner")
        .copied()
        .ok_or("missing waveform.color_by_corner")?;
    let overlay_btn = app
        .last_layout
        .control_rects
        .get("waveform.overlay_raw")
        .copied()
        .ok_or("missing waveform.overlay_raw")?;

    // Toggle `Color by corner` on.
    assert!(!app.waveform_ui.color_by_corner);
    click_at(&mut app, &ctx, color_btn.center());
    assert!(app.waveform_ui.color_by_corner);

    // Toggle corner 1 (`ff`) off, then back on.
    click_at(&mut app, &ctx, corner1_rect.center());
    {
        let ds = app.session.sim_dataset().ok_or("missing ds")?;
        assert_eq!(app.waveform_ui.effective_overlay_plots(ds), vec![0]);
    }
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        !app.last_layout
            .control_rects
            .contains_key("waveform.color_by_corner"),
        "color_by_corner chip should hide when only 1 corner is active"
    );

    let corner1_rect_again = app
        .last_layout
        .control_rects
        .get("waveform.corner.1")
        .copied()
        .ok_or("missing waveform.corner.1 after toggle")?;
    click_at(&mut app, &ctx, corner1_rect_again.center());
    {
        let ds = app.session.sim_dataset().ok_or("missing ds")?;
        assert_eq!(app.waveform_ui.effective_overlay_plots(ds), vec![0, 1]);
    }

    // Click `Overlay .raw...` -> emits ImportRawFile { append: true }.
    let _ = app.drain_platform_requests();
    click_at(&mut app, &ctx, overlay_btn.center());
    let reqs = app.drain_platform_requests();
    assert!(matches!(
        reqs.as_slice(),
        [PlatformRequest::ImportRawFile { append: true, .. }]
    ));
    Ok(())
}

#[test]
fn smart_visual_encoding_distinguishes_single_vs_multi_trace_and_color_by_corner()
-> Result<(), Box<dyn Error>> {
    let mut app = LunarSchemUi::new();
    app.deliver_raw_import_with_options(
        "tt.raw",
        &make_tran_raw(6, 3.3, 1e-3),
        false,
        Some("tt".to_owned()),
    );
    app.deliver_raw_import_with_options(
        "ff.raw",
        &make_tran_raw(6, 3.6, 1e-3),
        true,
        Some("ff".to_owned()),
    );
    app.deliver_raw_import_with_options(
        "ss.raw",
        &make_tran_raw(6, 2.8, 1e-3),
        true,
        Some("ss".to_owned()),
    );

    let ds = app.session.sim_dataset().ok_or("missing ds")?.clone();
    let pal = PlotTheme::Dark.palette();

    // 1 visible trace -> distinct palette colors per corner, Solid style.
    app.waveform_ui.panes[0].traces = vec![WaveformTraceConfig::new("v(vout)")];
    app.waveform_ui.color_by_corner = false;
    let spec_single = lunarschem_ui_egui::waveform::paint::build_active_plot_spec(
        &ds,
        &app.waveform_ui,
        800,
        400,
        PlotTheme::Dark,
    )
    .ok_or("missing single-trace spec")?;
    let single_traces = &spec_single.panes[0].traces;
    assert_eq!(single_traces.len(), 3);
    assert_eq!(single_traces[0].color, Some(pal.trace_colors[0]));
    assert_eq!(single_traces[1].color, Some(pal.trace_colors[1]));
    assert_eq!(single_traces[2].color, Some(pal.trace_colors[2]));
    assert!(
        single_traces
            .iter()
            .all(|t| t.line_style == LineStyle::Solid)
    );

    // 2 visible traces + color_by_corner = false -> per-signal color + Solid/Dashed/Dotted per corner.
    app.waveform_ui.panes[0].traces = vec![
        WaveformTraceConfig::new("v(vin)"),
        WaveformTraceConfig::new("v(vout)"),
    ];
    let spec_multi = lunarschem_ui_egui::waveform::paint::build_active_plot_spec(
        &ds,
        &app.waveform_ui,
        800,
        400,
        PlotTheme::Dark,
    )
    .ok_or("missing multi-trace spec")?;
    let multi_traces = &spec_multi.panes[0].traces;
    assert_eq!(multi_traces.len(), 6);
    // First 3 are v(vin) across tt/ff/ss
    assert_eq!(multi_traces[0].color, Some(pal.trace_colors[0]));
    assert_eq!(multi_traces[1].color, Some(pal.trace_colors[0]));
    assert_eq!(multi_traces[2].color, Some(pal.trace_colors[0]));
    assert_eq!(multi_traces[0].line_style, LineStyle::Solid);
    assert_eq!(multi_traces[1].line_style, LineStyle::Dashed);
    assert_eq!(multi_traces[2].line_style, LineStyle::Dotted);
    // Next 3 are v(vout) across tt/ff/ss
    assert_eq!(multi_traces[3].color, Some(pal.trace_colors[1]));
    assert_eq!(multi_traces[4].color, Some(pal.trace_colors[1]));
    assert_eq!(multi_traces[5].color, Some(pal.trace_colors[1]));
    assert_eq!(multi_traces[3].line_style, LineStyle::Solid);
    assert_eq!(multi_traces[4].line_style, LineStyle::Dashed);
    assert_eq!(multi_traces[5].line_style, LineStyle::Dotted);

    // Toggling `color_by_corner = true` switches 2+ traces to per-corner palette colors.
    app.waveform_ui.color_by_corner = true;
    let spec_by_corner = lunarschem_ui_egui::waveform::paint::build_active_plot_spec(
        &ds,
        &app.waveform_ui,
        800,
        400,
        PlotTheme::Dark,
    )
    .ok_or("missing color-by-corner spec")?;
    let cbc_traces = &spec_by_corner.panes[0].traces;
    assert_eq!(cbc_traces[0].color, Some(pal.trace_colors[0]));
    assert_eq!(cbc_traces[1].color, Some(pal.trace_colors[1]));
    assert_eq!(cbc_traces[2].color, Some(pal.trace_colors[2]));
    assert_eq!(cbc_traces[3].color, Some(pal.trace_colors[0]));
    assert_eq!(cbc_traces[4].color, Some(pal.trace_colors[1]));
    assert_eq!(cbc_traces[5].color, Some(pal.trace_colors[2]));
    assert!(cbc_traces.iter().all(|t| t.line_style == LineStyle::Solid));
    Ok(())
}

#[test]
fn downsampled_badge_appears_when_streaming_large_raw() -> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let src_pts = DEFAULT_DOWNSAMPLE_MAX_POINTS + 232;
    let raw_bytes = encode_large_binary_tran_raw(src_pts);
    app.deliver_raw_stream(
        "big_tran.raw",
        Cursor::new(raw_bytes),
        false,
        Some("tt".to_owned()),
    );

    let ds = app.session.sim_dataset().ok_or("missing streamed ds")?;
    let plot = &ds.plots[0];
    assert!(plot.downsampled);
    assert_eq!(plot.source_points, Some(src_pts));
    assert!(plot.point_count() <= DEFAULT_DOWNSAMPLE_MAX_POINTS);
    assert!(src_pts > plot.point_count());

    app.set_waveform_mode(WaveformViewMode::FullPage);
    let out = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .registered_controls
            .contains("waveform.downsampled_badge"),
        "expected waveform.downsampled_badge in registered_controls"
    );

    let mut texts = Vec::new();
    collect_shape_texts(&out.shapes, &mut texts);
    assert!(
        texts.iter().any(|(t, _)| t.contains("Downsampled")),
        "expected Downsampled badge text in rendered shapes"
    );
    Ok(())
}

#[test]
fn multi_corner_cursor_hud_and_stats_drawer_render_cleanly_in_headless_frames()
-> Result<(), Box<dyn Error>> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    // Load two transient corners with distinct adaptive X grids.
    app.deliver_raw_import_with_options(
        "tt.raw",
        &make_tran_raw(8, 3.0, 1.0e-3),
        false,
        Some("tt".to_owned()),
    );
    app.deliver_raw_import_with_options(
        "ff.raw",
        &make_tran_raw(12, 3.8, 0.7e-3),
        true,
        Some("ff".to_owned()),
    );
    app.waveform_ui.panes[0].traces = vec![WaveformTraceConfig::new("v(vout)")];
    app.waveform_ui.cursors_enabled = true;
    app.waveform_ui.cursor_a = 1.0e-3;
    app.waveform_ui.cursor_b = 4.0e-3;
    app.waveform_ui.show_sidebar = true;
    app.set_waveform_mode(WaveformViewMode::FullPage);

    let out1 = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!out1.shapes.is_empty());
    assert!(app.last_layout.control_rects.contains_key("waveform.plot"));
    assert!(
        app.last_layout
            .control_rects
            .contains_key("waveform.side_drawer")
    );

    let mut texts = Vec::new();
    collect_shape_texts(&out1.shapes, &mut texts);
    assert!(
        texts.iter().any(|(t, _)| t.contains("v(vout) [tt]")),
        "expected tt cursor readout in HUD"
    );
    assert!(
        texts.iter().any(|(t, _)| t.contains("v(vout) [ff]")),
        "expected ff cursor readout in HUD"
    );

    // Click the `Stats` tab inside the side drawer and verify per-corner stats render cleanly.
    let stats_pos = texts
        .iter()
        .find(|(t, _)| t == "Stats")
        .map(|(_, pos)| Pos2::new(pos.x + 12.0, pos.y + 6.0))
        .ok_or("missing Stats tab label in side drawer")?;
    click_at(&mut app, &ctx, stats_pos);
    let out_stats = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let mut stats_texts = Vec::new();
    collect_shape_texts(&out_stats.shapes, &mut stats_texts);
    assert!(
        stats_texts
            .iter()
            .any(|(t, _)| t.contains("min:") && t.contains("rms:")),
        "expected Stats drawer measurements for overlaid corners"
    );

    // Also render multi-corner AC Bode overlay + Stacked mode with Stats drawer open.
    app.deliver_raw_import_with_options(
        "ac_tt.raw",
        &make_ac_bode_raw(1_000.0),
        false,
        Some("tt".to_owned()),
    );
    app.deliver_raw_import_with_options(
        "ac_ff.raw",
        &make_ac_bode_raw(10_000.0),
        true,
        Some("ff".to_owned()),
    );
    let bode_out = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!bode_out.shapes.is_empty());

    app.waveform_ui.panes[0].bode_mode = BodeDisplayMode::Stacked;
    let stacked_out = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!stacked_out.shapes.is_empty());
    Ok(())
}

#[test]
fn reconcile_reseeds_traces_on_disjoint_dataset_and_formats_multi_plot_status()
-> Result<(), Box<dyn Error>> {
    let mut app = LunarSchemUi::new();
    // Dataset A has `v(vout)`.
    app.deliver_raw_import("a.raw", &make_tran_raw(6, 3.3, 1e-3));
    assert_eq!(app.waveform_ui.panes.len(), 1);
    assert!(app.waveform_ui.total_trace_count() > 0);

    // Dataset B has a completely different node name `v(qa_sig)` -> must re-seed instead of leaving empty panes.
    let raw_b = b"Title: disjoint\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(qa_sig)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t1.5\n";
    app.deliver_raw_import("b.raw", raw_b);
    assert_eq!(app.waveform_ui.panes.len(), 1);
    assert_eq!(app.waveform_ui.panes[0].traces.len(), 1);
    assert_eq!(app.waveform_ui.panes[0].traces[0].expr, "v(qa_sig)");

    // Multi-plot delivery formats both plot names in `sim_ui.status`.
    let mut multi_raw = Vec::new();
    multi_raw.extend_from_slice(&make_ac_bode_raw(1_000.0));
    multi_raw.extend_from_slice(&make_tran_raw(5, 2.5, 1e-3));
    app.trigger_run_sim();
    let reqs = app.drain_platform_requests();
    let PlatformRequest::RunSimulation { run_id, tab_id, .. } = reqs[0] else {
        return Err("expected RunSimulation".into());
    };
    app.deliver_sim_result(
        run_id,
        tab_id,
        Ok(SimDelivery {
            raw_bytes: multi_raw,
            log: "ok".to_owned(),
            simulator_version: Some("47".to_owned()),
            duration_ms: Some(4),
            digital_vcd: None,
        }),
    );
    match &app.sim_ui.status {
        SimRunStatus::Completed { summary, .. } => {
            assert!(
                summary.contains("AC Analysis") && summary.contains("Transient Analysis"),
                "expected both plots in status summary, got `{summary}`"
            );
        }
        other => return Err(format!("expected Completed status, got {other:?}").into()),
    }
    Ok(())
}

/// Two tabs, a three-corner sweep started in the first, which is returned.
fn start_three_corners() -> Result<(LunarSchemUi, u64), Box<dyn Error>> {
    let mut app = LunarSchemUi::new();
    let divider = builtin_samples()
        .iter()
        .find(|s| s.id == "divider_lsch")
        .ok_or("missing divider_lsch sample")?;
    app.load_sample(divider);
    let first = app.active_tab_id();
    app.open_new_tab();
    app.switch_tab(0);
    app.sim_ui.corners = lunarschem_sim::default_pvt_corners();
    app.sim_ui.mode = AnalysisMode::Tran;
    app.trigger_run_corners();
    Ok((app, first))
}

/// Answer the one queued run request.
fn answer(app: &mut LunarSchemUi, outcome: Result<(), &str>) -> Result<(), Box<dyn Error>> {
    let requests = app.drain_platform_requests();
    let [PlatformRequest::RunSimulation { run_id, tab_id, .. }] = requests.as_slice() else {
        return Err(format!("expected one run request, got {requests:?}").into());
    };
    let outcome = outcome.map_err(str::to_owned).map(|()| SimDelivery {
        raw_bytes: make_tran_raw(6, 3.3, 1e-3),
        log: "ok".to_owned(),
        simulator_version: None,
        duration_ms: Some(10),
        digital_vcd: None,
    });
    app.deliver_sim_result(*run_id, *tab_id, outcome);
    Ok(())
}

fn corner_names(app: &LunarSchemUi) -> Vec<String> {
    app.session
        .sim_dataset()
        .map(|ds| ds.plots.iter().filter_map(|p| p.corner.clone()).collect())
        .unwrap_or_default()
}

/// Everything a background run must leave alone.
fn on_screen(app: &LunarSchemUi) -> String {
    format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        app.active_tab_id(),
        app.session.revision(),
        app.sim_ui.status,
        app.panels,
        app.camera,
        app.last_error(),
        (app.selected_net.as_deref(), app.waveform_ui.panes.len()),
    )
}

#[test]
fn a_corner_sweep_finishes_in_a_background_tab() -> Result<(), Box<dyn Error>> {
    let (mut app, first) = start_three_corners()?;
    answer(&mut app, Ok(()))?;
    assert!(app.switch_tab(1));
    let before = on_screen(&app);
    answer(&mut app, Ok(()))?;
    answer(&mut app, Ok(()))?;
    assert!(app.drain_platform_requests().is_empty());
    assert_eq!(on_screen(&app), before);
    assert!(app.session.sim_dataset().is_none());

    assert!(app.switch_tab(0));
    assert_eq!(app.active_tab_id(), first);
    assert_eq!(corner_names(&app), ["tt", "ff", "ss"]);
    assert_eq!(app.waveform_ui.overlay_plot_indices, [0, 1, 2]);
    assert!(matches!(
        &app.sim_ui.status,
        SimRunStatus::Completed { summary, .. } if summary == "Completed 3 corners"
    ));
    Ok(())
}

#[test]
fn a_failed_corner_in_a_background_tab_ends_the_sweep() -> Result<(), Box<dyn Error>> {
    let (mut app, _) = start_three_corners()?;
    answer(&mut app, Ok(()))?;
    assert!(app.switch_tab(1));
    answer(&mut app, Err("no convergence"))?;
    assert!(app.drain_platform_requests().is_empty());
    assert_eq!(app.last_error(), None);
    assert!(app.switch_tab(0));
    assert_eq!(corner_names(&app), ["tt"]);
    assert!(matches!(
        &app.sim_ui.status,
        SimRunStatus::Failed { message } if message == "Corner `ff` failed: no convergence"
    ));
    Ok(())
}

#[test]
fn a_queued_probe_is_plotted_when_a_background_run_finishes() -> Result<(), Box<dyn Error>> {
    let (mut app, _) = start_three_corners()?;
    app.probe_net("vout", false);
    assert_eq!(app.sim_ui.pending_probes.len(), 1);
    assert!(app.switch_tab(1));
    for _ in 0..3 {
        answer(&mut app, Ok(()))?;
    }
    assert!(app.switch_tab(0));
    assert!(app.sim_ui.pending_probes.is_empty());
    assert!(app.waveform_ui.contains_trace("v(vout)"));
    Ok(())
}
