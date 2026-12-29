// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for M10A Phase 5B engine simulation commands:
//! streaming/appending `sim.load_raw` (`max_points`, `signals`, `corner`,
//! `Session::load_raw_reader`), `sim.corners.*`, and multi-corner
//! `sim.plot.render` / `sim.measure`.

use std::error::Error;
use std::fmt::Write as _;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use lunarschem_engine::{Session, base64};
use lunarschem_sim::{RawLoadOptions, SimBackend, SimError, SimOutput, SimRequest};
use serde_json::{Value, json};

fn make_ascii_tran_raw(npts: usize, v_scale: f64, dt: f64) -> String {
    let mut out = format!(
        "Title: * Tran Test\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 4\nNo. Points: {npts}\nVariables:\n\t0\ttime\ttime\n\t1\tv(in)\tvoltage\n\t2\tv(out)\tvoltage\n\t3\ti(r1)\tcurrent\nValues:\n"
    );
    for i in 0..npts {
        let t = (i as f64) * dt;
        let vin = 3.3;
        let vout = v_scale * (1.0 - (-t / 2e-3).exp());
        let ir1 = (vin - vout) / 1000.0;
        let _ = writeln!(out, "{i}\t{t:.6e}\n\t{vin:.6e}\n\t{vout:.6e}\n\t{ir1:.6e}");
    }
    out
}

fn make_ascii_ac_raw(corner_gain: f64, fc_hz: f64) -> String {
    let freqs = [10.0, 100.0, 1_000.0, 10_000.0, 100_000.0, 1_000_000.0];
    let mut out = format!(
        "Title: * AC Test\nPlotname: AC Analysis\nFlags: complex\nNo. Variables: 2\nNo. Points: {}\nVariables:\n\t0\tfrequency\tfrequency\tgrid=3\n\t1\tv(out)\tvoltage\nValues:\n",
        freqs.len()
    );
    for (i, &f) in freqs.iter().enumerate() {
        let r = f / fc_hz;
        let denom = 1.0 + r * r;
        let re = corner_gain / denom;
        let im = -corner_gain * r / denom;
        let _ = writeln!(out, "{i}\t{f:.6e},0.0\n\t{re:.6e},{im:.6e}");
    }
    out
}

#[test]
fn sim_load_raw_supports_append_corner_max_points_signals_and_reader() -> Result<(), Box<dyn Error>>
{
    let mut s = Session::new();

    // 1. Load 60-point ASCII raw with downsampling + signal filter + corner tag.
    let raw_tt = make_ascii_tran_raw(60, 3.0, 1e-4);
    let res1 = s.execute(
        "sim.load_raw",
        &json!({
            "raw_ascii": raw_tt,
            "corner": "tt",
            "max_points": 16,
            "signals": ["v(out)"],
            "log": "loaded tt"
        }),
    )?;
    assert_eq!(res1["plots"].as_array().map(Vec::len), Some(1));
    assert_eq!(res1["plots"][0]["corner"], json!("tt"));
    assert_eq!(res1["plots"][0]["downsampled"], json!(true));
    assert_eq!(res1["plots"][0]["source_points"], json!(60));
    let pts0 = res1["plots"][0]["point_count"]
        .as_u64()
        .ok_or("missing point_count")?;
    assert!(pts0 <= 16, "expected <= 16 points, got {pts0}");
    let sigs0 = res1["plots"][0]["signals"]
        .as_array()
        .ok_or("missing signals")?;
    assert_eq!(sigs0.len(), 2);
    assert_eq!(sigs0[0]["name"], json!("time"));
    assert_eq!(sigs0[1]["name"], json!("v(out)"));

    // 2. Append second corner via base64 with a different adaptive timestep.
    let raw_ff = make_ascii_tran_raw(45, 3.6, 1.5e-4);
    let res2 = s.execute(
        "sim.load_raw",
        &json!({
            "raw_base64": base64::encode(raw_ff.as_bytes()),
            "append": true,
            "corner": "ff",
            "max_points": 16,
            "signals": ["v(out)"]
        }),
    )?;
    assert_eq!(res2["plots"].as_array().map(Vec::len), Some(2));
    assert_eq!(res2["plots"][0]["corner"], json!("tt"));
    assert_eq!(res2["plots"][1]["corner"], json!("ff"));

    // 3. Stream-append third corner directly via `Session::load_raw_reader`.
    let raw_ss = make_ascii_tran_raw(80, 2.7, 0.8e-4);
    let opts = RawLoadOptions {
        max_points_per_signal: Some(12),
        signal_filter: Some(vec!["v(out)".to_owned()]),
        corner_label: Some("ss".to_owned()),
        ..RawLoadOptions::streaming_default()
    };
    let res3 = s.load_raw_reader(
        Cursor::new(raw_ss.as_bytes()),
        &opts,
        true,
        Some("streamed ss".to_owned()),
    )?;
    assert_eq!(res3["plots"].as_array().map(Vec::len), Some(3));
    assert_eq!(res3["plots"][2]["corner"], json!("ss"));
    assert_eq!(res3["plots"][2]["downsampled"], json!(true));
    assert_eq!(res3["plots"][2]["source_points"], json!(80));
    assert_eq!(s.sim_last_log(), Some("streamed ss"));
    Ok(())
}

