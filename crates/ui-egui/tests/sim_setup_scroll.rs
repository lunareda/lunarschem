// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless tests: the log at the foot of Simulation Setup can be scrolled to.

mod dock_support;

use dock_support::Harness;
use egui::{Event, Modifiers, MouseWheelUnit, Vec2};
use lunarschem_engine::NativeLibraryProvider;
use lunarschem_ui_egui::{PanelId, PanelPlacement, WebSimConfig};

#[test]
fn the_wheel_brings_the_log_into_view() -> Result<(), String> {
    let mut failures = Vec::new();
    // The web build adds a backend section, which pushes the log further down.
    for web in [false, true] {
        for placement in [
            PanelPlacement::Floating,
            PanelPlacement::DockLeft,
            PanelPlacement::DockRight,
            PanelPlacement::DockBottom,
        ] {
            for minimum in [false, true] {
                for with_log in [false, true] {
                    let case = format!("{placement:?} minimum={minimum} log={with_log} web={web}");
                    let mut h = Harness::new();
                    h.size = Vec2::new(1376.0, 640.0);
                    h.idle(5);
                    if web {
                        h.app.web_sim = Some(WebSimConfig::default());
                    }
                    h.open(PanelId::SimSetup, placement);
                    if with_log && !web {
                        let run = h.app.sim_ui.active_run_id;
                        assert!(run.is_none());
                        h.app.trigger_run_sim();
                        let run = h.app.sim_ui.active_run_id.ok_or("no run")?;
                        let tab = h.app.active_tab_id();
                        h.app.deliver_sim_result(
                            run,
                            tab,
                            Ok(lunarschem_ui_egui::SimDelivery {
                                raw_bytes: dock_support::RAW.to_vec(),
                                log: "a line of the ngspice log\n".repeat(200),
                                simulator_version: None,
                                duration_ms: Some(1),
                                digital_vcd: None,
                            }),
                        );
                        h.app.close_panel(PanelId::Waveforms);
                    }
                    h.app.sim_ui.show_log_preview = true;
                    h.app.sim_ui.show_deck_preview = false;
                    if minimum {
                        match placement {
                            PanelPlacement::Floating => {
                                h.app.panels.get_mut(PanelId::SimSetup).floating_size =
                                    Some(Vec2::ZERO);
                            }
                            _ => {
                                let dock = h.rect(PanelId::SimSetup).ok_or("no dock")?;
                                let (from, to) = if placement == PanelPlacement::DockLeft {
                                    let from = egui::pos2(dock.right(), dock.center().y);
                                    (from, egui::pos2(0.0, from.y))
                                } else if placement == PanelPlacement::DockRight {
                                    let from = egui::pos2(dock.left(), dock.center().y);
                                    (from, egui::pos2(1376.0, from.y))
                                } else {
                                    let from = egui::pos2(dock.center().x, dock.top());
                                    (from, egui::pos2(from.x, 640.0))
                                };
                                h.drag(from, to);
                            }
                        }
                    }
                    h.idle(30);
                    let panel = h.rect(PanelId::SimSetup).ok_or("not shown")?;
                    let zoom = h.app.camera.zoom;
                    h.frame(vec![Event::PointerMoved(panel.center())]);
                    for _ in 0..40 {
                        h.frame(vec![Event::MouseWheel {
                            unit: MouseWheelUnit::Point,
                            delta: Vec2::new(0.0, -60.0),
                            modifiers: Modifiers::NONE,
                        }]);
                        h.idle(4);
                        let preview = h.control("sim.preview")?;
                        // In view: it starts inside the panel, or fills it.
                        if preview.top() < panel.bottom() - 16.0 {
                            break;
                        }
                    }
                    let preview = h.control("sim.preview")?;
                    let seen = preview.intersect(panel);
                    if !(seen.height() >= 12.0 && seen.width() >= 40.0) {
                        failures.push(format!("{case}: {preview:?} in {panel:?}"));
                    }
                    if h.app.camera.zoom != zoom {
                        failures.push(format!("{case}: the canvas zoomed"));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

/// A folder with a PDK of two symbols, removed at the end.
struct Pdk(std::path::PathBuf);

impl Pdk {
    fn new() -> std::io::Result<Self> {
        let name = format!("lunarschem-ui-corner-{}", std::process::id());
        let pdk = Self(std::env::temp_dir().join(name));
        let parts = pdk.0.join("sky130A/libs.tech/xschem/sky130_fd_pr");
        std::fs::create_dir_all(&parts)?;
        let symbol = |k: &str| {
            format!(
                "v {{xschem version=3.4.8 file_version=1.2}}\nG {{}}\nK {{{k}}}\nV {{}}\nS {{}}\nE {{}}\n"
            )
        };
        let nfet = "type=nmos\nformat=\"X@name 0 sky130_fd_pr__nfet_01v8\"\ntemplate=\"name=M1\"";
        std::fs::write(parts.join("nfet_01v8.sym"), symbol(nfet))?;
        let corner =
            "type=netlist_commands\nformat=\".lib models.spice tt\"\ntemplate=\"name=CORNER\"";
        std::fs::write(parts.join("corner.sym"), symbol(corner))?;
        Ok(pdk)
    }
}

impl Drop for Pdk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_run_without_the_pdk_models_offers_the_part_that_loads_them()
-> Result<(), Box<dyn std::error::Error>> {
    let pdk = Pdk::new()?;
    let folders = [pdk.0.clone()];
    let provider = NativeLibraryProvider::discover_with_env(None, None, &folders, None);
    let mut h = Harness::new();
    h.app
        .set_library_provider(Some(std::sync::Arc::new(provider)));
    let place = serde_json::json!({ "symbol": "sky130_fd_pr/nfet_01v8.sym" });
    h.app.session.execute("sch.instance.place", &place)?;
    let count = |h: &Harness| {
        let sheet = h.app.session.document.as_schematic();
        sheet.map(|s| s.instances.len())
    };
    let before = count(&h);
    h.open(PanelId::SimSetup, PanelPlacement::DockRight);
    h.app.trigger_run_sim();
    let run = h.app.sim_ui.active_run_id.ok_or("no run")?;
    let tab = h.app.active_tab_id();
    let failed =
        "simulation execution failed: Error: unknown subckt: xm1 0 sky130_fd_pr__nfet_01v8";
    h.app.deliver_sim_result(run, tab, Err(failed.to_owned()));
    let said = h.app.last_error().ok_or("no error shown")?.to_owned();
    assert!(said.contains("sky130_fd_pr/corner.sym"), "{said}");
    h.idle(4);

    h.click("sim.add_corner")?;
    let deck = h.app.sim_ui.last_prepared_deck.clone().unwrap_or_default();
    assert!(deck.contains(".lib models.spice tt"), "{deck}");
    assert!(h.app.sim_ui.active_run_id.is_some_and(|id| id != run));
    h.idle(4);
    assert!(!h.has("sim.add_corner"));
    // It is an edit like any other.
    assert_ne!(count(&h), before);
    h.app.session.execute("edit.undo", &serde_json::json!({}))?;
    assert_eq!(count(&h), before);
    Ok(())
}

#[test]
fn a_run_without_a_part_says_so() -> Result<(), Box<dyn std::error::Error>> {
    let mut h = Harness::new();
    let sheet = "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {}\nV {}\nS {}\nE {}\nC {sky130_fd_pr/nfet_01v8.sym} 0 0 0 0 {name=M1}\n";
    let load = serde_json::json!({ "name": "n.sch", "text": sheet });
    h.app.session.execute("doc.load", &load)?;
    h.app.trigger_run_sim();
    let shown = h
        .app
        .toasts
        .texts()
        .any(|t| t.contains("not in the netlist"));
    assert!(shown);
    Ok(())
}
