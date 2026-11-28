// SPDX-License-Identifier: GPL-3.0-or-later
//! Modern CAD-style floating workspace shell: Top App Bar, Floating Ribbon,
//! Browser, Context Inspector, Bottom Nav Pill, and Read-Only History Scrubber (ADR 0004).

use egui::{Align, Align2, Area, Id, Layout, Order, Pos2, Rect, RichText, Vec2};
use ferroschem_core::{Document, LayerRole};
use ferroschem_render::PalettePreset;

use crate::app::{AppView, FerroSchemUi, HomeSection, RibbonTab, ShellLayoutSnapshot};
use crate::canvas::Selection;
use crate::theme::UiTheme;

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

/// Top Application Bar: Home, File, Undo/Redo, multi-doc tabs, optional AI toggle, Settings.
pub fn show_top_app_bar(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let resp = egui::TopBottomPanel::top("top_app_bar")
        .exact_height(32.0)
        .frame(theme.bar_frame())
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Home").clicked() {
                    ui_state.view = AppView::Home;
                }
                layout.register("top.home");

                ui.separator();

                let doc_label = ui_state
                    .session
                    .document_name
                    .as_deref()
                    .unwrap_or("Untitled.sch");
                let tab_btn = ui.selectable_label(true, doc_label);
                if tab_btn.clicked() {
                    ui_state.selection = Selection::None;
                }
                layout.register("top.tab.active");

                if ui.small_button("+").clicked() {
                    ui_state.view = AppView::Home;
                    ui_state.home_section = HomeSection::Start;
                }
                layout.register("top.tab.new");

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Theme").clicked() {
                        ui_state.cycle_theme();
                    }
                    layout.register("top.theme");

                    if ui_state.show_ai_features {
                        let _ = ui.selectable_label(false, "AI Assistant");
                        layout.register("top.ai_assistant");
                    }

                    ui.label(
                        RichText::new(ui_state.theme_id.label())
                            .small()
                            .color(theme.text_muted),
                    );
                });
            });
        });
    layout.top_bar_rect = Some(resp.response.rect);
}

/// Bottom full-width Read-Only `History` scrubber bar (`|◀ ◀ ▶ ▶|` + timeline markers).
pub fn show_history_scrubber(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let resp = egui::TopBottomPanel::bottom("history_scrubber_bar")
        .exact_height(32.0)
        .frame(theme.bar_frame())
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("History").strong().small());

                let len = ui_state.history.len();
                let cursor = ui_state.history_cursor;

                if ui
                    .add_enabled(cursor > 0, egui::Button::new("|<"))
                    .clicked()
                {
                    ui_state.scrub_history(0);
                }
                layout.register("history.first");

                if ui.add_enabled(cursor > 0, egui::Button::new("<")).clicked() {
                    ui_state.scrub_history(cursor.saturating_sub(1));
                }
                layout.register("history.prev");

                if ui
                    .add_enabled(cursor + 1 < len, egui::Button::new(">"))
                    .clicked()
                {
                    ui_state.scrub_history(cursor + 1);
                }
                layout.register("history.next");

                if ui
                    .add_enabled(cursor + 1 < len, egui::Button::new(">|"))
                    .clicked()
                {
                    ui_state.scrub_history(len.saturating_sub(1));
                }
                layout.register("history.last");

                ui.separator();

                let mut jump_to = None;
                for (idx, snap) in ui_state.history.iter().enumerate() {
                    let active = idx == cursor;
                    if ui
                        .selectable_label(active, format!("[{}] {}", idx + 1, snap.label))
                        .clicked()
                    {
                        jump_to = Some(idx);
                    }
                    layout.register(format!("history.marker.{idx}"));
                }
                if let Some(target) = jump_to {
                    ui_state.scrub_history(target);
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("Read-Only").small().color(theme.text_muted));
                });
            });
        });
    layout.history_bar_rect = Some(resp.response.rect);
}

