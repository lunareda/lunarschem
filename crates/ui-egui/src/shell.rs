// SPDX-License-Identifier: GPL-3.0-or-later
//! Modern CAD-style floating workspace shell: Top App Bar, Floating Ribbon (`View`,
//! `Edit`, `Inspect`), Bottom Nav Pill, SPICE preview card, and live `History` Scrubber.

use egui::{
    Align, Align2, Area, Color32, CornerRadius, Frame, Id, Layout, Margin, Order, Pos2, Rect,
    RichText, Stroke, Vec2,
};

use crate::app::FerroSchemUi;
use crate::icons::{IconId, icon_button, icon_label_button};
use crate::sim_panel::{ALL_ANALYSIS_MODES, analysis_mode_label};
use crate::theme::UiTheme;
use crate::types::{
    ActiveTool, AppView, NavigationPreset, NetlistExportFormat, PersistenceStatus, RibbonTab,
    ShellLayoutSnapshot, SimRunStatus, WaveformViewMode, format_grid_spacing, primary_mod_label,
    shift_mod_label,
};
use crate::typography::{muted_caption, panel_title, section_heading};

const FLOATING_MARGIN: f32 = 12.0;

/// Top Application Bar: Home, File menu, Save, Undo/Redo, multi-doc tab strip, New Tab, AI, Theme.
pub fn show_top_app_bar(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let mod_key = primary_mod_label();
    let shift_mod = shift_mod_label();
    let metrics = ui_state.typography.metrics();
    let resp = egui::TopBottomPanel::top("top_app_bar")
        .exact_height(metrics.top_bar_height)
        .frame(theme.bar_frame())
        .show(ctx, |ui| {
            let bar_width = ui.available_width();
            let compact = bar_width < 840.0;
            let ultra_compact = bar_width < 760.0;

            let mut right_reserve = 36.0; // Theme icon + margin
            if !compact {
                right_reserve += 88.0; // Theme label
            }
            if ui_state.show_ai_features {
                right_reserve += if compact { 32.0 } else { 118.0 };
            }
            right_reserve += if compact { 32.0 } else { 90.0 }; // Console button
            if ui_state.persistence_status.is_some() {
                right_reserve += if ultra_compact { 34.0 } else { 112.0 };
            }
            let font_scale = (ui_state.typography.ui_size / 15.0).max(1.0);
            right_reserve = right_reserve * font_scale + 10.0;

            ui.horizontal_centered(|ui| {
                let left_start_x = ui.cursor().left();
                let home_resp = if ultra_compact {
                    icon_button(ui, IconId::Home, "Home", theme.text_primary, true)
                } else {
                    icon_label_button(ui, IconId::Home, "Home", false, theme.text_primary)
                };
                if home_resp.clicked() {
                    ui_state.view = AppView::Home;
                }
                layout.register_rect("top.home", home_resp.rect);

                ui.menu_button("File", |ui| {
                    if ui.button(format!("New Schematic   [{mod_key}N]")).clicked() {
                        ui_state.open_new_tab();
                        ui.close_menu();
                    }
                    layout.register("file.new");

                    if ui.button("New Symbol").clicked() {
                        ui_state.open_new_symbol_tab();
                        ui.close_menu();
                    }
                    layout.register("file.new_symbol");

                    if ui.button(format!("Open...   [{mod_key}O]")).clicked() {
                        ui_state.request_open_file();
                        ui.close_menu();
                    }
                    layout.register("file.open");

                    ui.separator();

                    if ui.button(format!("Save   [{mod_key}S]")).clicked() {
                        ui_state.request_save();
                        ui.close_menu();
                    }
                    layout.register("file.save");

                    if ui.button(format!("Save As...   [{shift_mod}S]")).clicked() {
                        ui_state.request_save_as();
                        ui.close_menu();
                    }
                    layout.register("file.save_as");

                    let can_export_netlist = ui_state.session.document.as_schematic().is_some();
                    if ui
                        .add_enabled(can_export_netlist, egui::Button::new("Export SPICE..."))
                        .clicked()
                    {
                        ui_state.request_export_netlist(NetlistExportFormat::Spice);
                        ui.close_menu();
                    }
                    layout.register("file.export_spice");

                    if ui
                        .add_enabled(can_export_netlist, egui::Button::new("Export Verilog..."))
                        .clicked()
                    {
                        ui_state.request_export_netlist(NetlistExportFormat::Verilog);
                        ui.close_menu();
                    }
                    layout.register("file.export_verilog");

                    if ui
                        .add_enabled(can_export_netlist, egui::Button::new("Export VHDL..."))
                        .clicked()
                    {
                        ui_state.request_export_netlist(NetlistExportFormat::Vhdl);
                        ui.close_menu();
                    }
                    layout.register("file.export_vhdl");

                    if can_export_netlist {
                        ui.separator();
                        if ui.button("Make Symbol from Schematic").clicked() {
                            let _ = ui_state.make_symbol_from_active_schematic("classic");
                            ui.close_menu();
                        }
                        layout.register("file.make_symbol");

                        if ui.button("Make Symbol (Power Top/Bottom)").clicked() {
                            let _ = ui_state.make_symbol_from_active_schematic("power_tb");
                            ui.close_menu();
                        }
                        layout.register("file.make_symbol_power_tb");
                    }

                    ui.separator();

                    if ui.button(format!("Close Tab   [{mod_key}W]")).clicked() {
                        let idx = ui_state.active_tab_index();
                        let _ = ui_state.request_close_tab(idx);
                        ui.close_menu();
                    }
                    layout.register("file.close_tab");
                });
                layout.register("top.file");

                let save_tip = format!("Save [{mod_key}S]");
                if icon_button(ui, IconId::Save, &save_tip, theme.text_primary, true).clicked() {
                    ui_state.request_save();
                }
                layout.register("top.save");

                ui.separator();

                let undo_tip = format!("Undo [{mod_key}Z]");
                let can_undo = ui_state.session.is_enabled("edit.undo");
                if icon_button(ui, IconId::Undo, &undo_tip, theme.text_primary, can_undo).clicked()
                {
                    let _ = ui_state.undo();
                }
                layout.register("top.undo");

                let redo_tip = format!("Redo [{shift_mod}Z]");
                let can_redo = ui_state.session.is_enabled("edit.redo");
                if icon_button(ui, IconId::Redo, &redo_tip, theme.text_primary, can_redo).clicked()
                {
                    let _ = ui_state.redo();
                }
                layout.register("top.redo");

                ui.separator();

                let used_prefix = (ui.cursor().left() - left_start_x).max(0.0);
                let tabs_max_width = (bar_width - used_prefix - right_reserve - 12.0).max(96.0);
                let row_h = ui.available_height();

                ui.allocate_ui_with_layout(
                    Vec2::new(tabs_max_width, row_h),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                        egui::ScrollArea::horizontal()
                            .id_salt("top_tabs_scroll")
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                            )
                            .max_width(tabs_max_width)
                            .show(ui, |ui| {
                                ui.horizontal_centered(|ui| {
                                    let tabs = ui_state.tab_summaries();
                                    let show_close = tabs.len() > 1;
                                    let mut switch_to: Option<usize> = None;
                                    let mut close_idx: Option<usize> = None;

                                    for tab in &tabs {
                                        let doc_label = if tab.dirty {
                                            format!("{}*", tab.title)
                                        } else {
                                            tab.title.clone()
                                        };
                                        let active_is_schematic = tab.active
                                            && ui_state.waveform_ui.mode
                                                != WaveformViewMode::FullPage;
                                        let mut tab_resp =
                                            ui.selectable_label(active_is_schematic, doc_label);
                                        if let Some(path) = &tab.source_path {
                                            tab_resp = tab_resp.on_hover_text(path);
                                        }
                                        if tab_resp.clicked() {
                                            if tab.active {
                                                if ui_state.waveform_ui.mode
                                                    == WaveformViewMode::FullPage
                                                {
                                                    ui_state
                                                        .set_waveform_mode(WaveformViewMode::Closed);
                                                } else {
                                                    ui_state.clear_selection();
                                                }
                                            } else {
                                                switch_to = Some(tab.index);
                                            }
                                        }
                                        let clipped_tab_rect =
                                            tab_resp.rect.intersect(ui.clip_rect());
                                        layout.register_rect(
                                            format!("top.tab.{}", tab.index),
                                            clipped_tab_rect,
                                        );
                                        if tab.active {
                                            layout.register_rect(
                                                "top.tab.active",
                                                clipped_tab_rect,
                                            );
                                        }
                                        if show_close {
                                            let close_resp = icon_button(
                                                ui,
                                                IconId::Close,
                                                &format!("Close {} [{mod_key}W]", tab.title),
                                                theme.text_muted,
                                                true,
                                            );
                                            if close_resp.clicked() {
                                                close_idx = Some(tab.index);
                                            }
                                            layout.register_rect(
                                                format!("top.tab.close.{}", tab.index),
                                                close_resp.rect,
                                            );
                                        }
                                    }
                                    if let Some(target) = switch_to {
                                        let _ = ui_state.switch_tab(target);
                                    }
                                    if let Some(target) = close_idx {
                                        let _ = ui_state.request_close_tab(target);
                                    }

                                    let plus_resp = icon_button(
                                        ui,
                                        IconId::Plus,
                                        &format!("New Tab [{mod_key}N]"),
                                        theme.text_primary,
                                        true,
                                    );
                                    if plus_resp.clicked() {
                                        ui_state.open_new_tab();
                                    }
                                    layout.register_rect("top.tab.new", plus_resp.rect);

                                    if ui_state.session.sim_dataset().is_some()
                                        || ui_state.waveform_ui.mode != WaveformViewMode::Closed
                                    {
                                        ui.separator();
                                        let wf_active =
                                            ui_state.waveform_ui.mode == WaveformViewMode::FullPage;
                                        let unread = ui_state.waveform_ui.unread_probes;
                                        let wf_label = if unread > 0 && !wf_active {
                                            format!("Waveforms (+{unread})")
                                        } else {
                                            "Waveforms".to_owned()
                                        };
                                        let wf_resp = icon_label_button(
                                            ui,
                                            IconId::Waveform,
                                            &wf_label,
                                            wf_active,
                                            if wf_active {
                                                theme.accent
                                            } else {
                                                theme.text_primary
                                            },
                                        )
                                        .on_hover_text(
                                            "Switch between Schematic and Full-Tab Waveforms [Shift+W]",
                                        );
                                        if wf_resp.clicked() {
                                            let next = if wf_active {
                                                WaveformViewMode::Closed
                                            } else {
                                                WaveformViewMode::FullPage
                                            };
                                            ui_state.set_waveform_mode(next);
                                        }
                                        layout.register_rect("top.tab.waveforms", wf_resp.rect);
                                    }
                                });
                            });
                    },
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let theme_resp = if compact {
                        icon_button(
                            ui,
                            IconId::Palette,
                            &format!("Cycle UI Theme ({})", ui_state.theme_id.label()),
                            theme.text_primary,
                            true,
                        )
                    } else {
                        icon_label_button(
                            ui,
                            IconId::Palette,
                            ui_state.theme_id.label(),
                            false,
                            theme.text_primary,
                        )
                        .on_hover_text("Cycle UI Theme")
                    };
                    if theme_resp.clicked() {
                        ui_state.cycle_theme();
                    }
                    layout.register_rect("top.theme", theme_resp.rect);

                    if ui_state.show_ai_features {
                        let pending = ui_state.session.proposals().len();
                        let label = if pending > 0 {
                            format!("AI Assistant ({pending})")
                        } else {
                            "AI Assistant".to_owned()
                        };
                        let resp = if compact {
                            icon_button(ui, IconId::Sparkles, &label, theme.accent, true)
                        } else {
                            icon_label_button(
                                ui,
                                IconId::Sparkles,
                                &label,
                                ui_state.assistant.panel_open,
                                theme.accent,
                            )
                        };
                        if resp.clicked() {
                            ui_state.toggle_assistant_panel();
                        }
                        layout.register_rect("top.ai_assistant", resp.rect);
                    }

                    let console_resp = if compact {
                        icon_button(
                            ui,
                            IconId::Terminal,
                            "Toggle Script Console [Ctrl+`]",
                            theme.text_primary,
                            true,
                        )
                    } else {
                        icon_label_button(
                            ui,
                            IconId::Terminal,
                            "Console",
                            ui_state.script_console.open,
                            theme.text_primary,
                        )
                        .on_hover_text("Toggle Script Console [Ctrl+`]")
                    };
                    if console_resp.clicked() {
                        ui_state.toggle_script_console();
                    }
                    layout.register_rect("top.script_console", console_resp.rect);

                    if let Some(status) = ui_state.persistence_status.as_ref() {
                        let resp =
                            render_persistence_badge(ui, status, theme, ultra_compact);
                        layout.register_rect("top.persistence_status", resp.rect);
                    }
                });
            });
        });
    layout.top_bar_rect = Some(resp.response.rect);
}

