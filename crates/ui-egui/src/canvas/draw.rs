// SPDX-License-Identifier: GPL-3.0-or-later
//! Interactive Symbol Editor & graphic drawing overlays, `(0, 0)` origin
//! crosshair, and click/multi-vertex drawing input handlers.

use egui::{
    Color32, ComboBox, CornerRadius, FontId, Key, PointerButton, Pos2, Rect, RichText, Shape,
    Stroke, StrokeKind, TextEdit,
};
use ferroschem_core::{LayerRole, PinDirection, Point};
use ferroschem_render::Camera2d;

use crate::app::FerroSchemUi;
use crate::app::types::{ActiveTool, ShellLayoutSnapshot, SymbolDrawState};
use crate::canvas::paint::{paint_dashed_or_solid_segment, to_pos2};
use crate::canvas::snap::SnapKind;
use crate::components::button::tool_button;
use crate::inspector::symbol::layer_label;
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;

/// Pending interactive shape/pin creation emitted by `canvas_draw` in one frame.
#[derive(Debug, Clone, Default)]
pub struct SymbolDrawCommits {
    pub pin: Option<(Point, PinDirection)>,
    pub line: Option<(Point, Point, LayerRole)>,
    pub rect: Option<(Point, Point, LayerRole)>,
    pub arc: Option<(Point, f64, f64, f64, LayerRole)>,
    pub polygon: Option<(Vec<Point>, bool, LayerRole)>,
    pub text: Option<(String, Point, f64, LayerRole)>,
}

/// Paint subtle `(0, 0)` symbol origin axis crosshairs and center reticle.
pub(crate) fn paint_symbol_origin_crosshair(
    painter: &egui::Painter,
    canvas_rect: Rect,
    camera: &Camera2d,
) {
    let origin_screen = to_pos2(camera.world_to_screen(Point::new(0.0, 0.0)));
    let axis_col = Color32::from_rgba_unmultiplied(248, 189, 56, 70);
    let reticle_col = Color32::from_rgba_unmultiplied(248, 189, 56, 170);

    if origin_screen.x >= canvas_rect.left() && origin_screen.x <= canvas_rect.right() {
        painter.line_segment(
            [
                Pos2::new(origin_screen.x, canvas_rect.top()),
                Pos2::new(origin_screen.x, canvas_rect.bottom()),
            ],
            Stroke::new(1.0_f32, axis_col),
        );
    }
    if origin_screen.y >= canvas_rect.top() && origin_screen.y <= canvas_rect.bottom() {
        painter.line_segment(
            [
                Pos2::new(canvas_rect.left(), origin_screen.y),
                Pos2::new(canvas_rect.right(), origin_screen.y),
            ],
            Stroke::new(1.0_f32, axis_col),
        );
    }
    if canvas_rect.expand(12.0).contains(origin_screen) {
        painter.circle_stroke(origin_screen, 6.0, Stroke::new(1.2_f32, reticle_col));
        painter.circle_filled(origin_screen, 2.0, reticle_col);
    }
}

