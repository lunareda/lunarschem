// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::sim::test_fixtures::sample_ascii_multiplot;

#[test]
fn op_summary_bode_measure_and_plot_render_work_cleanly() -> Result<(), Box<dyn std::error::Error>>
{
    let mut s = Session::new();
    s.execute(
        "sim.load_raw",
        &json!({ "raw_ascii": sample_ascii_multiplot() }),
    )?;

    // OP summary must include index 0 (`v(in)`) and `i(v1)`.
    let op = s.execute("sim.op.summary", &json!({}))?;
    let voltages = op
        .get("node_voltages")
        .and_then(Value::as_array)
        .ok_or("missing node_voltages")?;
    assert_eq!(voltages.len(), 1);
    assert_eq!(
        voltages
            .first()
            .and_then(|v| v.get("name"))
            .and_then(Value::as_str),
        Some("v(in)")
    );
    let currents = op
        .get("branch_currents")
        .and_then(Value::as_array)
        .ok_or("missing branch_currents")?;
    assert_eq!(currents.len(), 1);

    // AC Bode measurement + PNG/SVG plot rendering
    let meas = s.execute(
        "sim.measure",
        &json!({ "plot": "ac", "signal": "v(out)", "cursor_a": 100.0, "cursor_b": 100000.0 }),
    )?;
    let f3db = meas
        .get("bode")
        .and_then(|b| b.get("cutoff_3db_hz"))
        .and_then(Value::as_f64)
        .ok_or("missing cutoff_3db_hz")?;
    assert!(
        (95_000.0..=101_000.0).contains(&f3db),
        "expected ~97.7 kHz log-interpolated -3dB cutoff, got {f3db}"
    );
    assert!(meas.get("cursors").is_some());

    let png = s.execute(
        "sim.plot.render",
        &json!({ "plot": "ac", "format": "png", "width": 320, "height": 240 }),
    )?;
    let b64 = png
        .get("png_base64")
        .and_then(Value::as_str)
        .ok_or("missing png_base64")?;
    assert!(base64::decode(b64)?.starts_with(b"\x89PNG\r\n\x1a\n"));

    let svg = s.execute(
        "sim.plot.render",
        &json!({ "plot": "ac", "format": "svg", "width": 320, "height": 240 }),
    )?;
    assert!(
        svg.get("svg")
            .and_then(Value::as_str)
            .is_some_and(|text| text.contains("<svg"))
    );
    Ok(())
}

/// The gain of an AC run used to be shown on the schematic as a DC voltage (6.85 kV on a 1.8 V
/// circuit).
#[test]
fn an_ac_result_is_no_operating_point() -> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    let raw = "Title: ac only\nDate: today\nPlotname: AC Analysis\nFlags: complex\n\
        No. Variables: 2\nNo. Points: 2\nVariables:\n\t0\tfrequency\tfrequency\n\
        \t1\tv(out)\tvoltage\nValues:\n0\t1.0,0.0\n\t6850.0,0.0\n1\t10.0,0.0\n\t6840.0,-9.0\n";
    s.execute("sim.load_raw", &json!({ "raw_ascii": raw }))?;
    let err = s.execute("sim.op.summary", &json!({}));
    assert!(err.is_err_and(|e| e.to_string().contains(".op")));
    Ok(())
}

/// A picture of an op-amp used to show the currents inside its resistors, which come first in the file.
#[test]
fn a_picture_shows_the_nets_of_the_top_sheet_and_outputs_first()
-> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    let raw = "Title: t\nDate: today\nPlotname: Transient Analysis\nFlags: real\n\
        No. Variables: 7\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\
        \t1\ti(@b.x1.r1[i])\tcurrent\n\t2\tv(x1.n1)\tvoltage\n\t3\tv(vdd)\tvoltage\n\
        \t4\tv(a)\tvoltage\n\t5\tv(b)\tvoltage\n\t6\tv(vout)\tvoltage\nValues:\n\
        0\t0\n\t1\n\t1\n\t1.8\n\t0\n\t0\n\t0\n1\t1\n\t2\n\t2\n\t1.8\n\t1\n\t1\n\t1\n";
    s.execute("sim.load_raw", &json!({ "raw_ascii": raw }))?;
    let plot = s
        .sim_dataset()
        .and_then(|d| d.plots.first())
        .ok_or("no plot")?;
    assert_eq!(signals_to_show(plot), ["v(a)", "v(b)", "v(vout)"]);
    Ok(())
}
