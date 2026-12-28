// SPDX-License-Identifier: GPL-3.0-or-later
//! `lunarschem-cli list` shows the workspace's testbenches, corners and members;
//! `lunarschem-cli test` simulates each testbench at its corners and checks every limit,
//! with a non-zero exit when one fails, so a build service can run it.
//!
//! A limit names a signal, and passes when all of the signal's values over the run stay
//! within `min` and `max` (for an AC run, its magnitude in dB). A limit may also name one
//! of the schematic's own `.meas` results, which passes when that value is within them;
//! a measurement that failed fails its limit.

use std::path::Path;
use std::process::ExitCode;

use lunarschem_engine::Circuit;
use lunarschem_script::{CornerConfig, LoadedWorkspace, TestbenchConfig};
use lunarschem_sim::CornerSpec;
use serde_json::{Value, json};

use super::{open, print_json};
use crate::flags::Flags;
use crate::simulate::sim::layouts::circuit;
use crate::simulate::sim::{incomplete_run, parse_sim_args, run_and_measure};

pub(crate) fn run_list(args: &[String]) -> Result<(), String> {
    let flags = Flags::parse(args, &[], &["json"])?;
    let (_, ws) = open()?;
    let m = &ws.merged;
    if flags.has("json") {
        return print_json(&json!({
            "name": ws.name(),
            "root": ws.root,
            "testbenches": m.testbenches,
            "corners": m.corners,
            "members": ws.member_dirs(),
        }));
    }
    println!("workspace `{}` in {}", ws.name(), ws.root);
    if m.testbenches.is_empty() {
        println!("no testbenches (add a [testbenches.<name>] section)");
    }
    for (name, tb) in &m.testbenches {
        let corners = if tb.corners.is_empty() {
            String::new()
        } else {
            format!("  corners: {}", tb.corners.join(", "))
        };
        println!(
            "  test {name}: {} ({}){corners}, {} limit(s)",
            tb.file,
            tb.analysis
                .as_deref()
                .unwrap_or("analysis from the schematic"),
            tb.limits.len()
        );
    }
    for (name, c) in &m.corners {
        println!(
            "  corner {name}: lib {} temperature {} supply {}",
            c.lib.as_deref().unwrap_or("-"),
            c.temperature.as_deref().unwrap_or("-"),
            c.supply.as_deref().unwrap_or("-")
        );
    }
    for member in ws.member_dirs() {
        println!("  member {member}");
    }
    Ok(())
}

