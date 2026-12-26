// SPDX-License-Identifier: GPL-3.0-or-later
//! The pill at the bottom of the canvas: zoom, fit, grid, pointer position and
//! a hint for the active tool.

use egui::{Align2, Area, Id, Label, Order, Rect, RichText, Ui, Vec2};

use crate::app::LunarSchemUi;
use crate::app::types::{ActiveTool, NavigationPreset, ShellLayoutSnapshot, format_grid_spacing};
use crate::components::button::tool_button;
use crate::shell::toolbar::{Bar, Group, show_toolbar};
use crate::style::icons::{IconId, icon_button};
use crate::style::layout::{InputMode, SizeClass};
use crate::style::theme::UiTheme;

pub(super) const fn group(section: u8, rank: u8, draw: fn(&mut Bar<'_>, &mut Ui, bool)) -> Group {
    Group {
        section,
        rank,
        extra: false,
        draw,
    }
}

pub(super) const fn extra(section: u8, rank: u8, draw: fn(&mut Bar<'_>, &mut Ui, bool)) -> Group {
    Group {
        extra: true,
        ..group(section, rank, draw)
    }
}

/// Zoom out, zoom in and Fit rank first: they stay on the narrowest canvas.
const GROUPS: [Group; 8] = [
    group(0, 0, show_zoom_out),
    group(0, 2, show_zoom_level),
    group(0, 0, show_zoom_in),
    group(1, 0, show_fit),
    group(1, 1, show_grid),
    group(1, 3, show_spacing),
    extra(2, 4, show_position),
    extra(3, 5, show_hint),
];

/// On a phone used by touch, two fingers zoom, so only Fit stays.
const TOUCH_PHONE_GROUPS: [Group; 1] = [group(0, 0, show_fit)];

/// Centered floating Bottom 2D Navigation Pill (Zoom, Fit `F`, Grid `G`, world coords).
pub fn show_bottom_nav_pill(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let touch_phone =
        SizeClass::of_ctx(ctx) == SizeClass::Phone && InputMode::of_ctx(ctx) == InputMode::Touch;
    let center_x = canvas_rect.center().x;
    let bottom_y = canvas_rect.bottom() - 10.0;

    // ui-components: allow: the bottom navigation pill is a fixed canvas overlay
    let area = Area::new(Id::new("bottom_nav_pill"))
        .order(Order::Foreground)
        // A new area is assumed to be 400 high, which would draw the pill in
        // the middle of the canvas for its first frame.
        .default_height(36.0)
        .anchor(
            Align2::CENTER_BOTTOM,
            Vec2::new(
                center_x - ctx.screen_rect().center().x,
                bottom_y - ctx.screen_rect().bottom(),
            ),
        )
        .show(ctx, |ui| {
            let mut bar = Bar {
                ui_state,
                theme,
                layout,
            };
            let groups: &[Group] = if touch_phone {
                &TOUCH_PHONE_GROUPS
            } else {
                &GROUPS
            };
            show_toolbar(&mut bar, ui, canvas_rect, groups);
        });

    layout.nav_pill_rect = Some(area.response.rect);
}

pub(super) fn show_zoom_out(bar: &mut Bar<'_>, ui: &mut Ui, _icons: bool) {
    let color = bar.theme.text_primary;
    let response = icon_button(ui, IconId::Minus, "Zoom Out [-]", color, true);
    if response.clicked() {
        bar.ui_state.zoom_center(0.8);
    }
    bar.layout.register_rect("nav.zoom_out", response.rect);
}

pub(super) fn show_zoom_level(bar: &mut Bar<'_>, ui: &mut Ui, _icons: bool) {
    ui.label(format!("{:.0}%", bar.ui_state.camera.zoom * 100.0));
}

pub(super) fn show_zoom_in(bar: &mut Bar<'_>, ui: &mut Ui, _icons: bool) {
    let color = bar.theme.text_primary;
    let response = icon_button(ui, IconId::Plus, "Zoom In [+]", color, true);
    if response.clicked() {
        bar.ui_state.zoom_center(1.25);
    }
    bar.layout.register_rect("nav.zoom_in", response.rect);
}

pub(super) fn show_fit(bar: &mut Bar<'_>, ui: &mut Ui, icons: bool) {
    let fit = tool_button(ui, icons, IconId::Maximize, "Fit [F]", false, bar.theme);
    if fit.clicked() {
        bar.ui_state.fit_to_view();
    }
    bar.layout.register_rect("nav.fit", fit.rect);
}

pub(super) fn show_grid(bar: &mut Bar<'_>, ui: &mut Ui, icons: bool) {
    let on = bar.ui_state.show_grid;
    let response = tool_button(ui, icons, IconId::Grid, "Grid [Shift+G]", on, bar.theme);
    if response.clicked() {
        bar.ui_state.show_grid = !on;
    }
    bar.layout.register_rect("nav.grid", response.rect);
}

pub(super) fn show_spacing(bar: &mut Bar<'_>, ui: &mut Ui, _icons: bool) {
    let response = ui
        .small_button(format_grid_spacing(bar.ui_state.grid_spacing))
        .on_hover_text("Grid step (click to cycle, [ / ] to adjust)");
    if response.clicked() {
        bar.ui_state.cycle_grid_spacing();
    }
    bar.layout.register_rect("nav.grid.spacing", response.rect);
}

pub(super) fn show_position(bar: &mut Bar<'_>, ui: &mut Ui, _icons: bool) {
    let coord_text = match bar.ui_state.hovered_world {
        Some(pt) => format!("({:.1}, {:.1})", pt.x, pt.y),
        None => "(---, ---)".to_owned(),
    };
    ui.label(
        RichText::new(coord_text)
            .monospace()
            .small()
            .color(bar.theme.text_muted),
    );
}

pub(super) fn show_hint(bar: &mut Bar<'_>, ui: &mut Ui, _icons: bool) {
    let place_hint;
    let move_hint;
    let hint = if bar.ui_state.drag_move.is_some() {
        let rb = bar.ui_state.active_move_rubberband().short_label();
        let mod_key = crate::app::types::primary_mod_label();
        if bar.ui_state.active_tool == ActiveTool::Move {
            move_hint = format!(
                "Moving · Tab: Rubberband ({rb}) · {mod_key}R/Space: Rotate · X/Y: Flip · Click: Place · Esc: Cancel"
            );
        } else {
            move_hint =
                format!("Dragging · Tab: Rubberband ({rb}) · {mod_key}R: Rotate · X/Y: Flip");
        }
        move_hint.as_str()
    } else if bar.ui_state.drag_label.is_some() {
        "Dragging Label · Alt: Free (off-grid) · Release: Commit"
    } else {
        match (bar.ui_state.active_tool, bar.ui_state.navigation.preset) {
            (ActiveTool::Select, NavigationPreset::PanFirstTrackpad) => {
                "Drag Part: Move · Drag Bg: Pan · Shift+Drag: Box · Right-Click: Menu"
            }
            (ActiveTool::Select, NavigationPreset::PanFirstMouse) => {
                "Drag Part: Move · Right-Drag: Pan · Right-Click: Menu"
            }
            (ActiveTool::Select, NavigationPreset::ClassicCad) => {
                "Drag: Box · Drag Part: Move · Space+Drag: Pan · Right-Click: Menu"
            }
            (ActiveTool::BoxSelect, _) => "Drag: Box Select",
            (ActiveTool::Wire, _) => "Click: Wire · Pin/Wire auto-ends · Space: Elbow",
            (ActiveTool::Place, _) => {
                let short = bar
                    .ui_state
                    .place_tool
                    .symbol
                    .rsplit('/')
                    .next()
                    .unwrap_or(&bar.ui_state.place_tool.symbol)
                    .trim_end_matches(".sym")
                    .trim_end_matches(".lsym")
                    .trim_end_matches(".fsym");
                let flip = if bar.ui_state.place_tool.flip {
                    " F"
                } else {
                    ""
                };
                let mod_key = crate::app::types::primary_mod_label();
                place_hint = format!(
                    "Placing {short} ({}°{flip}) · {mod_key}R / Space: Rotate · X/Y: Flip · Esc: Cancel",
                    bar.ui_state.place_tool.rot.degrees()
                );
                place_hint.as_str()
            }
            (ActiveTool::Paste, _) => {
                let mod_key = crate::app::types::primary_mod_label();
                place_hint = format!(
                    "Click: Paste · Shift+Click: Stamp · {mod_key}R/Space/X/Y · Esc: Cancel"
                );
                place_hint.as_str()
            }
            (ActiveTool::Move, _) => {
                let mod_key = crate::app::types::primary_mod_label();
                place_hint = format!(
                    "Move Cursor & Click: Commit · Tab: Rubberband · {mod_key}R/Space/X/Y · Esc: Cancel"
                );
                place_hint.as_str()
            }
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
        }
    };
    // One line only: beside an open panel a long hint is shortened, and hovering shows it all.
    ui.add(Label::new(RichText::new(hint).small().color(bar.theme.text_muted)).truncate());
}
