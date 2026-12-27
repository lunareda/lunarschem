// SPDX-License-Identifier: GPL-3.0-or-later
//! `lunarschem-cli pex`: extract the wires of a layout, and simulate a testbench with and without them.

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use lunarschem_engine::{Session, base64};
use lunarschem_sim::{MAX_TIMEOUT_MS as MAX_SIM_TIMEOUT_MS, NativeNgspiceBackend};
use serde_json::{Map, Value, json};

use crate::assets::{infer_render_format, write_file_with_dirs};
use crate::flags::Flags;
use crate::lvs_cmd::open_schematic;
use crate::verify_cmd::{
    common, failure, finish, list, new_session, print_json, print_problems, text, write_log,
};

/// Largest SPICE testbench read.
const MAX_DECK: u64 = 64 * 1024 * 1024;

pub(crate) fn run_pex(args: &[String]) -> ExitCode {
    finish(pex(args))
}

fn pex(args: &[String]) -> Result<bool, String> {
    let flags = Flags::parse(
        args,
        &[
            "cell",
            "output",
            "testbench",
            "tran",
            "signals",
            "plot",
            "port",
            "pdk",
            "pdk-root",
            "lib",
            "rcfile",
            "timeout",
            "log",
        ],
        &["resistance", "no-connection-check", "json"],
    )?;
    let [layout] = flags.positional.as_slice() else {
        return Err("pass one layout file (.gds or .mag)".to_owned());
    };
    let mut params = common(&flags)?;
    params.insert("layout".to_owned(), Value::from(layout.as_str()));
    params.insert("resistance".to_owned(), json!(flags.has("resistance")));
    let check = !flags.has("no-connection-check");
    params.insert("check_connections".to_owned(), json!(check));

    let (session, report) = match flags.one("testbench") {
        Some(testbench) => simulate(&flags, testbench, params)?,
        None => {
            for flag in ["tran", "signals", "plot", "port"] {
                if flags.one(flag).is_some() {
                    return Err(format!("`--{flag}` needs a `--testbench`"));
                }
            }
            let mut session =
                new_session(params.get("layout").and_then(Value::as_str).unwrap_or(""))?;
            let report = session
                .execute("verify.pex.extract", &Value::Object(params))
                .map_err(|e| failure(&e))?;
            (session, report)
        }
    };
    write_log(&session, &flags)?;
    let complete = report.get("complete").and_then(Value::as_bool) == Some(true);
    // A netlist with parts missing is not written where somebody would simulate it.
    if complete && let Some(out) = flags.one("output") {
        let netlist = session.layout_netlist().unwrap_or_default();
        write_file_with_dirs(Path::new(out), netlist.as_bytes())?;
    }
    if flags.has("json") {
        print_json(&report)?;
    } else {
        print_report(&report, complete);
    }
    if complete {
        Ok(true)
    } else {
        Err("the extraction is not complete".to_owned())
    }
}

fn simulate(
    flags: &Flags,
    testbench: &str,
    mut params: Map<String, Value>,
) -> Result<(Session, Value), String> {
    // A SPICE testbench is given as text, a schematic is opened.
    let mut opened = Map::new();
    let mut session = open_schematic(flags, testbench, &mut opened)?;
    if opened.contains_key("schematic_netlist") {
        let size = fs::metadata(testbench)
            .map_err(|e| format!("cannot read {testbench}: {e}"))?
            .len();
        if size > MAX_DECK {
            return Err(format!("{testbench} is too large"));
        }
        let deck = fs::read(testbench).map_err(|e| format!("cannot read {testbench}: {e}"))?;
        params.insert(
            "deck".to_owned(),
            Value::from(String::from_utf8_lossy(&deck).into_owned()),
        );
    }
    if let Some(dir) = Path::new(testbench)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    {
        params.insert("working_dir".to_owned(), json!(dir.display().to_string()));
    }
    let mut config = Map::new();
    if let Some(tran) = flags.one("tran") {
        let (step, stop) = tran
            .split_once(',')
            .ok_or("`--tran` needs step,stop such as 10p,20n")?;
        config.insert("mode".to_owned(), json!("tran"));
        config.insert("tran".to_owned(), json!({ "step": step, "stop": stop }));
    }
    // `--timeout` also limits each of the two simulation runs, up to the
    // simulator's own ceiling.
    if let Some(seconds) = flags.number("timeout")?.filter(|s| *s > 0.0) {
        let ms = (seconds * 1_000.0).clamp(100.0, MAX_SIM_TIMEOUT_MS as f64) as u64;
        config.insert("timeout_ms".to_owned(), json!(ms));
    }
    if !config.is_empty() {
        params.insert("config".to_owned(), Value::Object(config));
    }
    let mut ports = Map::new();
    for pair in flags.all("port") {
        let (layout, schematic) = pair
            .split_once('=')
            .ok_or("`--port` needs layout=schematic")?;
        ports.insert(layout.to_owned(), Value::from(schematic));
    }
    params.insert("port_map".to_owned(), Value::Object(ports));

    session.set_sim_backend(Some(Box::new(NativeNgspiceBackend::default())));
    let mut report = session
        .execute("verify.pex.simulate", &Value::Object(params))
        .map_err(|e| failure(&e))?;
    let signals: Vec<&str> = flags
        .one("signals")
        .map(|s| s.split(',').map(str::trim).collect())
        .unwrap_or_default();
    if session.sim_dataset().is_some() {
        let mut measured = Vec::new();
        for signal in &signals {
            measured.push(measure(&mut session, signal)?);
        }
        if let Some(obj) = report.as_object_mut() {
            obj.insert("measurements".to_owned(), Value::Array(measured));
        }
    }
    if let Some(out) = flags.one("plot")
        && session.sim_dataset().is_some()
    {
        let out = Path::new(out);
        let mut plot = json!({
            "format": infer_render_format(out),
            "corners": ["schematic", "layout"],
        });
        if !signals.is_empty()
            && let Some(obj) = plot.as_object_mut()
        {
            obj.insert("signals".to_owned(), json!(signals));
        }
        let picture = session
            .execute("sim.plot.render", &plot)
            .map_err(|e| e.to_string())?;
        let bytes = match picture.get("svg").and_then(Value::as_str) {
            Some(svg) => svg.as_bytes().to_vec(),
            None => base64::decode(text(&picture, "png_base64"))?,
        };
        write_file_with_dirs(out, &bytes)?;
    }
    Ok((session, report))
}

