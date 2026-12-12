// SPDX-License-Identifier: GPL-3.0-or-later
//! Collapsible floating Left `Browser` card (Canvas Palette, press-and-drag Layers,
//! Instances with subcircuit descent, Nets, Ports, and Symbol Pins).

use egui::{Align, Area, Id, Layout, Order, Pos2, Rect};
use ferroschem_core::{Document, LayerRole};
use ferroschem_render::PalettePreset;

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::canvas::HitTarget;
use crate::style::icons::{IconId, icon_button, icon_label_button};
use crate::style::theme::UiTheme;
use crate::style::typography::{panel_title, section_heading};

const FLOATING_SIDE_WIDTH: f32 = 248.0;
const FLOATING_MARGIN: f32 = 12.0;

fn layer_list() -> [(LayerRole, &'static str); 7] {
    [
        (LayerRole::Wire, "Wires"),
        (LayerRole::SymbolBody, "Symbol Body"),
        (LayerRole::Pin, "Pins"),
        (LayerRole::Text, "Text"),
        (LayerRole::PinAnnotation, "Pin Numbers"),
        (LayerRole::NetAnnotation, "Net Labels"),
        (LayerRole::SimAnnotation, "Sim Back-Annotation"),
    ]
}

/// Collapsible floating Left `Browser` card (Palette, Layers, Instances, Nets, Ports).
pub fn show_browser_card(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) -> f32 {
    let top_y = layout
        .ribbon_rect
        .map_or(canvas_rect.top() + 48.0, |r| r.bottom() + 8.0);
    let pos = Pos2::new(canvas_rect.left() + FLOATING_MARGIN, top_y);
    let max_h = (canvas_rect.bottom() - top_y - 64.0).max(120.0);

    let target_side_w = (ui_state.typography.ui_size * 17.0).max(FLOATING_SIDE_WIDTH);
    let card_w = if ui_state.browser_collapsed {
        if canvas_rect.width() < 680.0 {
            108.0
        } else {
            (ui_state.typography.ui_size * 8.6).max(124.0)
        }
    } else if canvas_rect.width() < 760.0 {
        (canvas_rect.width() * 0.38).clamp(150.0, target_side_w)
    } else {
        target_side_w
    };
    let area = Area::new(Id::new("floating_browser"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            theme.card_frame().show(ui, |ui| {
                ui.set_width(card_w);
                ui.set_max_height(max_h);

                ui.horizontal(|ui| {
                    ui.label(panel_title("Browser", theme));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let icon = if ui_state.browser_collapsed {
                            IconId::ChevronDown
                        } else {
                            IconId::ChevronUp
                        };
                        if icon_button(ui, icon, "Toggle Browser", theme.text_primary, true)
                            .clicked()
                        {
                            ui_state.browser_collapsed = !ui_state.browser_collapsed;
                        }
                        layout.register("browser.toggle");
                    });
                });

                if ui_state.browser_collapsed {
                    return;
                }

                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("browser_scroll")
                    .max_height((max_h - 40.0).max(80.0))
                    .show(ui, |ui| {
                        show_browser_body(ui_state, ui, theme, layout);
                    });
            });
        });

    layout.browser_rect = Some(area.response.rect);
    if ui_state.browser_collapsed {
        0.0
    } else {
        area.response.rect.width() + FLOATING_MARGIN * 2.0
    }
}

