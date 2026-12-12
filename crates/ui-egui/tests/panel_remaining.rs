// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for what is particular to ERC, Simulation Setup and
//! the AI Assistant as panels.

mod dock_support;

use dock_support::{Harness, placements};
use ferroschem_ui_egui::{PanelId, PanelPlacement};

/// A wire with both ends loose, so ERC has something to report.
const DANGLING: &str = "v {xschem version=3.4.8}\nN 0 0 100 0 {lab=a}\n";

#[test]
fn turning_ai_features_off_removes_the_assistant_everywhere() {
    for (placement, name) in placements(PanelId::Assistant) {
        let mut h = Harness::new();
        h.open(PanelId::Assistant, placement);
        assert!(h.rect(PanelId::Assistant).is_some(), "{name}");
        h.app.set_show_ai_features(false);
        h.idle(5);
        assert!(!h.app.panels.assistant.open, "{name}");
        assert!(h.rect(PanelId::Assistant).is_none(), "{name}");
        let left: Vec<&String> = h
            .app
            .last_layout
            .registered_controls
            .iter()
            .filter(|id| id.starts_with("ai.") || id.as_str() == "top.ai_assistant")
            .collect();
        assert!(left.is_empty(), "{name}: {left:?}");

        h.app.open_panel(PanelId::Assistant);
        h.idle(3);
        assert!(!h.app.panels.assistant.open, "{name}: reopened");
    }
}

#[test]
fn an_erc_result_in_a_full_tab_jumps_back_to_the_schematic() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.load_document_text("dangling.sch", DANGLING)?;
    h.app
        .set_panel_placement(PanelId::Erc, PanelPlacement::FullTab);
    h.app.run_erc();
    h.idle(10);
    assert!(h.app.last_layout.canvas_rect.is_none());

    h.click("erc.issue.0")?;
    assert!(h.app.last_layout.canvas_rect.is_some());
    assert!(h.app.panel_open_here(PanelId::Erc));
    assert!(h.has("erc.top_tab"));
    Ok(())
}

#[test]
fn loading_a_document_leaves_erc_and_sim_setup_open() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.run_erc();
    h.app.open_panel(PanelId::SimSetup);
    h.idle(5);
    h.app.load_document_text("dangling.sch", DANGLING)?;
    h.idle(5);
    assert!(h.app.panels.erc.open && h.app.panels.sim_setup.open);
    assert!(h.app.erc_panel.report.is_none());
    Ok(())
}
