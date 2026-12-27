// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end simulation verification for all built-in ready-to-simulate samples.

#![cfg(not(target_arch = "wasm32"))]

use lunarschem_core::{Point, Rotation};
use lunarschem_engine::Session;
use lunarschem_render::stroke_font::{
    measure_text_height, measure_text_width, readable_text_layout,
};
use lunarschem_render::{
    BoundingBox, DrawItem, LayerPalette, PalettePreset, Scene2d, SceneOptions,
    transform_symbol_point,
};
use lunarschem_sim::NativeNgspiceBackend;
use lunarschem_ui_egui::builtin_samples;
use serde_json::{Value, json};

fn ngspice_available() -> bool {
    NativeNgspiceBackend::default().probe_version().is_ok()
}

fn load_sample_session(id: &str) -> Result<Session, String> {
    let sample = builtin_samples()
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("missing built-in sample `{id}`"))?;
    let mut session = Session::new();
    session.set_sim_backend(Some(Box::new(NativeNgspiceBackend::default())));
    session
        .execute(
            "doc.load",
            &json!({ "name": sample.doc_name, "text": sample.text }),
        )
        .map_err(|e| e.to_string())?;
    Ok(session)
}

fn find_node_voltage(op: &Value, target_name: &str) -> Option<f64> {
    op["node_voltages"]
        .as_array()?
        .iter()
        .find(|row| {
            row["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(target_name))
        })
        .and_then(|row| row["value"].as_f64())
}

#[test]
fn all_five_builtin_schematic_samples_netlist_and_simulate_accurately() -> Result<(), String> {
    if !ngspice_available() {
        return Ok(());
    }

    // 1. RC Low-Pass: R=10k, C=100p -> f_-3dB ~= 159.15 kHz
    let mut rc = load_sample_session("rc_lowpass")?;
    rc.execute("sim.run", &json!({}))
        .map_err(|e| e.to_string())?;
    let rc_meas = rc
        .execute("sim.measure", &json!({ "signal": "v(VOUT)" }))
        .map_err(|e| e.to_string())?;
    let f_3db = rc_meas["bode"]["cutoff_3db_hz"]
        .as_f64()
        .ok_or("missing RC cutoff_3db_hz")?;
    assert!(
        (f_3db - 159_155.0).abs() < 8_000.0,
        "unexpected RC cutoff: {f_3db}"
    );

    // 2. Voltage Divider: 3.3V * 1k / (2k + 1k) = 1.1V
    let mut div = load_sample_session("divider_lsch")?;
    div.execute("sim.run", &json!({}))
        .map_err(|e| e.to_string())?;
    let div_op = div
        .execute("sim.op.summary", &json!({}))
        .map_err(|e| e.to_string())?;
    let vmid = find_node_voltage(&div_op, "v(vmid)").ok_or("missing v(VMID) operating point")?;
    assert!((vmid - 1.1).abs() < 1e-4, "unexpected VMID: {vmid}");

    // 3. RLC Bandpass: L=1mH, C=100nF, R=100 -> peak near 15.9 kHz (~0 dB)
    let mut rlc = load_sample_session("rlc_bandpass")?;
    rlc.execute("sim.run", &json!({}))
        .map_err(|e| e.to_string())?;
    let rlc_samples = rlc
        .execute(
            "sim.sample",
            &json!({ "signal": "v(VOUT)", "max_points": 500 }),
        )
        .map_err(|e| e.to_string())?;
    let mut best_freq = 0.0_f64;
    let mut best_mag = -1_000.0_f64;
    let rows = rlc_samples["samples"]
        .as_array()
        .ok_or("missing rlc samples")?;
    for row in rows {
        if let (Some(x), Some(m)) = (row["x"].as_f64(), row["magnitude_db"].as_f64())
            && m > best_mag
        {
            best_mag = m;
            best_freq = x;
        }
    }
    assert!(
        (best_freq - 15_915.0).abs() < 1_500.0 && best_mag.abs() < 0.2,
        "unexpected RLC peak: freq={best_freq}, mag_db={best_mag}"
    );

    // 4. Inverting Op-Amp: Rf/Rin = 10k/1k -> |V(VOUT)| ~= 10 (~20.0 dB)
    let mut opamp = load_sample_session("opamp_inverting")?;
    opamp
        .execute("sim.run", &json!({}))
        .map_err(|e| e.to_string())?;
    let op_meas = opamp
        .execute("sim.measure", &json!({ "signal": "v(VOUT)" }))
        .map_err(|e| e.to_string())?;
    let gain_db = op_meas["bode"]["passband_gain_db"]
        .as_f64()
        .ok_or("missing opamp passband_gain_db")?;
    assert!(
        (gain_db - 20.0).abs() < 0.1,
        "unexpected opamp gain_db: {gain_db}"
    );

    // 5. NMOS Common-Source: Vdd=3.3, Vin=1.5, Vto=0.7, kp=200u, W/L=20, Rd=1k -> Vd ~= 2.02 V
    let mut nmos = load_sample_session("nmos_common_source")?;
    nmos.execute("sim.run", &json!({}))
        .map_err(|e| e.to_string())?;
    let nmos_op = nmos
        .execute("sim.op.summary", &json!({}))
        .map_err(|e| e.to_string())?;
    let vd = find_node_voltage(&nmos_op, "v(vd)").ok_or("missing v(VD) operating point")?;
    assert!((vd - 2.02).abs() < 0.05, "unexpected NMOS V(VD): {vd}");

    // 6. CMOS Inverter (built-in generic NMOS & PMOS models): VIN=0..3.3V pulse -> VOUT inverts cleanly
    let mut inv = load_sample_session("cmos_inverter")?;
    inv.execute("sim.run", &json!({}))
        .map_err(|e| e.to_string())?;
    let inv_samples = inv
        .execute(
            "sim.sample",
            &json!({ "signal": "v(VOUT)", "max_points": 400 }),
        )
        .map_err(|e| e.to_string())?;
    let inv_rows = inv_samples["samples"]
        .as_array()
        .ok_or("missing cmos_inverter samples")?;
    let mut vout_at_low_vin = None;
    let mut vout_at_high_vin = None;
    for row in inv_rows {
        let t = row["x"].as_f64().unwrap_or(-1.0);
        let v = row["y"].as_f64().unwrap_or(-1.0);
        if (20e-9..=40e-9).contains(&t) {
            vout_at_high_vin = Some(v);
        } else if (70e-9..=90e-9).contains(&t) {
            vout_at_low_vin = Some(v);
        }
    }
    let hi = vout_at_high_vin.ok_or("missing VOUT during VIN=3.3V")?;
    let lo = vout_at_low_vin.ok_or("missing VOUT during VIN=0V")?;
    assert!(hi < 0.1, "expected low VOUT when VIN=3.3V, got {hi}");
    assert!(lo > 3.2, "expected high VOUT when VIN=0V, got {lo}");

    Ok(())
}

fn text_world_bounds(
    content: &str,
    pos: Point,
    rot: Rotation,
    flip: bool,
    font_size: f64,
) -> Option<BoundingBox> {
    let w = measure_text_width(content, font_size);
    let h = measure_text_height(content, font_size);
    let (display_rot, x_shift, y_shift) = readable_text_layout(rot, flip, Default::default(), w, h);
    let p0 = transform_symbol_point(Point::new(x_shift, y_shift), pos, display_rot, false);
    let p1 = transform_symbol_point(
        Point::new(x_shift + w, y_shift + h),
        pos,
        display_rot,
        false,
    );
    BoundingBox::from_points(p0, p1)
}

#[test]
fn all_builtin_samples_have_non_overlapping_title_and_spice_directive() -> Result<(), String> {
    let circuit_samples = [
        ("rc_lowpass", "RC Low-Pass Filter"),
        ("divider_lsch", "Resistive Divider (.lsch)"),
        ("rlc_bandpass", "Series RLC Bandpass Filter"),
        ("opamp_inverting", "Inverting Op-Amp Stage"),
        ("nmos_common_source", "NMOS Common-Source Operating Point"),
        ("cmos_inverter", "CMOS Inverter (.tran)"),
    ];

    for (id, expected_title_prefix) in circuit_samples {
        let session = load_sample_session(id)?;
        let sch = session
            .document
            .as_schematic()
            .ok_or_else(|| format!("{id}: expected schematic"))?;
        let resolver = session.resolver();
        let palette = LayerPalette::from_preset(PalettePreset::DarkIc);
        let scene = Scene2d::from_schematic_with_resolver(
            sch,
            &palette,
            &SceneOptions::default(),
            &resolver,
            None,
            "",
        );

        let mut title_box: Option<BoundingBox> = None;
        let mut spice_box: Option<BoundingBox> = None;

        for item in &scene.items {
            let DrawItem::Text {
                content,
                pos,
                rot,
                flip,
                font_size,
                ..
            } = item
            else {
                continue;
            };
            let Some(tb) = text_world_bounds(content, *pos, *rot, *flip, *font_size) else {
                continue;
            };
            if content.starts_with(expected_title_prefix) {
                title_box = BoundingBox::union_opt(title_box, Some(tb));
            } else if content == "SPICE" || content.starts_with('.') {
                spice_box = BoundingBox::union_opt(spice_box, Some(tb));
            }
        }

        let title = title_box.ok_or_else(|| format!("{id}: missing title text in Scene2d"))?;
        let spice = spice_box.ok_or_else(|| format!("{id}: missing SPICE directive in Scene2d"))?;

        assert!(
            !title.intersects(&spice),
            "{id}: title {title:?} overlaps SPICE directive {spice:?}"
        );
        let vertical_gap = spice.min.y - title.max.y;
        assert!(
            vertical_gap >= 8.0,
            "{id}: title bottom ({}) is too close to SPICE directive top ({}) (gap = {vertical_gap:.2})",
            title.max.y,
            spice.min.y
        );
    }

    Ok(())
}
