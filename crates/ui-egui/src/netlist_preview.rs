// SPDX-License-Identifier: GPL-3.0-or-later
//! Immediate-mode `egui` rendering for the floating, resizable, collapsible
//! Netlist Preview window (`SPICE | Verilog | VHDL`) and its collapsed title card.

use egui::{
    Align, CursorIcon, FontId, Frame, Id, Layout, Margin, Order, Pos2, Rect, RichText, Sense,
    Stroke, TextWrapMode, Vec2,
};

use crate::app::FerroSchemUi;
use crate::icons::{IconId, icon_button, paint_icon};
use crate::netlist_highlight::{format_line_numbers, highlight_netlist_layout_job};
use crate::theme::UiTheme;
use crate::types::{NetlistExportFormat, ShellLayoutSnapshot};

const CODE_FONT_SIZE: f32 = 12.5;

fn clamp_pos_in_canvas(pos: Pos2, canvas_rect: Rect, width: f32, height: f32) -> Pos2 {
    let max_x = (canvas_rect.right() - width - 8.0).max(canvas_rect.left() + 8.0);
    let max_y = (canvas_rect.bottom() - height - 8.0).max(canvas_rect.top() + 8.0);
    Pos2::new(
        pos.x.clamp(canvas_rect.left() + 8.0, max_x),
        pos.y.clamp(canvas_rect.top() + 8.0, max_y),
    )
}

fn default_window_geometry(
    canvas_rect: Rect,
    layout: &ShellLayoutSnapshot,
) -> (Pos2, Vec2, f32, f32) {
    const MARGIN: f32 = 12.0;
    let left_edge = layout
        .browser_rect
        .map_or(canvas_rect.left() + MARGIN, |r| r.right() + MARGIN);
    let mut right_edge = layout
        .inspector_rect
        .map_or(canvas_rect.right() - MARGIN, |r| r.left() - MARGIN);
    if let Some(ar) = layout.assistant_panel_rect {
        right_edge = right_edge.min(ar.left() - MARGIN);
    }
    let top_y = layout
        .ribbon_rect
        .map_or(canvas_rect.top() + 56.0, |r| r.bottom() + 8.0);
    let bottom_y = layout
        .nav_pill_rect
        .map_or(canvas_rect.bottom() - 56.0, |r| r.top() - 8.0);

    let corridor_w = right_edge - left_edge;
    let (pos_x, pos_y, width, height, max_w) = if corridor_w >= 200.0 {
        let w = corridor_w.min(540.0);
        let h = (bottom_y - top_y - 16.0).clamp(180.0, 420.0);
        (left_edge + (corridor_w - w) * 0.5, top_y, w, h, corridor_w)
    } else if let Some(ar) = layout.assistant_panel_rect
        && bottom_y - (ar.bottom() + MARGIN) >= 120.0
    {
        let w = ar
            .width()
            .min(canvas_rect.width() - MARGIN * 2.0)
            .max(200.0);
        let max_x = (canvas_rect.right() - w - MARGIN).max(canvas_rect.left() + MARGIN);
        let x = ar.left().clamp(canvas_rect.left() + MARGIN, max_x);
        let y = ar.bottom() + MARGIN;
        let h = (bottom_y - y - 16.0).clamp(120.0, 320.0);
        (x, y, w, h, w)
    } else {
        let w = (canvas_rect.width() - MARGIN * 2.0).clamp(200.0, 420.0);
        let h = (bottom_y - top_y - 16.0).clamp(160.0, 380.0);
        (canvas_rect.center().x - w * 0.5, top_y, w, h, w)
    };

    (
        clamp_pos_in_canvas(Pos2::new(pos_x, pos_y), canvas_rect, width, height),
        Vec2::new(width, height),
        max_w.max(width),
        (canvas_rect.height() - 16.0).max(200.0),
    )
}

/// Render the floating Netlist Preview window (or its collapsed single-line card).
pub fn show_netlist_preview(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.netlist_preview.open {
        return;
    }
    if ui_state.netlist_preview.collapsed {
        show_collapsed_preview_card(ui_state, ctx, theme, canvas_rect, layout);
        return;
    }
    show_expanded_preview_window(ui_state, ctx, theme, canvas_rect, layout);
}

