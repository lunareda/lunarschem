// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for pinned panels: copies that stay with one document.

mod dock_support;

use dock_support::{Harness, RAW};
use egui::{Key, Modifiers, Pos2};
use ferroschem_ui_egui::{
    FloatingId, MAX_PINNED_PANELS, PanelId, PanelPlacement, PlatformRequest, SimDelivery,
    SimRunStatus,
};

const SHEET: &str = "(ferroschem_sch (version 1))\n";

/// A harness with the sample as tab A, and `key` pinned for it.
fn pinned(kind: PanelId) -> Result<(Harness, u64), String> {
    let mut h = Harness::new();
    let key = h.app.pin_panel(kind)?;
    h.idle(5);
    Ok((h, key))
}

/// Open a second, empty schematic and make it active.
fn open_b(h: &mut Harness) -> Result<u64, String> {
    let id = h.app.open_document_in_new_tab("b.fsch", SHEET, None)?;
    h.idle(5);
    Ok(id)
}

fn id(key: u64, control: &str) -> String {
    format!("pinned.{key}.{control}")
}

/// Press the title of a pinned panel, which brings it to the front.
fn front(h: &mut Harness, key: u64, prefix: &str) -> Result<(), String> {
    h.click(&id(key, &format!("{prefix}.title")))
}

fn documents(h: &Harness) -> Vec<(u64, String)> {
    h.app
        .tab_summaries()
        .into_iter()
        .map(|tab| (tab.id, tab.title))
        .collect()
}

fn traces(h: &Harness) -> usize {
    h.app.waveform_ui.total_trace_count()
}

fn run_requests(h: &mut Harness) -> Vec<(u64, u64)> {
    h.app
        .drain_platform_requests()
        .into_iter()
        .filter_map(|request| match request {
            PlatformRequest::RunSimulation { run_id, tab_id, .. } => Some((run_id, tab_id)),
            _ => None,
        })
        .collect()
}

fn delivery() -> SimDelivery {
    SimDelivery {
        raw_bytes: RAW.to_vec(),
        log: String::new(),
        simulator_version: None,
        duration_ms: None,
    }
}

/// Every piece of text painted in one more frame.
fn shown_text(h: &mut Harness) -> Vec<String> {
    fn text(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| text(s, out)),
            _ => {}
        }
    }
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, h.size)),
        ..egui::RawInput::default()
    };
    let app = &mut h.app;
    let output = h.ctx.run(input, |ctx| app.ui(ctx));
    let mut all = Vec::new();
    for clipped in &output.shapes {
        text(&clipped.shape, &mut all);
    }
    all
}

/// egui paints a warning where two widgets share an id.
fn assert_no_id_clash(h: &mut Harness) {
    assert!(
        !shown_text(h).iter().any(|t| t.contains("use of")),
        "id clash"
    );
}

/// Type into the expression field of a viewer's dialog.
fn type_expression(h: &mut Harness, field: &str, text: &str) -> Result<(), String> {
    h.click(field)?;
    h.frame(vec![egui::Event::Text(text.to_owned())]);
    h.idle(2);
    Ok(())
}

#[test]
fn a_pinned_netlist_stays_with_its_document() -> Result<(), String> {
    let (mut h, key) = pinned(PanelId::Netlist)?;
    let a = h.app.active_tab_id();
    let a_name = h.app.document_title(a);
    let b = open_b(&mut h)?;
    h.app
        .set_panel_placement(PanelId::Netlist, PanelPlacement::Floating);
    h.open(PanelId::Netlist, PanelPlacement::Floating);

    assert_eq!(h.app.active_tab_id(), b);
    assert!(h.has(&id(key, "netlist_preview.format.spice")));
    assert!(h.has("netlist_preview.format.spice"));
    assert_eq!(h.app.pinned_panels()[0].tab_id(), a);
    assert_eq!(h.app.netlist_preview.top_name.as_deref(), Some("b.fsch"));
    assert!(a_name.len() > 1);
    assert_no_id_clash(&mut h);

    // A format change in the pinned copy leaves the main one alone.
    front(&mut h, key, "netlist_preview")?;
    h.click(&id(key, "netlist_preview.format.vhdl"))?;
    assert_eq!(h.app.netlist_preview.format.label(), "SPICE");
    assert_eq!(h.app.active_tab_id(), b);
    Ok(())
}

