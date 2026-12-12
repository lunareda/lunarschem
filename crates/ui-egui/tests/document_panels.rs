// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests: a panel's tab, and its window, belong to a document.

mod dock_support;

use dock_support::{Harness, RAW};
use egui::{Key, Modifiers, Vec2};
use ferroschem_ui_egui::{
    PanelId, PanelPlacement, PlatformRequest, ProbeRequest, RibbonTab, SimDelivery,
    WaveformViewMode,
};

const SHEET: &str = "(ferroschem_sch (version 1))\n";
const WAVES: PanelId = PanelId::Waveforms;

fn open(h: &mut Harness, name: &str) -> Result<u64, String> {
    let id = h.app.open_document_in_new_tab(name, SHEET, None)?;
    h.idle(3);
    Ok(id)
}

/// Run the active document's simulation and deliver `RAW` to it.
fn simulate(h: &mut Harness) -> Result<(), String> {
    h.app.trigger_run_sim();
    let (run, tab) = dispatched(h)?;
    deliver(h, run, tab);
    Ok(())
}

fn dispatched(h: &mut Harness) -> Result<(u64, u64), String> {
    h.app
        .drain_platform_requests()
        .into_iter()
        .find_map(|request| match request {
            PlatformRequest::RunSimulation { run_id, tab_id, .. } => Some((run_id, tab_id)),
            _ => None,
        })
        .ok_or_else(|| "no run was asked for".to_owned())
}

fn deliver(h: &mut Harness, run: u64, tab: u64) {
    let outcome = Ok(SimDelivery {
        raw_bytes: RAW.to_vec(),
        log: String::new(),
        simulator_version: None,
        duration_ms: None,
    });
    h.app.deliver_sim_result(run, tab, outcome);
    h.idle(5);
}

/// The document tabs that have a panel tab of `kind`.
fn tabbed(h: &Harness, kind: PanelId) -> Vec<u64> {
    h.app
        .pinned_panels()
        .iter()
        .filter(|p| p.kind() == kind && p.placement() == PanelPlacement::FullTab)
        .map(|p| p.tab_id())
        .collect()
}

fn showing_waveforms(h: &Harness) -> bool {
    h.app.waveform_mode() == WaveformViewMode::FullPage
}

/// Prefer tabs for `kind` and open the active document's.
fn open_tab(h: &mut Harness, kind: PanelId) {
    h.app.set_panel_placement(kind, PanelPlacement::FullTab);
    h.app.open_panel(kind);
    h.idle(5);
}

/// Whether the control `id` was painted with a selection fill.
fn is_marked(h: &mut Harness, id: &str) -> Result<bool, String> {
    let rect = h.control(id)?;
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, h.size)),
        ..egui::RawInput::default()
    };
    let app = &mut h.app;
    let output = h.ctx.run(input, |ctx| app.ui(ctx));
    Ok(output.shapes.iter().any(|clipped| {
        matches!(
            &clipped.shape,
            egui::Shape::Rect(shape)
                if shape.fill != egui::Color32::TRANSPARENT
                    && (shape.rect.min - rect.min).length() < 1.0
                    && (shape.rect.max - rect.max).length() < 1.0
        )
    }))
}