/// Process pointer clicks, double-clicks, and `Enter` for Symbol/Graphic drawing tools.
pub(crate) fn handle_symbol_draw_input(
    ui: &egui::Ui,
    response: &egui::Response,
    camera: &Camera2d,
    active_tool: ActiveTool,
    draw_state: &mut SymbolDrawState,
    hover_world: Point,
    commits: &mut SymbolDrawCommits,
) {
    let finish_poly_key =
        active_tool == ActiveTool::DrawPolygon && ui.input(|i| i.key_pressed(Key::Enter));
    if finish_poly_key && draw_state.polygon_points.len() >= 2 {
        let pts = std::mem::take(&mut draw_state.polygon_points);
        commits.polygon = Some((pts, draw_state.polygon_closed, draw_state.layer));
        return;
    }

    if response.double_clicked_by(PointerButton::Primary) && active_tool == ActiveTool::DrawPolygon
    {
        if draw_state.polygon_points.len() >= 2 {
            let pts = std::mem::take(&mut draw_state.polygon_points);
            commits.polygon = Some((pts, draw_state.polygon_closed, draw_state.layer));
        }
        return;
    }

    if !response.clicked_by(PointerButton::Primary) {
        return;
    }
    let pt = hover_world;
    match active_tool {
        ActiveTool::DrawPin => {
            commits.pin = Some((pt, draw_state.pin_dir.clone()));
        }
        ActiveTool::DrawLine => {
            if let Some(start) = draw_state.line_start {
                if (pt.x - start.x).hypot(pt.y - start.y) > 1e-6 {
                    commits.line = Some((start, pt, draw_state.layer));
                    draw_state.line_start = None;
                }
            } else {
                draw_state.line_start = Some(pt);
            }
        }
        ActiveTool::DrawRect => {
            if let Some(start) = draw_state.rect_start {
                if (pt.x - start.x).abs() > 1e-6 || (pt.y - start.y).abs() > 1e-6 {
                    commits.rect = Some((start, pt, draw_state.layer));
                    draw_state.rect_start = None;
                }
            } else {
                draw_state.rect_start = Some(pt);
            }
        }
        ActiveTool::DrawArc => {
            if let Some(center) = draw_state.arc_center {
                let radius = (pt.x - center.x).hypot(pt.y - center.y);
                if radius > 1e-3 {
                    let start_deg = (-(pt.y - center.y))
                        .atan2(pt.x - center.x)
                        .to_degrees()
                        .rem_euclid(360.0);
                    let start_angle = if (draw_state.arc_sweep_deg.abs() - 360.0).abs() < 1e-3 {
                        0.0
                    } else {
                        start_deg
                    };
                    commits.arc = Some((
                        center,
                        radius,
                        start_angle,
                        draw_state.arc_sweep_deg,
                        draw_state.layer,
                    ));
                    draw_state.arc_center = None;
                }
            } else {
                draw_state.arc_center = Some(pt);
            }
        }
        ActiveTool::DrawPolygon => {
            let duplicate = draw_state
                .polygon_points
                .last()
                .is_some_and(|last| (last.x - pt.x).hypot(last.y - pt.y) <= 1e-6);
            if !duplicate {
                draw_state.polygon_points.push(pt);
            }
        }
        ActiveTool::DrawText => {
            let text = if draw_state.text_draft.trim().is_empty() {
                "@name".to_owned()
            } else {
                draw_state.text_draft.clone()
            };
            commits.text = Some((text, pt, draw_state.text_scale, LayerRole::Text));
        }
        _ => {
            let _ = camera;
        }
    }
}

