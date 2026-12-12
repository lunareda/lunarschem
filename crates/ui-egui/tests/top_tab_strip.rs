// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for the tab strip of the top bar.

mod dock_support;

use dock_support::{Harness, RAW};
use egui::{Key, Modifiers, Rect, Vec2};
use ferroschem_ui_egui::{PanelId, PanelPlacement, RibbonTab};

fn check(h: &Harness, names: &[String]) -> Result<(), String> {
    let bar = h.app.last_layout.top_bar_rect.ok_or("no top bar")?;
    let rects = names
        .iter()
        .map(|n| h.control(n).map(|r| (n, r)))
        .collect::<Result<Vec<(&String, Rect)>, _>>()?;
    for (i, (name, rect)) in rects.iter().enumerate() {
        if !(rect.width() >= 16.0 && bar.contains_rect(rect.shrink(0.5))) {
            return Err(format!("{name} {rect:?} not inside {bar:?}"));
        }
        for (other, b) in rects.iter().skip(i + 1) {
            if rect.shrink(0.5).intersects(b.shrink(0.5)) {
                return Err(format!("{name} overlaps {other}: {rect:?} {b:?}"));
            }
        }
    }
    Ok(())
}

#[test]
fn many_documents_and_panel_tabs_share_one_reachable_strip() -> Result<(), String> {
    let tabbed = [
        PanelId::Netlist,
        PanelId::Waveforms,
        PanelId::Erc,
        PanelId::SimSetup,
    ];
    for width in [1280.0, 640.0] {
        let mut h = Harness::new();
        h.size = Vec2::new(width, 740.0);
        for _ in 0..19 {
            h.app.open_new_tab();
        }
        for id in tabbed {
            h.open(id, PanelPlacement::FullTab);
        }
        let fixed = ["top.tab.new", "top.home", "top.theme", "top.script_console"];
        let in_reach = |h: &Harness, tab: String, close: String| {
            let mut names: Vec<String> = fixed.map(str::to_owned).to_vec();
            names.extend([tab, close.clone()]);
            check(h, &names).map_err(|e| format!("{width}: {e}"))?;
            if h.control(&close)?.right() > h.control("top.tab.new")?.left() {
                return Err(format!("{width}: {close} is past New Tab"));
            }
            Ok::<(), String>(())
        };
        for id in tabbed {
            h.app.open_panel(id);
            h.idle(40);
            let tab = format!("{}.top_tab", dock_support::prefix(id));
            let close = format!("{tab}.close");
            in_reach(&h, tab, close)?;
        }
        for index in [0, 19, 10] {
            h.app.switch_tab(index);
            h.idle(40);
            in_reach(
                &h,
                format!("top.tab.{index}"),
                format!("top.tab.close.{index}"),
            )?;
        }
        h.click("top.tab.new")?;
        assert_eq!(h.app.tab_summaries().len(), 21, "{width}");
    }
    Ok(())
}

#[test]
fn a_waveforms_tab_exists_only_while_it_is_open() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(10);
    assert!(!h.has("top.tab.waveforms"), "results alone made a tab");

    h.key(Key::W, Modifiers::SHIFT);
    h.idle(10);
    h.control("top.tab.waveforms")?;
    h.click("waveform.top_tab.close")?;
    assert!(!h.has("top.tab.waveforms"));
    assert!(h.rect(PanelId::Waveforms).is_none());
    h.canvas()?;
    assert!(
        h.app.session.sim_dataset().is_some(),
        "results were dropped"
    );

    h.key(Key::W, Modifiers::SHIFT);
    h.idle(10);
    assert!(h.rect(PanelId::Waveforms).is_some());
    h.control("top.tab.waveforms")?;
    Ok(())
}

#[test]
fn the_ribbon_opens_waveforms_without_results() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.ribbon_tab = RibbonTab::Simulate;
    h.idle(5);
    assert!(!h.has("top.tab.waveforms"));
    h.click("ribbon.sim.wave.full")?;
    h.control("top.tab.waveforms")?;
    assert!(h.rect(PanelId::Waveforms).is_some());
    Ok(())
}

#[test]
fn ctrl_w_closes_the_panel_tab_and_then_the_document() {
    let mut h = Harness::new();
    h.app.open_new_tab();
    h.open(PanelId::Netlist, PanelPlacement::FullTab);
    h.key(Key::W, Modifiers::COMMAND);
    assert!(!h.app.panels.netlist.open);
    assert_eq!(h.app.tab_count(), 2);
    h.key(Key::W, Modifiers::COMMAND);
    assert_eq!(h.app.tab_count(), 1);
}

#[test]
fn the_active_document_tab_scrolls_into_view() -> Result<(), String> {
    let mut h = Harness::new();
    for _ in 0..19 {
        h.app.open_new_tab();
    }
    for index in [0, 19, 10] {
        h.app.switch_tab(index);
        h.idle(40);
        let full = h.control(&format!("top.tab.{index}"))?;
        let close = h.control(&format!("top.tab.close.{index}"))?;
        assert!(full.width() > 40.0, "tab {index} hidden: {full:?}");
        check(&h, &[format!("top.tab.{index}"), "top.tab.new".to_owned()])?;
        assert!(close.right() <= h.control("top.tab.new")?.left(), "{index}");
    }
    Ok(())
}

#[test]
fn six_panel_tabs_never_cover_the_buttons_on_the_right() -> Result<(), String> {
    let tabbed = [
        PanelId::ScriptConsole,
        PanelId::Netlist,
        PanelId::Waveforms,
        PanelId::Erc,
        PanelId::SimSetup,
        PanelId::Assistant,
    ];
    let mut failures = Vec::new();
    for width in [480.0, 900.0] {
        for font in [15.0, 20.0] {
            let mut h = Harness::new();
            h.size = Vec2::new(width, 740.0);
            h.app.set_ui_font_size(font);
            h.app.deliver_raw_import("test.raw", RAW);
            for id in tabbed {
                h.open(id, PanelPlacement::FullTab);
            }
            for id in tabbed {
                h.app.open_panel(id);
                h.idle(40);
                let case = format!("{width} {font}pt {id:?}");
                let bar = h.app.last_layout.top_bar_rect.ok_or("no top bar")?;
                let prefix = dock_support::prefix(id);
                let mut names = vec![
                    "top.home".to_owned(),
                    "top.tab.new".to_owned(),
                    "top.theme".to_owned(),
                    "top.script_console".to_owned(),
                    "top.ai_assistant".to_owned(),
                    format!("{prefix}.top_tab"),
                ];
                names.extend(
                    tabbed
                        .iter()
                        .filter(|&&o| o != id)
                        .map(|&o| format!("{}.top_tab", dock_support::prefix(o))),
                );
                let mut visible = Vec::new();
                for (i, name) in names.iter().enumerate() {
                    let rect = h.control(name)?;
                    // Tabs scrolled out of view have no area; the rest must show.
                    let required = i < 6;
                    if rect.width() > 0.5 && rect.height() > 0.5 {
                        visible.push((name, rect));
                    }
                    if required && !(rect.width() >= 12.0 && bar.contains_rect(rect.shrink(0.5))) {
                        failures.push(format!("{case}: {name} {rect:?} not inside {bar:?}"));
                    }
                }
                for (i, (name, a)) in visible.iter().enumerate() {
                    for (other, b) in visible.iter().skip(i + 1) {
                        if a.shrink(0.5).intersects(b.shrink(0.5)) {
                            failures.push(format!("{case}: {name} {a:?} overlaps {other} {b:?}"));
                        }
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}