/// Floating Ribbon card anchored below Top App Bar.
pub fn show_floating_ribbon(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let ribbon_pos = Pos2::new(
        canvas_rect.left() + FLOATING_MARGIN,
        canvas_rect.top() + 8.0,
    );
    let area = Area::new(Id::new("floating_ribbon"))
        .order(Order::Foreground)
        .fixed_pos(ribbon_pos)
        .show(ctx, |ui| {
            theme.pill_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    let mode = match &ui_state.session.document {
                        Document::Schematic(_) => "Schematic",
                        Document::Symbol(_) => "Symbol",
                    };
                    ui.label(RichText::new(mode).strong().color(theme.accent));
                    ui.separator();

                    if ui
                        .selectable_label(ui_state.ribbon_tab == RibbonTab::View, "View")
                        .clicked()
                    {
                        ui_state.ribbon_tab = RibbonTab::View;
                    }
                    layout.register("ribbon.tab.view");

                    if ui
                        .selectable_label(ui_state.ribbon_tab == RibbonTab::Inspect, "Inspect")
                        .clicked()
                    {
                        ui_state.ribbon_tab = RibbonTab::Inspect;
                    }
                    layout.register("ribbon.tab.inspect");

                    ui.separator();

                    match ui_state.ribbon_tab {
                        RibbonTab::View => {
                            if ui.button("Fit [F]").clicked() {
                                ui_state.fit_to_view();
                            }
                            layout.register("ribbon.fit");
                            if ui
                                .selectable_label(ui_state.show_grid, "Grid [G]")
                                .clicked()
                            {
                                ui_state.show_grid = !ui_state.show_grid;
                            }
                            layout.register("ribbon.grid");
                            if ui.selectable_label(ui_state.show_pins, "Pins").clicked() {
                                ui_state.show_pins = !ui_state.show_pins;
                            }
                            layout.register("ribbon.pins");
                        }
                        RibbonTab::Inspect => {
                            let path = ui_state.session.hier_path();
                            let path_label = if path.is_empty() {
                                "root"
                            } else {
                                path.as_str()
                            };
                            ui.label(RichText::new(format!("Path: {path_label}")).small());
                            if let Some(conn) = &ui_state.connectivity {
                                ui.separator();
                                ui.label(
                                    RichText::new(format!("Nets: {}", conn.nets.len())).small(),
                                );
                            }
                            if ui_state.session.document.as_schematic().is_some() {
                                if ui
                                    .selectable_label(ui_state.show_spice_preview, "SPICE Netlist")
                                    .clicked()
                                {
                                    if ui_state.show_spice_preview {
                                        ui_state.show_spice_preview = false;
                                    } else {
                                        ui_state.generate_spice_preview();
                                    }
                                }
                                layout.register("ribbon.inspect.spice");
                            }
                            if !path.is_empty() && ui.button("Ascend").clicked() {
                                let _ = ui_state.ascend_hierarchy();
                            }
                            layout.register("ribbon.inspect.path");
                        }
                    }
                });
            });
        });
    layout.ribbon_rect = Some(area.response.rect);
}

