// SPDX-License-Identifier: GPL-3.0-or-later
use super::test_fixtures::{MockSimBackend, sample_ascii_multiplot};
use super::*;
use lunarschem_sim::SimRequest;

#[test]
fn sim_run_tracks_stale_without_mutating_history_and_reports_config()
-> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    let cfg_before = s.execute("sim.config.get", &Value::Null)?;
    assert_eq!(
        cfg_before.get("has_backend").and_then(Value::as_bool),
        Some(false)
    );
    assert_eq!(
        cfg_before.get("has_results").and_then(Value::as_bool),
        Some(false)
    );

    s.set_sim_backend(Some(Box::new(MockSimBackend {
        raw: sample_ascii_multiplot().into_bytes(),
    })));

    let initial_hist_len = s.history().len();
    let initial_doc_rev = s.document_revision();

    let cfg_after = s.execute("sim.config.set", &json!({ "mode": "op" }))?;
    assert_eq!(
        cfg_after.get("backend_name").and_then(Value::as_str),
        Some("mock-spice")
    );

    let run_res = s.execute(
        "sim.run",
        &json!({ "deck": "* direct\nV1 in 0 1\n.op\n.end\n" }),
    )?;
    assert_eq!(run_res.get("stale").and_then(Value::as_bool), Some(false));
    assert_eq!(s.history().len(), initial_hist_len);
    assert_eq!(s.document_revision(), initial_doc_rev);
    assert!(!s.is_sim_stale());
    assert_eq!(
        s.sim_last_raw_bytes(),
        Some(sample_ascii_multiplot().as_bytes())
    );
    assert!(s.sim_last_deck().is_some_and(|d| d.contains("V1 in 0 1")));
    assert_eq!(s.sim_last_log(), Some("Mock ngspice ok"));

    // Editing the schematic flips `stale` to `true` without clearing the waveform.
    s.execute("sch.wire.add", &json!({ "a": [0, 0], "b": [100, 0] }))?;
    assert!(s.is_sim_stale());
    let sigs = s.execute("sim.signals", &Value::Null)?;
    assert_eq!(sigs.get("stale").and_then(Value::as_bool), Some(true));

    s.execute("sim.clear", &Value::Null)?;
    assert!(s.sim_dataset().is_none());
    assert!(s.sim_last_raw_bytes().is_none());
    assert!(s.sim_last_deck().is_none());
    assert!(s.sim_last_log().is_none());
    Ok(())
}

#[test]
fn project_sim_config_and_osdi_libs_propagate_to_prepare_and_sim_request()
-> Result<(), Box<dyn std::error::Error>> {
    use lunarschem_sim::{SimBackend, SimOutput};

    #[derive(Debug)]
    struct CaptureSpiceInitBackend {
        seen: std::sync::Arc<std::sync::Mutex<Option<Option<String>>>>,
        raw: Vec<u8>,
    }
    impl SimBackend for CaptureSpiceInitBackend {
        fn name(&self) -> &'static str {
            "capture"
        }
        fn run(&self, request: &SimRequest) -> Result<SimOutput, SimError> {
            if let Ok(mut guard) = self.seen.lock() {
                *guard = Some(request.spiceinit.clone());
            }
            Ok(SimOutput {
                raw_bytes: self.raw.clone(),
                log: "ok".to_owned(),
                exit_code: 0,
                duration_ms: 1,
                simulator_version: Some("capture".to_owned()),
                digital_vcd: None,
            })
        }
    }

    let mut s = Session::new();
    let captured = std::sync::Arc::new(std::sync::Mutex::new(None));
    s.set_sim_backend(Some(Box::new(CaptureSpiceInitBackend {
        seen: std::sync::Arc::clone(&captured),
        raw: sample_ascii_multiplot().into_bytes(),
    })));

    s.execute(
        "project.config.load_toml",
        &json!({
            "text": "[sim]\nextra_options = [\"set ngbehavior=hsa\", \"option klu\"]\nosdi_libs = [\"/pdk/ihp/psp103.osdi\"]\n"
        }),
    )?;

    let prepared = s.execute(
        "sim.prepare",
        &json!({ "deck": "* test\nV1 in 0 1\n.op\n.end\n" }),
    )?;
    let native_init = prepared
        .get("spiceinit")
        .and_then(Value::as_str)
        .unwrap_or("");
    let wasm_init = prepared
        .get("spiceinit_wasm")
        .and_then(Value::as_str)
        .unwrap_or("");
    assert!(native_init.contains("set ngbehavior=hsa"));
    assert!(native_init.contains("option klu"));
    assert!(native_init.contains("osdi /pdk/ihp/psp103.osdi"));
    assert!(wasm_init.contains("set ngbehavior=hsa"));
    assert!(!wasm_init.contains("osdi"));
    assert!(prepared["diagnostics"].to_string().contains("OSDI"));

    s.execute(
        "sim.run",
        &json!({ "deck": "* test\nV1 in 0 1\n.op\n.end\n" }),
    )?;
    let seen = captured
        .lock()
        .map_err(|_| "lock poisoned")?
        .clone()
        .flatten()
        .unwrap_or_default();
    assert!(seen.contains("osdi /pdk/ihp/psp103.osdi"));
    Ok(())
}