#[test]
fn sim_corners_list_set_prepare_and_run_with_mock_backend() -> Result<(), Box<dyn Error>> {
    #[derive(Debug)]
    struct MockCornerBackend {
        seen_decks: Arc<Mutex<Vec<String>>>,
    }

    impl SimBackend for MockCornerBackend {
        fn name(&self) -> &'static str {
            "mock-corner-spice"
        }

        fn run(&self, request: &SimRequest) -> Result<SimOutput, SimError> {
            if let Ok(mut guard) = self.seen_decks.lock() {
                guard.push(request.deck.clone());
            }
            let scale = if request.deck.contains(".temp -40") {
                3.6
            } else if request.deck.contains(".temp 125") {
                2.7
            } else {
                3.3
            };
            let raw = make_ascii_tran_raw(5, scale, 1e-3).into_bytes();
            Ok(SimOutput {
                raw_bytes: raw,
                log: format!("ran deck ({} bytes)", request.deck.len()),
                exit_code: 0,
                duration_ms: 3,
                simulator_version: Some("mock-47".to_owned()),
                digital_vcd: None,
            })
        }
    }

    let mut s = Session::new();
    let initial = s.execute("sim.corners.list", &Value::Null)?;
    assert_eq!(initial["corners"].as_array().map(Vec::len), Some(0));

    // Set standard PVT preset
    let pvt = s.execute("sim.corners.set", &json!({ "preset": "pvt" }))?;
    assert_eq!(pvt["corners"].as_array().map(Vec::len), Some(3));
    assert_eq!(pvt["corners"][0]["name"], json!("tt"));
    assert_eq!(pvt["corners"][1]["name"], json!("ff"));
    assert_eq!(pvt["corners"][2]["name"], json!("ss"));

    // Set custom corner array (one disabled, two enabled with params)
    let custom = s.execute(
        "sim.corners.set",
        &json!({
            "corners": [
                {
                    "name": "fast_cold",
                    "enabled": true,
                    "temp_c": -40.0,
                    "lib_section": "ff",
                    "params": { "vdd": "1.98" }
                },
                {
                    "name": "disabled_skip",
                    "enabled": false,
                    "temp_c": 27.0,
                    "lib_section": "tt"
                },
                {
                    "name": "slow_hot",
                    "enabled": true,
                    "temp_c": 125.0,
                    "lib_section": "ss",
                    "params": { "vdd": "1.62" }
                }
            ]
        }),
    )?;
    assert_eq!(custom["corners"].as_array().map(Vec::len), Some(3));
    let listed = s.execute("sim.corners.list", &Value::Null)?;
    assert_eq!(listed["corners"][1]["enabled"], json!(false));

    let base_deck = "\
* Corner Prep
.lib \"/pdk/models.lib\" tt
.temp 25
V1 in 0 1.8
R1 in out 1k
C1 out 0 1u
.tran 1m 4m
.end
";
    let prepared = s.execute("sim.corners.prepare", &json!({ "deck": base_deck }))?;
    let prep_corners = prepared["corners"]
        .as_array()
        .ok_or("missing prepared corners")?;
    assert_eq!(prep_corners.len(), 2);
    let deck0 = prep_corners[0]["deck"].as_str().ok_or("missing deck0")?;
    let deck1 = prep_corners[1]["deck"].as_str().ok_or("missing deck1")?;
    assert!(deck0.contains(".lib \"/pdk/models.lib\" ff"));
    assert!(deck0.contains(".temp -40"));
    assert!(deck0.contains(".param vdd=1.98"));
    assert!(deck1.contains(".lib \"/pdk/models.lib\" ss"));
    assert!(deck1.contains(".temp 125"));
    assert!(deck1.contains(".param vdd=1.62"));

    // Run via mock SimBackend
    let seen = Arc::new(Mutex::new(Vec::new()));
    s.set_sim_backend(Some(Box::new(MockCornerBackend {
        seen_decks: Arc::clone(&seen),
    })));
    let run_res = s.execute("sim.corners.run", &json!({ "deck": base_deck }))?;
    assert_eq!(run_res["backend"], json!("mock-corner-spice"));
    assert_eq!(run_res["stale"], json!(false));
    assert_eq!(run_res["corners"].as_array().map(Vec::len), Some(2));
    assert_eq!(run_res["plots"].as_array().map(Vec::len), Some(2));
    assert_eq!(run_res["plots"][0]["corner"], json!("fast_cold"));
    assert_eq!(run_res["plots"][1]["corner"], json!("slow_hot"));

    // The corners run at the same time, so either may reach the simulator first.
    let recorded = seen.lock().map_err(|_| "lock poisoned")?;
    assert_eq!(recorded.len(), 2);
    for temp in [".temp -40", ".temp 125"] {
        assert!(recorded.iter().any(|deck| deck.contains(temp)), "{temp}");
    }
    Ok(())
}