/// Collapsible floating Left `Browser` card (Document Settings, Hierarchy, Instances, Layers).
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

    let area = Area::new(Id::new("floating_browser"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            theme.card_frame().show(ui, |ui| {
                ui.set_width(FLOATING_SIDE_WIDTH);
                ui.set_max_height(max_h);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Browser").strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let arrow = if ui_state.browser_collapsed { "v" } else { "^" };
                        if ui.small_button(arrow).clicked() {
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
    ui.label(
        RichText::new("Canvas Palette")
            .small()
            .color(theme.text_muted),
    );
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
    ui.label(RichText::new("Layers").small().color(theme.text_muted));
    show_layer_toggles(
        &mut ui_state.hidden_layers,
        &mut ui_state.layer_drag_target,
        ui,
        layout,
    );

    ui.add_space(6.0);
    match &ui_state.session.document {
        Document::Schematic(sch) => {
            ui.label(
                RichText::new(format!("Instances ({})", sch.instances.len()))
                    .small()
                    .color(theme.text_muted),
            );
            let mut selected_inst: Option<usize> = None;
            let mut descend_name: Option<String> = None;
            for (idx, inst) in sch.instances.iter().enumerate() {
                let name = inst.instance_name().unwrap_or(inst.symbol.as_str());
                let selected = ui_state.selection == Selection::Instance(idx);
                ui.horizontal(|ui| {
                    if ui.selectable_label(selected, name).clicked() {
                        selected_inst = Some(idx);
                    }
                    layout.register(format!("browser.instance.{idx}"));
                    if ferroschem_render::resolve_subcircuit_sheet(inst, &ui_state.session.library)
                        .is_some()
                        && ui.small_button("->").clicked()
                    {
                        descend_name = Some(name.to_owned());
                    }
                });
            }
            if let Some(idx) = selected_inst {
                ui_state.selection = Selection::Instance(idx);
                ui_state.select_net(None);
            }
            if let Some(target) = descend_name {
                let _ = ui_state.descend_hierarchy(&target);
            }

            if let Some(conn) = ui_state.connectivity.clone() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("Nets ({})", conn.nets.len()))
                        .small()
                        .color(theme.text_muted),
                );
                let mut net_to_select: Option<String> = None;
                for net in &conn.nets {
                    let selected = ui_state.selected_net.as_deref() == Some(net.name.as_str());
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
                    if ui
                        .selectable_label(selected, format!("{}{tag}", net.name))
                        .clicked()
                    {
                        net_to_select = Some(net.name.clone());
                    }
                    layout.register(format!("browser.net.{}", net.name));
                }
                if let Some(net_name) = net_to_select {
                    ui_state.selection = Selection::None;
                    ui_state.select_net(Some(net_name));
                }

                if !conn.ports.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("Ports ({})", conn.ports.len()))
                            .small()
                            .color(theme.text_muted),
                    );
                    for port in &conn.ports {
                        ui.label(
                            RichText::new(format!("{} ({})", port.name, port.direction.as_str()))
                                .small(),
                        );
                    }
                }
            }
        }
        Document::Symbol(sym) => {
            ui.label(
                RichText::new(format!("Pins ({})", sym.pins.len()))
                    .small()
                    .color(theme.text_muted),
            );
            for (idx, pin) in sym.pins.iter().enumerate() {
                let selected = ui_state.selection == Selection::Pin(idx);
                if ui
                    .selectable_label(selected, format!("{} ({})", pin.name, pin.dir.as_str()))
                    .clicked()
                {
                    ui_state.selection = Selection::Pin(idx);
                }
                layout.register(format!("browser.pin.{idx}"));
            }
        }
    }
}

fn show_layer_toggles(
    hidden_layers: &mut Vec<LayerRole>,
    drag_target: &mut Option<bool>,
    ui: &mut egui::Ui,
    layout: &mut ShellLayoutSnapshot,
) {
    let pointer_down = ui.input(|i| i.pointer.primary_down());
    if !pointer_down {
        *drag_target = None;
    }

    for (role, label) in layer_list() {
        let visible = !hidden_layers.contains(&role);
        let prefix = if visible { "[o]" } else { "[ ]" };
        let resp = ui.selectable_label(visible, format!("{prefix} {label}"));
        if resp.clicked() || (resp.hovered() && pointer_down && drag_target.is_none()) {
            let next_visible = !visible;
            *drag_target = Some(next_visible);
            set_layer_visibility(hidden_layers, role, next_visible);
        } else if resp.hovered()
            && pointer_down
            && let Some(target_vis) = *drag_target
        {
            set_layer_visibility(hidden_layers, role, target_vis);
        }
        layout.register(format!("browser.layer.{label}"));
    }
}

fn set_layer_visibility(hidden_layers: &mut Vec<LayerRole>, role: LayerRole, visible: bool) {
    if visible {
        hidden_layers.retain(|r| *r != role);
    } else if !hidden_layers.contains(&role) {
        hidden_layers.push(role);
    }
}

/// Collapsible, non-focus-stealing floating Right Context `Inspector` card.
pub fn show_inspector_card(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) -> f32 {
    let top_y = layout
        .ribbon_rect
        .map_or(canvas_rect.top() + 48.0, |r| r.bottom() + 8.0);
    let card_w = FLOATING_SIDE_WIDTH;
    let pos = Pos2::new(canvas_rect.right() - card_w - FLOATING_MARGIN - 20.0, top_y);
    let max_h = (canvas_rect.bottom() - top_y - 64.0).max(120.0);

    let area = Area::new(Id::new("floating_inspector"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            theme.card_frame().show(ui, |ui| {
                ui.set_width(card_w);
                ui.set_max_height(max_h);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Inspector").strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let arrow = if ui_state.inspector_collapsed {
                            "v"
                        } else {
                            "^"
                        };
                        if ui.small_button(arrow).clicked() {
                            ui_state.inspector_collapsed = !ui_state.inspector_collapsed;
                        }
                        layout.register("inspector.toggle");
                    });
                });

                if ui_state.inspector_collapsed {
                    return;
                }
                ui.separator();
                show_inspector_body(ui_state, ui, theme, layout);
            });
        });

    layout.inspector_rect = Some(area.response.rect);
    if ui_state.inspector_collapsed {
        0.0
    } else {
        area.response.rect.width() + FLOATING_MARGIN * 2.0
    }
}