#[test]
fn a_change_in_one_waveform_copy_does_not_reach_the_other() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    let key = h.app.pin_panel(PanelId::Waveforms)?;
    h.idle(5);
    let before = traces(&h);
    assert_eq!(before, 1);
    assert_no_id_clash(&mut h);

    // Main and pinned show the same document.
    front(&mut h, key, "waveform")?;
    h.click(&id(key, "waveform.add_pane"))?;
    h.click(&id(key, "waveform.log_x"))?;
    assert_eq!(h.app.waveform_ui.panes.len(), 1);
    assert_eq!(h.app.waveform_ui.x_scale_override, None);
    assert!(h.has(&id(key, "waveform.plot")));

    h.app.waveform_ui.panes.clear();
    open_b(&mut h)?;
    assert!(h.has(&id(key, "waveform.plot")));
    assert_eq!(traces(&h), 0);
    assert!(h.app.session.sim_dataset().is_none());
    Ok(())
}

#[test]
fn each_copy_has_its_own_axis_dialog() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    let key = h.app.pin_panel(PanelId::Waveforms)?;
    h.idle(5);
    front(&mut h, key, "waveform")?;
    h.click(&id(key, "waveform.add_expr"))?;
    assert!(
        h.app.waveform_ui.axis_dialog.is_none(),
        "main dialog opened"
    );
    // Esc closes the dialog before the panel.
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.app.pinned_panels().len(), 1);
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.app.pinned_panels().is_empty());

    h.click("waveform.add_expr")?;
    assert!(h.app.waveform_ui.axis_dialog.is_some());
    Ok(())
}

#[test]
fn a_run_from_a_pinned_sim_setup_belongs_to_its_document() -> Result<(), String> {
    let (mut h, key) = pinned(PanelId::SimSetup)?;
    let a = h.app.active_tab_id();
    let waves = h.app.pin_panel(PanelId::Waveforms)?;
    let b = open_b(&mut h)?;
    let inspector = h.app.inspector_collapsed;
    h.app.drain_platform_requests();
    // Out of the way of the button.
    h.app.set_pinned_collapsed(waves, true);
    front(&mut h, key, "sim.drawer")?;
    h.click(&id(key, "sim.run"))?;

    let runs = run_requests(&mut h);
    assert_eq!(runs.len(), 1);
    let (run_id, tab_id) = runs[0];
    assert_eq!(tab_id, a);
    assert_eq!(h.app.active_tab_id(), b);
    assert_eq!(h.app.sim_ui.status, SimRunStatus::Idle);

    h.app.deliver_sim_result(run_id, tab_id, Ok(delivery()));
    h.app.set_pinned_collapsed(waves, false);
    h.idle(10);
    assert!(
        h.has(&id(waves, "waveform.plot")),
        "no plot in pinned panel"
    );
    assert!(!h.app.panels.waveforms.open);
    assert!(h.app.session.sim_dataset().is_none());
    assert_eq!(h.app.inspector_collapsed, inspector);
    assert_eq!(h.app.active_tab_id(), b);
    Ok(())
}

#[test]
fn a_symbol_in_front_keeps_the_panels_and_the_inspector() -> Result<(), String> {
    let (mut h, key) = pinned(PanelId::Erc)?;
    h.app.open_new_symbol_tab();
    h.idle(5);
    let inspector = h.app.inspector_collapsed;
    assert!(h.has(&id(key, "erc.rerun")));
    front(&mut h, key, "erc")?;
    h.click(&id(key, "erc.rerun"))?;
    assert!(!h.app.panels.erc.open, "the main ERC panel opened");
    assert_eq!(h.app.inspector_collapsed, inspector);
    assert!(h.app.session.document.as_schematic().is_none());
    assert!(h.app.erc_panel.report.is_none());
    Ok(())
}

