// SPDX-License-Identifier: GPL-3.0-or-later
//! The floating panel window: move and resize.

use egui::emath::GuiRounding as _;
use egui::{
    Align, Id, Layout, Order, Pos2, Rect, Sense, TextStyle, TextWrapMode, Ui, UiBuilder, Vec2,
    WidgetInfo, WidgetText, WidgetType,
};

use super::card::show_card;
use super::edge_tab::{home_side, show_edge_tab};
use super::geometry::{PanelEnv, clamp_pos_in_canvas, default_geometry};
use super::header::{HeaderParts, show_header};
use super::press::{before_egui_moves, dragged_to, forget_press, latched_press, on_header_edge};
use super::side;
use super::spec::{PanelAnchor, PanelSpec};
use super::state::{DockSide, PanelPlacement, PanelState};
use crate::app::types::ShellLayoutSnapshot;
use crate::style::theme::UiTheme;
use crate::style::typography::{DEFAULT_UI_FONT_SIZE, panel_title, panel_title_style};

/// Something the user asked of a panel. Apply with `PanelLayout::apply_event`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelEvent {
    Close,
    Collapse,
    Expand,
    Place(PanelPlacement),
    /// A dock tab was picked.
    Activate,
    /// Pin a copy of the panel for the document it shows.
    Pin,
}

/// The title of a panel that belongs to one document and is named after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceTitle {
    pub text: String,
    /// Shown on hover, for example the document's full path.
    pub tooltip: String,
    /// A pinned copy, which cannot be moved to a dock or a tab, or pinned
    /// again. A document's own window can.
    pub copy: bool,
}

/// What tells one floating window of a panel from another.
#[derive(Debug, Clone)]
pub struct PanelInstance {
    pub window_id: Id,
    pub collapsed_window_id: Id,
    /// `Some` for a pinned panel: it replaces the panel's titles.
    pub title: Option<InstanceTitle>,
}

impl PanelInstance {
    /// The main window of the panel `spec` describes.
    #[must_use]
    pub fn main(spec: &PanelSpec) -> Self {
        Self {
            window_id: Id::new(spec.window_id),
            collapsed_window_id: Id::new(spec.collapsed_window_id),
            title: None,
        }
    }
}

/// What happened to a floating panel this frame.
#[derive(Debug, Clone, Copy)]
pub struct PanelOutput {
    pub event: Option<PanelEvent>,
    /// `None` when the panel was not drawn.
    pub rect: Option<Rect>,
    pub floating_pos: Option<Pos2>,
    pub floating_size: Option<Vec2>,
    pub collapsed_pos: Option<Pos2>,
    /// The canvas edge a side card belongs to.
    pub edge: Option<DockSide>,
    /// The primary button went down on the panel this frame.
    pub pressed: bool,
}

/// Passed to every panel slot.
pub struct PanelFrame<'a> {
    pub theme: &'a UiTheme,
    pub layout: &'a mut ShellLayoutSnapshot,
    /// Width the slot may plan for, so slots can agree on a compact arrangement.
    pub width: f32,
}

