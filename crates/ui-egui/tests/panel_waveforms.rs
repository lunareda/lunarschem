// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for when results and probes bring the Waveforms
//! panel forward.

mod dock_support;

use dock_support::{Harness, RAW};
use egui::{Key, Modifiers};
use ferroschem_ui_egui::{PanelId, PanelPlacement, SimDelivery, SimRunStatus, WaveformViewMode};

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

#[test]
fn a_background_simulation_result_changes_nothing_on_screen() {
    let mut h = Harness::new();
    h.app.trigger_run_sim();
    let runs: Vec<_> = h
        .app
        .drain_platform_requests()
        .into_iter()
        .filter_map(|request| match request {
            ferroschem_ui_egui::PlatformRequest::RunSimulation { tab_id, run_id, .. } => {
                Some((tab_id, run_id))
            }
            _ => None,
        })
        .collect();
    assert_eq!(runs.len(), 1, "expected one run request");
    h.app.open_new_tab();
    h.idle(5);
    let canvas = h.app.last_layout.canvas_rect;
    let inspector = h.app.inspector_collapsed;
    for (tab_id, run_id) in runs {
        h.app.deliver_sim_result(
            tab_id,
            run_id,
            Ok(SimDelivery {
                raw_bytes: RAW.to_vec(),
                log: String::new(),
                simulator_version: None,
                duration_ms: None,
            }),
        );
    }
    h.idle(5);
    assert!(!h.app.panels.waveforms.open);
    assert_eq!(h.app.last_layout.canvas_rect, canvas);
    assert_eq!(h.app.inspector_collapsed, inspector);
    assert!(h.app.switch_tab(0));
    assert!(matches!(
        h.app.sim_ui.status,
        SimRunStatus::Completed { .. }
    ));
}

/// The ribbon is drawn after the docks, so these move a panel that has already
/// been drawn in the same frame.
#[test]
fn ribbon_switcher_moves_a_docked_viewer_without_drawing_it_twice() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.app.ribbon_tab = ferroschem_ui_egui::RibbonTab::Simulate;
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

fn visit_waveforms_tab_and_return(h: &mut Harness) -> Result<(), String> {
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    h.key(Key::W, Modifiers::SHIFT);
    h.click("top.tab.0")?;
    assert!(h.rect(PanelId::Waveforms).is_none());
    Ok(())
}

#[test]
fn results_select_the_waveforms_tab_after_a_visit_to_it() -> Result<(), String> {
    let mut h = Harness::new();
    visit_waveforms_tab_and_return(&mut h)?;
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    assert_eq!(h.app.waveform_mode(), WaveformViewMode::FullPage);
    assert!(h.rect(PanelId::Waveforms).is_some());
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
fn probing_brings_a_covered_waveforms_dock_to_the_front() {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.open(PanelId::ScriptConsole, PanelPlacement::DockRight);
    h.app.probe_net("VIN", false);
    h.idle(3);
    assert!(h.rect(PanelId::Waveforms).is_some());

    // A background full tab keeps the toast and the unread count.
    h.app.set_waveform_mode(WaveformViewMode::FullPage);
    h.app.set_waveform_mode(WaveformViewMode::Closed);
    h.app
        .set_panel_placement(PanelId::Waveforms, PanelPlacement::FullTab);
    h.app.open_panel(PanelId::Waveforms);
    h.app
        .set_panel_placement(PanelId::Waveforms, PanelPlacement::FullTab);
    h.app.open_script_console();
    h.idle(3);
    h.app.probe_net("VIN", false);
    assert_eq!(h.app.waveform_ui.unread_probes, 1);
    assert_eq!(h.app.panels.waveforms.placement, PanelPlacement::FullTab);
}

#[test]
fn loading_a_document_resets_waveforms_and_leaves_the_panel_open() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    h.app.waveform_ui.cursors_enabled = true;
    h.app
        .load_document_text("blank.sch", "v {xschem version=3.4.8}\n")?;
    h.idle(3);
    assert!(h.app.panels.waveforms.open);
    assert!(h.rect(PanelId::Waveforms).is_some());
    assert!(!h.app.waveform_ui.cursors_enabled);
    // The previous circuit's plots and operating points are gone.
    assert!(h.app.session.sim_dataset().is_none());
    assert!(h.app.waveform_ui.panes.is_empty());
    assert!(h.has("waveform.empty.run"));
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
