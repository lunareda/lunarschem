// SPDX-License-Identifier: GPL-3.0-or-later
//! The collapsed form of a side card: a slim vertical tab flush against the
//! left or right edge of the canvas. Tabs cannot be moved.

use std::f32::consts::FRAC_PI_2;

use egui::emath::GuiRounding as _;
use egui::epaint::TextShape;
use egui::{
    Area, Color32, Context, CornerRadius, CursorIcon, FontId, Order, Pos2, Rect, Sense, Stroke,
    StrokeKind, TextStyle, Vec2, WidgetInfo, WidgetType,
};

use super::host::{PanelEvent, PanelInstance, PanelOutput};
use super::spec::{PanelAnchor, PanelSpec, spec};
use super::state::{DockSide, PanelId, PanelLayout, PanelPlacement, PanelState};
use crate::app::types::ShellLayoutSnapshot;
use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;
use crate::style::typography::DEFAULT_UI_FONT_SIZE;

/// Width of a tab at the default UI font size.
const WIDTH: f32 = 28.0;
/// Space above the icon and below the chevron.
const PADDING: f32 = 8.0;
/// Space between icon, title and chevron, and between stacked tabs.
const GAP: f32 = 6.0;
const ICON: f32 = 16.0;
const CHEVRON: f32 = 12.0;

/// Where one tab goes this frame.
#[derive(Debug, Clone, Copy)]
pub(super) struct EdgeTab {
    side: DockSide,
    rect: Rect,
    /// `false` where the canvas is too low for the titles.
    titled: bool,
    /// `false` where it is too low even for the chevron.
    chevron: bool,
}

/// How much of a tab is drawn, most first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fill {
    Titled,
    Chevron,
    Icon,
}

/// The tabs of all collapsed side cards, so that those sharing an edge stack
/// and other panels can keep clear of them.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct EdgeTabs([Option<EdgeTab>; PanelId::ALL.len()]);

/// The canvas edge a side card belongs to.
pub(super) fn home_side(spec: &PanelSpec, state: &PanelState) -> DockSide {
    state
        .edge
        .unwrap_or(if spec.anchor == PanelAnchor::RightEdge {
            DockSide::Right
        } else {
            DockSide::Left
        })
}

fn scale(ctx: &Context) -> f32 {
    let size = ctx
        .style()
        .text_styles
        .get(&TextStyle::Body)
        .map_or(DEFAULT_UI_FONT_SIZE, |font| font.size);
    let scale = size / DEFAULT_UI_FONT_SIZE;
    if scale.is_finite() {
        scale.clamp(0.9, 2.0)
    } else {
        1.0
    }
}

fn title_font(ctx: &Context) -> FontId {
    TextStyle::Button.resolve(&ctx.style())
}

/// Height of the tab of `spec` drawn with `fill`.
fn length(ctx: &Context, spec: &PanelSpec, fill: Fill) -> f32 {
    let scale = scale(ctx);
    if fill == Fill::Icon {
        return (PADDING * 2.0 + ICON * scale).ceil();
    }
    let ends = PADDING * 2.0 + (ICON + CHEVRON) * scale + GAP;
    if fill == Fill::Chevron {
        return ends.ceil();
    }
    let font = title_font(ctx);
    let title = ctx.fonts(|fonts| {
        fonts
            .layout_no_wrap(spec.short_title.to_owned(), font, Color32::PLACEHOLDER)
            .size()
            .x
    });
    (ends + GAP + title).ceil()
}

impl EdgeTabs {
    /// Lay the tabs out down the edges of `canvas`, between `rows` (below the
    /// ribbon, above the bottom toolbar). Panels on one edge stack in
    /// [`PanelId::ALL`] order. Where they do not fit there, they lose their
    /// titles, may use the room beside `bars` that does not reach their edge,
    /// and at last lose their chevrons.
    pub(super) fn plan(
        ctx: &Context,
        panels: &PanelLayout,
        has_schematic: bool,
        canvas: Rect,
        rows: (f32, f32),
        bars: &[Rect],
    ) -> Self {
        let mut tabs = Self::default();
        let width = (WIDTH * scale(ctx)).round();
        for side in [DockSide::Left, DockSide::Right] {
            let here = || {
                PanelId::ALL.into_iter().filter(|&id| {
                    let state = panels.get(id);
                    spec(id).side.is_some()
                        && state.collapsed
                        && panels.placement(id) == PanelPlacement::Floating
                        && panels.is_shown(id, has_schematic)
                        && home_side(spec(id), state) == side
                })
            };
            let x = if side == DockSide::Left {
                canvas.left()
            } else {
                canvas.right() - width
            };
            let wide = beside_bars(canvas, x, width, bars);
            let needed = |fill| -> f32 {
                here()
                    .map(|id| length(ctx, spec(id), fill) + GAP)
                    .sum::<f32>()
                    - GAP
            };
            let fits = |fill, (top, bottom): (f32, f32)| needed(fill) <= bottom - top;
            let (fill, (top, _)) = [
                (Fill::Titled, rows),
                (Fill::Chevron, rows),
                (Fill::Chevron, wide),
                (Fill::Icon, wide),
            ]
            .into_iter()
            .find(|&(fill, room)| fits(fill, room))
            .unwrap_or((Fill::Icon, wide));
            let mut y = top;
            for id in here() {
                let height = length(ctx, spec(id), fill);
                let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height));
                if let Some(slot) = tabs.0.get_mut(id as usize) {
                    *slot = Some(EdgeTab {
                        side,
                        rect,
                        titled: fill == Fill::Titled,
                        chevron: fill != Fill::Icon,
                    });
                }
                y += height + GAP;
            }
        }
        tabs
    }

    pub(super) fn get(&self, id: PanelId) -> Option<EdgeTab> {
        self.0.get(id as usize).copied().flatten()
    }

    /// The part of `canvas` between the tabs.
    pub(super) fn free(&self, canvas: Rect) -> Rect {
        let mut free = canvas;
        for tab in self.0.iter().flatten() {
            if tab.side == DockSide::Left {
                free.min.x = free.min.x.max(tab.rect.right());
            } else {
                free.max.x = free.max.x.min(tab.rect.left());
            }
        }
        free
    }
}