/// Paint ghost previews for active Symbol/Graphic drawing tools (`Pin`, `Line`, `Rect`, `Arc`,
/// `Polygon`, `Text`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_symbol_tool_preview(
    painter: &egui::Painter,
    camera: &Camera2d,
    active_tool: ActiveTool,
    draw_state: &SymbolDrawState,
    hover_world: Point,
    snap_kind: SnapKind,
    color: Color32,
) {
    let sp = to_pos2(camera.world_to_screen(hover_world));
    let stroke = Stroke::new(1.5_f32, color);
    let snap_col = if snap_kind == SnapKind::Grid {
        color
    } else {
        color.linear_multiply(0.75)
    };
    painter.circle_stroke(sp, 4.0, Stroke::new(1.2_f32, snap_col));

    match active_tool {
        ActiveTool::DrawPin => {
            let side = (5.0 * camera.zoom).clamp(6.0, 14.0) as f32;
            painter.rect(
                Rect::from_center_size(sp, egui::Vec2::splat(side)),
                CornerRadius::ZERO,
                color.linear_multiply(0.25),
                stroke,
                StrokeKind::Middle,
            );
        }
        ActiveTool::DrawLine => {
            if let Some(start) = draw_state.line_start {
                let sa = to_pos2(camera.world_to_screen(start));
                paint_dashed_or_solid_segment(painter, sa, sp, stroke, Some(6.0), 1.0);
                painter.circle_filled(sa, 3.0, color);
            }
        }
        ActiveTool::DrawRect => {
            if let Some(start) = draw_state.rect_start {
                let sa = to_pos2(camera.world_to_screen(start));
                let rect = Rect::from_two_pos(sa, sp);
                painter.rect(
                    rect,
                    CornerRadius::ZERO,
                    color.linear_multiply(0.10),
                    stroke,
                    StrokeKind::Middle,
                );
            }
        }
        ActiveTool::DrawArc => {
            if let Some(center) = draw_state.arc_center {
                let sc = to_pos2(camera.world_to_screen(center));
                let radius_world = (hover_world.x - center.x).hypot(hover_world.y - center.y);
                let radius_px = (radius_world * camera.zoom) as f32;
                paint_dashed_or_solid_segment(
                    painter,
                    sc,
                    sp,
                    Stroke::new(1.0_f32, color.linear_multiply(0.7)),
                    Some(4.0),
                    1.0,
                );
                if radius_px >= 2.0 {
                    if (draw_state.arc_sweep_deg.abs() - 360.0).abs() < 1e-3 {
                        painter.circle_stroke(sc, radius_px, stroke);
                    } else {
                        let start_deg = (-(hover_world.y - center.y))
                            .atan2(hover_world.x - center.x)
                            .to_degrees();
                        let steps = 32usize;
                        let pts: Vec<Pos2> = (0..=steps)
                            .map(|i| {
                                let t = i as f64 / steps as f64;
                                let rad = (start_deg + draw_state.arc_sweep_deg * t).to_radians();
                                to_pos2(camera.world_to_screen(Point::new(
                                    center.x + radius_world * rad.cos(),
                                    center.y - radius_world * rad.sin(),
                                )))
                            })
                            .collect();
                        painter.add(Shape::line(pts, stroke));
                    }
                }
            }
        }
        ActiveTool::DrawPolygon => {
            if !draw_state.polygon_points.is_empty() {
                let mut screen_pts: Vec<Pos2> = draw_state
                    .polygon_points
                    .iter()
                    .map(|&p| to_pos2(camera.world_to_screen(p)))
                    .collect();
                for &pt in &screen_pts {
                    painter.circle_filled(pt, 3.0, color);
                }
                screen_pts.push(sp);
                painter.add(Shape::line(screen_pts.clone(), stroke));
                if draw_state.polygon_closed && screen_pts.len() >= 3 {
                    paint_dashed_or_solid_segment(
                        painter,
                        sp,
                        screen_pts[0],
                        Stroke::new(1.0_f32, color.linear_multiply(0.65)),
                        Some(5.0),
                        1.0,
                    );
                }
            }
        }
        ActiveTool::DrawText => {
            let label = if draw_state.text_draft.trim().is_empty() {
                "@name"
            } else {
                draw_state.text_draft.as_str()
            };
            let font_px = (draw_state.text_scale * 42.0 * camera.zoom).clamp(9.0, 28.0) as f32;
            painter.text(
                sp,
                egui::Align2::LEFT_TOP,
                label,
                FontId::monospace(font_px),
                color,
            );
        }
        _ => {}
    }
}

