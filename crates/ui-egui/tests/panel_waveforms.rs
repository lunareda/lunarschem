// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for when results and probes bring the Waveforms
//! panel forward.

mod dock_support;

use dock_support::{Harness, RAW};
use egui::{Key, Modifiers};
use ferroschem_ui_egui::{PanelId, PanelPlacement, ProbeRequest, WaveformViewMode};

#[test]
fn leaving_the_waveforms_tab_does_not_reopen_a_dock() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    h.key(Key::W, Modifiers::SHIFT);
    assert_eq!(h.app.waveform_mode(), WaveformViewMode::FullPage);
    // The selected tab is not a toggle.
    h.click("top.tab.waveforms")?;
    assert_eq!(h.app.waveform_mode(), WaveformViewMode::FullPage);
    h.click("waveform.top_tab.close")?;
    assert_eq!(h.app.waveform_mode(), WaveformViewMode::Closed);
    assert!(h.rect(PanelId::Waveforms).is_none());
    assert!(h.app.waveform_ui.prefer_tab_probing);
    h.app.probe_net("VIN", false);
    assert_eq!(h.app.waveform_mode(), WaveformViewMode::Closed);
    assert_eq!(h.app.waveform_ui.unread_probes, 1);
    Ok(())
}

#[test]
fn results_reopen_waveforms_where_they_are_preferred() {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    assert_eq!(h.app.waveform_mode(), WaveformViewMode::SplitRight);
    h.app.set_waveform_mode(WaveformViewMode::SplitBottom);
    h.app.set_waveform_mode(WaveformViewMode::FullPage);
    h.app.set_waveform_mode(WaveformViewMode::Closed);
    h.app
        .set_panel_placement(PanelId::Waveforms, PanelPlacement::Floating);
    h.app
        .set_panel_placement(PanelId::Waveforms, PanelPlacement::FullTab);
    h.app.deliver_raw_import("test.raw", RAW);
    // A preference for a tab has no fallback to the last dock.
    assert_eq!(h.app.waveform_mode(), WaveformViewMode::FullPage);
}

/// The ribbon is drawn after the docks, so these move a panel that has already
/// been drawn in the same frame.
#[test]
fn ribbon_switcher_moves_a_docked_viewer_without_drawing_it_twice() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.app.toolbar_menu.open = Some(ferroschem_ui_egui::ToolMenu::Simulate);
    h.idle(5);
    for (id, mode) in [
        ("ribbon.sim.wave.floating", WaveformViewMode::Floating),
        ("ribbon.sim.wave.docked", WaveformViewMode::SplitBottom),
        ("ribbon.sim.wave.floating", WaveformViewMode::Floating),
        ("ribbon.sim.wave.split_right", WaveformViewMode::SplitRight),
        ("ribbon.sim.wave.docked", WaveformViewMode::SplitBottom),
        ("ribbon.sim.wave.split_right", WaveformViewMode::SplitRight),
        ("ribbon.sim.wave.full", WaveformViewMode::FullPage),
    ] {
        h.click(id)?;
        assert_eq!(h.app.waveform_mode(), mode, "{id}");
        assert!(h.rect(PanelId::Waveforms).is_some(), "{id}");
    }
    Ok(())
}

#[test]
fn results_bring_a_covered_waveforms_dock_to_the_front() {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.open(PanelId::ScriptConsole, PanelPlacement::DockRight);
    assert!(h.rect(PanelId::Waveforms).is_none());
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    assert!(h.rect(PanelId::Waveforms).is_some());
}

#[test]
fn results_do_not_leave_another_full_tab() -> Result<(), String> {
    for placement in [PanelPlacement::DockRight, PanelPlacement::Floating] {
        let mut h = Harness::new();
        h.app.set_panel_placement(PanelId::Waveforms, placement);
        h.open(PanelId::Netlist, PanelPlacement::FullTab);
        h.app.deliver_raw_import("test.raw", RAW);
        h.idle(3);
        assert!(h.rect(PanelId::Netlist).is_some(), "left the netlist tab");
        assert!(h.app.panels.waveforms.open);
        h.control("toast.probe")?;
        h.click("top.tab.0")?;
        assert!(h.rect(PanelId::Waveforms).is_some(), "{placement:?}");
        assert_eq!(h.app.panels.waveforms.placement, placement);
    }
    Ok(())
}

#[test]
fn results_under_a_collapsed_card_leave_it_collapsed_and_say_so() -> Result<(), String> {
    let mut h = Harness::new();
    h.app
        .set_panel_placement(PanelId::Waveforms, PanelPlacement::Floating);
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    h.click("waveform.collapse")?;
    h.idle(200);
    assert!(!h.has("toast.probe"));
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    assert!(h.app.panels.waveforms.collapsed);
    h.control("toast.probe")?;
    Ok(())
}

const PROBE_RAW: &[u8] = b"Title: test\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 4\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(vin)\tvoltage\n\t2\tv(vout)\tvoltage\n\t3\ti(v1)\tcurrent\nValues:\n0\t0.0\n\t0.0\n\t0.0\n\t0.0\n1\t1.0e-3\n\t5.0\n\t2.0\n\t1.0e-3\n";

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
    h.app.deliver_raw_import("test.raw", PROBE_RAW);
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
            h.app.deliver_raw_import("test.raw", PROBE_RAW);
            h.idle(3);
            assert_eq!(count(&h, expr), 1, "{expr} visible={visible}");
        }
    }
}
