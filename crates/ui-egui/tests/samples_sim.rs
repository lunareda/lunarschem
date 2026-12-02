// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end simulation verification for all built-in ready-to-simulate samples.

#![cfg(not(target_arch = "wasm32"))]

use ferroschem_engine::Session;
use ferroschem_sim::NativeNgspiceBackend;
use ferroschem_ui_egui::builtin_samples;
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
    let mut div = load_sample_session("divider_fsch")?;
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

    Ok(())
}
