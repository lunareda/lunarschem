// SPDX-License-Identifier: GPL-3.0-or-later
use ferroschem_sim::{NativeNgspiceBackend, SimBackend, SimRequest};
use serde_json::{Value, json};

use ferroschem_engine::{EngineError, Session};

#[test]
fn presets_and_validate_commands_cover_categories_and_reject_unsafe_exprs()
-> Result<(), EngineError> {
    let mut s = Session::new();
    let all = s.execute("sim.behavioral.presets", &json!({}))?;
    let presets = all["presets"]
        .as_array()
        .ok_or_else(|| EngineError::InvalidParams("expected presets array".into()))?;
    assert!(presets.len() >= 8);
    let symbols = all["symbols"]
        .as_array()
        .ok_or_else(|| EngineError::InvalidParams("expected symbols array".into()))?;
    assert_eq!(symbols.len(), 4);

    let filtered = s.execute(
        "sim.behavioral.presets",
        &json!({ "category": "Nonlinear" }),
    )?;
    let filtered_presets = filtered["presets"]
        .as_array()
        .ok_or_else(|| EngineError::InvalidParams("expected filtered presets array".into()))?;
    assert!(filtered_presets.len() >= 2);
    assert!(
        filtered_presets
            .iter()
            .all(|p| p["category"] == json!("Nonlinear"))
    );

    let ok = s.execute(
        "sim.behavioral.validate",
        &json!({ "expr": "V = {gain} * V(inp, inm)" }),
    )?;
    assert_eq!(ok["valid"], json!(true));
    assert_eq!(ok["kind"], json!("voltage"));
    assert_eq!(ok["referenced_nodes"], json!(["inm", "inp"]));
    assert_eq!(ok["referenced_params"], json!(["gain"]));

    let bad = s.execute("sim.behavioral.validate", &json!({ "expr": "V = `id`" }))?;
    assert_eq!(bad["valid"], json!(false));
    Ok(())
}

#[test]
fn behavioral_place_places_preset_supports_undo_and_rejects_unsafe_func() -> Result<(), EngineError>
{
    let mut s = Session::new();
    let placed = s.execute(
        "sim.behavioral.place",
        &json!({
            "pos": [80.0, 40.0],
            "preset": "soft_limiter",
            "name": "BLIM"
        }),
    )?;
    assert_eq!(placed["symbol"], json!("devices/bsource.sym"));
    assert_eq!(placed["name"], json!("BLIM"));

    let spice = s.execute("netlist.spice", &json!({ "top_name": "beh_test" }))?;
    let deck = spice["spice"].as_str().unwrap_or("");
    assert!(deck.contains("BLIM"), "missing BLIM in:\n{deck}");
    assert!(
        deck.contains("tanh(10 * V(inp, inm))"),
        "missing func in:\n{deck}"
    );

    s.execute("edit.undo", &Value::Null)?;
    let after_undo = s.execute("doc.instances", &Value::Null)?;
    assert_eq!(after_undo.as_array().map_or(99, Vec::len), 0);

    let err = s.execute(
        "sim.behavioral.place",
        &json!({
            "pos": [0.0, 0.0],
            "func": "V = 1\n.control\nshell id\n.endc"
        }),
    );
    assert!(matches!(err, Err(EngineError::InvalidParams(_))));

    let bad_param = s.execute(
        "sim.behavioral.place",
        &json!({
            "pos": [0.0, 0.0],
            "symbol": "devices/bsource_diff.sym",
            "props": { "gain": "`whoami`" }
        }),
    );
    assert!(matches!(bad_param, Err(EngineError::InvalidParams(_))));
    Ok(())
}