/// Shared Edit-ribbon tools for Symbol Editor (`DrawPin` + `Draw*`) and Schematic annotations.
pub(crate) fn show_symbol_draw_ribbon(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    is_symbol: bool,
    icons_only: bool,
) {
    if is_symbol {
        let response = tool_button(
            ui,
            icons_only,
            IconId::Pin,
            "Pin [P]",
            ui_state.active_tool == ActiveTool::DrawPin,
            theme,
        );
        if response.clicked() {
            ui_state.set_tool(ActiveTool::DrawPin);
        }
        layout.register_rect("ribbon.tool.draw_pin", response.rect);
    }

    let response = tool_button(
        ui,
        icons_only,
        IconId::Line,
        "Line [L]",
        ui_state.active_tool == ActiveTool::DrawLine,
        theme,
    );
    if response.clicked() {
        ui_state.set_tool(ActiveTool::DrawLine);
    }
    layout.register_rect("ribbon.tool.draw_line", response.rect);

    let response = tool_button(
        ui,
        icons_only,
        IconId::Rect,
        "Rect",
        ui_state.active_tool == ActiveTool::DrawRect,
        theme,
    );
    if response.clicked() {
        ui_state.set_tool(ActiveTool::DrawRect);
    }
    layout.register_rect("ribbon.tool.draw_rect", response.rect);

    if is_symbol {
        let response = tool_button(
            ui,
            icons_only,
            IconId::Arc,
            "Arc",
            ui_state.active_tool == ActiveTool::DrawArc,
            theme,
        );
        if response.clicked() {
            ui_state.set_tool(ActiveTool::DrawArc);
        }
        layout.register_rect("ribbon.tool.draw_arc", response.rect);

        let response = tool_button(
            ui,
            icons_only,
            IconId::Polygon,
            "Poly",
            ui_state.active_tool == ActiveTool::DrawPolygon,
            theme,
        );
        if response.clicked() {
            ui_state.set_tool(ActiveTool::DrawPolygon);
        }
        layout.register_rect("ribbon.tool.draw_polygon", response.rect);
    }

    let response = tool_button(
        ui,
        icons_only,
        IconId::Text,
        "Text [T]",
        ui_state.active_tool == ActiveTool::DrawText,
        theme,
    );
    if response.clicked() {
        ui_state.set_tool(ActiveTool::DrawText);
    }
    layout.register_rect("ribbon.tool.draw_text", response.rect);

    match ui_state.active_tool {
        ActiveTool::DrawPin => {
            ui.separator();
            for dir in [PinDirection::In, PinDirection::Out, PinDirection::InOut] {
                if ui
                    .selectable_label(ui_state.symbol_draw.pin_dir == dir, dir.as_str())
                    .clicked()
                {
                    ui_state.symbol_draw.pin_dir = dir;
                }
            }
            ui.label(RichText::new("Prefix").color(theme.text_muted));
            ui.add(TextEdit::singleline(&mut ui_state.symbol_draw.pin_prefix).desired_width(36.0));
        }
        ActiveTool::DrawArc => {
            ui.separator();
            ui.label(RichText::new("Sweep").color(theme.text_muted));
            for deg in [360.0_f64, 180.0, 90.0, -90.0] {
                let selected = (ui_state.symbol_draw.arc_sweep_deg - deg).abs() < 1e-3;
                if ui
                    .selectable_label(selected, format!("{deg:.0}°"))
                    .clicked()
                {
                    ui_state.symbol_draw.arc_sweep_deg = deg;
                }
            }
            show_draw_layer_combo(ui, &mut ui_state.symbol_draw.layer);
        }
        ActiveTool::DrawPolygon => {
            ui.separator();
            ui.checkbox(&mut ui_state.symbol_draw.polygon_closed, "Closed");
            show_draw_layer_combo(ui, &mut ui_state.symbol_draw.layer);
            if ui_state.symbol_draw.polygon_points.len() >= 2 && ui.small_button("Finish").clicked()
            {
                let pts = std::mem::take(&mut ui_state.symbol_draw.polygon_points);
                let commits = SymbolDrawCommits {
                    polygon: Some((
                        pts,
                        ui_state.symbol_draw.polygon_closed,
                        ui_state.symbol_draw.layer,
                    )),
                    ..SymbolDrawCommits::default()
                };
                ui_state.commit_draw_commits(commits);
            }
            if !ui_state.symbol_draw.polygon_points.is_empty()
                && ui.small_button("Cancel").clicked()
            {
                ui_state.symbol_draw.polygon_points.clear();
            }
        }
        ActiveTool::DrawText => {
            ui.separator();
            ui.add(TextEdit::singleline(&mut ui_state.symbol_draw.text_draft).desired_width(84.0));
            for scale in [0.15_f64, 0.2, 0.3, 0.4] {
                let selected = (ui_state.symbol_draw.text_scale - scale).abs() < 1e-3;
                if ui
                    .selectable_label(selected, format!("{scale:.2}"))
                    .clicked()
                {
                    ui_state.symbol_draw.text_scale = scale;
                }
            }
        }
        ActiveTool::DrawLine | ActiveTool::DrawRect => {
            ui.separator();
            show_draw_layer_combo(ui, &mut ui_state.symbol_draw.layer);
        }
        _ => {}
    }
}

fn show_draw_layer_combo(ui: &mut egui::Ui, layer: &mut LayerRole) {
    let options = [
        (LayerRole::SymbolBody, "Body"),
        (LayerRole::Text, "Text"),
        (LayerRole::Wire, "Wire"),
        (LayerRole::Pin, "Pin"),
        (LayerRole::Custom(3), "Custom(3)"),
    ];
    ComboBox::from_id_salt("draw_layer_combo")
        .width(74.0)
        .selected_text(layer_label(*layer))
        .show_ui(ui, |ui| {
            for (role, label) in options {
                if ui.selectable_label(*layer == role, label).clicked() {
                    *layer = role;
                }
            }
        });
}