#[test]
fn an_erc_row_switches_to_its_document() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.run_erc();
    let has_issue = h
        .app
        .erc_panel
        .report
        .as_ref()
        .is_some_and(|r| !r.issues.is_empty());
    if !has_issue {
        h.app.load_document_text(
            "loose.sch",
            "v {xschem version=3.4.5 file_version=1.2}\nN 0 0 40 0 {}\n",
        )?;
        h.app.run_erc();
    }
    h.app.close_panel(PanelId::Erc);
    let a = h.app.active_tab_id();
    let key = h.app.pin_panel(PanelId::Erc)?;
    open_b(&mut h)?;
    let before = documents(&h);
    front(&mut h, key, "erc")?;
    h.click(&id(key, "erc.issue.0"))?;
    assert_eq!(h.app.active_tab_id(), a);
    assert_eq!(documents(&h), before);
    assert_eq!(h.app.pinned_panels().len(), 1);
    Ok(())
}

#[test]
fn closing_the_document_closes_its_panels() -> Result<(), String> {
    let (mut h, _) = pinned(PanelId::Netlist)?;
    let a = h.app.active_tab_id();
    h.app.commit_wire(
        ferroschem_core::Point::new(0.0, 0.0),
        ferroschem_core::Point::new(40.0, 0.0),
        ferroschem_ui_egui::WireElbowMode::HorizontalFirst,
    );
    open_b(&mut h)?;
    let other = h.app.pin_panel(PanelId::Netlist)?;

    let index = documents(&h)
        .iter()
        .position(|(id, _)| *id == a)
        .ok_or("no tab")?;
    assert!(!h.app.request_close_tab(index), "expected a prompt");
    h.idle(3);
    h.app.cancel_pending_tab_close();
    assert_eq!(h.app.pinned_panels().len(), 2);

    h.app.request_close_tab(index);
    h.app.confirm_discard_pending_tab_close();
    h.idle(3);
    let left: Vec<u64> = h.app.pinned_panels().iter().map(|p| p.key()).collect();
    assert_eq!(left, [other]);

    // The last tab is blanked rather than removed; its panels still go.
    assert!(h.app.close_tab(0));
    assert!(h.app.pinned_panels().is_empty());
    Ok(())
}

#[test]
fn a_replaced_document_keeps_its_panel() -> Result<(), String> {
    let (mut h, key) = pinned(PanelId::Netlist)?;
    h.app.load_document_text("next.fsch", SHEET)?;
    open_b(&mut h)?;
    let panel = &h.app.pinned_panels()[0];
    assert_eq!(h.app.document_title(panel.tab_id()), "next.fsch");
    assert!(h.has(&id(key, "netlist_preview.format.spice")));

    h.app.replace_workspace_tabs(
        vec![ferroschem_ui_egui::RestoredTabInput {
            title: "r.fsch".to_owned(),
            source_path: None,
            text: SHEET.to_owned(),
            dirty: false,
        }],
        0,
        &[],
    );
    assert!(h.app.pinned_panels().is_empty());
    Ok(())
}

#[test]
fn esc_closes_the_front_floating_panel_one_at_a_time() -> Result<(), String> {
    let (mut h, first) = pinned(PanelId::Netlist)?;
    h.open(PanelId::Erc, PanelPlacement::Floating);
    h.app.pin_panel(PanelId::SimSetup)?;
    h.idle(5);
    let keys =
        |h: &Harness| -> Vec<u64> { h.app.pinned_panels().iter().map(|p| p.key()).collect() };

    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(keys(&h), [first]);
    assert!(h.app.panels.erc.open);
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.app.panels.erc.open);
    assert_eq!(keys(&h), [first]);
    h.key(Key::Escape, Modifiers::NONE);
    assert!(keys(&h).is_empty());
    Ok(())
}