/// The rows free for tabs in the column at `x`, `width` wide: the whole edge
/// but for the toolbars in `bars` that reach the column.
fn beside_bars(canvas: Rect, x: f32, width: f32, bars: &[Rect]) -> (f32, f32) {
    const MARGIN: f32 = 8.0;
    let (mut top, mut bottom) = (canvas.top() + MARGIN, canvas.bottom() - MARGIN);
    for bar in bars {
        if bar.right() <= x || bar.left() >= x + width {
            continue;
        }
        if bar.center().y < canvas.center().y {
            top = top.max(bar.bottom() + MARGIN);
        } else {
            bottom = bottom.min(bar.top() - MARGIN);
        }
    }
    (top, bottom)
}

/// Text turned a quarter, centred on `center`: read from bottom to top on the
/// left edge, from top to bottom on the right one.
fn paint_title(ui: &egui::Ui, center: Pos2, title: &str, side: DockSide, color: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(title.to_owned(), title_font(ui.ctx()), color);
    let size = galley.size();
    // A turned galley rotates about its own top-left corner.
    let (corner, angle) = if side == DockSide::Left {
        (center + Vec2::new(-size.y, size.x) / 2.0, -FRAC_PI_2)
    } else {
        (center + Vec2::new(size.y, -size.x) / 2.0, FRAC_PI_2)
    };
    let corner = corner.round_to_pixels(ui.ctx().pixels_per_point());
    ui.painter()
        .add(TextShape::new(corner, galley, color).with_angle(angle));
}

/// Draw the tab of a collapsed side card. A click expands it.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_edge_tab(
    ctx: &Context,
    theme: &UiTheme,
    spec: &PanelSpec,
    instance: &PanelInstance,
    tab: EdgeTab,
    canvas: Rect,
    layout: &mut ShellLayoutSnapshot,
    output: &mut PanelOutput,
) {
    let tooltip = format!("Show {}", spec.short_title);
    let shown = Area::new(instance.collapsed_window_id)
        .order(Order::Foreground)
        .fixed_pos(tab.rect.min)
        .movable(false)
        .constrain(false)
        .show(ctx, |ui| {
            ui.set_clip_rect(canvas);
            let (rect, response) = ui.allocate_exact_size(tab.rect.size(), Sense::click());
            response
                .widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &tooltip));

            let lit = response.hovered() || response.has_focus();
            let (fill, border) = if lit {
                (theme.surface_elevated, theme.border_active)
            } else {
                (theme.surface_card, theme.border_subtle)
            };
            let round = theme.card_rounding;
            let left = tab.side == DockSide::Left;
            let (outer, inner) = (0, round);
            let corners = CornerRadius {
                nw: if left { outer } else { inner },
                sw: if left { outer } else { inner },
                ne: if left { inner } else { outer },
                se: if left { inner } else { outer },
            };
            ui.painter().rect(
                rect,
                corners,
                fill,
                Stroke::new(1.0_f32, border),
                StrokeKind::Inside,
            );

            let scale = scale(ui.ctx());
            let x = rect.center().x;
            let icon = Rect::from_center_size(
                Pos2::new(x, rect.top() + PADDING + ICON * scale / 2.0),
                Vec2::splat(ICON * scale),
            );
            paint_icon(ui.painter(), icon, spec.icon, theme.accent);
            let chevron = Rect::from_center_size(
                Pos2::new(x, rect.bottom() - PADDING - CHEVRON * scale / 2.0),
                Vec2::splat(CHEVRON * scale),
            );
            // Into the canvas.
            let arrow = if left {
                IconId::ChevronRight
            } else {
                IconId::ChevronLeft
            };
            if tab.chevron {
                paint_icon(ui.painter(), chevron, arrow, theme.text_muted);
            }
            if tab.titled {
                let middle = Pos2::new(x, (icon.bottom() + chevron.top()) / 2.0);
                paint_title(ui, middle, spec.short_title, tab.side, theme.text_primary);
            }
            response
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(&tooltip)
        });

    let response = shown.inner;
    output.rect = Some(response.rect);
    output.pressed =
        response.is_pointer_button_down_on() && ctx.input(|i| i.pointer.primary_pressed());
    if response.clicked() {
        output.event = Some(PanelEvent::Expand);
    }
    let prefix = spec.id_prefix;
    for id in ["title", "collapse", "expand"] {
        layout.register_rect(format!("{prefix}.{id}"), response.rect);
    }
    if let Some(card) = spec.side {
        layout.register_rect(card.toggle_alias, response.rect);
    }
}
