// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for the order in which Esc undoes things.

mod dock_support;

use dock_support::{Harness, RAW};
use egui::{Key, Modifiers, Pos2};
use lunarschem_ui_egui::{ActiveTool, AppView, PanelId, PanelPlacement};

fn esc(h: &mut Harness) {
    h.key(Key::Escape, Modifiers::NONE);
}

fn open(h: &Harness, id: PanelId) -> bool {
    h.app.panels.get(id).open
}

#[test]
fn floating_panels_close_one_at_a_time_newest_first() -> Result<(), String> {
    let mut h = Harness::new();
    h.open(PanelId::Erc, PanelPlacement::Floating);
    h.open(PanelId::Netlist, PanelPlacement::Floating);
    // Pressing the part of ERC left uncovered makes it the most recently used.
    let erc = h.rect(PanelId::Erc).ok_or("no ERC")?;
    let netlist = h.rect(PanelId::Netlist).ok_or("no netlist")?;
    let edge = Pos2::new(erc.right() - 6.0, erc.center().y);
    assert!(!netlist.contains(edge));
    h.button(edge, true);
    h.button(edge, false);
    h.idle(30);
    esc(&mut h);
    assert!(!open(&h, PanelId::Erc) && open(&h, PanelId::Netlist));
    esc(&mut h);
    assert!(!open(&h, PanelId::Netlist));
    Ok(())
}

#[test]
fn a_tool_in_progress_goes_first() {
    let mut h = Harness::new();
    h.open(PanelId::Erc, PanelPlacement::Floating);
    h.app.select_all();
    h.app.set_tool(ActiveTool::Wire);
    h.app.wire_draw.start = Some(lunarschem_core::Point::new(0.0, 0.0));

    esc(&mut h);
    assert!(h.app.wire_draw.start.is_none());
    assert_eq!(h.app.active_tool, ActiveTool::Wire);
    esc(&mut h);
    assert_eq!(h.app.active_tool, ActiveTool::Select);
    assert!(open(&h, PanelId::Erc));
    esc(&mut h);
    assert!(!open(&h, PanelId::Erc));
    assert!(!h.app.session.selection.is_empty());
    esc(&mut h);
    assert!(h.app.session.selection.is_empty());
}

#[test]
fn docked_panels_and_collapsed_cards_stay() {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.open(PanelId::Netlist, PanelPlacement::DockBottom);
    h.open(PanelId::Erc, PanelPlacement::Floating);
    h.app.panels.set_collapsed(PanelId::Erc, true);
    h.idle(3);
    for _ in 0..3 {
        esc(&mut h);
    }
    for id in [PanelId::Waveforms, PanelId::Netlist, PanelId::Erc] {
        assert!(open(&h, id), "{id:?}");
    }
}

#[test]
fn a_focused_field_closes_its_floating_panel_ahead_of_newer_ones() -> Result<(), String> {
    let mut h = Harness::new();
    h.open(PanelId::FindReplace, PanelPlacement::Floating);
    h.open(PanelId::Erc, PanelPlacement::Floating);
    h.app.set_tool(ActiveTool::Wire);
    // The ribbon grows with the tool and pushes the panel down.
    h.idle(3);
    h.click("find.query")?;
    esc(&mut h);
    assert!(!open(&h, PanelId::FindReplace));
    assert!(open(&h, PanelId::Erc));
    assert_eq!(h.app.active_tool, ActiveTool::Wire);
    Ok(())
}

#[test]
fn a_focused_field_in_a_dock_only_loses_focus() -> Result<(), String> {
    let mut h = Harness::new();
    h.open(PanelId::FindReplace, PanelPlacement::DockRight);
    h.app.set_tool(ActiveTool::Wire);
    // The ribbon grows with the tool and pushes the panel down.
    h.idle(3);
    h.click("find.query")?;
    assert!(h.ctx.wants_keyboard_input());
    esc(&mut h);
    assert!(!h.ctx.wants_keyboard_input());
    assert!(open(&h, PanelId::FindReplace));
    assert_eq!(h.app.active_tool, ActiveTool::Wire);
    esc(&mut h);
    assert_eq!(h.app.active_tool, ActiveTool::Select);
    Ok(())
}

#[test]
fn home_goes_back_to_the_workspace_without_touching_panels() {
    let mut h = Harness::new();
    h.open(PanelId::Erc, PanelPlacement::Floating);
    h.app.view = AppView::Home;
    h.idle(3);
    esc(&mut h);
    assert_eq!(h.app.view, AppView::Workspace);
    assert!(open(&h, PanelId::Erc));
}

#[test]
fn ctrl_f_focuses_the_query_so_one_press_closes_find() {
    let mut h = Harness::new();
    h.app.open_find_replace(false);
    h.idle(5);
    assert!(h.ctx.wants_keyboard_input());
    esc(&mut h);
    assert!(!open(&h, PanelId::FindReplace));
}

#[test]
fn a_menu_takes_the_press_and_nothing_else_happens() -> Result<(), String> {
    for button in ["script_console.snippets", "top.file"] {
        let mut h = Harness::new();
        h.open(PanelId::ScriptConsole, PanelPlacement::Floating);
        h.open(PanelId::Erc, PanelPlacement::Floating);
        h.open(PanelId::ScriptConsole, PanelPlacement::Floating);
        h.app.set_tool(ActiveTool::Wire);
        h.idle(3);
        h.click(button)?;
        esc(&mut h);
        h.idle(3);
        assert!(open(&h, PanelId::ScriptConsole), "{button}");
        assert!(open(&h, PanelId::Erc), "{button}");
        assert_eq!(h.app.active_tool, ActiveTool::Wire, "{button}");
        // The menu is gone, so the next press moves on.
        esc(&mut h);
        assert_eq!(h.app.active_tool, ActiveTool::Select, "{button}");
    }
    Ok(())
}

#[test]
fn a_popup_on_screen_takes_the_press() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.set_tool(ActiveTool::Wire);
    h.idle(5);
    h.click("top.theme")?;
    assert!(h.ctx.memory(|m| m.any_popup_open()));
    esc(&mut h);
    assert!(!h.ctx.memory(|m| m.any_popup_open()));
    assert_eq!(h.app.active_tool, ActiveTool::Wire);
    Ok(())
}

#[test]
fn a_popup_left_behind_does_not_swallow_the_press() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.set_tool(ActiveTool::Wire);
    h.app.double_click_popup_editor = false;
    let vsrc_idx = h
        .app
        .session
        .document
        .as_schematic()
        .and_then(|s| {
            s.instances
                .iter()
                .position(|i| i.symbol.to_ascii_lowercase().contains("vsource"))
        })
        .ok_or("no vsource in default schematic")?;
    let _ = h
        .app
        .session
        .execute("sel.set", &serde_json::json!({ "instances": [vsrc_idx] }));
    h.app.sync_from_revision();
    h.open(PanelId::Inspector, PanelPlacement::Floating);
    h.idle(5);
    h.click("inspector.source.kind")?;
    // The card collapses and leaves the Select list's popup behind.
    h.app.set_panel_collapsed(PanelId::Inspector, true);
    h.idle(5);
    assert!(
        h.ctx.memory(|m| m.any_popup_open()),
        "no stale popup to test"
    );
    esc(&mut h);
    assert!(!h.ctx.memory(|m| m.any_popup_open()));
    assert_eq!(h.app.active_tool, ActiveTool::Select);
    Ok(())
}