#[test]
fn multipin_behavioral_blocks_netlist_and_optionally_simulate_in_ngspice()
-> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    // Differential amplifier driving OUTP/OUTM and ideal comparator sensing INP/0.
    s.execute(
        "sim.behavioral.place",
        &json!({
            "pos": [120.0, 0.0],
            "symbol": "devices/bsource_diff.sym",
            "name": "BDIFF",
            "props": { "gain": "10" }
        }),
    )?;
    s.execute(
        "sim.behavioral.place",
        &json!({
            "pos": [280.0, 0.0],
            "symbol": "devices/comparator_ideal.sym",
            "name": "BCMP",
            "props": { "vlow": "0", "vhigh": "3.3", "gain": "100" }
        }),
    )?;
    s.execute(
        "sim.behavioral.place",
        &json!({
            "pos": [440.0, 0.0],
            "symbol": "devices/bsource_limiter.sym",
            "name": "BLIM",
            "props": { "vcm": "1.65", "vswing": "1.65", "gain": "5" }
        }),
    )?;

    // Wire pins of BDIFF: inp=(-40,-20)->(80,-20), inm=(-40,20)->(80,20),
    // outp=(40,-20)->(160,-20), outm=(40,20)->(160,20)
    s.execute(
        "sch.wire.add",
        &json!({ "a": [40.0, -20.0], "b": [80.0, -20.0], "lab": "INP" }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [40.0, 20.0], "b": [80.0, 20.0], "lab": "0" }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [160.0, -20.0], "b": [200.0, -20.0], "lab": "DIFF_OUT" }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [160.0, 20.0], "b": [200.0, 20.0], "lab": "0" }),
    )?;
    // BCMP at (280,0): inp=(240,-20), inm=(240,20), out=(320,0)
    s.execute(
        "sch.wire.add",
        &json!({ "a": [220.0, -20.0], "b": [240.0, -20.0], "lab": "INP" }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [220.0, 20.0], "b": [240.0, 20.0], "lab": "0" }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [320.0, 0.0], "b": [360.0, 0.0], "lab": "CMP_OUT" }),
    )?;
    // BLIM at (440,0): in=(400,0), out=(480,0), ref=(440,30)
    s.execute(
        "sch.wire.add",
        &json!({ "a": [380.0, 0.0], "b": [400.0, 0.0], "lab": "INP" }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [480.0, 0.0], "b": [520.0, 0.0], "lab": "LIM_OUT" }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [440.0, 30.0], "b": [440.0, 60.0], "lab": "0" }),
    )?;

    // Drive INP = 0.25V with a voltage source so ngspice can solve OP.
    s.execute(
        "sch.instance.place",
        &json!({
            "symbol": "devices/vsource.sym",
            "pos": [0.0, 0.0],
            "props": { "name": "V1", "value": "0.25" }
        }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [0.0, -30.0], "b": [0.0, -40.0], "lab": "INP" }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [0.0, 30.0], "b": [0.0, 40.0], "lab": "0" }),
    )?;

    let prepared = s.execute("sim.prepare", &json!({ "top_name": "beh_multipin" }))?;
    let deck = prepared["deck"].as_str().ok_or("missing deck")?;
    assert!(
        deck.contains("BDIFF DIFF_OUT 0 V=(10)*V(INP,0)"),
        "unexpected deck:\n{deck}"
    );
    assert!(
        deck.contains("BCMP CMP_OUT 0 V=(0)+((3.3)-(0))*(0.5+0.5*tanh((100)*(V(INP)-V(0))))"),
        "unexpected deck:\n{deck}"
    );
    assert!(
        deck.contains("BLIM LIM_OUT 0 V=(1.65)+(1.65)*tanh((5)*V(INP,0))"),
        "unexpected deck:\n{deck}"
    );

    let backend = NativeNgspiceBackend::default();
    if backend.probe_version().is_ok() {
        let out = backend.run(&SimRequest {
            deck: deck.to_owned(),
            timeout_ms: 5_000,
            working_dir: None,
            extra_files: Vec::new(),
            cosim: Default::default(),
            spiceinit: None,
        })?;
        let ds = ferroschem_sim::parse_raw_bytes(&out.raw_bytes)?;
        let plot = ds.plots.first().ok_or("missing OP plot")?;
        let diff_v = plot
            .signals
            .iter()
            .find(|sig| sig.name.eq_ignore_ascii_case("v(diff_out)"))
            .and_then(|s| s.data.real_at(0));
        let cmp_v = plot
            .signals
            .iter()
            .find(|sig| sig.name.eq_ignore_ascii_case("v(cmp_out)"))
            .and_then(|s| s.data.real_at(0));
        assert!(
            (diff_v.unwrap_or(0.0) - 2.5).abs() < 1e-6,
            "diff_v={diff_v:?}"
        );
        assert!((cmp_v.unwrap_or(0.0) - 3.3).abs() < 1e-3, "cmp_v={cmp_v:?}");
    }
    Ok(())
}
