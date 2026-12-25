// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 8 waveform viewer: saved views per design, measurements that follow a rerun, and notes that
//! reach the export.

use std::error::Error;

use ferroschem_ui_egui::waveform::analysis::{MeasureRow, NoteAnchor, PlotNote, WaveformAnalysis};
use ferroschem_ui_egui::waveform::paint::build_active_plot_spec;
use ferroschem_ui_egui::{WaveformPaneConfig, WaveformTraceConfig, WaveformUiState, WaveformView};
use ferrosignal::{
    MeasureKind, Plot, PlotTheme, ScaleMode, Signal, SignalKind, WaveformDataset,
    render_multi_plot_svg,
};

/// A 0 to `high` volt ramp that rises over the first `rise` seconds of a 10 s run.
fn ramp(high: f64, rise: f64) -> Plot {
    let xs: Vec<f64> = (0..=1000).map(|i| f64::from(i) * 0.01).collect();
    let ys = xs.iter().map(|&t| high * (t / rise).min(1.0)).collect();
    Plot {
        title: "ramp".to_owned(),
        plot_name: "Transient Analysis".to_owned(),
        date: String::new(),
        x_index: 0,
        default_x_scale: ScaleMode::Linear,
        signals: vec![
            Signal::new_real("time", SignalKind::Time, xs),
            Signal::new_real("v(x1.out)", SignalKind::Voltage, ys),
        ],
        corner: None,
        source_points: None,
        downsampled: false,
        digital: Vec::new(),
    }
}

fn state_with_trace() -> WaveformUiState {
    WaveformUiState {
        panes: vec![WaveformPaneConfig {
            traces: vec![WaveformTraceConfig::new("v(x1.out)")],
            ..WaveformPaneConfig::default()
        }],
        ..WaveformUiState::default()
    }
}

#[test]
fn a_saved_view_comes_back_and_a_damaged_part_costs_only_that_part() -> Result<(), Box<dyn Error>> {
    let mut wf = state_with_trace();
    wf.panes[0].traces.push(WaveformTraceConfig::new("v(gone)"));
    wf.analysis
        .add_measurement(MeasureRow::new(MeasureKind::RiseTime, "v(x1.out)"));
    wf.analysis.notes.push(PlotNote {
        text: "edge".to_owned(),
        anchor: NoteAnchor::Trace {
            expr: "v(x1.out)".to_owned(),
            x: 0.5,
        },
        arrow: true,
    });
    let mut saved = serde_json::to_value(WaveformView::capture(&wf))?;
    saved["notes"]
        .as_array_mut()
        .ok_or("notes")?
        .push(serde_json::json!({ "text": 3 }));
    let file = serde_json::json!({ "/designs/amp.sch": saved, "/designs/broken.sch": "nonsense" });

    let views = WaveformView::map_from_value(Some(&file));
    assert_eq!(views.len(), 1, "the damaged design entry is dropped");
    let view = views.get("/designs/amp.sch").ok_or("view")?;

    let mut fresh = WaveformUiState::default();
    view.apply(&mut fresh, &ramp(1.0, 1.0));
    let exprs: Vec<&str> = fresh
        .panes
        .iter()
        .flat_map(|p| p.traces.iter())
        .map(|t| t.expr.as_str())
        .collect();
    assert_eq!(
        exprs,
        ["v(x1.out)"],
        "a trace the new results lack is left out"
    );
    assert_eq!(fresh.analysis.measurements.len(), 1);
    assert_eq!(
        fresh.analysis.notes.len(),
        1,
        "the unreadable note is skipped"
    );
    Ok(())
}

#[test]
fn saved_measurements_recompute_after_a_rerun() -> Result<(), Box<dyn Error>> {
    let mut analysis = WaveformAnalysis::default();
    analysis.add_measurement(MeasureRow::new(MeasureKind::RiseTime, "v(x1.out)"));
    let first = WaveformDataset {
        plots: vec![ramp(1.0, 1.0)],
    };
    let before = analysis.results(&first, 1, &[0], (0.0, 0.0))[0][0]
        .value
        .ok_or("first")?;
    let second = WaveformDataset {
        plots: vec![ramp(1.0, 2.0)],
    };
    let after = analysis.results(&second, 2, &[0], (0.0, 0.0))[0][0]
        .value
        .ok_or("second")?;
    assert!(
        (before - 0.8).abs() < 0.02,
        "10 to 90 percent of a 1 s ramp, got {before}"
    );
    assert!(
        (after - 1.6).abs() < 0.02,
        "the rerun's slower ramp reads back, got {after}"
    );
    Ok(())
}

#[test]
fn a_note_on_a_trace_sits_on_the_curve_and_reaches_the_export() -> Result<(), Box<dyn Error>> {
    let dataset = WaveformDataset {
        plots: vec![ramp(2.0, 4.0)],
    };
    let mut wf = state_with_trace();
    wf.analysis.notes.push(PlotNote {
        text: "half way".to_owned(),
        anchor: NoteAnchor::Trace {
            expr: "v(x1.out)".to_owned(),
            x: 2.0,
        },
        arrow: false,
    });
    let spec = build_active_plot_spec(&dataset, &wf, 800, 400, PlotTheme::Dark).ok_or("spec")?;
    let note = spec.notes.first().ok_or("note")?;
    assert_eq!(note.pane, 0);
    assert!(
        (note.y - 1.0).abs() < 1e-6,
        "the note reads the trace at its X, got {}",
        note.y
    );
    let svg = render_multi_plot_svg(&dataset, 0, &spec)?;
    assert!(svg.contains("half way"));
    Ok(())
}