#[test]
fn sim_load_raw_parses_base64_and_samples_waveform() -> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    let raw = sample_ascii_multiplot();
    let b64 = base64::encode(raw.as_bytes());
    s.execute(
        "sim.load_raw",
        &json!({ "raw_base64": b64, "log": "loaded raw" }),
    )?;
    assert_eq!(s.sim_last_raw_bytes(), Some(raw.as_bytes()));
    assert_eq!(s.sim_last_log(), Some("loaded raw"));
    let pt = s.execute(
        "sim.sample",
        &json!({ "plot": 1, "signal": "out", "x": 100000.0 }),
    )?;
    assert_eq!(pt.get("is_complex").and_then(Value::as_bool), Some(true));
    let re = pt.get("re").and_then(Value::as_f64).ok_or("missing re")?;
    assert!((re - 0.5).abs() < 1e-6);
    Ok(())
}

#[test]
fn sim_prepare_resolves_builtin_spice_probe_vsource_arith_and_forwards_diagnostics()
-> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    let sch_text = "\
v {xschem version=3.4.8 file_version=1.2}
G {}
K {}
V {}
S {}
E {}
N 0 -50 0 -30 {lab=IN}
N 0 30 80 30 {lab=OUT}
C {devices/vsource_arith.sym} 0 0 0 0 {name=E5 VOL=temper}
C {devices/spice_probe.sym} 80 30 0 0 {name=p1 attrs=\"\"}
C {missing_part.sym} 120 0 0 0 {name=X9}
";
    s.execute("doc.load", &json!({ "name": "tb.sch", "text": sch_text }))?;

    let prepared = s.execute("sim.prepare", &Value::Null)?;
    let deck = prepared
        .get("deck")
        .and_then(Value::as_str)
        .ok_or("missing deck")?;
    assert!(deck.contains("E5 IN OUT VOL=' temper '"), "deck:\n{deck}");
    assert!(deck.contains(".save v(out)"), "deck:\n{deck}");

    let diags = prepared
        .get("diagnostics")
        .and_then(Value::as_array)
        .ok_or("missing diagnostics")?;
    assert!(
        diags.iter().any(|d| {
            d.get("message")
                .and_then(Value::as_str)
                .is_some_and(|m| m.contains("unresolved symbol `missing_part.sym`"))
        }),
        "expected UnresolvedSymbol in sim.prepare diagnostics: {diags:?}"
    );
    Ok(())
}

/// `wave.load` reads a VCD file and an FST file of the same run into the same digital groups,
/// tells the formats apart by name and by content, refuses data it cannot place, and leaves
/// `sim.load_raw` working beside it.
#[test]
fn a_dump_without_signals_is_told_from_a_damaged_one() {
    let empty = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/digital/no_signals.fst"
    ));
    let counter = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/digital/counter.fst"
    ));
    assert!(crate::is_empty_dump(empty));
    assert!(!crate::is_empty_dump(counter));
    assert!(!crate::is_empty_dump(
        counter.get(..400).unwrap_or_default()
    ));
}

