// SPDX-License-Identifier: GPL-3.0-or-later
//! The numbers of a run as text: `--measure` and `--op-summary` without `--json`.

use lunarschem_script::eng::format_eng_value;
use serde_json::Value;

/// `value` with the suffix that spares its zeros, such as `1.81p A`.
fn number(value: f64, unit: &str) -> String {
    let digits = format_eng_value(value, 5);
    format!("{digits} {unit}").trim_end().to_owned()
}

fn label(key: &str) -> String {
    match key {
        "peak_to_peak" => "peak to peak".to_owned(),
        key => key.replace('_', " "),
    }
}

/// The units that the names of the Bode results end in.
fn unit_of(key: &str) -> &'static str {
    match key.rsplit('_').next() {
        Some("hz") => "Hz",
        Some("db") => "dB",
        Some("deg") => "deg",
        _ => "",
    }
}

/// One `--measure` result, at each corner that the run had.
pub(super) fn print_measurement(measured: &Value) {
    let signal = measured["signal"].as_str().unwrap_or("");
    match measured["corners"].as_array().filter(|c| !c.is_empty()) {
        Some(corners) => {
            for corner in corners {
                let name = corner["corner"].as_str().unwrap_or("");
                print_one(&format!("{signal} [{name}]"), corner);
            }
        }
        None => print_one(signal, measured),
    }
}

fn print_one(title: &str, result: &Value) {
    // One of the schematic's own `.meas` lines: a single value, or none when it failed.
    if let Some(value) = result.get("value") {
        let value = value
            .as_f64()
            .map_or_else(|| "failed".to_owned(), |v| number(v, ""));
        println!("  {title} = {value}");
        return;
    }
    println!("  {title}:");
    let unit = result["unit"].as_str().unwrap_or("");
    for (section, unit) in [("stats", unit), ("mag_db_stats", "dB"), ("bode", "")] {
        for (key, value) in result[section].as_object().into_iter().flatten() {
            let Some(value) = value.as_f64().filter(|_| key != "sample_count") else {
                continue;
            };
            let unit = if section == "bode" {
                unit_of(key)
            } else {
                unit
            };
            // "cutoff_3db_hz": the unit is said beside the number.
            let name = label(key);
            println!("    {name:<20} {}", number(value, unit));
        }
    }
}

/// The voltages and currents of the operating point.
pub(super) fn print_op_summary(summary: &Value) {
    for (title, key) in [
        ("node voltages", "node_voltages"),
        ("branch currents", "branch_currents"),
        ("other", "other"),
    ] {
        let rows = summary[key].as_array().filter(|rows| !rows.is_empty());
        let Some(rows) = rows else { continue };
        println!("  {title}:");
        for row in rows {
            let value = row["value"].as_f64().unwrap_or(f64::NAN);
            let unit = row["unit"].as_str().unwrap_or("");
            println!(
                "    {:<24} {}",
                row["name"].as_str().unwrap_or(""),
                number(value, unit)
            );
        }
    }
}