/// One content slot of a panel.
pub type PanelSlot<C> = fn(&mut C, &mut Ui, &mut PanelFrame<'_>);

/// The content of a panel, drawn with the caller's context `C`.
pub struct PanelView<C> {
    /// Short state shown on the collapsed card.
    pub caption: fn(&C) -> String,
    /// Name of the document shown, for the pin button's tooltip.
    pub document: fn(&C) -> String,
    /// Left of the header after the title.
    pub header_lead: PanelSlot<C>,
    /// Right of the header, laid out right to left.
    pub header_actions: PanelSlot<C>,
    pub body: PanelSlot<C>,
}

/// Draw `spec` as a floating window, or collapsed: as its title card, or for a
/// side card as its edge tab.
///
/// `state` is only read; changes are reported in the returned [`PanelOutput`].
#[allow(clippy::too_many_arguments)]
pub fn show_floating_panel<C>(
    cx: &mut C,
    ctx: &egui::Context,
    theme: &UiTheme,
    spec: &PanelSpec,
    instance: &PanelInstance,
    state: &PanelState,
    env: &PanelEnv,
    layout: &mut ShellLayoutSnapshot,
    view: &PanelView<C>,
) -> PanelOutput {
    let mut output = PanelOutput {
        event: None,
        rect: None,
        floating_pos: state.floating_pos,
        floating_size: state.floating_size,
        // An edge tab cannot be moved, so there is no position to keep.
        collapsed_pos: state.collapsed_pos.filter(|_| spec.side.is_none()),
        edge: state.edge,
        pressed: false,
    };
    let visible = state.open
        && state.placement == PanelPlacement::Floating
        && (!spec.requires_schematic || env.has_schematic);
    // A window that goes away mid-drag must not resume it when it comes back.
    if !visible || state.collapsed {
        forget_press(ctx, instance.window_id);
    }
    if !visible || !state.collapsed {
        forget_press(ctx, instance.collapsed_window_id);
    }
    if !visible {
        return output;
    }
    // Minimum height grows with the UI font so body controls are never cut off.
    let scale = font_scale(ctx);
    let default_scale = if spec.scale_default_with_font {
        scale
    } else {
        1.0
    };
    let mut default_size = spec.default_size * default_scale;
    if let Some(card) = &spec.side {
        default_size.x = side::outer_width(ctx, instance.window_id, card, state, env);
    }
    // A side card that was not moved opens at the edge it belongs to.
    let anchor = match spec.side {
        Some(_) if home_side(spec, state) == DockSide::Right => PanelAnchor::RightEdge,
        Some(_) => PanelAnchor::LeftEdge,
        None => spec.anchor,
    };
    let spec = &PanelSpec {
        min_size: Vec2::new(spec.min_size.x, spec.min_size.y * scale),
        default_size,
        anchor,
        ..*spec
    };
    let mut frame = PanelFrame {
        theme,
        layout,
        width: 0.0,
    };
    if state.collapsed && spec.side.is_some() {
        if let Some(tab) = env.tabs.get(spec.id) {
            show_edge_tab(
                ctx,
                theme,
                spec,
                instance,
                tab,
                env.canvas,
                frame.layout,
                &mut output,
            );
        }
    } else if state.collapsed {
        show_card(
            cx,
            ctx,
            spec,
            instance,
            state,
            env,
            view,
            &mut frame,
            &mut output,
        );
    } else {
        show_window(
            cx,
            ctx,
            spec,
            instance,
            state,
            env,
            view,
            &mut frame,
            &mut output,
        );
    }
    output
}

/// Height egui gives a separator in a top-down layout.
const SEPARATOR_HEIGHT: f32 = 6.0;

#[allow(clippy::too_many_arguments)]
fn show_window<C>(
    cx: &mut C,
    ctx: &egui::Context,
    spec: &PanelSpec,
    instance: &PanelInstance,
    state: &PanelState,
    env: &PanelEnv,
    view: &PanelView<C>,
    frame: &mut PanelFrame<'_>,
    output: &mut PanelOutput,
) {
    let id = instance.window_id;
    let window_frame = if spec.side.is_some() {
        frame.theme.card_frame()
    } else {
        frame.theme.modal_frame()
    };
    let margins = window_frame.total_margin().sum();
    let default_rect = default_geometry(spec, env);
    let previous = ctx.memory(|m| m.area_rect(id));
    let max_size = (env.canvas.size() - margins - Vec2::splat(16.0)).max(spec.min_size);
    // Content size the window should have unless the user is resizing it. A
    // side card that was never resized is as tall as its content.
    let fitted = spec.side.filter(|_| state.floating_size.is_none());
    let content = if fitted.is_some() {
        let room = default_rect.size() - margins;
        let height = side::natural_size(ctx, id).map_or(room.y, |n| n.y.min(room.y));
        Vec2::new(room.x, height).min(max_size)
    } else {
        (state.floating_size.unwrap_or(default_rect.size()) - margins)
            .max(spec.min_size)
            .min(max_size)
    };
    let requested = clamp_pos_in_canvas(
        state.floating_pos.unwrap_or(default_rect.min),
        env.canvas,
        content + margins,
    );
    // egui keeps the size a window first had. Pinning the limits makes an
    // untouched panel follow its default; they open up while the user drags, not
    // on a mere click.
    let press = latched_press(ctx, id, previous, true);
    output.pressed = press.is_some() && ctx.input(|i| i.pointer.primary_pressed());
    let size = previous.map_or(content + margins, |r| r.size());
    let moved_to = press.and_then(|press| dragged_to(ctx, id, press, env.canvas, size));
    let position = moved_to.unwrap_or(requested);
    // On the header's top edge egui would resize the window. With no resize
    // edges there, the press falls to the window itself and moves it.
    let header_edge = match press {
        Some(press) => press.on_header_edge(ctx),
        None => previous
            .zip(ctx.input(|i| i.pointer.hover_pos()))
            .is_some_and(|(rect, pos)| on_header_edge(ctx, rect, pos)),
    };
    let drag = press.filter(|p| p.dragging && !header_edge);
    let (min_limit, max_limit) = match drag {
        Some(press) => {
            let room = press.room(ctx, env.canvas, position) - margins;
            (
                spec.min_size.min(content),
                max_size.min(room.max(spec.min_size)),
            )
        }
        None => (content, content),
    };

    let shown = egui::Window::new(spec.window_title)
        .id(id)
        .title_bar(false)
        .order(Order::Foreground)
        .collapsible(false)
        .resizable(!header_edge)
        .movable(true)
        .constrain_to(env.canvas)
        .current_pos(before_egui_moves(ctx, id, position))
        .default_size(content)
        .min_size(min_limit)
        .max_size(max_limit)
        .frame(window_frame)
        .show(ctx, |ui| {
            // Claim exactly what the window offers and draw into a clipped child.
            // The content then never feeds back into the window size.
            let available = ui.available_size().max(Vec2::ZERO);
            let (rect, _) = ui.allocate_exact_size(available, Sense::hover());
            // A fitted card keeps its own width however wide the window had to
            // become, so that the content cannot ratchet the window wider.
            let width = fitted.map_or(rect.width(), |card| {
                side::default_content_width(ctx, &card, env).min(rect.width())
            });
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(
                        rect.min,
                        Vec2::new(width, rect.height()),
                    ))
                    .layout(Layout::top_down(Align::Min)),
            );
            let clip = rect.expand(child.visuals().clip_rect_margin);
            child.set_clip_rect(clip.intersect(ui.clip_rect()));
            let parts = HeaderParts {
                title: true,
                collapse: true,
                close: spec.closable,
                placement: PanelPlacement::Floating,
                instance: instance.title.as_ref(),
            };
            output.event = show_header(cx, &mut child, spec, view, frame, parts);
            if spec.side.is_some() {
                let top = child.cursor().top() - rect.top();
                let body = side::show_scrolled_body(cx, &mut child, spec, view, frame);
                // The separator and its spacing lie between header and body.
                let above = top + child.spacing().item_spacing.y + SEPARATOR_HEIGHT;
                let wanted = Vec2::new(body.x, above + body.y);
                side::set_natural_size(
                    ctx,
                    id,
                    wanted.max(Vec2::new(child.min_rect().width(), 0.0)),
                );
            } else {
                (view.body)(cx, &mut child, frame);
            }
        });

    if let Some(shown) = shown {
        let rect = shown.response.rect;
        if let Some(pos) = moved_to {
            output.floating_pos = Some(pos);
        } else if let (Some(press), Some(previous)) = (drag, previous)
            && (rect.size() - previous.size()).length() > 0.5
        {
            output.floating_size = Some(rect.size());
            // A left or top edge moves the window; the opposite side stays put.
            let (left, top) = press.near_left_top(ctx);
            // An unmoved card on the right keeps following that side.
            let follows = spec.anchor == PanelAnchor::RightEdge && state.floating_pos.is_none();
            if top || (left && !follows) {
                let pos = Pos2::new(
                    if left {
                        press.window.right() - rect.width()
                    } else {
                        position.x
                    },
                    if top {
                        press.window.bottom() - rect.height()
                    } else {
                        position.y
                    },
                );
                // egui places windows on a fine grid; match it.
                output.floating_pos =
                    Some(clamp_pos_in_canvas(pos, env.canvas, rect.size()).round_ui());
            }
        }
        output.rect = Some(rect);
        // A card the user placed belongs to the nearer edge. One that a small
        // canvas has pushed from its place keeps the edge it had.
        let pushed = moved_to.is_none()
            && state.edge.is_some()
            && state
                .floating_pos
                .is_some_and(|pos| (pos - requested).length() > 0.5);
        if spec.side.is_some() && output.floating_pos.is_some() && !pushed {
            output.edge = Some(if rect.center().x > env.canvas.center().x {
                DockSide::Right
            } else {
                DockSide::Left
            });
        }
    }
}