fn show_inspector_body(
    ui_state: &FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    if let Some(net) = &ui_state.inspected_net {
        ui.label(RichText::new("Net").strong().color(theme.accent));
        ui.label(format!("Name: {}", net.name));
        ui.label(format!("Bus Width: {}", net.bus_width));
        if net.is_global {
            let kind = net.global_kind.as_deref().unwrap_or("Global");
            ui.label(format!("Scope: {kind}"));
        }
        if net.is_port {
            ui.label("Sheet Port: yes");
        }
        if net.is_noconn {
            ui.label("NoConn: yes");
        }
        ui.label(format!("Wires: {}", net.wire_indices.len()));
        if net.signals.len() > 1 {
            let preview: Vec<&str> = net.signals.iter().take(8).map(String::as_str).collect();
            let suffix = if net.signals.len() > 8 { ", ..." } else { "" };
            ui.label(format!("Signals: {}{suffix}", preview.join(", ")));
        }
        if !net.device_pins.is_empty() {
            ui.separator();
            ui.label(
                RichText::new(format!("Device Pins ({})", net.device_pins.len()))
                    .small()
                    .color(theme.text_muted),
            );
            for pin in &net.device_pins {
                let inst_lbl = pin.instance_name.as_deref().unwrap_or("inst");
                ui.label(format!("{inst_lbl}.{}", pin.pin_name));
            }
        }
        layout.register("inspector.net.details");
        return;
    }

    match (&ui_state.session.document, ui_state.selection) {
        (Document::Schematic(sch), Selection::Instance(idx)) => {
            if let Some(inst) = sch.instances.get(idx) {
                ui.label(RichText::new("Instance").strong().color(theme.accent));
                ui.label(format!("Symbol: {}", inst.symbol));
                ui.label(format!(
                    "Pos: ({:.1}, {:.1})  Rot: {}°  Flip: {}",
                    inst.pos.x,
                    inst.pos.y,
                    inst.rot.degrees(),
                    inst.flip
                ));
                if let Some(conn) = &ui_state.connectivity {
                    let inst_pins: Vec<_> = conn
                        .pin_to_net
                        .iter()
                        .filter(|p| p.instance_index == idx)
                        .collect();
                    if !inst_pins.is_empty() {
                        ui.separator();
                        ui.label(
                            RichText::new("Connected Pins")
                                .small()
                                .color(theme.text_muted),
                        );
                        for p in inst_pins {
                            ui.label(format!("pin #{} -> {}", p.pin_index, p.net));
                        }
                    }
                }
                ui.separator();
                for (k, v) in inst.props.iter() {
                    ui.label(format!("{k} = {v}"));
                }
            }
        }
        (Document::Schematic(sch), Selection::Wire(idx)) => {
            if let Some(wire) = sch.wires.get(idx) {
                ui.label(RichText::new("Wire").strong().color(theme.accent));
                ui.label(format!(
                    "({:.1}, {:.1}) -> ({:.1}, {:.1})",
                    wire.a.x, wire.a.y, wire.b.x, wire.b.y
                ));
                if let Some(conn) = &ui_state.connectivity
                    && let Some(net_name) = conn.wire_to_net.get(&idx.to_string())
                {
                    ui.label(format!("Net: {net_name}"));
                }
                for (k, v) in wire.props.iter() {
                    ui.label(format!("{k} = {v}"));
                }
            }
        }
        (Document::Symbol(sym), Selection::Pin(idx)) => {
            if let Some(pin) = sym.pins.get(idx) {
                ui.label(RichText::new("Pin").strong().color(theme.accent));
                ui.label(format!("Name: {}", pin.name));
                ui.label(format!("Dir: {}", pin.dir.as_str()));
                ui.label(format!("Pos: ({:.1}, {:.1})", pin.pos.x, pin.pos.y));
                for (k, v) in pin.props.iter() {
                    ui.label(format!("{k} = {v}"));
                }
            }
        }
        (Document::Schematic(sch), _) => {
            ui.label(
                RichText::new("Schematic Summary")
                    .strong()
                    .color(theme.accent),
            );
            ui.label(format!("Wires: {}", sch.wires.len()));
            ui.label(format!("Instances: {}", sch.instances.len()));
            ui.label(format!("Graphics: {}", sch.graphics.lines.len()));
            if let Some(conn) = &ui_state.connectivity {
                ui.label(format!("Nets: {}", conn.nets.len()));
                ui.label(format!("Ports: {}", conn.ports.len()));
                if !conn.diagnostics.is_empty() {
                    ui.label(format!(
                        "Diagnostics: {}{}",
                        conn.diagnostics.len(),
                        if conn.has_shorts { " (SHORTS)" } else { "" }
                    ));
                }
            }
        }
        (Document::Symbol(sym), _) => {
            ui.label(RichText::new("Symbol Summary").strong().color(theme.accent));
            ui.label(format!("Pins: {}", sym.pins.len()));
            ui.label(format!("Lines: {}", sym.graphics.lines.len()));
            ui.label(format!("Texts: {}", sym.graphics.texts.len()));
        }
    }
}

