// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for docking, dock tabs, full tabs and the Inspector.

mod dock_support;

use dock_support::{H, Harness, RAW, W, WORKSPACE, placements, prefix};
use egui::{Key, Modifiers, Pos2, Vec2};
use lunarschem_ui_egui::{ActiveTool, PanelId, PanelPlacement, WaveformViewMode};

#[test]
fn header_switcher_moves_a_panel_through_every_placement() -> Result<(), String> {
    for id in WORKSPACE {
        let mut h = Harness::new();
        h.app.deliver_raw_import("test.raw", RAW);
        h.open(id, PanelPlacement::Floating);
        for (placement, name) in placements(id) {
            h.click(&format!("{}.placement.{name}", prefix(id)))?;
            assert_eq!(h.app.panels.get(id).placement, placement, "{id:?} {name}");
            assert!(h.rect(id).is_some(), "{id:?} {name}");
        }
        // Only a floating window, the last stop without a full tab, collapses.
        let floating = h.app.panels.get(id).placement == PanelPlacement::Floating;
        assert_eq!(
            h.has(&format!("{}.collapse", prefix(id))),
            floating,
            "{id:?}"
        );
    }
    Ok(())
}

#[test]
fn two_panels_on_one_side_share_it_as_tabs() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.open(PanelId::ScriptConsole, PanelPlacement::DockRight);
    assert!(h.has("waveform.dock_tab") && h.has("script_console.dock_tab"));
    assert!(!h.has("script_console.collapse"));
    assert!(h.rect(PanelId::ScriptConsole).is_some());
    assert!(h.rect(PanelId::Waveforms).is_none());

    h.click("waveform.dock_tab")?;
    assert!(h.rect(PanelId::Waveforms).is_some());
    assert!(h.rect(PanelId::ScriptConsole).is_none());
    assert!(!h.app.script_console.editor_has_focus);
    assert_eq!(h.app.waveform_mode(), WaveformViewMode::SplitRight);

    h.click("script_console.dock_tab")?;
    assert!(h.app.script_console.editor_has_focus);
    h.click("script_console.dock_tab.close")?;
    assert!(!h.app.panels.script_console.open);
    assert!(h.rect(PanelId::Waveforms).is_some());
    assert!(!h.has("waveform.dock_tab"));
    Ok(())
}

#[test]
fn right_and_bottom_docks_shrink_the_canvas_and_fit_stays_inside() -> Result<(), String> {
    let mut h = Harness::new();
    let before = h.canvas()?;
    h.app.deliver_raw_import("test.raw", RAW);
    h.open(PanelId::Netlist, PanelPlacement::DockBottom);
    let canvas = h.canvas()?;
    assert!(canvas.width() < before.width() - 250.0, "{canvas:?}");
    assert!(canvas.height() < before.height() - 150.0, "{canvas:?}");

    h.key(Key::F, Modifiers::NONE);
    let visible = h.app.last_layout.unoccluded_rect.ok_or("no viewport")?;
    let bounds = h.app.current_scene().bounds.ok_or("empty scene")?;
    for corner in [bounds.min, bounds.max] {
        let at = h.app.camera.world_to_screen(corner);
        assert!(
            at.x >= visible.x - 1.0
                && at.x <= visible.x + visible.width + 1.0
                && at.y >= visible.y - 1.0
                && at.y <= visible.y + visible.height + 1.0,
            "{at:?} outside {visible:?}"
        );
        assert!(canvas.contains(Pos2::new(at.x as f32, at.y as f32)));
    }
    Ok(())
}

#[test]
fn dock_resize_by_drag_does_not_snap_back() -> Result<(), String> {
    for id in WORKSPACE {
        for placement in [PanelPlacement::DockRight, PanelPlacement::DockBottom] {
            let mut h = Harness::new();
            h.app.deliver_raw_import("test.raw", RAW);
            h.app.close_panel(PanelId::Waveforms);
            h.open(id, placement);
            let start = h.rect(id).ok_or("not docked")?;
            h.idle(10);
            assert_eq!(h.rect(id), Some(start), "{id:?} {placement:?}: drifts");

            let right = placement == PanelPlacement::DockRight;
            let (from, delta) = if right {
                (
                    Pos2::new(start.left(), start.center().y),
                    Vec2::new(-90.0, 0.0),
                )
            } else {
                (
                    Pos2::new(start.center().x, start.top()),
                    Vec2::new(0.0, -90.0),
                )
            };
            h.drag(from, from + delta);
            let grown = h.rect(id).ok_or("gone")?;
            let gained = if right {
                grown.width() - start.width()
            } else {
                grown.height() - start.height()
            };
            assert!(
                (gained - 90.0).abs() <= 6.0,
                "{id:?} {placement:?}: gained {gained}"
            );
            for _ in 0..10 {
                h.idle(1);
                assert_eq!(h.rect(id), Some(grown), "{id:?} {placement:?}: unstable");
            }
        }
    }
    Ok(())
}