#[test]
fn new_panels_are_offset_and_stop_at_the_limit() -> Result<(), String> {
    let mut h = Harness::new();
    let mut keys = Vec::new();
    for _ in 0..MAX_PINNED_PANELS {
        keys.push(h.app.pin_panel(PanelId::Netlist)?);
    }
    h.idle(5);
    let mut corners: Vec<(i32, i32)> = keys
        .iter()
        .map(|&key| {
            let r = h.control(&id(key, "window"))?;
            #[allow(clippy::cast_possible_truncation)]
            Ok((r.left() as i32, r.top() as i32))
        })
        .collect::<Result<_, String>>()?;
    corners.sort_unstable();
    corners.dedup();
    assert_eq!(corners.len(), MAX_PINNED_PANELS);

    assert!(h.app.pin_panel(PanelId::Netlist).is_err());
    assert!(
        h.app
            .last_command_error
            .as_deref()
            .is_some_and(|e| e.contains("16"))
    );
    assert_eq!(h.app.pinned_panels().len(), MAX_PINNED_PANELS);
    Ok(())
}

#[test]
fn no_tab_is_lost_while_panels_of_other_documents_are_drawn() -> Result<(), String> {
    let (mut h, _) = pinned(PanelId::Netlist)?;
    h.app.pin_panel(PanelId::Erc)?;
    open_b(&mut h)?;
    h.app.pin_panel(PanelId::SimSetup)?;
    h.app.pin_panel(PanelId::Waveforms)?;
    h.app.open_new_symbol_tab();
    h.idle(3);
    let before = documents(&h);
    let active = h.app.active_tab_id();
    h.idle(100);
    assert_eq!(documents(&h), before);
    assert_eq!(h.app.active_tab_id(), active);
    Ok(())
}

#[test]
fn the_header_button_pins_and_a_card_collapses() -> Result<(), String> {
    let mut h = Harness::new();
    h.open(PanelId::Netlist, PanelPlacement::DockRight);
    h.click("netlist_preview.pin")?;
    let key = h.app.pinned_panels().first().ok_or("not pinned")?.key();
    assert!(!h.has(&id(key, "netlist_preview.pin")));
    assert!(!h.has(&id(key, "netlist_preview.placement.tab")));

    h.click(&id(key, "netlist_preview.collapse"))?;
    assert!(h.app.pinned_panels()[0].collapsed());
    h.click(&id(key, "netlist_preview.expand"))?;
    assert!(!h.app.pinned_panels()[0].collapsed());

    // It stays over a full tab, and is not on the Home page.
    h.open(PanelId::Waveforms, PanelPlacement::FullTab);
    assert!(h.has(&id(key, "netlist_preview.title")));
    h.click(&id(key, "netlist_preview.close"))?;
    assert!(h.app.pinned_panels().iter().all(|p| !p.is_copy()));
    Ok(())
}

#[test]
fn a_raw_file_asked_for_in_a_pinned_viewer_goes_to_its_document() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    let a = h.app.active_tab_id();
    let key = h.app.pin_panel(PanelId::Waveforms)?;
    let b = open_b(&mut h)?;
    h.app.close_panel(PanelId::Waveforms);
    h.app.drain_platform_requests();
    front(&mut h, key, "waveform")?;
    h.click(&id(key, "waveform.overlay_raw"))?;
    assert_eq!(h.app.active_tab_id(), b);
    assert!(
        h.app
            .drain_platform_requests()
            .contains(&PlatformRequest::ImportRawFile {
                tab_id: a,
                append: true
            })
    );

    h.app.deliver_raw_import_to(a, "more.raw", RAW, true, None);
    h.idle(5);
    assert_eq!(h.app.active_tab_id(), b);
    assert!(h.app.session.sim_dataset().is_none());
    assert!(!h.app.panels.waveforms.open);
    h.app.switch_tab(0);
    assert_eq!(h.app.session.sim_dataset().map(|d| d.plots.len()), Some(2));

    h.app.switch_tab(1);
    h.app
        .deliver_raw_stream_to(a, "new.raw", std::io::Cursor::new(RAW), false, None);
    h.app.switch_tab(0);
    assert_eq!(h.app.session.sim_dataset().map(|d| d.plots.len()), Some(1));
    Ok(())
}

