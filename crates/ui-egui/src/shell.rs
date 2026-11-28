// SPDX-License-Identifier: GPL-3.0-or-later
//! Modern CAD-style floating workspace shell: Top App Bar, Floating Ribbon,
//! Browser, Bottom Nav Pill, SPICE preview card, and live `History` Scrubber (ADR 0004/0005).

use egui::{Align, Align2, Area, Id, Layout, Order, Pos2, Rect, RichText, Vec2};
use ferroschem_core::{Document, LayerRole};
use ferroschem_render::PalettePreset;

use crate::app::{AppView, FerroSchemUi, HomeSection, RibbonTab, ShellLayoutSnapshot};
use crate::canvas::HitTarget;
use crate::icons::{IconId, icon_button, icon_label_button};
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

/// Top Application Bar: Home, Undo/Redo, active document tab, New, optional AI toggle, Theme.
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
                if icon_label_button(ui, IconId::Home, "Home", false, theme.text_primary).clicked()
                {
                    ui_state.view = AppView::Home;
                }
                layout.register("top.home");

                ui.separator();

                let can_undo = ui_state.session.is_enabled("edit.undo");
                if icon_button(
                    ui,
                    IconId::Undo,
                    "Undo [Cmd/Ctrl+Z]",
                    theme.text_primary,
                    can_undo,
                )
                .clicked()
                {
                    let _ = ui_state.undo();
                }
                layout.register("top.undo");

                let can_redo = ui_state.session.is_enabled("edit.redo");
                if icon_button(
                    ui,
                    IconId::Redo,
                    "Redo [Cmd/Ctrl+Shift+Z]",
                    theme.text_primary,
                    can_redo,
                )
                .clicked()
                {
                    let _ = ui_state.redo();
                }
                layout.register("top.redo");

                ui.separator();

                let base_name = ui_state
                    .session
                    .document_name
                    .as_deref()
                    .unwrap_or("Untitled.sch");
                let dirty = ui_state.session.history().cursor() > 0;
                let doc_label = if dirty {
                    format!("{base_name}*")
                } else {
                    base_name.to_owned()
                };
                let tab_btn = ui.selectable_label(true, doc_label);
                if tab_btn.clicked() {
                    ui_state.clear_selection();
                }
                layout.register("top.tab.active");

                if icon_button(ui, IconId::Plus, "New / Open", theme.text_primary, true).clicked() {
                    ui_state.view = AppView::Home;
                    ui_state.home_section = HomeSection::Start;
                }
                layout.register("top.tab.new");

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(
                        ui,
                        IconId::Palette,
                        "Cycle UI Theme",
                        theme.text_primary,
                        true,
                    )
                    .clicked()
                    {
                        ui_state.cycle_theme();
                    }
                    layout.register("top.theme");

                    if ui_state.show_ai_features {
                        let _ = icon_label_button(
                            ui,
                            IconId::Sparkles,
                            "AI Assistant",
                            false,
                            theme.accent,
                        );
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

/// Bottom full-width live `History` scrubber bar backed by `Session::history()`.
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

                let (len, cursor, markers): (usize, usize, Vec<(String, bool, usize)>) = {
                    let hist = ui_state.session.history();
                    let list = hist
                        .entries()
                        .iter()
                        .map(|e| (e.label.clone(), e.is_group, e.step_count))
                        .collect();
                    (hist.len(), hist.cursor(), list)
                };

                if icon_button(
                    ui,
                    IconId::SkipBack,
                    "First snapshot",
                    theme.text_primary,
                    cursor > 0,
                )
                .clicked()
                {
                    ui_state.scrub_history(0);
                }
                layout.register("history.first");

                if icon_button(
                    ui,
                    IconId::StepBack,
                    "Previous snapshot",
                    theme.text_primary,
                    cursor > 0,
                )
                .clicked()
                {
                    ui_state.scrub_history(cursor.saturating_sub(1));
                }
                layout.register("history.prev");

                if icon_button(
                    ui,
                    IconId::StepForward,
                    "Next snapshot",
                    theme.text_primary,
                    cursor + 1 < len,
                )
                .clicked()
                {
                    ui_state.scrub_history(cursor + 1);
                }
                layout.register("history.next");

                if icon_button(
                    ui,
                    IconId::SkipForward,
                    "Latest snapshot",
                    theme.text_primary,
                    cursor + 1 < len,
                )
                .clicked()
                {
                    ui_state.scrub_history(len.saturating_sub(1));
                }
                layout.register("history.last");

                ui.separator();

                let mut jump_to = None;
                for (idx, (label, is_group, step_count)) in markers.iter().enumerate() {
                    let active = idx == cursor;
                    let badge = if *is_group {
                        format!(" (x{step_count})")
                    } else {
                        String::new()
                    };
                    if ui
                        .selectable_label(active, format!("[{}] {label}{badge}", idx + 1))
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
                    ui.label(
                        RichText::new(format!("Step {}/{}", cursor + 1, len.max(1)))
                            .small()
                            .color(theme.text_muted),
                    );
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
                            if icon_label_button(
                                ui,
                                IconId::Maximize,
                                "Fit [F]",
                                false,
                                theme.text_primary,
                            )
                            .clicked()
                            {
                                ui_state.fit_to_view();
                            }
                            layout.register("ribbon.fit");

                            if icon_label_button(
                                ui,
                                IconId::Grid,
                                "Grid [G]",
                                ui_state.show_grid,
                                theme.text_primary,
                            )
                            .clicked()
                            {
                                ui_state.show_grid = !ui_state.show_grid;
                            }
                            layout.register("ribbon.grid");

                            if icon_label_button(
                                ui,
                                IconId::Pin,
                                "Pins",
                                ui_state.show_pins,
                                theme.text_primary,
                            )
                            .clicked()
                            {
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
                                if icon_label_button(
                                    ui,
                                    IconId::Spice,
                                    "SPICE Netlist",
                                    ui_state.show_spice_preview,
                                    theme.text_primary,
                                )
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
                            if !path.is_empty()
                                && icon_label_button(
                                    ui,
                                    IconId::Ascend,
                                    "Ascend",
                                    false,
                                    theme.text_primary,
                                )
                                .clicked()
                            {
                                let _ = ui_state.ascend_hierarchy();
                            }
                            layout.register("ribbon.inspect.path");
                        }
                    }

                    ui.separator();
                    if icon_label_button(
                        ui,
                        IconId::Search,
                        "Search [S]",
                        ui_state.command_palette_open,
                        theme.text_primary,
                    )
                    .clicked()
                    {
                        ui_state.toggle_command_palette();
                    }
                    layout.register("ribbon.search_commands");
                });
            });
        });
    layout.ribbon_rect = Some(area.response.rect);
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
        theme,
        layout,
    );

    ui.add_space(6.0);
    let shift_held = ui.input(|i| i.modifiers.shift);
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
                let selected = ui_state.session.selection.instances.contains(&idx);
                ui.horizontal(|ui| {
                    if ui.selectable_label(selected, name).clicked() {
                        selected_inst = Some(idx);
                    }
                    layout.register(format!("browser.instance.{idx}"));
                    if ferroschem_render::resolve_subcircuit_sheet(inst, &ui_state.session.library)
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
                    if icon_label_button(
                        ui,
                        IconId::Net,
                        &format!("{}{tag}", net.name),
                        selected,
                        theme.text_primary,
                    )
                    .clicked()
                    {
                        net_to_select = Some(net.name.clone());
                    }
                    layout.register(format!("browser.net.{}", net.name));
                }
                if let Some(net_name) = net_to_select {
                    ui_state.clear_selection();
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
            let mut selected_pin: Option<usize> = None;
            for (idx, pin) in sym.pins.iter().enumerate() {
                let selected = ui_state.session.selection.pins.contains(&idx);
                if ui
                    .selectable_label(selected, format!("{} ({})", pin.name, pin.dir.as_str()))
                    .clicked()
                {
                    selected_pin = Some(idx);
                }
                layout.register(format!("browser.pin.{idx}"));
            }
            if let Some(idx) = selected_pin {
                ui_state.select_hit(HitTarget::Pin(idx), shift_held);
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
    let pointer_down = ui.input(|i| i.pointer.primary_down());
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
                        if icon_button(ui, IconId::Close, "Close", theme.text_muted, true).clicked()
                        {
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
                    if icon_button(ui, IconId::Minus, "Zoom Out [-]", theme.text_primary, true)
                        .clicked()
                    {
                        ui_state.zoom_center(0.8);
                    }
                    layout.register("nav.zoom_out");

                    ui.label(format!("{:.0}%", ui_state.camera.zoom * 100.0));

                    if icon_button(ui, IconId::Plus, "Zoom In [+]", theme.text_primary, true)
                        .clicked()
                    {
                        ui_state.zoom_center(1.25);
                    }
                    layout.register("nav.zoom_in");

                    ui.separator();

                    if icon_label_button(ui, IconId::Maximize, "Fit [F]", false, theme.text_primary)
                        .clicked()
                    {
                        ui_state.fit_to_view();
                    }
                    layout.register("nav.fit");

                    if icon_label_button(
                        ui,
                        IconId::Grid,
                        "Grid [G]",
                        ui_state.show_grid,
                        theme.text_primary,
                    )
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