fn show_browser_body(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.label(section_heading("Canvas Palette", theme));
    ui.horizontal(|ui| {
        for (preset, short) in [
            (PalettePreset::DarkIc, "Dark"),
            (PalettePreset::LightCad, "Light"),
            (PalettePreset::Paper, "Paper"),
        ] {
            if ui
                .selectable_label(ui_state.palette_preset == preset, short)
                .clicked()
            {
                ui_state.set_palette(preset);
            }
            layout.register(format!("browser.palette.{}", preset.as_str()));
        }
    });

    ui.add_space(6.0);
    ui.label(section_heading("Layers", theme));
    show_layer_toggles(
        &mut ui_state.hidden_layers,
        &mut ui_state.layer_drag_target,
        ui,
        theme,
        layout,
    );

    ui.add_space(6.0);
    let shift_held = ui.input(|i| i.modifiers.shift);
    match &ui_state.session.document {
        Document::Schematic(sch) => {
            ui.label(section_heading(
                format!("Instances ({})", sch.instances.len()),
                theme,
            ));
            if sch.instances.is_empty() {
                ui.label(crate::style::typography::muted_caption(
                    "No instances yet — press [I] or [A]",
                    theme,
                ));
            }
            let mut selected_inst: Option<usize> = None;
            let mut descend_name: Option<String> = None;
            for (idx, inst) in sch.instances.iter().enumerate() {
                let name = inst.instance_name().unwrap_or(inst.symbol.as_str());
                let sym_short = inst
                    .symbol
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(inst.symbol.as_str())
                    .trim_end_matches(".fsym")
                    .trim_end_matches(".sym");
                let selected = ui_state.session.selection.instances.contains(&idx);
                ui.horizontal(|ui| {
                    if ui.selectable_label(selected, name).clicked() {
                        selected_inst = Some(idx);
                    }
                    layout.register(format!("browser.instance.{idx}"));
                    if sym_short != name {
                        ui.label(
                            egui::RichText::new(sym_short)
                                .font(crate::style::typography::small_mono_font_id(ui))
                                .color(theme.text_muted),
                        );
                    }
                    if ferroschem_render::resolve_subcircuit_sheet(
                        inst,
                        &ui_state.session.resolver(),
                    )
                    .is_some()
                        && icon_button(
                            ui,
                            IconId::Descend,
                            "Descend into subcircuit",
                            theme.accent,
                            true,
                        )
                        .clicked()
                    {
                        descend_name = Some(name.to_owned());
                    }
                });
            }
            if let Some(idx) = selected_inst {
                ui_state.select_hit(HitTarget::Instance(idx), shift_held);
            }
            if let Some(target) = descend_name {
                let _ = ui_state.descend_hierarchy(&target);
            }

            if let Some(conn) = ui_state.connectivity.clone() {
                ui.add_space(6.0);
                ui.label(section_heading(
                    format!("Nets ({})", conn.nets.len()),
                    theme,
                ));
                let mut net_to_select: Option<String> = None;
                let mut net_to_probe: Option<(String, bool)> = None;
                let mut net_to_highlight: Option<String> = None;
                let hl_map = ui_state.session.highlighted_nets().clone();
                for net in &conn.nets {
                    let selected = ui_state.selected_net.as_deref() == Some(net.name.as_str());
                    let hl_color = hl_map
                        .get(&net.name)
                        .copied()
                        .map(crate::canvas::overlay::highlight_color);
                    let mut tag = String::new();
                    if net.is_port {
                        tag.push_str(" [P]");
                    }
                    if net.is_global {
                        tag.push_str(" [G]");
                    }
                    if net.bus_width > 1 {
                        tag.push_str(&format!(" [{}]", net.bus_width));
                    }
                    ui.horizontal(|ui| {
                        let swatch_col = hl_color.unwrap_or(theme.text_muted);
                        let (swatch_rect, swatch_resp) =
                            ui.allocate_exact_size(egui::Vec2::splat(12.0), egui::Sense::click());
                        if hl_color.is_some() {
                            ui.painter()
                                .circle_filled(swatch_rect.center(), 4.5, swatch_col);
                        } else {
                            ui.painter().circle_stroke(
                                swatch_rect.center(),
                                4.0,
                                egui::Stroke::new(1.2_f32, swatch_col),
                            );
                        }
                        if swatch_resp
                            .on_hover_text("Toggle persistent cross-sheet net highlight [K]")
                            .clicked()
                        {
                            net_to_highlight = Some(net.name.clone());
                        }
                        if icon_label_button(
                            ui,
                            IconId::Net,
                            &format!("{}{tag}", net.name),
                            selected || hl_color.is_some(),
                            hl_color.unwrap_or(theme.text_primary),
                        )
                        .clicked()
                        {
                            net_to_select = Some(net.name.clone());
                        }
                        if icon_button(
                            ui,
                            IconId::Probe,
                            "Probe V(net) in Waveform Viewer (Shift+Click for new pane)",
                            theme.accent,
                            true,
                        )
                        .clicked()
                        {
                            net_to_probe = Some((net.name.clone(), shift_held));
                        }
                        layout.register(format!("browser.net.probe.{}", net.name));
                    });
                    layout.register(format!("browser.net.{}", net.name));
                }
                if let Some(net_name) = net_to_highlight {
                    ui_state.toggle_highlight_net(&net_name);
                }
                if let Some(net_name) = net_to_select {
                    ui_state.clear_selection();
                    ui_state.select_net(Some(net_name));
                }
                if let Some((net_name, new_pane)) = net_to_probe {
                    ui_state.probe_net(&net_name, new_pane);
                }

                if !conn.ports.is_empty() {
                    ui.add_space(4.0);
                    ui.label(section_heading(
                        format!("Ports ({})", conn.ports.len()),
                        theme,
                    ));
                    for port in &conn.ports {
                        ui.label(format!("{} ({})", port.name, port.direction.as_str()));
                    }
                }
            }
        }
        Document::Symbol(sym) => {
            ui.label(section_heading(format!("Pins ({})", sym.pins.len()), theme));
            let mut selected_hit: Option<HitTarget> = None;
            for (idx, pin) in sym.pins.iter().enumerate() {
                let selected = ui_state.session.selection.pins.contains(&idx);
                if ui
                    .selectable_label(selected, format!("{} ({})", pin.name, pin.dir.as_str()))
                    .clicked()
                {
                    selected_hit = Some(HitTarget::Pin(idx));
                }
                layout.register(format!("browser.pin.{idx}"));
            }

            let shape_total = sym.graphics.lines.len()
                + sym.graphics.rects.len()
                + sym.graphics.arcs.len()
                + sym.graphics.polygons.len()
                + sym.graphics.texts.len();
            if shape_total > 0 {
                ui.add_space(6.0);
                ui.label(section_heading(format!("Shapes ({shape_total})"), theme));
                for (idx, l) in sym.graphics.lines.iter().enumerate() {
                    let selected = ui_state.session.selection.lines.contains(&idx);
                    if ui
                        .selectable_label(
                            selected,
                            format!(
                                "Line #{idx} ({:.0},{:.0})->({:.0},{:.0})",
                                l.a.x, l.a.y, l.b.x, l.b.y
                            ),
                        )
                        .clicked()
                    {
                        selected_hit = Some(HitTarget::Line(idx));
                    }
                    layout.register(format!("browser.shape.line.{idx}"));
                }
                for (idx, r) in sym.graphics.rects.iter().enumerate() {
                    let selected = ui_state.session.selection.rects.contains(&idx);
                    if ui
                        .selectable_label(
                            selected,
                            format!(
                                "Rect #{idx} ({:.0},{:.0})..({:.0},{:.0})",
                                r.a.x, r.a.y, r.b.x, r.b.y
                            ),
                        )
                        .clicked()
                    {
                        selected_hit = Some(HitTarget::Rect(idx));
                    }
                    layout.register(format!("browser.shape.rect.{idx}"));
                }
                for (idx, a) in sym.graphics.arcs.iter().enumerate() {
                    let selected = ui_state.session.selection.arcs.contains(&idx);
                    if ui
                        .selectable_label(
                            selected,
                            format!(
                                "Arc #{idx} ({:.0},{:.0}) r={:.0}",
                                a.center.x, a.center.y, a.radius
                            ),
                        )
                        .clicked()
                    {
                        selected_hit = Some(HitTarget::Arc(idx));
                    }
                    layout.register(format!("browser.shape.arc.{idx}"));
                }
                for (idx, p) in sym.graphics.polygons.iter().enumerate() {
                    let selected = ui_state.session.selection.polygons.contains(&idx);
                    if ui
                        .selectable_label(selected, format!("Poly #{idx} ({} pts)", p.points.len()))
                        .clicked()
                    {
                        selected_hit = Some(HitTarget::Polygon(idx));
                    }
                    layout.register(format!("browser.shape.polygon.{idx}"));
                }
                for (idx, t) in sym.graphics.texts.iter().enumerate() {
                    let selected = ui_state.session.selection.texts.contains(&idx);
                    let preview: String = t.text.chars().take(18).collect();
                    if ui
                        .selectable_label(selected, format!("Text #{idx} \"{preview}\""))
                        .clicked()
                    {
                        selected_hit = Some(HitTarget::Text(idx));
                    }
                    layout.register(format!("browser.shape.text.{idx}"));
                }
            }

            if let Some(hit) = selected_hit {
                ui_state.select_hit(hit, shift_held);
            }
        }
    }
}

