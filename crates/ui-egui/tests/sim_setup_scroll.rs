// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless tests: the log at the foot of Simulation Setup can be scrolled to.

mod dock_support;

use dock_support::Harness;
use egui::{Event, Modifiers, MouseWheelUnit, Vec2};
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