#[test]
fn wave_load_reads_vcd_and_fst_into_the_same_digital_groups()
-> Result<(), Box<dyn std::error::Error>> {
    const VCD: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/digital/counter.vcd"
    ));
    const FST: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/digital/counter.fst"
    ));
    let digital = |summary: &Value| summary["plots"][0]["digital"].clone();

    let mut s = Session::new();
    let vcd = s.execute(
        "wave.load",
        &json!({ "bytes_base64": base64::encode(VCD), "name": "counter.vcd" }),
    )?;
    assert_eq!(vcd["format"], "vcd");
    let groups = digital(&vcd);
    let scopes: Vec<&str> = groups
        .as_array()
        .ok_or("no digital groups")?
        .iter()
        .filter_map(|g| g["scope"].as_str())
        .collect();
    assert_eq!(scopes, ["tb", "tb.dut"]);
    assert!(s.sim_dataset().is_some_and(|d| d.plots.len() == 1));

    // No name: the FST header tells the format. Same run, same groups.
    let fst = s.execute("wave.load", &json!({ "bytes_base64": base64::encode(FST) }))?;
    assert_eq!(fst["format"], "fst");
    assert_eq!(digital(&fst), groups);

    // Appended as a corner, the second file adds a plot labelled with it.
    let both = s.execute(
        "wave.load",
        &json!({ "bytes_base64": base64::encode(VCD), "name": "counter.vcd", "append": true, "corner": "rerun" }),
    )?;
    assert_eq!(both["plots"][1]["corner"], "rerun");

    // Bytes of no known format, and a cut-off FST file, are errors and leave the results alone.
    assert!(s.execute("wave.load", &json!({ "text": "hello" })).is_err());
    let cut = FST.get(..FST.len() / 2).ok_or("short fixture")?;
    assert!(
        s.execute(
            "wave.load",
            &json!({ "bytes_base64": base64::encode(cut), "format": "fst" })
        )
        .is_err()
    );
    assert!(s.sim_dataset().is_some_and(|d| d.plots.len() == 2));

    // `.raw` data still loads through both commands, and only `.raw` bytes are kept for export.
    let raw = sample_ascii_multiplot();
    let by_wave = s.execute("wave.load", &json!({ "text": raw, "name": "multi.raw" }))?;
    assert_eq!(by_wave["format"], "raw");
    s.execute("sim.load_raw", &json!({ "raw_ascii": raw }))?;
    assert!(s.sim_dataset().is_some_and(|d| d.plots.len() > 1));
    Ok(())
}

#[test]
fn includes_outside_the_project_get_a_sharing_warning() -> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    let deck =
        "* t\n.include models/ok.lib\n.include /opt/vendor/board.lib\nV1 in 0 1\n.op\n.end\n";
    let out = s.execute(
        "sim.prepare",
        &json!({ "deck": deck, "project_dir": "/home/me/proj" }),
    )?;
    let warnings: Vec<&str> = out["diagnostics"]
        .as_array()
        .map(|a| a.iter().filter_map(|d| d["message"].as_str()).collect())
        .unwrap_or_default();
    let outside: Vec<&&str> = warnings
        .iter()
        .filter(|m| m.contains("outside the project folder"))
        .collect();
    assert_eq!(outside.len(), 1, "{warnings:?}");
    assert!(outside[0].contains("/opt/vendor/board.lib") && outside[0].contains("shared"));
    Ok(())
}

