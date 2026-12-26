// SPDX-License-Identifier: GPL-3.0-or-later
//! Probing on the sheet of a subcircuit: its nets and devices have longer names in the results of
//! the testbench above, and a net at one of its pins has the name of the net outside.

use lunarschem_engine::base64;
use lunarschem_ui_egui::{LunarSchemUi, PlatformRequest, ProbeRequest, SimDelivery};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const STAGE_SYMBOL: &str = "v {xschem version=3.4.8}
K {type=subcircuit
format=\"@name @pinlist @symname\"
template=\"name=x1\"}
B 5 -2.5 -2.5 2.5 2.5 {name=A dir=in}
B 5 97.5 -2.5 102.5 2.5 {name=Y dir=out}
B 5 47.5 47.5 52.5 52.5 {name=VSS dir=inout}
";

/// `OUT` is a net inside, and also one of the testbench.
const STAGE: &str = "v {xschem version=3.4.8}
C {devices/nmos.sym} 0 0 0 0 {name=M1 model=sky130_fd_pr__nfet_01v8 w=1 l=0.15 m=1 spiceprefix=X}
N -60 0 -20 0 {lab=A}
N 20 -30 60 -30 {lab=Y}
N 20 0 20 30 {lab=OUT}
C {devices/ipin.sym} -60 0 0 0 {name=p1 lab=A}
C {devices/opin.sym} 60 -30 0 0 {name=p2 lab=Y}
C {devices/iopin.sym} 60 90 0 0 {name=p3 lab=VSS}
";

const TOP: &str = "v {xschem version=3.4.8}
C {stage.sym} 0 0 0 0 {name=x1}
C {stage.sym} 200 0 0 0 {name=x2}
N -40 0 0 0 {lab=IN}
N 100 0 200 0 {lab=MID}
N 300 0 340 0 {lab=OUT}
N 50 50 50 80 {lab=GND}
N 250 50 250 80 {lab=GND}
";

/// Each signal has a value of its own, so that a badge shows which one was read.
const SIGNALS: [(&str, &str); 7] = [
    ("v(in)", "0.1"),
    ("v(mid)", "0.2"),
    ("v(out)", "0.3"),
    ("v(x1.out)", "0.4"),
    ("v(x2.out)", "0.5"),
    ("i(@m.x1.xm1.msky130_fd_pr__nfet_01v8[id])", "0.6"),
    ("i(@m.x2.xm1.msky130_fd_pr__nfet_01v8[id])", "0.7"),
];

fn raw() -> Vec<u8> {
    let mut text = format!(
        "Title: t\nDate: d\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: {}\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n",
        SIGNALS.len() + 1
    );
    for (i, (name, _)) in SIGNALS.iter().enumerate() {
        let kind = if name.starts_with('v') {
            "voltage"
        } else {
            "current"
        };
        text.push_str(&format!("\t{}\t{name}\t{kind}\n", i + 1));
    }
    text.push_str("Values:\n");
    for (point, time) in ["0.0", "1.0e-3"].iter().enumerate() {
        text.push_str(&format!("{point}\t{time}\n"));
        for (_, value) in SIGNALS {
            text.push_str(&format!("\t{value}\n"));
        }
    }
    text.into_bytes()
}

fn testbench() -> Result<LunarSchemUi, Box<dyn std::error::Error>> {
    let mut app = LunarSchemUi::new();
    for (id, name, text) in [
        ("lib.register_symbol", "stage.sym", STAGE_SYMBOL),
        ("lib.register_schematic", "stage.sch", STAGE),
        ("doc.load", "two.sch", TOP),
    ] {
        app.session
            .execute(id, &json!({ "name": name, "text": text }))?;
    }
    app.sync_from_revision();
    Ok(app)
}

fn simulated() -> Result<LunarSchemUi, Box<dyn std::error::Error>> {
    let mut app = testbench()?;
    app.session.execute(
        "sim.load_raw",
        &json!({ "raw_base64": base64::encode(&raw()) }),
    )?;
    Ok(app)
}

fn open(app: &mut LunarSchemUi, block: &str) -> TestResult {
    app.descend_hierarchy(block)?;
    app.sync_from_revision();
    Ok(())
}

/// The expression and label of every trace.
fn traces(app: &LunarSchemUi) -> Vec<(String, String)> {
    let panes = app.waveform_ui.panes.iter();
    panes
        .flat_map(|p| &p.traces)
        .map(|t| (t.expr.clone(), t.label.clone().unwrap_or_default()))
        .collect()
}

fn probe(app: &mut LunarSchemUi, request: ProbeRequest) -> Vec<(String, String)> {
    app.waveform_ui.panes.clear();
    app.waveform_ui.active_pane_idx = None;
    app.handle_probe_request(request);
    traces(app)
}

fn voltage(app: &mut LunarSchemUi, net: &str) -> Vec<String> {
    let net = net.to_owned();
    let new_pane = false;
    let found = probe(app, ProbeRequest::Voltage { net, new_pane });
    found.into_iter().map(|(expr, _)| expr).collect()
}

#[test]
fn a_net_inside_is_the_one_of_the_block_that_is_open() -> TestResult {
    let mut app = simulated()?;
    assert_eq!(voltage(&mut app, "OUT"), ["v(out)"]);
    open(&mut app, "x1")?;
    assert_eq!(voltage(&mut app, "OUT"), ["v(x1.out)"]);
    app.ascend_hierarchy()?;
    open(&mut app, "x2")?;
    assert_eq!(voltage(&mut app, "OUT"), ["v(x2.out)"]);
    Ok(())
}

#[test]
fn a_net_at_a_pin_is_the_net_outside() -> TestResult {
    let mut app = simulated()?;
    open(&mut app, "x1")?;
    assert_eq!(voltage(&mut app, "A"), ["v(in)"]);
    assert_eq!(voltage(&mut app, "Y"), ["v(mid)"]);
    app.ascend_hierarchy()?;
    open(&mut app, "x2")?;
    assert_eq!(voltage(&mut app, "A"), ["v(mid)"]);
    assert_eq!(voltage(&mut app, "Y"), ["v(out)"]);
    // The net clicked on stays marked on the sheet under its own name.
    assert_eq!(app.selected_net.as_deref(), Some("Y"));
    Ok(())
}

#[test]
fn ground_outside_is_ground_inside() -> TestResult {
    let mut app = simulated()?;
    open(&mut app, "x1")?;
    assert!(voltage(&mut app, "VSS").is_empty());
    let why = app.last_error().unwrap_or_default().to_owned();
    assert!(why.contains("ground"), "{why}");
    Ok(())
}

#[test]
fn a_net_that_was_not_saved_is_not_taken_from_another_sheet() -> TestResult {
    let mut app = simulated()?;
    open(&mut app, "x1")?;
    // `MID` is a net of the testbench, not of this sheet.
    assert!(voltage(&mut app, "MID").is_empty());
    let why = app.last_error().unwrap_or_default().to_owned();
    assert!(why.contains("x1.MID"), "{why}");
    Ok(())
}

#[test]
fn differences_currents_and_power_are_of_the_open_block() -> TestResult {
    let mut app = simulated()?;
    open(&mut app, "x2")?;
    let new_pane = false;
    let difference = ProbeRequest::Differential {
        net_a: "A".to_owned(),
        net_b: "OUT".to_owned(),
        new_pane,
    };
    let current = ProbeRequest::Current {
        expr: "i(M1:D)".to_owned(),
        label: "I(M1:D)".to_owned(),
        new_pane,
    };
    let power = ProbeRequest::Power {
        expr: "v(Y) * i(M1:D)".to_owned(),
        label: "P(M1)".to_owned(),
        new_pane,
    };
    let saved = "i(@m.x2.xm1.msky130_fd_pr__nfet_01v8[id])";
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(
        probe(&mut app, difference),
        [pair("v(MID) - v(x2.OUT)", "V(MID, x2.OUT)")]
    );
    assert_eq!(probe(&mut app, current), [pair(saved, "I(x2.M1:D)")]);
    assert_eq!(
        probe(&mut app, power),
        [pair(&format!("v(OUT) * {saved}"), "P(x2.M1)")]
    );
    Ok(())
}

#[test]
fn voltages_on_the_sheet_are_of_the_open_block() -> TestResult {
    let mut app = simulated()?;
    let read = |app: &mut LunarSchemUi, net: &str| {
        let badges = app.compute_op_badges();
        badges.iter().find(|b| b.net == net).map(|b| b.voltage)
    };
    assert_eq!(read(&mut app, "OUT"), Some(0.3));
    open(&mut app, "x1")?;
    assert_eq!(read(&mut app, "OUT"), Some(0.4));
    assert_eq!(read(&mut app, "A"), Some(0.1));
    app.ascend_hierarchy()?;
    open(&mut app, "x2")?;
    assert_eq!(read(&mut app, "OUT"), Some(0.5));
    assert_eq!(read(&mut app, "A"), Some(0.2));
    Ok(())
}

fn finish_run(app: &mut LunarSchemUi) -> TestResult {
    let run = app
        .drain_platform_requests()
        .into_iter()
        .find_map(|r| match r {
            PlatformRequest::RunSimulation { run_id, tab_id, .. } => Some((run_id, tab_id)),
            _ => None,
        });
    let (run_id, tab_id) = run.ok_or("nothing was run")?;
    app.deliver_sim_result(
        run_id,
        tab_id,
        Ok(SimDelivery {
            raw_bytes: raw(),
            ..SimDelivery::default()
        }),
    );
    Ok(())
}

#[test]
fn a_block_opened_during_the_run_still_gets_its_own_signals() -> TestResult {
    let mut app = testbench()?;
    app.trigger_run_sim_direct();
    // Asked for on the top sheet, and answered when another is open.
    app.probe_net("OUT", false);
    open(&mut app, "x1")?;
    finish_run(&mut app)?;
    let found: Vec<_> = traces(&app).into_iter().map(|(expr, _)| expr).collect();
    assert!(found.contains(&"v(out)".to_owned()), "{found:?}");
    assert!(!found.contains(&"v(x1.out)".to_owned()), "{found:?}");
    assert_eq!(voltage(&mut app, "OUT"), ["v(x1.out)"]);
    assert!(!app.session.is_sim_stale());
    let _: Value = app.session.execute("hier.ascend", &Value::Null)?;
    assert!(!app.session.is_sim_stale());
    Ok(())
}