#[test]
fn a_raw_file_for_a_closed_tab_is_dropped() -> Result<(), String> {
    let mut h = Harness::new();
    let a = h.app.active_tab_id();
    open_b(&mut h)?;
    assert!(h.app.close_tab(0));
    h.app.deliver_raw_import_to(a, "late.raw", RAW, false, None);
    h.app
        .deliver_raw_import_to(a, "bad.raw", b"junk", false, None);
    assert!(h.app.session.sim_dataset().is_none());
    assert!(h.app.last_command_error.is_none());

    // Closing the only tab leaves a blank one that is not the same document.
    let b = h.app.active_tab_id();
    assert!(h.app.close_tab(0));
    assert_ne!(h.app.active_tab_id(), b);
    h.app.deliver_raw_import_to(b, "late.raw", RAW, false, None);
    assert!(h.app.session.sim_dataset().is_none());
    Ok(())
}

#[test]
fn enter_and_esc_act_on_the_front_dialog_only() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    let key = h.app.pin_panel(PanelId::Waveforms)?;
    h.idle(5);
    front(&mut h, key, "waveform")?;
    h.click(&id(key, "waveform.add_expr"))?;
    // The main viewer is docked, so it is not covered by the pinned one.
    h.click("waveform.add_expr")?;
    let main = h.control("waveform.dialog")?;
    let copy = h.control(&id(key, "waveform.dialog"))?;
    assert!(!main.intersects(copy), "{main:?} covers {copy:?}");
    assert_no_id_clash(&mut h);

    type_expression(&mut h, &id(key, "waveform.dialog.expr"), "v(vin)*2")?;
    type_expression(&mut h, "waveform.dialog.expr", "v(vin)*3")?;
    let traces_before = traces(&h);
    // The main dialog was pressed last.
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.app.waveform_ui.axis_dialog.is_none());
    assert_eq!(traces(&h), traces_before + 1);
    assert!(h.has(&id(key, "waveform.dialog")));

    // A back dialog that is pressed comes to the front.
    h.click("waveform.add_expr")?;
    h.click(&id(key, "waveform.dialog.expr"))?;
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.app.waveform_ui.axis_dialog.is_some());
    assert!(!h.has(&id(key, "waveform.dialog")));
    assert_eq!(h.app.pinned_panels().len(), 1);
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.app.waveform_ui.axis_dialog.is_none());
    Ok(())
}

#[test]
fn a_cut_off_title_has_one_tooltip_with_the_path() -> Result<(), String> {
    let mut h = Harness::new();
    let name = "a_very_long_document_name_that_cannot_fit_in_any_header.fsch";
    let path = format!("/designs/{name}");
    h.app
        .open_document_in_new_tab(name, SHEET, Some(path.clone()))?;
    let key = h.app.pin_panel(PanelId::Netlist)?;
    h.app.switch_tab(0);
    h.idle(5);
    let title = h.control(&id(key, "netlist_preview.title"))?;
    h.frame(vec![egui::Event::PointerMoved(title.center())]);
    h.idle(90);
    let full = format!("Netlist Preview - {name} (copy)\n{path}");
    let about: Vec<String> = shown_text(&mut h)
        .into_iter()
        .filter(|t| t.starts_with("Netlist Preview - "))
        .collect();
    // The title itself and one tooltip.
    assert_eq!(about, [format!("Netlist Preview - {name} (copy)"), full]);
    Ok(())
}

