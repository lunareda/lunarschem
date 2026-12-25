// SPDX-License-Identifier: GPL-3.0-or-later
//! A bus made in a logic lanes pane must not break the plot once the pane shows traces or an X-Y
//! plot, whether the pane is switched by hand or a saved view brings the bus back.

use std::error::Error;

use ferroschem_ui_egui::waveform::paint::build_active_plot_spec;
use ferroschem_ui_egui::{WaveformPaneConfig, WaveformTraceConfig, WaveformUiState, WaveformView};
use ferrosignal::{
    PaneMode, Plot, PlotTheme, Radix, ScaleMode, Signal, SignalKind, WaveformDataset,
    render_multi_plot_svg,
};

/// Two logic signals, the second at half the rate of the first.
fn counter() -> WaveformDataset {
    let xs: Vec<f64> = (0..400).map(|i| f64::from(i) * 1e-9).collect();
    let bit = |period: f64| -> Vec<f64> {
        xs.iter()
            .map(|t| {
                if (t / period).floor() % 2.0 == 1.0 {
                    1.0
                } else {
                    0.0
                }
            })
            .collect()
    };
    WaveformDataset {
        plots: vec![Plot {
            title: "counter".to_owned(),
            plot_name: "Transient Analysis".to_owned(),
            date: String::new(),
            x_index: 0,
            default_x_scale: ScaleMode::Linear,
            signals: vec![
                Signal::new_real("time", SignalKind::Time, xs.clone()),
                Signal::new_real("v(q0)", SignalKind::Voltage, bit(50e-9)),
                Signal::new_real("v(q1)", SignalKind::Voltage, bit(100e-9)),
            ],
            corner: None,
            source_points: None,
            downsampled: false,
            digital: Vec::new(),
        }],
    }
}

fn lanes_with_a_bus() -> WaveformUiState {
    let mut wf = WaveformUiState {
        panes: vec![WaveformPaneConfig {
            traces: vec![
                WaveformTraceConfig::new("v(q1)"),
                WaveformTraceConfig::new("v(q0)"),
            ],
            ..WaveformPaneConfig::default()
        }],
        ..WaveformUiState::default()
    };
    wf.set_pane_mode(
        0,
        PaneMode::Lanes {
            radix: Radix::default(),
        },
    );
    assert!(wf.group_lanes_into_bus(0));
    wf
}

fn plots(dataset: &WaveformDataset, wf: &WaveformUiState) -> Result<(), Box<dyn Error>> {
    let spec = build_active_plot_spec(dataset, wf, 800, 400, PlotTheme::Dark).ok_or("spec")?;
    render_multi_plot_svg(dataset, 0, &spec)?;
    Ok(())
}

#[test]
fn leaving_logic_lanes_splits_a_bus_back_into_its_signals() -> Result<(), Box<dyn Error>> {
    let dataset = counter();
    for mode in [
        PaneMode::Analog,
        PaneMode::Xy {
            x_signal: "v(q0)".to_owned(),
        },
    ] {
        let mut wf = lanes_with_a_bus();
        plots(&dataset, &wf)?;
        wf.set_pane_mode(0, mode);
        let exprs: Vec<&str> = wf.panes[0].traces.iter().map(|t| t.expr.as_str()).collect();
        assert_eq!(exprs, ["v(q1)", "v(q0)"]);
        plots(&dataset, &wf)?;
    }

    // A saved view can still hold a bus on a pane that shows traces.
    let mut stale = lanes_with_a_bus();
    stale.panes[0].mode = PaneMode::Analog;
    let view = WaveformView::capture(&stale);
    let mut wf = WaveformUiState::default();
    view.apply(&mut wf, &dataset.plots[0]);
    assert!(wf.panes[0].traces.iter().all(|t| t.bus.is_empty()));
    plots(&dataset, &wf)
}