/// Render a compact local-persistence / offline status pill with a descriptive hover tooltip.
pub(crate) fn render_persistence_badge(
    ui: &mut egui::Ui,
    status: &PersistenceStatus,
    theme: &UiTheme,
    compact_dot_only: bool,
) -> egui::Response {
    let (dot_color, text_color) = match status {
        PersistenceStatus::Loading => (theme.text_muted, theme.text_muted),
        PersistenceStatus::SavedLocal { offline: false } => (
            if theme.is_dark {
                Color32::from_rgb(0x4a, 0xde, 0x80)
            } else {
                Color32::from_rgb(0x15, 0x80, 0x3d)
            },
            theme.text_muted,
        ),
        PersistenceStatus::SavedLocal { offline: true } => (theme.accent, theme.text_primary),
        PersistenceStatus::Saving { .. } => (theme.accent, theme.accent),
        PersistenceStatus::Error { .. } => (theme.danger, theme.danger),
    };
    let inner = Frame::new()
        .fill(theme.surface_elevated)
        .stroke(Stroke::new(1.0_f32, theme.border_subtle))
        .corner_radius(CornerRadius::same(theme.pill_rounding))
        .inner_margin(Margin::symmetric(if compact_dot_only { 6 } else { 8 }, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(6.0), egui::Sense::hover());
                ui.painter()
                    .circle_filled(dot_rect.center(), 3.0, dot_color);
                if !compact_dot_only {
                    ui.label(
                        RichText::new(status.short_label())
                            .small()
                            .color(text_color),
                    );
                }
            });
        });
    inner.response.on_hover_text(status.detail_tooltip())
}