#[test]
fn multi_corner_plot_render_and_measure_all_corners_work_for_tran_and_bode()
-> Result<(), Box<dyn Error>> {
    let mut s = Session::new();

    // Load two transient corners with different adaptive grids.
    s.execute(
        "sim.load_raw",
        &json!({
            "raw_ascii": make_ascii_tran_raw(10, 3.0, 1e-3),
            "corner": "tt"
        }),
    )?;
    s.execute(
        "sim.load_raw",
        &json!({
            "raw_ascii": make_ascii_tran_raw(14, 3.8, 0.8e-3),
            "append": true,
            "corner": "ff"
        }),
    )?;

    // Multi-corner SVG via `plots: [0, 1]`
    let svg_res = s.execute(
        "sim.plot.render",
        &json!({
            "plot": 0,
            "plots": [0, 1],
            "signals": ["v(out)"],
            "format": "svg",
            "width": 640,
            "height": 360
        }),
    )?;
    assert_eq!(svg_res["plots"], json!([0, 1]));
    let svg = svg_res["svg"].as_str().ok_or("missing svg")?;
    assert!(svg.starts_with("<svg"));
    assert!(svg.contains("[tt, ff]"));
    assert!(svg.contains("v(out) [tt]"));
    assert!(svg.contains("v(out) [ff]"));

    // Multi-corner PNG via `corners: ["tt", "ff"]`
    let png_res = s.execute(
        "sim.plot.render",
        &json!({
            "plot": 0,
            "corners": ["tt", "ff"],
            "signals": ["v(out)"],
            "format": "png",
            "width": 480,
            "height": 300
        }),
    )?;
    assert_eq!(png_res["plots"], json!([0, 1]));
    let b64 = png_res["png_base64"].as_str().ok_or("missing png_base64")?;
    assert!(base64::decode(b64)?.starts_with(b"\x89PNG\r\n\x1a\n"));

    // `sim.measure` with `all_corners: true`
    let meas = s.execute(
        "sim.measure",
        &json!({
            "plot": 0,
            "signal": "v(out)",
            "all_corners": true,
            "cursor_a": 1e-3,
            "cursor_b": 4e-3
        }),
    )?;
    let corners_arr = meas["corners"]
        .as_array()
        .ok_or("missing corners array in sim.measure")?;
    assert_eq!(corners_arr.len(), 2);
    assert_eq!(corners_arr[0]["corner"], json!("tt"));
    assert_eq!(corners_arr[1]["corner"], json!("ff"));
    let tt_max = corners_arr[0]["stats"]["max"]
        .as_f64()
        .ok_or("missing tt max")?;
    let ff_max = corners_arr[1]["stats"]["max"]
        .as_f64()
        .ok_or("missing ff max")?;
    assert!(
        ff_max > tt_max,
        "expected ff max ({ff_max}) > tt max ({tt_max})"
    );
    assert!(corners_arr[0]["cursors"].is_object());
    assert!(corners_arr[1]["cursors"].is_object());

    // Append two AC Bode corners and verify multi-corner Bode render + measure.
    s.execute(
        "sim.load_raw",
        &json!({
            "raw_ascii": make_ascii_ac_raw(1.0, 1_000.0),
            "append": true,
            "corner": "ac_tt"
        }),
    )?;
    s.execute(
        "sim.load_raw",
        &json!({
            "raw_ascii": make_ascii_ac_raw(1.0, 10_000.0),
            "append": true,
            "corner": "ac_ff"
        }),
    )?;

    let bode_svg = s.execute(
        "sim.plot.render",
        &json!({
            "plot": 2,
            "corners": ["ac_tt", "ac_ff"],
            "signals": ["v(out)"],
            "format": "svg",
            "width": 640,
            "height": 420
        }),
    )?;
    assert_eq!(bode_svg["plots"], json!([2, 3]));
    let bode_svg_txt = bode_svg["svg"].as_str().ok_or("missing bode svg")?;
    assert!(bode_svg_txt.contains("[ac_tt, ac_ff]"));

    let bode_meas = s.execute(
        "sim.measure",
        &json!({
            "plot": 2,
            "signal": "v(out)",
            "all_corners": true
        }),
    )?;
    let ac_corners = bode_meas["corners"]
        .as_array()
        .ok_or("missing ac corners")?;
    assert_eq!(ac_corners.len(), 2);
    let fc_tt = ac_corners[0]["bode"]["cutoff_3db_hz"]
        .as_f64()
        .ok_or("missing ac_tt cutoff")?;
    let fc_ff = ac_corners[1]["bode"]["cutoff_3db_hz"]
        .as_f64()
        .ok_or("missing ac_ff cutoff")?;
    assert!(
        fc_ff > fc_tt * 5.0,
        "expected fc_ff ({fc_ff}) >> fc_tt ({fc_tt})"
    );
    Ok(())
}

#[test]
fn only_replacing_the_document_starts_a_new_generation() -> Result<(), Box<dyn Error>> {
    let mut session = Session::new();
    let text = "v {xschem version=3.4.8}\nN 0 0 100 0 {lab=a}\n";
    let start = session.document_generation();

    session.execute("doc.load", &json!({ "text": text, "name": "a.sch" }))?;
    let loaded = session.document_generation();
    assert!(loaded > start);

    session.execute("sch.wire.add", &json!({ "a": [0, 0], "b": [0, 50] }))?;
    session.execute("edit.undo", &Value::Null)?;
    assert_eq!(session.document_generation(), loaded);

    assert!(session.execute("doc.load", &json!({ "text": 1 })).is_err());
    assert_eq!(session.document_generation(), loaded);

    session.execute("doc.new", &json!({ "kind": "schematic" }))?;
    assert!(session.document_generation() > loaded);
    Ok(())
}