#[test]
fn each_simulated_document_gets_its_own_waveforms_tab() -> Result<(), String> {
    let mut h = Harness::new();
    let a = h.app.active_tab_id();
    h.app.set_panel_placement(WAVES, PanelPlacement::FullTab);
    simulate(&mut h)?;
    assert_eq!(tabbed(&h, WAVES), [a]);
    assert!(showing_waveforms(&h));

    let b = open(&mut h, "b.fsch")?;
    assert_eq!(tabbed(&h, WAVES), [a]);
    assert!(!showing_waveforms(&h), "switching selects no panel tab");
    assert!(!h.has("waveform.top_tab"));
    assert!(h.has(&format!("waveform.top_tab.{a}")));

    simulate(&mut h)?;
    assert_eq!(tabbed(&h, WAVES), [a, b]);
    assert!(showing_waveforms(&h));
    assert_eq!(h.app.active_tab_id(), b);
    // Each stands right after its document.
    let left = |h: &Harness, id: &str| h.control(id).map(|r| r.left());
    let order = [
        left(&h, "top.tab.0")?,
        left(&h, &format!("waveform.top_tab.{a}"))?,
        left(&h, "top.tab.1")?,
        left(&h, "waveform.top_tab")?,
    ];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");

    // Selecting A's panel tab makes A active; its document tab its schematic.
    h.click(&format!("waveform.top_tab.{a}"))?;
    assert_eq!(h.app.active_tab_id(), a);
    assert!(showing_waveforms(&h));
    assert!(h.app.session.sim_dataset().is_some());
    h.click("top.tab.1")?;
    assert!(!showing_waveforms(&h));
    assert!(h.app.last_layout.canvas_rect.is_some());
    assert_eq!(tabbed(&h, WAVES), [a, b]);
    Ok(())
}

#[test]
fn shift_w_and_closing_work_on_the_document_in_front() -> Result<(), String> {
    let mut h = Harness::new();
    let a = h.app.active_tab_id();
    open_tab(&mut h, WAVES);
    let b = open(&mut h, "b.fsch")?;
    h.key(Key::W, Modifiers::SHIFT);
    assert_eq!(tabbed(&h, WAVES), [a, b]);
    assert!(showing_waveforms(&h));
    h.key(Key::W, Modifiers::SHIFT);
    assert!(!showing_waveforms(&h));
    assert_eq!(tabbed(&h, WAVES), [a, b]);
    h.key(Key::W, Modifiers::SHIFT);
    h.key(Key::W, Modifiers::COMMAND);
    assert_eq!(tabbed(&h, WAVES), [a]);
    assert_eq!(h.app.tab_count(), 2, "the document stays");
    assert_eq!(h.app.active_tab_id(), b);
    assert!(h.app.last_layout.canvas_rect.is_some());

    // The x of a tab not in view closes only that one and selects nothing.
    h.click(&format!("waveform.top_tab.close.{a}"))?;
    assert!(tabbed(&h, WAVES).is_empty());
    assert_eq!(h.app.active_tab_id(), b);

    open_tab(&mut h, WAVES);
    assert!(h.app.close_tab(1));
    h.idle(3);
    assert!(tabbed(&h, WAVES).is_empty());
    assert!(!h.has("waveform.top_tab"));
    Ok(())
}

#[test]
fn a_tab_keeps_its_documents_traces_and_netlist() -> Result<(), String> {
    let mut h = Harness::new();
    let a = h.app.active_tab_id();
    open_tab(&mut h, PanelId::Netlist);
    h.app.deliver_raw_import("test.raw", RAW);
    open_tab(&mut h, WAVES);
    let traces = h.app.waveform_ui.total_trace_count();
    let netlist = h.app.netlist_preview.text.clone();
    open(&mut h, "b.fsch")?;
    open_tab(&mut h, PanelId::Netlist);
    assert_ne!(h.app.netlist_preview.text, netlist);
    h.click(&format!("netlist_preview.top_tab.{a}"))?;
    assert_eq!(h.app.netlist_preview.text, netlist);
    h.click("waveform.top_tab")?;
    assert_eq!(h.app.waveform_ui.total_trace_count(), traces);
    Ok(())
}

#[test]
fn background_results_and_probes_change_no_tab() -> Result<(), String> {
    let mut h = Harness::new();
    let a = h.app.active_tab_id();
    h.app.set_panel_placement(WAVES, PanelPlacement::FullTab);
    h.app.trigger_run_sim();
    let (run, tab) = dispatched(&mut h)?;
    let b = open(&mut h, "b.fsch")?;
    deliver(&mut h, run, tab);
    assert!(tabbed(&h, WAVES).is_empty());
    assert_eq!(h.app.active_tab_id(), b);

    // A probe with the tab behind the schematic only leaves a notice.
    assert!(h.app.switch_tab(0));
    open_tab(&mut h, WAVES);
    h.click("top.tab.0")?;
    h.app.probe_net("vin", false);
    h.idle(3);
    assert!(!showing_waveforms(&h));
    assert_eq!(h.app.waveform_ui.unread_probes, 1);
    assert_eq!(tabbed(&h, WAVES), [a]);

    h.app.handle_probe_request(ProbeRequest::Voltage {
        net: "vin".to_owned(),
        new_pane: false,
    });
    assert_eq!(tabbed(&h, WAVES), [a]);
    Ok(())
}