#[test]
fn right_dock_collapses_the_inspector_and_restores_it() {
    let mut h = Harness::new();
    assert!(!h.app.panels.inspector.collapsed);
    h.open(PanelId::Netlist, PanelPlacement::DockRight);
    assert!(h.app.panels.inspector.collapsed);
    h.open(PanelId::ScriptConsole, PanelPlacement::DockRight);
    h.app.close_panel(PanelId::Netlist);
    assert!(h.app.panels.inspector.collapsed);
    h.app.close_panel(PanelId::ScriptConsole);
    assert!(!h.app.panels.inspector.collapsed);

    // A manual change while docked is kept.
    h.app.panels.set_collapsed(PanelId::Inspector, true);
    h.open(PanelId::Netlist, PanelPlacement::DockRight);
    h.app.set_panel_collapsed(PanelId::Inspector, false);
    h.idle(3);
    assert!(!h.app.panels.inspector.collapsed);
    h.app.close_panel(PanelId::Netlist);
    assert!(!h.app.panels.inspector.collapsed);
}

#[test]
fn a_dock_hidden_by_a_symbol_takes_no_space() -> Result<(), String> {
    let mut h = Harness::new();
    h.open(PanelId::Netlist, PanelPlacement::DockRight);
    h.app.load_document_text(
        "part.sym",
        "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1\"}\n",
    )?;
    h.idle(5);
    assert!(h.app.panels.netlist.open);
    assert!(h.rect(PanelId::Netlist).is_none());
    assert_eq!(h.canvas()?.right(), W);
    assert!(!h.app.panels.inspector.collapsed);
    Ok(())
}

#[test]
fn full_tab_shortcuts_leave_the_schematic_alone() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.app.select_all();
    h.open(PanelId::Netlist, PanelPlacement::FullTab);
    assert!(h.has("netlist_preview.top_tab"));
    let revision = h.app.session.revision();
    let selection = h.app.session.selection.clone();
    // Esc is not in this list: it returns to the document
    // (`escape_leaves_a_full_tab_and_keeps_it_open`).
    for key in [Key::W, Key::R, Key::Delete, Key::Backspace, Key::X] {
        h.key(key, Modifiers::NONE);
    }
    for key in [Key::X, Key::D, Key::Z, Key::A] {
        h.key(key, Modifiers::COMMAND);
    }
    assert_eq!(h.app.session.revision(), revision);
    assert_eq!(h.app.session.selection, selection);
    assert_eq!(h.app.active_tool, ActiveTool::Select);

    // The floating console opens over the tab without leaving it.
    h.key(Key::Backtick, Modifiers::CTRL);
    assert!(h.rect(PanelId::ScriptConsole).is_some());
    assert!(h.rect(PanelId::Netlist).is_some());
    h.key(Key::Backtick, Modifiers::CTRL);
    assert!(!h.app.panels.script_console.open);

    // A document tab returns to the schematic and keeps the panel tab.
    h.click("top.tab.0")?;
    assert!(h.rect(PanelId::Netlist).is_none());
    assert!(h.app.panel_open_here(PanelId::Netlist));
    h.click("netlist_preview.top_tab")?;
    assert!(h.rect(PanelId::Netlist).is_some());
    h.click("netlist_preview.top_tab.close")?;
    assert!(!h.app.panel_open_here(PanelId::Netlist));
    Ok(())
}

#[test]
fn narrow_window_with_a_right_dock_keeps_a_canvas() -> Result<(), String> {
    for id in WORKSPACE {
        let mut h = Harness::new();
        h.open(id, PanelPlacement::DockRight);
        h.size = Vec2::new(640.0, 740.0);
        h.idle(5);
        assert!(h.canvas()?.width() >= 120.0, "{id:?}: {:?}", h.canvas()?);
    }
    Ok(())
}