fn show_collapsed_preview_card(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    const COLLAPSED_W: f32 = 256.0;
    const COLLAPSED_H: f32 = 38.0;

    let (default_expanded_pos, _, _, _) = default_window_geometry(canvas_rect, layout);
    let fallback = ui_state
        .netlist_preview
        .expanded_pos
        .unwrap_or(default_expanded_pos);
    let default_pos = clamp_pos_in_canvas(
        ui_state.netlist_preview.collapsed_pos.unwrap_or(fallback),
        canvas_rect,
        COLLAPSED_W,
        COLLAPSED_H,
    );

    let mut expand_clicked = false;
    let mut close_clicked = false;

    let mut win = egui::Window::new("Netlist Preview Collapsed")
        .id(Id::new("floating_netlist_preview_collapsed"))
        .title_bar(false)
        .order(Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .constrain_to(canvas_rect)
        .default_pos(default_pos)
        .fixed_size(Vec2::new(COLLAPSED_W, COLLAPSED_H))
        .frame(theme.card_frame());
    if let Some(pos) = ui_state.netlist_preview.collapsed_pos {
        win = win.current_pos(clamp_pos_in_canvas(
            pos,
            canvas_rect,
            COLLAPSED_W,
            COLLAPSED_H,
        ));
    }

    let format = ui_state.netlist_preview.format;
    let inner = win.show(ctx, |ui| {
        ui.set_width(COLLAPSED_W - 22.0);
        ui.horizontal(|ui| {
            let (icon_rect, icon_resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            paint_icon(ui.painter(), icon_rect, IconId::Spice, theme.accent);
            icon_resp.on_hover_cursor(CursorIcon::Grab);

            let title_resp = ui
                .add(egui::Label::new(RichText::new("Netlist Preview").strong()).selectable(false))
                .on_hover_cursor(CursorIcon::Grab);
            layout.register_rect("netlist_preview.title", title_resp.rect);

            ui.add(
                egui::Label::new(
                    RichText::new(format.label())
                        .small()
                        .color(theme.text_muted),
                )
                .selectable(false),
            )
            .on_hover_cursor(CursorIcon::Grab);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let close_resp =
                    icon_button(ui, IconId::Close, "Close [Esc]", theme.text_muted, true);
                if close_resp.clicked() {
                    close_clicked = true;
                }
                layout.register_rect("netlist_preview.close", close_resp.rect);

                let expand_resp = icon_button(
                    ui,
                    IconId::ChevronDown,
                    "Expand Netlist Preview",
                    theme.text_primary,
                    true,
                );
                if expand_resp.clicked() {
                    expand_clicked = true;
                }
                layout.register_rect("netlist_preview.expand", expand_resp.rect);
            });
        });
    });

    if let Some(win_resp) = inner {
        ui_state.netlist_preview.collapsed_pos = Some(win_resp.response.rect.min);
        layout.netlist_preview_rect = Some(win_resp.response.rect);
    }

    if expand_clicked {
        ui_state.netlist_preview.collapsed = false;
    }
    if close_clicked {
        ui_state.netlist_preview.open = false;
    }
}