#[test]
fn builtin_nmos_and_pmos_inverter_simulates_without_manual_model_card()
-> Result<(), Box<dyn std::error::Error>> {
    let backend = lunarschem_sim::NativeNgspiceBackend::default();
    if backend.probe_version().is_err() {
        return Ok(());
    }

    let mut s = Session::new();
    s.set_sim_backend(Some(Box::new(backend)));
    // Build a CMOS inverter using only built-in devices/nmos.sym and devices/pmos.sym.
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/vsource.sym", "pos": [-100.0, 0.0], "name": "Vdd", "props": { "value": "3.3" } }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/gnd.sym", "pos": [-100.0, 30.0], "name": "g1" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/lab_pin.sym", "pos": [-100.0, -30.0], "name": "l1", "props": { "lab": "VDD" } }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/vsource.sym", "pos": [-40.0, 0.0], "name": "Vin", "props": { "value": "3.3" } }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/gnd.sym", "pos": [-40.0, 30.0], "name": "g2" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/lab_pin.sym", "pos": [-40.0, -30.0], "name": "l2", "props": { "lab": "VIN" } }),
    )?;
    // PMOS at (80, -40): s=(100,-70), g=(60,-40), d=(100,-10), b=(100,-40)
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/pmos.sym", "pos": [80.0, -40.0], "name": "M2" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/lab_pin.sym", "pos": [100.0, -70.0], "name": "l3", "props": { "lab": "VDD" } }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/lab_pin.sym", "pos": [100.0, -40.0], "name": "l4", "props": { "lab": "VDD" } }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/lab_pin.sym", "pos": [60.0, -40.0], "name": "l5", "props": { "lab": "VIN" } }),
    )?;
    // NMOS at (80, 40): d=(100,10), g=(60,40), s=(100,70), b=(100,40)
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/nmos.sym", "pos": [80.0, 40.0], "name": "M1" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/lab_pin.sym", "pos": [60.0, 40.0], "name": "l6", "props": { "lab": "VIN" } }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/gnd.sym", "pos": [100.0, 70.0], "name": "g3" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/gnd.sym", "pos": [100.0, 40.0], "name": "g4" }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [100.0, -10.0], "b": [100.0, 10.0], "lab": "VOUT" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/lab_pin.sym", "pos": [100.0, 0.0], "name": "l7", "props": { "lab": "VOUT" } }),
    )?;

    let res = s.execute("sim.run", &json!({ "config": { "mode": "op" } }))?;
    assert_eq!(res["exit_code"], json!(0), "{res:#}");
    let op_hi = s.execute("sim.op.summary", &json!({}))?;
    let vout_hi = op_hi["node_voltages"]
        .as_array()
        .and_then(|n| {
            n.iter().find(|r| {
                r["name"]
                    .as_str()
                    .is_some_and(|k| k.eq_ignore_ascii_case("v(vout)"))
            })
        })
        .and_then(|r| r["value"].as_f64())
        .ok_or("missing v(vout) for high input")?;
    assert!(
        vout_hi < 0.05,
        "expected VOUT ~ 0 V for VIN=3.3 V, got {vout_hi}"
    );

    // Switch Vin to 0 V -> output must pull up to 3.3 V.
    s.execute(
        "sch.prop.set",
        &json!({ "target": { "kind": "instance", "index": 3 }, "key": "value", "value": "0" }),
    )?;
    s.execute("sim.run", &json!({ "config": { "mode": "op" } }))?;
    let op_lo = s.execute("sim.op.summary", &json!({}))?;
    let vout_lo = op_lo["node_voltages"]
        .as_array()
        .and_then(|n| {
            n.iter().find(|r| {
                r["name"]
                    .as_str()
                    .is_some_and(|k| k.eq_ignore_ascii_case("v(vout)"))
            })
        })
        .and_then(|r| r["value"].as_f64())
        .ok_or("missing v(vout) for low input")?;
    assert!(
        vout_lo > 3.25,
        "expected VOUT ~ 3.3 V for VIN=0 V, got {vout_lo}"
    );
    Ok(())
}

/// The voltage doubles its own growth and has no value after 20 ns.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_transient_that_ngspice_breaks_off_is_no_clean_run() -> Result<(), Box<dyn std::error::Error>> {
    let backend = lunarschem_sim::NativeNgspiceBackend::default();
    if backend.probe_version().is_err() {
        return Ok(());
    }
    let mut s = Session::new();
    s.set_sim_backend(Some(Box::new(backend)));
    let lines = "C1 x 0 1n ic=1\nB1 0 x I = 0.05*V(x)*V(x)\nR1 x 0 1g\n.tran 0.1n 100n uic";
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/code_shown.sym", "pos": [0.0, 0.0], "name": "s1", "props": { "value": lines } }),
    )?;
    let res = s.execute("sim.run", &json!({}))?;
    let said = res["diagnostics"].as_array().is_some_and(|list| {
        list.iter().any(|d| {
            d["severity"] == "error"
                && d["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("broke off"))
        })
    });
    assert!(said, "{res:#}");
    assert!(s.sim_dataset().is_some(), "the part that ran stays");
    Ok(())
}