/// Dismissible floating SPICE Netlist preview card triggered from the Inspect ribbon tab.
pub fn show_spice_preview_card(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.show_spice_preview {
        return;
    }
    let Some(spice_text) = ui_state.spice_preview.as_deref() else {
        return;
    };

    let pos = Pos2::new(
        canvas_rect.left() + FLOATING_SIDE_WIDTH + FLOATING_MARGIN * 3.0,
        canvas_rect.top() + 56.0,
    );
    let max_w =
        (canvas_rect.width() - FLOATING_SIDE_WIDTH * 2.0 - FLOATING_MARGIN * 6.0).max(260.0);
    let max_h = (canvas_rect.height() - 140.0).max(160.0);

    Area::new(Id::new("spice_preview_card"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            theme.card_frame().show(ui, |ui| {
                ui.set_max_width(max_w);
                ui.set_max_height(max_h);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("SPICE Netlist").strong().color(theme.accent));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Close").clicked() {
                            ui_state.show_spice_preview = false;
                        }
                        layout.register("spice_preview.close");
                    });
                });
                ui.separator();
                egui::ScrollArea::both()
                    .id_salt("spice_preview_scroll")
                    .max_height((max_h - 48.0).max(100.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new(spice_text).monospace().small());
                    });
            });
        });
}

/// Centered floating Bottom 2D Navigation Pill (Zoom, Fit `F`, Grid `G`, world coords).
pub fn show_bottom_nav_pill(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let center_x = canvas_rect.center().x;
    let bottom_y = canvas_rect.bottom() - 10.0;

    let area = Area::new(Id::new("bottom_nav_pill"))
        .order(Order::Foreground)
        .anchor(
            Align2::CENTER_BOTTOM,
            Vec2::new(
                center_x - ctx.screen_rect().center().x,
                bottom_y - ctx.screen_rect().bottom(),
            ),
        )
        .show(ctx, |ui| {
            theme.pill_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.small_button("-").clicked() {
                        ui_state.zoom_center(0.8);
                    }
                    layout.register("nav.zoom_out");

                    ui.label(format!("{:.0}%", ui_state.camera.zoom * 100.0));

                    if ui.small_button("+").clicked() {
                        ui_state.zoom_center(1.25);
                    }
                    layout.register("nav.zoom_in");

                    ui.separator();

                    if ui.button("Fit [F]").clicked() {
                        ui_state.fit_to_view();
                    }
                    layout.register("nav.fit");

                    if ui
                        .selectable_label(ui_state.show_grid, "Grid [G]")
                        .clicked()
                    {
                        ui_state.show_grid = !ui_state.show_grid;
                    }
                    layout.register("nav.grid");

                    ui.separator();

                    let coord_text = match ui_state.hovered_world {
                        Some(pt) => format!("({:.1}, {:.1})", pt.x, pt.y),
                        None => "(---, ---)".to_owned(),
                    };
                    ui.label(
                        RichText::new(coord_text)
                            .monospace()
                            .small()
                            .color(theme.text_muted),
                    );
                });
            });
        });

    layout.nav_pill_rect = Some(area.response.rect);
}