/// Bottom full-width live `History` scrubber bar backed by `Session::history()`.
pub fn show_history_scrubber(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let metrics = ui_state.typography.metrics();
    let resp = egui::TopBottomPanel::bottom("history_scrubber_bar")
        .exact_height(metrics.history_bar_height)
        .frame(theme.bar_frame())
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(section_heading("History", theme));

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
                let scroll_max_w = (ui.available_width() - 96.0).max(80.0);
                egui::ScrollArea::horizontal()
                    .id_salt("history_markers_scroll")
                    .max_width(scroll_max_w)
                    .show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            for (idx, (label, is_group, step_count)) in markers.iter().enumerate() {
                                let active = idx == cursor;
                                let badge = if *is_group {
                                    format!(" (x{step_count})")
                                } else {
                                    String::new()
                                };
                                if ui
                                    .selectable_label(
                                        active,
                                        format!("[{}] {label}{badge}", idx + 1),
                                    )
                                    .clicked()
                                {
                                    jump_to = Some(idx);
                                }
                                layout.register(format!("history.marker.{idx}"));
                            }
                        });
                    });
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

/// Floating Ribbon card anchored below Top App Bar (`View`, `Edit`, `Inspect`, `Search [S]`).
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
    let max_outer_w = (canvas_rect.width() - FLOATING_MARGIN * 2.0).max(200.0);
    let max_inner_w = (max_outer_w - 20.0).max(180.0);
    let area = Area::new(Id::new("floating_ribbon"))
        .order(Order::Foreground)
        .fixed_pos(ribbon_pos)
        .show(ctx, |ui| {
            ui.set_max_width(max_outer_w);
            theme.pill_frame().show(ui, |ui| {
                ui.set_max_width(max_inner_w);
                ui.horizontal_wrapped(|ui| {
                    let is_schematic = ui_state.session.document.as_schematic().is_some();
                    let mode = if is_schematic { "Schematic" } else { "Symbol" };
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
                        .selectable_label(ui_state.ribbon_tab == RibbonTab::Edit, "Edit")
                        .clicked()
                    {
                        ui_state.ribbon_tab = RibbonTab::Edit;
                    }
                    layout.register("ribbon.tab.edit");

                    if ui
                        .selectable_label(ui_state.ribbon_tab == RibbonTab::Inspect, "Inspect")
                        .clicked()
                    {
                        ui_state.ribbon_tab = RibbonTab::Inspect;
                    }
                    layout.register("ribbon.tab.inspect");

                    if is_schematic {
                        if ui
                            .selectable_label(
                                ui_state.ribbon_tab == RibbonTab::Simulate,
                                "Simulate",
                            )
                            .clicked()
                        {
                            ui_state.ribbon_tab = RibbonTab::Simulate;
                        }
                        layout.register("ribbon.tab.simulate");
                    }

                    ui.separator();

                    match ui_state.ribbon_tab {
                        RibbonTab::View => show_view_ribbon(ui_state, ui, theme, layout),
                        RibbonTab::Edit => show_edit_ribbon(ui_state, ui, theme, layout),
                        RibbonTab::Inspect => show_inspect_ribbon(ui_state, ui, theme, layout),
                        RibbonTab::Simulate => show_simulate_ribbon(ui_state, ui, theme, layout),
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

fn show_view_ribbon(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    if icon_label_button(ui, IconId::Maximize, "Fit [F]", false, theme.text_primary).clicked() {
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

fn show_edit_ribbon(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    if icon_label_button(
        ui,
        IconId::Select,
        "Select",
        ui_state.active_tool == ActiveTool::Select,
        theme.text_primary,
    )
    .clicked()
    {
        ui_state.set_tool(ActiveTool::Select);
    }
    layout.register("ribbon.tool.select");

    if icon_label_button(
        ui,
        IconId::BoxSelect,
        "Box [B]",
        ui_state.active_tool == ActiveTool::BoxSelect,
        theme.text_primary,
    )
    .clicked()
    {
        ui_state.set_tool(ActiveTool::BoxSelect);
    }
    layout.register("ribbon.tool.box_select");

    let is_schematic = ui_state.session.document.as_schematic().is_some();
    if is_schematic {
        if icon_label_button(
            ui,
            IconId::Wire,
            "Wire [W]",
            ui_state.active_tool == ActiveTool::Wire,
            theme.text_primary,
        )
        .clicked()
        {
            ui_state.set_tool(ActiveTool::Wire);
        }
        layout.register("ribbon.tool.wire");

        if ui_state.active_tool == ActiveTool::Wire {
            if ui
                .small_button(ui_state.wire_draw.elbow.short_label())
                .on_hover_text("Flip Manhattan elbow [Space]")
                .clicked()
            {
                ui_state.wire_draw.elbow = ui_state.wire_draw.elbow.toggle();
                ui_state.wire_draw.elbow_locked = true;
            }
            layout.register("ribbon.wire.elbow");
        }

        if icon_label_button(
            ui,
            IconId::Search,
            "Components [A]",
            ui_state.component_picker.open,
            theme.text_primary,
        )
        .clicked()
        {
            ui_state.open_component_picker();
        }
        layout.register("ribbon.tool.components");

        if icon_label_button(
            ui,
            IconId::Place,
            "Place [I]",
            ui_state.active_tool == ActiveTool::Place,
            theme.text_primary,
        )
        .clicked()
        {
            ui_state.set_tool(ActiveTool::Place);
        }
        layout.register("ribbon.tool.place");

        if ui_state.active_tool == ActiveTool::Place {
            let mut symbols: Vec<String> = ui_state
                .session
                .library
                .symbol_names()
                .into_iter()
                .take(5)
                .map(str::to_owned)
                .collect();
            if symbols.is_empty() {
                symbols = ferroschem_engine::builtin_fundamentals()
                    .entries
                    .iter()
                    .take(5)
                    .map(|e| e.id.clone())
                    .collect();
            }
            for sym_key in symbols {
                let short = sym_key.rsplit('/').next().unwrap_or(sym_key.as_str());
                let active = ui_state.place_tool.symbol == sym_key;
                if ui.selectable_label(active, short).clicked() {
                    ui_state.place_tool.symbol = sym_key.clone();
                    ui_state.place_tool.prop_overrides.clear();
                }
                layout.register(format!("ribbon.place.sym.{sym_key}"));
            }
            ui.label(
                RichText::new(format!(
                    "{}°{}",
                    ui_state.place_tool.rot.degrees(),
                    if ui_state.place_tool.flip { " F" } else { "" }
                ))
                .small()
                .color(theme.text_muted),
            );
        }
    }

    crate::canvas_draw::show_symbol_draw_ribbon(ui_state, ui, theme, layout, !is_schematic);

    ui.separator();
    let has_sel = !ui_state.session.selection.is_empty();
    if ui
        .add_enabled(has_sel, egui::Button::new("Copy"))
        .on_hover_text("Copy selection [Ctrl/Cmd+C]")
        .clicked()
    {
        let _ = ui_state.copy_selection(Some(ui.ctx()));
    }
    layout.register("ribbon.edit.copy");

    if ui
        .add_enabled(has_sel, egui::Button::new("Cut"))
        .on_hover_text("Cut selection [Ctrl/Cmd+X]")
        .clicked()
    {
        let _ = ui_state.cut_selection(Some(ui.ctx()));
    }
    layout.register("ribbon.edit.cut");

    let has_clip =
        ui_state.clipboard_snippet.is_some() || ui_state.session.clipboard_snippet().is_some();
    if ui
        .add_enabled(has_clip, egui::Button::new("Paste"))
        .on_hover_text("Paste clipboard [Ctrl/Cmd+V]")
        .clicked()
    {
        let _ = ui_state.begin_paste(None);
    }
    layout.register("ribbon.edit.paste");

    if ui
        .add_enabled(has_sel, egui::Button::new("Dup"))
        .on_hover_text("Duplicate selection [Ctrl/Cmd+D]")
        .clicked()
    {
        let _ = ui_state.duplicate_selection();
    }
    layout.register("ribbon.edit.duplicate");

    if ui
        .add_enabled(
            has_sel,
            egui::Button::new("Move [M]").selected(ui_state.active_tool == ActiveTool::Move),
        )
        .on_hover_text("Modal Move with R/X/Y transform [M]")
        .clicked()
    {
        ui_state.begin_modal_move();
    }
    layout.register("ribbon.edit.move");

    if is_schematic {
        if ui
            .small_button(ui_state.rubberband_mode.short_label())
            .on_hover_text("Cycle rubberband wire mode (Orthogonal / Straight / Off)")
            .clicked()
        {
            ui_state.rubberband_mode = ui_state.rubberband_mode.cycle();
        }
        layout.register("ribbon.edit.rubberband");
    }

    ui.separator();

    if icon_label_button(
        ui,
        IconId::Grid,
        "Snap",
        ui_state.session.snap_to_grid,
        theme.text_primary,
    )
    .clicked()
    {
        ui_state.toggle_grid_snap();
    }
    layout.register("ribbon.edit.snap");

    if ui
        .small_button("-")
        .on_hover_text("Finer grid spacing [")
        .clicked()
    {
        ui_state.step_grid_spacing(false);
    }
    layout.register("ribbon.grid.finer");

    if ui
        .small_button(format_grid_spacing(ui_state.grid_spacing))
        .on_hover_text("Grid spacing [ / ] (click to cycle)")
        .clicked()
    {
        ui_state.cycle_grid_spacing();
    }
    layout.register("ribbon.grid.spacing");

    if ui
        .small_button("+")
        .on_hover_text("Coarser grid spacing ]")
        .clicked()
    {
        ui_state.step_grid_spacing(true);
    }
    layout.register("ribbon.grid.coarser");
}

fn show_inspect_ribbon(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let path = ui_state.session.hier_path();
    let path_label = if path.is_empty() {
        "root"
    } else {
        path.as_str()
    };
    ui.label(format!("Path: {path_label}"));
    if let Some(conn) = &ui_state.connectivity {
        ui.separator();
        ui.label(format!("Nets: {}", conn.nets.len()));
    }
    if ui_state.session.document.as_schematic().is_some() {
        if icon_label_button(
            ui,
            IconId::Spice,
            "Netlist",
            ui_state.netlist_preview.open,
            theme.text_primary,
        )
        .clicked()
        {
            if ui_state.netlist_preview.open {
                ui_state.netlist_preview.open = false;
            } else {
                ui_state.open_netlist_preview(ui_state.netlist_preview.format);
            }
        }
        layout.register("ribbon.inspect.netlist");

        if icon_label_button(
            ui,
            IconId::EditSymbol,
            "Make Symbol",
            false,
            theme.text_primary,
        )
        .clicked()
        {
            let _ = ui_state.make_symbol_from_active_schematic("classic");
        }
        layout.register("ribbon.inspect.make_symbol");

        let hl_count = ui_state.session.highlighted_nets().len();
        let hl_target = ui_state.resolve_highlight_net_target();
        if ui
            .add_enabled(
                hl_target.is_some(),
                egui::Button::new(if hl_count > 0 {
                    format!("Highlight ({hl_count})")
                } else {
                    "Highlight [K]".to_owned()
                }),
            )
            .on_hover_text("Toggle net highlight (propagates across hierarchy) [K]")
            .clicked()
            && let Some(net_name) = hl_target
        {
            ui_state.toggle_highlight_net(&net_name);
        }
        layout.register("ribbon.inspect.highlight");

        if hl_count > 0
            && ui
                .small_button("Clear HL")
                .on_hover_text("Clear all highlighted nets [Shift+K]")
                .clicked()
        {
            ui_state.clear_highlighted_nets();
        }
        layout.register("ribbon.inspect.clear_highlight");
    }

    if icon_label_button(
        ui,
        IconId::Search,
        "Find",
        ui_state.find_replace.open,
        theme.text_primary,
    )
    .on_hover_text("Find & Replace across sheet or hierarchy [Ctrl/Cmd+F / H]")
    .clicked()
    {
        ui_state.open_find_replace(false);
    }
    layout.register("ribbon.inspect.find");

    if ui_state.session.document.as_schematic().is_some() {
        let erc_label = match ui_state.erc_panel.counts() {
            Some((0, 0)) => "ERC (OK)".to_owned(),
            Some((e, w)) => format!("ERC ({e}E/{w}W)"),
            None => "Run ERC".to_owned(),
        };
        if ui
            .button(erc_label)
            .on_hover_text("Run Electrical Rule Check (erc.run)")
            .clicked()
        {
            ui_state.run_erc();
        }
        layout.register("ribbon.inspect.erc");
    }
    if !path.is_empty()
        && icon_label_button(ui, IconId::Ascend, "Ascend", false, theme.text_primary).clicked()
    {
        let _ = ui_state.ascend_hierarchy();
    }
    layout.register("ribbon.inspect.path");
}

fn show_simulate_ribbon(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui_state.sync_sim_drafts_from_session();

    let is_running = matches!(ui_state.sim_ui.status, SimRunStatus::Running { .. });
    if is_running {
        if icon_label_button(ui, IconId::Stop, "Stop", true, theme.danger).clicked() {
            ui_state.cancel_running_sim();
        }
        layout.register("ribbon.sim.stop");
    } else {
        if icon_label_button(ui, IconId::Play, "Run [F5]", false, theme.accent).clicked() {
            ui_state.trigger_run_sim();
        }
        layout.register("ribbon.sim.run");
    }

    let prev_mode = ui_state.sim_ui.mode;
    egui::ComboBox::from_id_salt("ribbon_sim_mode")
        .width(68.0)
        .selected_text(analysis_mode_label(ui_state.sim_ui.mode))
        .show_ui(ui, |ui| {
            for mode in ALL_ANALYSIS_MODES {
                ui.selectable_value(&mut ui_state.sim_ui.mode, mode, analysis_mode_label(mode));
            }
        });
    if ui_state.sim_ui.mode != prev_mode {
        let _ = ui_state.apply_sim_config_drafts();
    }
    layout.register("ribbon.sim.mode");

    if icon_label_button(
        ui,
        IconId::Spice,
        "Setup & Log",
        ui_state.sim_ui.drawer_open,
        theme.text_primary,
    )
    .clicked()
    {
        ui_state.sim_ui.drawer_open = !ui_state.sim_ui.drawer_open;
    }
    layout.register("ribbon.sim.drawer");

    if icon_label_button(
        ui,
        IconId::Probe,
        "Probe [P]",
        ui_state.active_tool == ActiveTool::Probe,
        theme.text_primary,
    )
    .clicked()
    {
        ui_state.set_tool(ActiveTool::Probe);
    }
    layout.register("ribbon.tool.probe");

    ui.separator();
    ui.label(RichText::new("Waveforms:").color(theme.text_muted));
    for (mode, label, icon, id) in [
        (
            WaveformViewMode::Closed,
            "Off",
            IconId::Close,
            "ribbon.sim.wave.off",
        ),
        (
            WaveformViewMode::SplitRight,
            "Right",
            IconId::SplitRight,
            "ribbon.sim.wave.split_right",
        ),
        (
            WaveformViewMode::SplitBottom,
            "Bottom",
            IconId::DockBottom,
            "ribbon.sim.wave.docked",
        ),
        (
            WaveformViewMode::Floating,
            "Float",
            IconId::WindowFloat,
            "ribbon.sim.wave.floating",
        ),
        (
            WaveformViewMode::FullPage,
            "Tab",
            IconId::ExpandFull,
            "ribbon.sim.wave.full",
        ),
    ] {
        let active = ui_state.waveform_ui.mode == mode;
        if icon_label_button(ui, icon, label, active, theme.text_primary).clicked() {
            ui_state.set_waveform_mode(mode);
        }
        layout.register(id);
    }

    if ui
        .selectable_label(ui_state.sim_ui.show_op_badges, "OP")
        .on_hover_text("Toggle DC operating-point canvas voltage badges")
        .clicked()
    {
        ui_state.sim_ui.show_op_badges = !ui_state.sim_ui.show_op_badges;
    }
    layout.register("ribbon.sim.op_badges");

    if icon_label_button(ui, IconId::Upload, "Import .raw", false, theme.text_primary).clicked() {
        ui_state.request_import_raw();
    }
    layout.register("ribbon.sim.import_raw");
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
    let max_outer_w = (canvas_rect.width() - FLOATING_MARGIN * 2.0).max(200.0);
    let max_inner_w = (max_outer_w - 20.0).max(180.0);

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
            ui.set_max_width(max_outer_w);
            theme.pill_frame().show(ui, |ui| {
                ui.set_max_width(max_inner_w);
                ui.horizontal_wrapped(|ui| {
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

                    if ui
                        .small_button(format_grid_spacing(ui_state.grid_spacing))
                        .on_hover_text("Grid step (click to cycle, [ / ] to adjust)")
                        .clicked()
                    {
                        ui_state.cycle_grid_spacing();
                    }
                    layout.register("nav.grid.spacing");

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

                    ui.separator();

                    let hint = match (ui_state.active_tool, ui_state.navigation.preset) {
                        (ActiveTool::Select, NavigationPreset::PanFirstTrackpad) => {
                            "Drag: Pan · 2-Finger/Middle/Shift+Drag: Box"
                        }
                        (ActiveTool::Select, NavigationPreset::PanFirstMouse) => {
                            "Drag/Right: Pan · Middle/Shift+Drag: Box"
                        }
                        (ActiveTool::Select, NavigationPreset::ClassicCad) => {
                            "Drag: Box · Middle/Right/Space: Pan"
                        }
                        (ActiveTool::BoxSelect, _) => "Drag: Box Select",
                        (ActiveTool::Wire, _) => "Click: Wire · Pin/Wire auto-ends · Space: Elbow",
                        (ActiveTool::Place, _) => "Click: Place · R/X/Y",
                        (ActiveTool::Paste, _) => "Click: Paste · Shift+Click: Stamp · R/X/Y · Esc: Cancel",
                        (ActiveTool::Move, _) => "Move Cursor & Click: Commit · R/X/Y · Esc: Cancel",
                        (ActiveTool::Probe, _) => {
                            "Click Wire: V · Drag Net->Net: Vdiff · Click Part/Pin: I · Alt+Click: Power · Shift: New Pane"
                        }
                        (ActiveTool::DrawPin, _) => "Click: Place Pin · Esc: Exit",
                        (ActiveTool::DrawLine, _) => "Click Start -> Click End · Esc: Cancel",
                        (ActiveTool::DrawRect, _) => "Click Corner 1 -> Click Corner 2 · Esc: Cancel",
                        (ActiveTool::DrawArc, _) => "Click Center -> Click Radius Point · Esc: Cancel",
                        (ActiveTool::DrawPolygon, _) => {
                            "Click Vertices · Double-Click/Enter: Finish · Esc: Cancel"
                        }
                        (ActiveTool::DrawText, _) => "Click: Place Text Label · Esc: Exit",
                    };
                    ui.label(RichText::new(hint).small().color(theme.text_muted));
                });
            });
        });

    layout.nav_pill_rect = Some(area.response.rect);
}

/// Modal confirmation dialog when closing a workspace tab with unsaved changes.
pub fn show_pending_tab_close_modal(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(pending) = ui_state.pending_tab_close.clone() else {
        return;
    };
    egui::Area::new(egui::Id::new("pending_tab_close_modal"))
        .order(Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            theme.modal_frame().show(ui, |ui| {
                ui.set_min_width(320.0);
                ui.set_max_width(440.0);
                ui.label(panel_title("Unsaved Changes", theme));
                ui.separator();
                ui.label(
                    RichText::new(format!(
                        "Save changes to \"{}\" before closing?",
                        pending.title
                    ))
                    .strong(),
                );
                ui.add_space(4.0);
                ui.label(muted_caption(
                    "Your unsaved edits will be lost if you discard them.",
                    theme,
                ));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let cancel_resp = ui.button("Cancel");
                    if cancel_resp.clicked() {
                        ui_state.cancel_pending_tab_close();
                    }
                    layout.register_rect("modal.close_tab.cancel", cancel_resp.rect);

                    let save_resp = ui.button("Save");
                    if save_resp.clicked() {
                        if let Some(idx) = ui_state.find_tab_index_by_id(pending.tab_id) {
                            if ui_state.active_tab_id() != pending.tab_id {
                                let _ = ui_state.switch_tab(idx);
                            }
                            ui_state.request_save();
                        }
                        ui_state.cancel_pending_tab_close();
                    }
                    layout.register_rect("modal.close_tab.save", save_resp.rect);

                    let discard_resp =
                        ui.button(RichText::new("Discard Changes").color(theme.danger));
                    if discard_resp.clicked() {
                        let _ = ui_state.confirm_discard_pending_tab_close();
                    }
                    layout.register_rect("modal.close_tab.discard", discard_resp.rect);
                });
            });
        });
}