fn show_expanded_preview_window(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let (default_pos, default_size, max_w, max_h) = default_window_geometry(canvas_rect, layout);
    let mut next_format: Option<NetlistExportFormat> = None;
    let mut toggle_changed = false;
    let mut copy_clicked = false;
    let mut export_clicked = false;
    let mut collapse_clicked = false;
    let mut close_clicked = false;

    let active_format = ui_state.netlist_preview.format;
    let raw_text = ui_state
        .netlist_preview
        .text
        .as_deref()
        .unwrap_or("")
        .to_owned();
    let display_text = raw_text.trim_end_matches('\n');
    let line_count = if display_text.is_empty() {
        1
    } else {
        display_text.split('\n').count()
    };

    let mut win = egui::Window::new("Netlist Preview")
        .id(Id::new("floating_netlist_preview"))
        .title_bar(false)
        .order(Order::Foreground)
        .collapsible(false)
        .resizable(true)
        .movable(true)
        .constrain_to(canvas_rect)
        .default_pos(default_pos)
        .default_size(default_size)
        .min_size(Vec2::new(200.0, 120.0))
        .max_size(Vec2::new(max_w.max(200.0), max_h))
        .frame(theme.card_frame());
    let anchor_pos = ui_state.netlist_preview.expanded_pos.unwrap_or(default_pos);
    win = win.current_pos(clamp_pos_in_canvas(
        anchor_pos,
        canvas_rect,
        default_size.x,
        default_size.y,
    ));

    let inner = win.show(ctx, |ui| {
        ui.set_min_width((default_size.x - 24.0).max(176.0));
        ui.set_max_width((default_size.x - 24.0).max(176.0));

        // Header row 1: icon + title + Copy/Export + Collapse/Close
        ui.horizontal(|ui| {
            let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            paint_icon(ui.painter(), icon_rect, IconId::Spice, theme.accent);
            let title_resp = ui
                .add(egui::Label::new(RichText::new("Netlist").strong()).selectable(false))
                .on_hover_cursor(CursorIcon::Grab);
            layout.register_rect("netlist_preview.title", title_resp.rect);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let close_resp =
                    icon_button(ui, IconId::Close, "Close [Esc]", theme.text_muted, true);
                if close_resp.clicked() {
                    close_clicked = true;
                }
                layout.register_rect("netlist_preview.close", close_resp.rect);

                let collapse_resp = icon_button(
                    ui,
                    IconId::ChevronUp,
                    "Collapse to Title Card",
                    theme.text_primary,
                    true,
                );
                if collapse_resp.clicked() {
                    collapse_clicked = true;
                }
                layout.register_rect("netlist_preview.collapse", collapse_resp.rect);

                let export_label = format!("Export .{}", active_format.extension());
                let export_resp = ui.small_button(export_label);
                if export_resp.clicked() {
                    export_clicked = true;
                }
                layout.register_rect("netlist_preview.export", export_resp.rect);

                let copy_resp = ui.small_button("Copy");
                if copy_resp.clicked() {
                    copy_clicked = true;
                }
                layout.register_rect("netlist_preview.copy", copy_resp.rect);
            });
        });

        // Header row 2: SPICE | Verilog | VHDL switcher + inline toggle
        ui.horizontal(|ui| {
            for fmt in [
                NetlistExportFormat::Spice,
                NetlistExportFormat::Verilog,
                NetlistExportFormat::Vhdl,
            ] {
                let selected = active_format == fmt;
                let resp = ui.selectable_label(selected, fmt.label());
                if resp.clicked() && !selected {
                    next_format = Some(fmt);
                }
                layout.register_rect(
                    format!(
                        "netlist_preview.format.{}",
                        fmt.label().to_ascii_lowercase()
                    ),
                    resp.rect,
                );
            }

            match active_format {
                NetlistExportFormat::Spice => {
                    let lvs_resp = ui.checkbox(&mut ui_state.netlist_preview.spice_lvs, "LVS");
                    if lvs_resp.changed() {
                        toggle_changed = true;
                    }
                    layout.register_rect("netlist_preview.toggle.lvs", lvs_resp.rect);
                }
                NetlistExportFormat::Verilog => {
                    let v2001_resp =
                        ui.checkbox(&mut ui_state.netlist_preview.verilog_2001, "V2001");
                    if v2001_resp.changed() {
                        toggle_changed = true;
                    }
                    layout.register_rect("netlist_preview.toggle.v2001", v2001_resp.rect);
                }
                NetlistExportFormat::Vhdl => {}
            }
        });

        ui.separator();

        // Highlighted monospace code body with synced line-number gutter
        let body_h = (ui.available_height() - 28.0).max(120.0);
        let code_font = FontId::monospace(CODE_FONT_SIZE);
        let gutter_text = format_line_numbers(line_count);
        let digits = line_count.max(1).to_string().len().max(2);
        let gutter_w = (digits as f32) * (CODE_FONT_SIZE * 0.62) + 8.0;
        let job = highlight_netlist_layout_job(display_text, active_format, theme, CODE_FONT_SIZE);

        Frame::new()
            .fill(theme.surface_base)
            .stroke(Stroke::new(1.0_f32, theme.border_subtle))
            .corner_radius(egui::CornerRadius::same(4))
            .inner_margin(Margin::symmetric(6, 4))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                egui::ScrollArea::both()
                    .id_salt("netlist_preview_scroll")
                    .auto_shrink([false, false])
                    .min_scrolled_height(body_h)
                    .max_height(body_h)
                    .show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui_with_layout(
                                Vec2::new(gutter_w, ui.available_height().max(body_h)),
                                Layout::top_down(Align::RIGHT),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&gutter_text)
                                                .font(code_font.clone())
                                                .color(theme.text_muted),
                                        )
                                        .wrap_mode(TextWrapMode::Extend)
                                        .selectable(false),
                                    );
                                },
                            );
                            ui.add(
                                egui::Label::new(job)
                                    .wrap_mode(TextWrapMode::Extend)
                                    .selectable(true),
                            );
                        });
                    });
            });

        // Compact footer metadata row
        ui.horizontal(|ui| {
            let top_label = ui_state
                .netlist_preview
                .top_name
                .as_deref()
                .unwrap_or("design");
            let unit_count = ui_state.netlist_preview.unit_count;
            let unit_noun = active_format.unit_noun(unit_count);
            let meta = format!("{top_label} · {line_count} lines · {unit_count} {unit_noun}");
            ui.label(RichText::new(meta).small().color(theme.text_muted));

            let diag_count = ui_state.netlist_preview.diagnostic_count;
            if diag_count > 0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{diag_count} diag"))
                            .small()
                            .color(theme.danger),
                    );
                });
            }
        });
    });

    if let Some(win_resp) = inner {
        if win_resp.response.dragged() {
            ui_state.netlist_preview.expanded_pos = Some(win_resp.response.rect.min);
        }
        layout.netlist_preview_rect = Some(win_resp.response.rect);
    }

    if let Some(fmt) = next_format {
        ui_state.netlist_preview.format = fmt;
        ui_state.refresh_netlist_preview();
    } else if toggle_changed {
        ui_state.refresh_netlist_preview();
    }
    if copy_clicked && !raw_text.is_empty() {
        ctx.copy_text(raw_text);
    }
    if export_clicked {
        ui_state.request_export_netlist(active_format);
    }
    if collapse_clicked {
        ui_state.netlist_preview.collapsed = true;
    }
    if close_clicked {
        ui_state.netlist_preview.open = false;
    }
}