#[test]
fn a_document_has_its_panel_in_one_place() -> Result<(), String> {
    let mut h = Harness::new();
    let a = h.app.active_tab_id();
    open_tab(&mut h, WAVES);
    let b = open(&mut h, "b.fsch")?;
    let c = open(&mut h, "c.fsch")?;
    // C shares the docked panel, which now becomes the preference.
    h.app.set_waveform_mode(WaveformViewMode::SplitRight);
    h.idle(5);
    assert!(h.rect(WAVES).is_some());
    assert_eq!(tabbed(&h, WAVES), [a]);

    // A has a tab, so the dock is not shown for it.
    assert!(h.app.switch_tab(0));
    h.idle(3);
    assert!(h.rect(WAVES).is_none());
    assert_eq!(
        h.app.document_placement(WAVES),
        Some(PanelPlacement::FullTab)
    );
    h.app.open_panel(WAVES);
    h.idle(3);
    assert!(showing_waveforms(&h), "asking for it shows A's own");

    // B docked, then moved to a tab: the dock is gone for B only.
    assert!(h.app.switch_tab(1));
    h.idle(3);
    assert!(h.rect(WAVES).is_some());
    h.app.set_waveform_mode(WaveformViewMode::FullPage);
    h.idle(3);
    assert_eq!(tabbed(&h, WAVES), [a, b]);
    assert!(h.app.switch_tab(2));
    assert_eq!(h.app.active_tab_id(), c);
    h.idle(3);
    assert_eq!(h.app.document_placement(WAVES), None);
    Ok(())
}

#[test]
fn the_ribbon_marks_and_closes_only_the_active_documents_tab() -> Result<(), String> {
    let mut h = Harness::new();
    let a = h.app.active_tab_id();
    open_tab(&mut h, WAVES);
    open(&mut h, "b.fsch")?;
    open_tab(&mut h, WAVES);
    h.app.ribbon_tab = RibbonTab::Simulate;
    h.click("waveform.top_tab")?;
    assert!(h.app.switch_tab(0));
    h.idle(3);
    assert!(is_marked(&mut h, "ribbon.sim.wave.full")?);
    h.click("ribbon.sim.wave.off")?;
    assert_eq!(tabbed(&h, WAVES).len(), 1);
    assert!(!tabbed(&h, WAVES).contains(&a));
    Ok(())
}

#[test]
fn only_switching_among_documents_opens_and_closes_nothing() -> Result<(), String> {
    for placement in [PanelPlacement::FullTab, PanelPlacement::Window] {
        let mut h = Harness::new();
        h.ctx
            .set_embed_viewports(placement != PanelPlacement::Window);
        h.idle(2);
        h.app.set_panel_placement(WAVES, placement);
        h.app.set_panel_placement(PanelId::Netlist, placement);
        open(&mut h, "b.fsch")?;
        open(&mut h, "c.fsch")?;
        for index in [0, 1, 2, 0] {
            h.app.switch_tab(index);
            h.idle(3);
        }
        assert!(h.app.pinned_panels().is_empty(), "{placement:?}");
    }
    Ok(())
}

#[test]
fn a_tab_of_a_document_that_became_a_symbol_can_be_closed() -> Result<(), String> {
    let mut h = Harness::new();
    open_tab(&mut h, PanelId::Netlist);
    h.app
        .session
        .execute("doc.new", &serde_json::json!({ "kind": "symbol" }))
        .map_err(|e| e.to_string())?;
    h.idle(5);
    assert!(h.has("panel.no_schematic"));
    h.click("netlist_preview.top_tab.close")?;
    assert!(h.app.pinned_panels().is_empty());
    Ok(())
}