fn show_layer_toggles(
    hidden_layers: &mut Vec<LayerRole>,
    drag_target: &mut Option<bool>,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let (pointer_down, pointer_pressed) =
        ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_pressed()));
    // Capture whether a press-and-drag gesture was active *before* clearing on release.
    // This prevents `resp.clicked()` on the release frame from undoing the press-frame toggle.
    let had_pointer_drag = drag_target.is_some();
    if !pointer_down {
        *drag_target = None;
    }

    for (role, label) in layer_list() {
        let visible = !hidden_layers.contains(&role);
        let icon = if visible { IconId::Eye } else { IconId::EyeOff };
        let color = if visible {
            theme.text_primary
        } else {
            theme.text_muted
        };
        let resp = icon_label_button(ui, icon, label, visible, color);
        // Use `rect_contains_pointer` instead of `resp.hovered()` so sweeping across
        // sibling rows while primary is held still hits rows even while the first button
        // owns egui's active pointer press.
        let pointer_over = ui.rect_contains_pointer(resp.rect);
        if pointer_pressed && pointer_over && drag_target.is_none() {
            let next_visible = !visible;
            if pointer_down {
                *drag_target = Some(next_visible);
            }
            set_layer_visibility(hidden_layers, role, next_visible);
        } else if pointer_down
            && pointer_over
            && let Some(target_vis) = *drag_target
        {
            set_layer_visibility(hidden_layers, role, target_vis);
        } else if resp.clicked() && !had_pointer_drag && !pointer_pressed {
            // Accessibility fallback: keyboard activation (Enter/Space on focused button).
            set_layer_visibility(hidden_layers, role, !visible);
        }
        layout.register_rect(format!("browser.layer.{label}"), resp.rect);
    }
}

fn set_layer_visibility(hidden_layers: &mut Vec<LayerRole>, role: LayerRole, visible: bool) {
    if visible {
        hidden_layers.retain(|r| *r != role);
    } else if !hidden_layers.contains(&role) {
        hidden_layers.push(role);
    }
}