pub(crate) fn run_test(args: &[String]) -> Result<ExitCode, String> {
    let flags = Flags::parse(args, &["corner", "timeout", "circuit"], &["json"])?;
    let asked = flags.one("circuit").map(circuit).transpose()?;
    let (_, ws) = open()?;
    let wanted = &flags.positional;
    let picked: Vec<(&String, &TestbenchConfig)> = ws
        .merged
        .testbenches
        .iter()
        .filter(|(name, _)| wanted.is_empty() || wanted.contains(name))
        .collect();
    if let Some(missing) = wanted
        .iter()
        .find(|w| !ws.merged.testbenches.contains_key(*w))
    {
        return Err(format!("no testbench named `{missing}`"));
    }
    if picked.is_empty() {
        println!("no testbenches to run");
        return Ok(ExitCode::SUCCESS);
    }
    let mut results = Vec::new();
    let mut failed = 0usize;
    let (corner, timeout) = (flags.one("corner"), flags.one("timeout"));
    let outcomes =
        lunarschem_sim::run_each(&picked, |(_, tb)| run_one(&ws, tb, corner, timeout, asked));
    for ((name, _), outcome) in picked.into_iter().zip(outcomes) {
        let (pass, value) = match outcome {
            Ok(checks) => {
                let pass = checks.iter().all(|c| c["pass"] == true);
                (
                    pass,
                    json!({ "testbench": name, "pass": pass, "checks": checks }),
                )
            }
            Err(error) => (
                false,
                json!({ "testbench": name, "pass": false, "error": error }),
            ),
        };
        if !pass {
            failed += 1;
        }
        if !flags.has("json") {
            print_result(&value);
        }
        results.push(value);
    }
    if flags.has("json") {
        print_json(
            &json!({ "passed": results.len() - failed, "failed": failed, "results": results }),
        )?;
    } else {
        println!("{} passed, {failed} failed", results.len() - failed);
    }
    Ok(if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn print_result(value: &Value) {
    let name = value["testbench"].as_str().unwrap_or("");
    if let Some(error) = value["error"].as_str() {
        println!("FAIL {name}: {error}");
        return;
    }
    let mark = if value["pass"] == true {
        "ok  "
    } else {
        "FAIL"
    };
    println!("{mark} {name}");
    for c in value["checks"].as_array().into_iter().flatten() {
        let corner = c["corner"]
            .as_str()
            .map(|s| format!(" [{s}]"))
            .unwrap_or_default();
        let mark = if c["pass"] == true { "ok  " } else { "FAIL" };
        if c["source"] == "meas" {
            let value = c["value"]
                .as_f64()
                .map_or_else(|| "failed".to_owned(), |_| number(&c["value"]));
            println!(
                "     {mark} {}{corner}: {value} (limits {} to {})",
                c["signal"].as_str().unwrap_or(""),
                number(&c["limit_min"]),
                number(&c["limit_max"])
            );
            continue;
        }
        println!(
            "     {mark} {}{corner}: min {} max {} (limits {} to {})",
            c["signal"].as_str().unwrap_or(""),
            number(&c["min"]),
            number(&c["max"]),
            number(&c["limit_min"]),
            number(&c["limit_max"])
        );
    }
}

/// A number with six significant digits and its engineering suffix (`319.98n`), or `-` when there is none.
fn number(value: &Value) -> String {
    value.as_f64().map_or_else(
        || "-".to_owned(),
        |v| lunarschem_script::eng::format_eng_value(v, 6),
    )
}

/// Whether a limit may look at a current that is only saved with every device's: `i(...)` or `@m1[id]`.
fn needs_device_currents(signal: &str) -> bool {
    let signal = signal.to_ascii_lowercase();
    signal.contains("i(") || signal.contains('@')
}

/// Simulate one testbench and check its limits; one entry per signal and corner. `timeout`, in seconds,
/// and `asked` go before the testbench's own.
fn run_one(
    ws: &LoadedWorkspace,
    tb: &TestbenchConfig,
    only_corner: Option<&str>,
    timeout: Option<&str>,
    asked: Option<Circuit>,
) -> Result<Vec<Value>, String> {
    let file = Path::new(&ws.root).join(&tb.file);
    let mut argv: Vec<String> = vec![file.to_string_lossy().into_owned()];
    if let Some(analysis) = &tb.analysis {
        argv.extend(analysis_flags(analysis)?);
    }
    if let Some(t) = timeout.or(tb.timeout.as_deref()) {
        argv.push("--timeout".into());
        argv.push(t.to_owned());
    }
    for signal in tb.limits.keys() {
        argv.push("--measure".into());
        argv.push(signal.clone());
    }
    if !tb.limits.keys().any(|signal| needs_device_currents(signal)) {
        argv.push("--no-currents".into());
    }
    let mut parsed = parse_sim_args(&argv)?;
    parsed.corners = corners_for(ws, tb, only_corner)?;
    let own = tb.circuit.as_deref().map(circuit).transpose()?;
    parsed.circuit.circuit = asked.or(own);
    let (_, report, measures) = run_and_measure(&parsed)?;
    // Limits on a part of the time that was asked for, or of the circuit, say nothing.
    if let Some(why) = incomplete_run(report.as_ref()) {
        return Err(why);
    }
    let mut checks = Vec::new();
    for ((signal, limit), measure) in tb.limits.iter().zip(&measures) {
        let lo = parse_limit(limit.min.as_deref())?;
        let hi = parse_limit(limit.max.as_deref())?;
        let per_corner = measure["corners"].as_array().filter(|c| !c.is_empty());
        let rows: Vec<&Value> = per_corner.map_or_else(|| vec![measure], |c| c.iter().collect());
        for row in rows {
            let stats = row
                .get("stats")
                .or_else(|| row.get("mag_db_stats"))
                .cloned()
                .unwrap_or_default();
            let min = stats["min"].as_f64();
            let max = stats["max"].as_f64();
            let pass = match (min, max) {
                (Some(min), Some(max)) => {
                    lo.is_none_or(|l| min >= l) && hi.is_none_or(|h| max <= h)
                }
                _ => false,
            };
            let mut check = json!({
                "signal": signal,
                "corner": row.get("corner"),
                "min": min,
                "max": max,
                "limit_min": lo,
                "limit_max": hi,
                "pass": pass,
            });
            if measure.get("source").and_then(Value::as_str) == Some("meas")
                && let Some(obj) = check.as_object_mut()
            {
                obj.insert("source".to_owned(), json!("meas"));
                obj.insert(
                    "value".to_owned(),
                    row.get("value").cloned().unwrap_or_default(),
                );
            }
            checks.push(check);
        }
    }
    Ok(checks)
}

fn parse_limit(raw: Option<&str>) -> Result<Option<f64>, String> {
    raw.map(|r| lunarschem_script::eng::from_eng(r).map_err(|e| format!("limit `{r}`: {e}")))
        .transpose()
}

/// `tran 1n 1u` and the like, as `sim` flags.
fn analysis_flags(analysis: &str) -> Result<Vec<String>, String> {
    let words: Vec<String> = analysis.split_whitespace().map(str::to_owned).collect();
    let (kind, rest) = words.split_first().ok_or("empty analysis")?;
    let flag = match kind.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "op" => "--op",
        "tran" => "--tran",
        "ac" => "--ac",
        "dc" => "--dc",
        other => return Err(format!("analysis `{other}` is not one of op, tran, ac, dc")),
    };
    let mut out = vec![flag.to_owned()];
    out.extend(rest.iter().cloned());
    Ok(out)
}

/// The corners a testbench runs at: those it lists, else the workspace's default corner when
/// it is defined, else none (the schematic's own models).
fn corners_for(
    ws: &LoadedWorkspace,
    tb: &TestbenchConfig,
    only: Option<&str>,
) -> Result<Vec<CornerSpec>, String> {
    let mut names: Vec<String> = if tb.corners.is_empty() {
        ws.merged
            .pdk
            .corner
            .iter()
            .filter(|c| ws.merged.corners.contains_key(*c))
            .cloned()
            .collect()
    } else {
        tb.corners.clone()
    };
    if let Some(only) = only {
        names.retain(|n| n == only);
        if names.is_empty() {
            return Err(format!("this testbench does not run at corner `{only}`"));
        }
    }
    names
        .iter()
        .map(|name| {
            let c = ws
                .merged
                .corners
                .get(name)
                .ok_or_else(|| format!("corner `{name}` is not defined in [corners]"))?;
            project_corner(name, c)
        })
        .collect()
}

/// The corner `name` as the workspace file describes it.
pub(crate) fn project_corner(name: &str, c: &CornerConfig) -> Result<CornerSpec, String> {
    let mut spec = CornerSpec::new(name);
    spec.temp_c = c
        .temperature
        .as_deref()
        .map(|t| {
            lunarschem_script::eng::from_eng(t)
                .map_err(|e| format!("corner `{name}` temperature: {e}"))
        })
        .transpose()?;
    spec.lib_section = c.lib.clone();
    spec.params.extend(c.vars.clone());
    if let Some(supply) = &c.supply {
        spec.params.insert("supply".to_owned(), supply.clone());
    }
    Ok(spec)
}