#[test]
fn a_pinned_netlist_follows_an_edit() -> Result<(), String> {
    let (mut h, _) = pinned(PanelId::Netlist)?;
    let has_c1 = |h: &mut Harness| shown_text(h).iter().any(|t| t.contains("100p"));
    assert!(has_c1(&mut h));
    let capacitor = h
        .app
        .session
        .document
        .as_schematic()
        .and_then(|s| {
            s.instances
                .iter()
                .position(|i| i.props.get("name") == Some("C1"))
        })
        .ok_or("no C1")?;
    h.app
        .session
        .execute("sel.set", &serde_json::json!({ "instances": [capacitor] }))
        .map_err(|e| e.to_string())?;
    h.app.delete_selection()?;
    h.idle(3);
    assert!(!has_c1(&mut h));
    open_b(&mut h)?;
    assert!(!has_c1(&mut h));
    Ok(())
}

#[test]
fn a_replaced_blank_tab_hands_over_its_panels() -> Result<(), String> {
    let mut h = Harness::new();
    let blank = h.app.open_new_tab();
    let key = h.app.pin_panel(PanelId::Netlist)?;
    let opened = h.app.open_document("c.fsch", SHEET, None)?;
    h.idle(3);
    assert_ne!(opened, blank);
    let panel = &h.app.pinned_panels()[0];
    assert_eq!((panel.key(), panel.tab_id()), (key, opened));
    assert!(shown_text(&mut h).contains(&"Netlist Preview - c.fsch (copy)".to_owned()));
    Ok(())
}

#[test]
fn the_title_follows_save_as() -> Result<(), String> {
    let (mut h, _) = pinned(PanelId::Netlist)?;
    let a = h.app.active_tab_id();
    open_b(&mut h)?;
    assert!(
        h.app
            .mark_tab_saved(a, Some("/designs/renamed.fsch".to_owned()))
    );
    h.idle(3);
    assert!(shown_text(&mut h).contains(&"Netlist Preview - renamed.fsch (copy)".to_owned()));
    Ok(())
}

#[test]
fn a_press_brings_a_panel_to_the_front() -> Result<(), String> {
    let (mut h, first) = pinned(PanelId::Netlist)?;
    h.open(PanelId::Erc, PanelPlacement::Floating);
    let second = h.app.pin_panel(PanelId::Netlist)?;
    h.idle(5);
    let under = h.control(&id(first, "window"))?;
    let over = h.control(&id(second, "window"))?;
    let shared = under.intersect(over).center();
    let top = |h: &Harness| h.ctx.layer_id_at(shared);
    let second_layer = top(&h);
    assert_eq!(
        h.app.panels.stacking().next_back(),
        Some(FloatingId::Pinned(second))
    );

    // The strip of the first panel that the second leaves uncovered.
    let edge = Pos2::new(under.left() + 12.0, under.center().y);
    h.button(edge, true);
    h.button(edge, false);
    h.idle(5);
    assert_eq!(
        h.app.panels.stacking().next_back(),
        Some(FloatingId::Pinned(first))
    );
    assert_ne!(top(&h), second_layer);

    // And over it again, from the main panel.
    h.app.open_panel(PanelId::Erc);
    h.idle(5);
    assert_eq!(
        h.app.panels.stacking().next_back(),
        Some(FloatingId::Main(PanelId::Erc))
    );
    Ok(())
}

/// Whether `text` was painted whole, or `None` if it was not painted at all.
fn painted_whole(h: &mut Harness, text: &str) -> Option<bool> {
    fn find(shape: &egui::Shape, text: &str) -> Option<bool> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(!t.galley.elided),
            egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, text)),
            _ => None,
        }
    }
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, h.size)),
        ..egui::RawInput::default()
    };
    let app = &mut h.app;
    let output = h.ctx.run(input, |ctx| app.ui(ctx));
    output.shapes.iter().find_map(|c| find(&c.shape, text))
}