#[test]
fn panel_tabs_fit_a_narrow_window() -> Result<(), String> {
    let mut h = Harness::new();
    open_tab(&mut h, WAVES);
    let b = open(&mut h, "a_rather_long_schematic_name.fsch")?;
    open_tab(&mut h, WAVES);
    open_tab(&mut h, PanelId::Netlist);
    h.size = Vec2::new(640.0, 740.0);
    h.idle(60);
    // The selected tab is scrolled into view, clear of the New Tab button.
    let shown = h.control("netlist_preview.top_tab")?;
    let plus = h.control("top.tab.new")?;
    assert!(
        shown.width() > 10.0 && shown.right() <= plus.left(),
        "{shown:?} {plus:?}"
    );
    assert!(plus.right() <= 640.0);
    assert_eq!(h.app.active_tab_id(), b);
    Ok(())
}

/// A has a Waveforms tab, B uses the shared dock. Returns A with B active.
fn tab_on_a_dock_on_b(h: &mut Harness) -> Result<u64, String> {
    let a = h.app.active_tab_id();
    open_tab(h, WAVES);
    open(h, "b.fsch")?;
    h.app.set_waveform_mode(WaveformViewMode::SplitRight);
    h.idle(5);
    assert!(h.rect(WAVES).is_some());
    Ok(a)
}

#[test]
fn closing_a_documents_tab_leaves_the_shared_dock_to_the_others() -> Result<(), String> {
    for way in ["x", "x from b", "shortcut", "off"] {
        let mut h = Harness::new();
        let a = tab_on_a_dock_on_b(&mut h)?;
        if way == "x from b" {
            h.click(&format!("waveform.top_tab.close.{a}"))?;
            assert!(h.rect(WAVES).is_some(), "{way}: B lost its dock");
            h.app.switch_tab(0);
        } else {
            h.app.switch_tab(0);
            h.app.open_panel(WAVES);
            h.idle(3);
            match way {
                "x" => h.click("waveform.top_tab.close")?,
                "shortcut" => h.key(Key::W, Modifiers::COMMAND),
                _ => h.app.set_waveform_mode(WaveformViewMode::Closed),
            }
        }
        h.idle(3);
        assert!(tabbed(&h, WAVES).is_empty(), "{way}");
        assert!(h.rect(WAVES).is_none(), "{way}: the dock popped up on A");
        assert!(!h.app.panel_open_here(WAVES), "{way}");
        assert_eq!(h.app.waveform_mode(), WaveformViewMode::Closed, "{way}");
        // Off again has nothing to close here.
        h.app.set_waveform_mode(WaveformViewMode::Closed);

        h.app.switch_tab(1);
        h.idle(3);
        assert!(h.rect(WAVES).is_some(), "{way}: B lost its dock");

        h.app.switch_tab(0);
        h.app.open_panel(WAVES);
        h.idle(3);
        assert!(h.app.panel_open_here(WAVES), "{way}");

        // Closing the shared panel itself closes it for all.
        h.app.close_panel(WAVES);
        h.app.switch_tab(1);
        h.idle(3);
        assert!(h.rect(WAVES).is_none(), "{way}");
    }
    Ok(())
}

#[test]
fn a_symbol_says_why_it_has_no_panel_tab() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.open_new_symbol_tab();
    for (kind, message) in [
        (
            PanelId::Netlist,
            "Open a schematic to use the netlist preview.",
        ),
        (PanelId::Erc, "Open a schematic to use the ERC diagnostics."),
    ] {
        h.app.last_command_error = None;
        h.app.set_panel_placement(kind, PanelPlacement::FullTab);
        h.app.open_panel(kind);
        assert_eq!(h.app.last_command_error.as_deref(), Some(message));
    }
    Ok(())
}