/// Minimum, maximum and the rising edges through the middle of the schematic's range.
fn measure(session: &mut Session, signal: &str) -> Result<Value, String> {
    let mut params = json!({ "signal": signal, "all_corners": true, "edge": "rising" });
    let first = session
        .execute("sim.measure", &params)
        .map_err(|e| e.to_string())?;
    let stat = |key: &str| {
        first
            .pointer(&format!("/stats/{key}"))
            .and_then(Value::as_f64)
    };
    if let (Some(min), Some(max), Some(obj)) = (stat("min"), stat("max"), params.as_object_mut()) {
        obj.insert("threshold".to_owned(), json!((min + max) / 2.0));
    }
    let measured = session
        .execute("sim.measure", &params)
        .map_err(|e| e.to_string())?;
    let runs: Vec<Value> = list(&measured, "corners")
        .map(|run| {
            let edges: Vec<f64> = run
                .get("crossings")
                .and_then(Value::as_array)
                .map(|c| c.iter().filter_map(Value::as_f64).collect())
                .unwrap_or_default();
            // The first periods may still be settling.
            let period = match edges.as_slice() {
                [.., a, b] => Some(b - a),
                _ => None,
            };
            json!({
                "run": run.get("corner"),
                "min": run.pointer("/stats/min"),
                "max": run.pointer("/stats/max"),
                "first_rise": edges.first(),
                "last_period": period,
            })
        })
        .collect();
    Ok(json!({ "signal": signal, "unit": measured.get("unit"), "runs": runs }))
}

fn print_report(report: &Value, complete: bool) {
    let n = |key: &str| report.get(key).and_then(Value::as_u64).unwrap_or(0);
    println!(
        "PEX {}: cell {}, {} devices, {} capacitors ({:.2} fF together), {} resistors",
        if complete { "done" } else { "NOT COMPLETE" },
        text(report, "cell"),
        n("devices"),
        n("capacitors"),
        report
            .get("total_capacitance_ff")
            .and_then(Value::as_f64)
            .unwrap_or(0.0),
        n("resistors"),
    );
    for run in list(report, "runs") {
        println!(
            "  simulated with the {} in {} ms",
            text(run, "run"),
            run.get("duration_ms").and_then(Value::as_u64).unwrap_or(0)
        );
    }
    for m in list(report, "measurements") {
        println!("  {}:", text(m, "signal"));
        for run in list(m, "runs") {
            let value = |key: &str| {
                run.get(key)
                    .and_then(Value::as_f64)
                    .map_or_else(|| "-".to_owned(), |v| format!("{v:.4e}"))
            };
            println!(
                "    {:<10} min {}  max {}  first rise {}  last period {}",
                text(run, "run"),
                value("min"),
                value("max"),
                value("first_rise"),
                value("last_period"),
            );
        }
    }
    for d in list(report, "diagnostics") {
        eprintln!("note: {}", text(d, "message"));
    }
    print_problems(report);
}