/// Header and tab controls of a dock at its narrowest or lowest.
#[test]
fn dock_headers_and_tabs_do_not_overlap_at_minimum_size() -> Result<(), String> {
    let mut failures = Vec::new();
    for font in [13.0, 20.0] {
        for placement in [PanelPlacement::DockRight, PanelPlacement::DockBottom] {
            for tabbed in [false, true] {
                for id in WORKSPACE {
                    let mut h = Harness::new();
                    h.app.set_ui_font_size(font);
                    h.app.deliver_raw_import("test.raw", RAW);
                    h.app.close_panel(PanelId::Waveforms);
                    if tabbed {
                        for other in WORKSPACE {
                            h.open(other, placement);
                        }
                    }
                    h.open(id, placement);
                    let start = h.rect(id).ok_or("not docked")?;
                    let from = if placement == PanelPlacement::DockRight {
                        Pos2::new(start.left(), start.center().y)
                    } else {
                        Pos2::new(start.center().x, start.top())
                    };
                    let to = if placement == PanelPlacement::DockRight {
                        Pos2::new(W, from.y)
                    } else {
                        Pos2::new(from.x, H)
                    };
                    h.drag(from, to);
                    let dock = h.rect(id).ok_or("gone")?;
                    let p = prefix(id);
                    let mut names: Vec<String> = placements(id)
                        .map(|(_, n)| format!("{p}.placement.{n}"))
                        .collect();
                    if tabbed {
                        for other in WORKSPACE {
                            names.push(format!("{}.dock_tab", prefix(other)));
                            names.push(format!("{}.dock_tab.close", prefix(other)));
                        }
                    } else {
                        names.push(format!("{p}.title"));
                        names.push(format!("{p}.close"));
                    }
                    if id == PanelId::Netlist {
                        names.push(format!("{p}.copy"));
                        names.push(format!("{p}.export"));
                    }
                    let rects = names
                        .iter()
                        .map(|n| h.control(n))
                        .collect::<Result<Vec<_>, _>>()?;
                    let case = format!("{font}pt {id:?} {placement:?} tabbed={tabbed}");
                    for (i, a) in rects.iter().enumerate() {
                        if !dock.contains_rect(a.shrink(1.0)) {
                            failures.push(format!("{case}: {} {a:?} outside {dock:?}", names[i]));
                        }
                        for (j, b) in rects.iter().enumerate().skip(i + 1) {
                            if a.shrink(1.0).intersects(b.shrink(1.0)) {
                                failures
                                    .push(format!("{case}: {} overlaps {}", names[i], names[j]));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

#[test]
fn switching_dock_tabs_does_not_resize_the_dock() -> Result<(), String> {
    for placement in [PanelPlacement::DockRight, PanelPlacement::DockBottom] {
        let mut h = Harness::new();
        h.app.deliver_raw_import("test.raw", RAW);
        h.open(PanelId::ScriptConsole, placement);
        h.open(PanelId::Waveforms, placement);
        let start = h.rect(PanelId::Waveforms).ok_or("not docked")?;
        let right = placement == PanelPlacement::DockRight;
        let from = if right {
            Pos2::new(start.left(), start.center().y)
        } else {
            Pos2::new(start.center().x, start.top())
        };
        let to = if right {
            Pos2::new(W, from.y)
        } else {
            Pos2::new(from.x, H)
        };
        h.drag(from, to);
        let shrunk = h.rect(PanelId::Waveforms).ok_or("gone")?;
        h.click("script_console.dock_tab")?;
        let other = h.rect(PanelId::ScriptConsole).ok_or("no console")?;
        h.click("waveform.dock_tab")?;
        let back = h.rect(PanelId::Waveforms).ok_or("gone")?;
        assert_eq!(shrunk.size(), other.size(), "{placement:?}");
        assert_eq!(shrunk.size(), back.size(), "{placement:?}");
    }
    Ok(())
}

#[test]
fn palette_commands_leave_a_full_tab_only_when_they_need_the_canvas() -> Result<(), String> {
    for (command, needs_canvas) in [
        ("lib.list", true),
        ("doc.find", true),
        ("erc.run", true),
        ("sel.all", true),
        ("edit.undo", true),
        ("sim.run", false),
        ("script.eval", false),
    ] {
        let mut h = Harness::new();
        h.open(PanelId::Netlist, PanelPlacement::FullTab);
        h.app.execute_palette_command(command);
        h.idle(3);
        assert_eq!(
            h.rect(PanelId::Netlist).is_none(),
            needs_canvas,
            "{command}"
        );
        if command == "lib.list" {
            assert!(
                h.app.last_layout.component_picker_rect.is_some(),
                "no picker"
            );
        }
    }
    Ok(())
}

#[test]
fn restoring_the_workspace_returns_to_the_documents() {
    let mut h = Harness::new();
    h.open(PanelId::Netlist, PanelPlacement::FullTab);
    let restored = h.app.replace_workspace_tabs(
        vec![lunarschem_ui_egui::RestoredTabInput {
            title: "a.sch".to_owned(),
            text: "v {xschem version=3.4.8}\n".to_owned(),
            source_path: None,
            dirty: false,
            unsaved_sheets: Vec::new(),
            sheets: Vec::new(),
            history: None,
        }],
        0,
        &[],
    );
    assert_eq!(restored, 1);
    h.idle(3);
    assert!(h.rect(PanelId::Netlist).is_none());
    // The tab went with the document it belonged to.
    assert!(!h.app.panel_open_here(PanelId::Netlist));
    assert!(!h.has("netlist_preview.top_tab"));
}