#[test]
fn a_pinned_title_uses_the_room_the_buttons_leave() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(3);
    let key = h.app.pin_panel(PanelId::Waveforms)?;
    h.idle(10);
    let name = h.app.document_title(h.app.active_tab_id());
    assert_eq!(
        painted_whole(&mut h, &format!("Waveforms - {name} (copy)")),
        Some(true)
    );
    let title = h.control(&id(key, "waveform.title"))?;
    let close = h.control(&id(key, "waveform.close"))?;
    assert!(title.right() < close.left());

    // A name that cannot fit is still cut short of the buttons.
    let long = format!("{}.fsch", "very_long_schematic_name".repeat(6));
    let b = h.app.open_document_in_new_tab(&long, SHEET, None)?;
    h.app.pin_panel(PanelId::Netlist)?;
    h.idle(10);
    assert_eq!(h.app.active_tab_id(), b);
    let other = h.app.pinned_panels()[1].key();
    let text = format!("Netlist Preview - {long} (copy)");
    assert_eq!(painted_whole(&mut h, &text), Some(false));
    let title = h.control(&id(other, "netlist_preview.title"))?;
    let close = h.control(&id(other, "netlist_preview.close"))?;
    assert!(title.right() < close.left(), "{title:?} {close:?}");
    assert!(title.width() > 350.0, "{title:?}");
    Ok(())
}

#[test]
fn a_new_copy_opens_beside_its_floating_source_else_in_the_middle() -> Result<(), String> {
    let mut h = Harness::new();
    h.open(PanelId::Netlist, PanelPlacement::Floating);
    let source = h.rect(PanelId::Netlist).ok_or("source")?;
    let first = h.app.pin_panel(PanelId::Netlist)?;
    let second = h.app.pin_panel(PanelId::Netlist)?;
    h.idle(10);
    let canvas = h.canvas()?;
    let a = h.control(&id(first, "window"))?;
    let b = h.control(&id(second, "window"))?;
    for copy in [a, b] {
        assert!(canvas.contains_rect(copy), "{copy:?}");
    }
    let offset = a.min - source.min;
    assert!(offset.x > 0.0 && offset.x <= 40.0, "{offset:?}");
    assert!(offset.y > 0.0 && offset.y <= 40.0, "{offset:?}");
    assert!((b.min - a.min).length() > 20.0);

    for placement in [PanelPlacement::DockRight, PanelPlacement::FullTab] {
        let mut h = Harness::new();
        h.open(PanelId::Netlist, placement);
        let key = h.app.pin_panel(PanelId::Netlist)?;
        h.idle(10);
        let copy = h.control(&id(key, "window"))?;
        // Over a full tab there is no canvas: its room is the space below the bar.
        let middle = h.app.last_layout.canvas_rect.map_or_else(
            || copy.center().x - h.size.x / 2.0,
            |canvas| copy.center().x - canvas.center().x,
        );
        assert!(middle.abs() < 40.0, "{placement:?}: {copy:?}");
    }
    Ok(())
}

#[test]
fn a_pinned_panel_stays_when_its_document_becomes_a_symbol() -> Result<(), String> {
    let (mut h, key) = pinned(PanelId::Netlist)?;
    h.app
        .session
        .execute("doc.new", &serde_json::json!({ "kind": "symbol" }))
        .map_err(|e| e.to_string())?;
    h.idle(5);
    h.control(&id(key, "panel.no_schematic"))?;
    assert!(h.control(&id(key, "netlist_preview.format.spice")).is_err());
    h.click(&id(key, "netlist_preview.close"))?;
    h.idle(3);
    assert!(h.app.pinned_panels().is_empty());
    Ok(())
}

#[test]
fn closing_a_tab_cancels_its_run() -> Result<(), String> {
    // Both the tab in front and one behind it.
    for behind in [false, true] {
        let mut h = Harness::new();
        h.app.trigger_run_sim();
        let (run, _) = *run_requests(&mut h).first().ok_or("no run")?;
        open_b(&mut h)?;
        if !behind {
            assert!(h.app.switch_tab(0));
        }
        h.app.drain_platform_requests();
        assert!(h.app.close_tab(0));
        let requests = h.app.drain_platform_requests();
        assert!(
            requests.iter().any(|r| matches!(
                r,
                PlatformRequest::CancelSimulation { run_id } if *run_id == run
            )),
            "behind={behind}: {requests:?}"
        );
    }
    Ok(())
}