/// How much header a panel's own slots need: so many font sizes plus points.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SlotRoom {
    pub ems: f32,
    pub points: f32,
}

/// Whether the slots fit a header `width` wide; if not, the body shows them.
pub(crate) fn slots_fit_header(ui: &Ui, width: f32, room: SlotRoom) -> bool {
    let font_size = TextStyle::Button.resolve(ui.style()).size;
    width >= font_size * room.ems + room.points
}

pub(crate) fn font_scale(ctx: &egui::Context) -> f32 {
    ctx.style()
        .text_styles
        .get(&TextStyle::Body)
        .map_or(1.0, |f| (f.size / DEFAULT_UI_FONT_SIZE).max(1.0))
}

/// "Close", naming only the keys that really close the panel where it is.
pub(super) fn close_tooltip(spec: &PanelSpec, esc_closes: bool) -> String {
    let keys: Vec<&str> = esc_closes
        .then_some("Esc")
        .into_iter()
        .chain(spec.close_shortcut)
        .collect();
    if keys.is_empty() {
        "Close".to_owned()
    } else {
        format!("Close [{}]", keys.join(" / "))
    }
}

/// A document title, cut off with an ellipsis at `max_width`.
pub(super) fn show_instance_title(
    ui: &mut Ui,
    theme: &UiTheme,
    title: &InstanceTitle,
    max_width: f32,
) -> egui::Response {
    // Painted here: a truncating `Label` adds a tooltip of its own.
    let galley = WidgetText::from(panel_title(&title.text, theme)).into_galley(
        ui,
        Some(TextWrapMode::Truncate),
        max_width,
        panel_title_style(),
    );
    let size = Vec2::new(galley.size().x, ui.spacing().interact_size.y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &title.text));
    if ui.is_rect_visible(rect) {
        let pos = Pos2::new(rect.left(), rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(pos, galley, theme.text_primary);
    }
    response.on_hover_text(&title.tooltip)
}
