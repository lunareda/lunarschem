// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless tests: probing a net whose trace cannot be seen only ever adds it.

mod dock_support;

use dock_support::Harness;
use ferroschem_ui_egui::{PanelId, PanelPlacement, ProbeRequest};

const RAW: &[u8] = b"Title: test\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 4\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(vin)\tvoltage\n\t2\tv(vout)\tvoltage\n\t3\ti(v1)\tcurrent\nValues:\n0\t0.0\n\t0.0\n\t0.0\n\t0.0\n1\t1.0e-3\n\t5.0\n\t2.0\n\t1.0e-3\n";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Hidden {
    Closed,
    CoveredDockTab,
    CollapsedCard,
    BackgroundFullTab,
}

const HIDDEN: [Hidden; 4] = [
    Hidden::Closed,
    Hidden::CoveredDockTab,
    Hidden::CollapsedCard,
    Hidden::BackgroundFullTab,
];

/// Each kind of probe with the expression it plots.
fn probes(new_pane: bool) -> [(ProbeRequest, &'static str); 4] {
    [
        (
            ProbeRequest::Voltage {
                net: "vout".to_owned(),
                new_pane,
            },
            "v(vout)",
        ),
        (
            ProbeRequest::Differential {
                net_a: "vin".to_owned(),
                net_b: "vout".to_owned(),
                new_pane,
            },
            "v(vin) - v(vout)",
        ),
        (
            ProbeRequest::Current {
                expr: "i(v1)".to_owned(),
                label: "I(V1)".to_owned(),
                new_pane,
            },
            "i(v1)",
        ),
        (
            ProbeRequest::Power {
                expr: "v(vin) * i(v1)".to_owned(),
                label: "P(V1)".to_owned(),
                new_pane,
            },
            "v(vin) * i(v1)",
        ),
    ]
}

fn count(h: &Harness, expr: &str) -> usize {
    h.app
        .waveform_ui
        .panes
        .iter()
        .flat_map(|p| &p.traces)
        .filter(|t| t.expr.eq_ignore_ascii_case(expr))
        .count()
}

/// Results loaded and no trace of the probes yet.
fn loaded() -> Harness {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    h.app.waveform_ui.panes.clear();
    h.app.waveform_ui.active_pane_idx = None;
    h.app.waveform_ui.add_pane_for("v(vin)");
    h
}

fn hide(h: &mut Harness, how: Hidden) {
    h.app.close_panel(PanelId::Waveforms);
    match how {
        Hidden::Closed => {}
        Hidden::CoveredDockTab => {
            h.open(PanelId::Waveforms, PanelPlacement::DockRight);
            h.open(PanelId::ScriptConsole, PanelPlacement::DockRight);
        }
        Hidden::CollapsedCard => {
            h.open(PanelId::Waveforms, PanelPlacement::Floating);
            h.app.panels.set_collapsed(PanelId::Waveforms, true);
        }
        Hidden::BackgroundFullTab => {
            h.open(PanelId::Waveforms, PanelPlacement::FullTab);
            h.click("top.tab.0").unwrap_or_default();
        }
    }
    h.idle(5);
    assert!(
        !h.app.panels.is_expanded(PanelId::Waveforms, true),
        "{how:?} is not hidden"
    );
}

#[test]
fn a_hidden_probe_adds_and_never_removes() {
    let mut failures = Vec::new();
    for how in HIDDEN {
        for (request, expr) in probes(false) {
            for plotted in [false, true] {
                let mut h = loaded();
                if plotted {
                    h.app.waveform_ui.add_pane_for(expr);
                    h.app.waveform_ui.select_pane(0);
                }
                hide(&mut h, how);
                h.app.handle_probe_request(request.clone());
                h.idle(3);
                if count(&h, expr) != 1 {
                    failures.push(format!(
                        "{how:?} {expr} plotted={plotted}: {} traces",
                        count(&h, expr)
                    ));
                }
                if plotted && h.app.waveform_ui.active_pane_idx != Some(1) {
                    failures.push(format!("{how:?} {expr}: its pane is not active"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn a_visible_probe_still_toggles() {
    for (request, expr) in probes(false) {
        let mut h = loaded();
        h.open(PanelId::Waveforms, PanelPlacement::Floating);
        for want in [1, 0, 1] {
            h.app.handle_probe_request(request.clone());
            h.idle(3);
            assert_eq!(count(&h, expr), want, "{expr}");
        }
    }
}

#[test]
fn a_new_pane_probe_is_unchanged() {
    for (request, expr) in probes(true) {
        let mut h = loaded();
        h.app.waveform_ui.add_pane_for(expr);
        hide(&mut h, Hidden::Closed);
        h.app.handle_probe_request(request);
        assert_eq!(count(&h, expr), 2, "{expr}");
    }
}

/// Probes made before there are results cannot have been seen, so they only
/// add, even where the viewer is on screen and already plots them.
#[test]
fn a_queued_probe_only_adds() {
    for (request, expr) in probes(false) {
        for visible in [false, true] {
            let mut h = Harness::new();
            h.app.close_panel(PanelId::Waveforms);
            if visible {
                h.open(PanelId::Waveforms, PanelPlacement::Floating);
            }
            h.app.waveform_ui.add_pane_for(expr);
            h.app.handle_probe_request(request.clone());
            h.app.deliver_raw_import("test.raw", RAW);
            h.idle(3);
            assert_eq!(count(&h, expr), 1, "{expr} visible={visible}");
        }
    }
}

fn visibility(h: &Harness, expr: &str) -> Vec<bool> {
    h.app
        .waveform_ui
        .panes
        .iter()
        .flat_map(|p| &p.traces)
        .filter(|t| t.expr.eq_ignore_ascii_case(expr))
        .map(|t| t.visible)
        .collect()
}

#[test]
fn a_hidden_probe_shows_a_trace_switched_off_in_the_legend() {
    for how in HIDDEN {
        for (request, expr) in probes(false) {
            let mut h = loaded();
            h.app.waveform_ui.add_pane_for(expr);
            for trace in h
                .app
                .waveform_ui
                .panes
                .iter_mut()
                .flat_map(|p| &mut p.traces)
            {
                trace.visible = false;
            }
            hide(&mut h, how);
            h.app.handle_probe_request(request);
            assert_eq!(visibility(&h, expr), vec![true], "{how:?} {expr}");
            // Only the probed trace is switched back on.
            assert_eq!(visibility(&h, "v(vin)"), vec![false], "{how:?} {expr}");
        }
    }
}
