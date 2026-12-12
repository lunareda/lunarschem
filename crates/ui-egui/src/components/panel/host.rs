// SPDX-License-Identifier: GPL-3.0-or-later
//! The floating panel window: collapsed card, move and resize.

use egui::emath::GuiRounding as _;
use egui::{
    Align, CursorIcon, Id, Label, LayerId, Layout, Order, Pos2, Rect, Sense, TextStyle,
    TextWrapMode, Ui, UiBuilder, Vec2, WidgetInfo, WidgetText, WidgetType,
};

use super::geometry::{PanelEnv, clamp_pos_in_canvas, default_collapsed_pos, default_geometry};
use super::header::{HeaderParts, show_header};
use super::spec::PanelSpec;
use super::state::{PanelPlacement, PanelState};
use crate::app::types::ShellLayoutSnapshot;
use crate::components::button::UiButton;
use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;
use crate::style::typography::{DEFAULT_UI_FONT_SIZE, muted_caption, panel_title};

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

/// Draw `spec` as a floating window or its collapsed title card.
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
        collapsed_pos: state.collapsed_pos,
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
    let spec = &PanelSpec {
        min_size: Vec2::new(spec.min_size.x, spec.min_size.y * scale),
        default_size: spec.default_size * default_scale,
        ..*spec
    };
    let mut frame = PanelFrame {
        theme,
        layout,
        width: 0.0,
    };
    if state.collapsed {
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
    let window_frame = frame.theme.modal_frame();
    let margins = window_frame.total_margin().sum();
    let default_rect = default_geometry(spec, env);
    let previous = ctx.memory(|m| m.area_rect(id));
    let max_size = (env.canvas.size() - margins - Vec2::splat(16.0)).max(spec.min_size);
    // Content size the window should have unless the user is resizing it.
    let content = (state.floating_size.unwrap_or(default_rect.size()) - margins)
        .max(spec.min_size)
        .min(max_size);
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
    let drag = press.filter(|p| p.dragging);
    let (min_limit, max_limit) = match drag {
        Some(press) => {
            let room = press.room(ctx, env.canvas, position) - margins;
            (spec.min_size, max_size.min(room.max(spec.min_size)))
        }
        None => (content, content),
    };

    let shown = egui::Window::new(spec.window_title)
        .id(id)
        .title_bar(false)
        .order(Order::Foreground)
        .collapsible(false)
        .resizable(true)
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
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            let clip = rect.expand(child.visuals().clip_rect_margin);
            child.set_clip_rect(clip.intersect(ui.clip_rect()));
            let parts = HeaderParts {
                title: true,
                collapse: true,
                close: true,
                placement: PanelPlacement::Floating,
                instance: instance.title.as_ref(),
            };
            output.event = show_header(cx, &mut child, spec, view, frame, parts);
            (view.body)(cx, &mut child, frame);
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
            if left || top {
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
    }
}

#[allow(clippy::too_many_arguments)]
fn show_card<C>(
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
    let id = instance.collapsed_window_id;
    let previous = ctx.memory(|m| m.area_rect(id));
    let size = previous.map_or(Vec2::new(240.0, 48.0), |r| r.size());
    let fallback = state
        .floating_pos
        .unwrap_or_else(|| default_collapsed_pos(spec, env, size));
    let requested = clamp_pos_in_canvas(state.collapsed_pos.unwrap_or(fallback), env.canvas, size);
    let press = latched_press(ctx, id, previous, false);
    output.pressed = press.is_some() && ctx.input(|i| i.pointer.primary_pressed());
    let moved_to = press.and_then(|press| dragged_to(ctx, id, press, env.canvas, size));

    let shown = egui::Window::new(format!("{} Collapsed", spec.window_title))
        .id(id)
        .title_bar(false)
        .order(Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .constrain_to(env.canvas)
        .current_pos(before_egui_moves(ctx, id, moved_to.unwrap_or(requested)))
        .frame(frame.theme.modal_frame())
        .show(ctx, |ui| {
            show_card_row(cx, ui, spec, instance.title.as_ref(), view, frame, output);
        });

    if let Some(shown) = shown {
        if let Some(pos) = moved_to {
            output.collapsed_pos = Some(pos);
        }
        output.rect = Some(shown.response.rect);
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

/// A primary press that began on a window, remembered until release.
#[derive(Debug, Clone, Copy)]
struct Press {
    origin: Pos2,
    /// The window when pressed.
    window: Rect,
    /// The pointer has gone further than a click does.
    dragging: bool,
    /// Last pass that saw the press, to discard one left over from a hidden window.
    pass: u64,
}

impl Press {
    /// Whether the press was close enough to the left or top side to resize it.
    fn near_left_top(&self, ctx: &egui::Context) -> (bool, bool) {
        let reach = ctx.style().interaction.resize_grab_radius_corner;
        (
            self.origin.x <= self.window.left() + reach,
            self.origin.y <= self.window.top() + reach,
        )
    }

    /// The largest outer size a resize from this press can reach on the canvas.
    fn room(&self, ctx: &egui::Context, canvas: Rect, position: Pos2) -> Vec2 {
        let (left, top) = self.near_left_top(ctx);
        let inner = canvas.shrink(8.0);
        Vec2::new(
            if left {
                self.window.right() - inner.left()
            } else {
                inner.right() - position.x
            },
            if top {
                self.window.bottom() - inner.top()
            } else {
                inner.bottom() - position.y
            },
        )
    }
}

/// egui's own id for moving a window by its background.
fn move_id(window: Id) -> Id {
    window.with("move")
}

/// Where to put a window so that it ends up at `position`.
///
/// egui moves a dragged window itself, by all the pointer's travel this frame,
/// including a jump onto a button before pressing it. The panel host decides
/// where windows go, so that travel is taken back in advance.
fn before_egui_moves(ctx: &egui::Context, window: Id, position: Pos2) -> Pos2 {
    if ctx.is_being_dragged(move_id(window)) {
        position - ctx.input(|i| i.pointer.delta())
    } else {
        position
    }
}

fn forget_press(ctx: &egui::Context, window: Id) {
    ctx.data_mut(|d| d.remove::<Press>(window.with("press")));
}

/// The press held on `window`, decided once on the frame the button goes down.
///
/// Still returned on the release frame, then forgotten.
fn latched_press(
    ctx: &egui::Context,
    window: Id,
    rect: Option<Rect>,
    resizable: bool,
) -> Option<Press> {
    let key = window.with("press");
    let pass = ctx.cumulative_pass_nr();
    let (pressed, down, released, origin) = ctx.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
            i.pointer
                .press_origin()
                .or_else(|| i.pointer.interact_pos()),
        )
    });
    let mut press = if pressed {
        let layer = LayerId::new(Order::Foreground, window);
        rect.zip(origin)
            .filter(|&(rect, origin)| press_hits(ctx, layer, rect, origin, resizable))
            .map(|(rect, origin)| Press {
                origin,
                window: rect,
                dragging: false,
                pass,
            })
    } else if down || released {
        ctx.data(|d| d.get_temp::<Press>(key))
            .filter(|p| pass.saturating_sub(p.pass) <= 1)
            .map(|p| Press { pass, ..p })
    } else {
        None
    };
    if let Some(press) = &mut press {
        let limit = ctx.options(|o| o.input_options.max_click_dist);
        press.dragging |= ctx
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|at| (at - press.origin).length() > limit);
    }
    match press {
        Some(press) if !released => ctx.data_mut(|d| d.insert_temp(key, press)),
        _ => forget_press(ctx, window),
    }
    press
}

/// Whether a press at `origin` belongs to the window on `layer`, not to
/// something overlapping or beside it.
fn press_hits(
    ctx: &egui::Context,
    layer: LayerId,
    rect: Rect,
    origin: Pos2,
    resizable: bool,
) -> bool {
    let top = ctx.layer_id_at(origin);
    if rect.contains(origin) {
        return top == Some(layer);
    }
    // Resize grab zones reach slightly outside the window.
    let reach = ctx.style().interaction.resize_grab_radius_corner;
    if !resizable || !rect.expand(reach).contains(origin) {
        return false;
    }
    let inner = rect.shrink(1.0);
    let edge = origin.clamp(inner.min, inner.max);
    let order: Vec<LayerId> = ctx.memory(|m| m.layer_ids().collect());
    let height = |id: LayerId| order.iter().position(|&l| l == id);
    ctx.layer_id_at(edge) == Some(layer) && top.is_none_or(|top| height(top) < height(layer))
}

/// Where a move drag puts the window: as far from where it started as the
/// pointer is, including the travel it takes to tell a drag from a click.
fn dragged_to(
    ctx: &egui::Context,
    window: Id,
    press: Press,
    canvas: Rect,
    size: Vec2,
) -> Option<Pos2> {
    // Stopping covers travel reported together with the release.
    let moving =
        ctx.is_being_dragged(move_id(window)) || ctx.drag_stopped_id() == Some(move_id(window));
    if !(press.dragging && moving) {
        return None;
    }
    let delta = ctx.input(|i| i.pointer.interact_pos())? - press.origin;
    Some(clamp_pos_in_canvas(press.window.min + delta, canvas, size))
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

/// Widest a document title gets on a collapsed card.
const CARD_TITLE_WIDTH: f32 = 220.0;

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
        TextStyle::Heading,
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

/// Icon, title, caption, expand and close. The card is as wide as these are.
fn show_card_row<C>(
    cx: &mut C,
    ui: &mut Ui,
    spec: &PanelSpec,
    instance: Option<&InstanceTitle>,
    view: &PanelView<C>,
    frame: &mut PanelFrame<'_>,
    output: &mut PanelOutput,
) {
    let theme = frame.theme;
    let prefix = spec.id_prefix;
    ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
    let mut event = None;
    // The bar senses clicks underneath its own widgets; drags fall through to the window.
    let bar = ui.scope_builder(
        UiBuilder::new().id_salt("panel_card").sense(Sense::click()),
        |ui| {
            ui.horizontal(|ui| {
                let (icon_rect, icon) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(ui.painter(), icon_rect, spec.icon, theme.accent);
                icon.on_hover_cursor(CursorIcon::Grab);

                let title = match instance {
                    Some(instance) => show_instance_title(ui, theme, instance, CARD_TITLE_WIDTH),
                    None => ui.add(
                        Label::new(panel_title(spec.short_title, theme))
                            .selectable(false)
                            .sense(Sense::click()),
                    ),
                }
                .on_hover_cursor(CursorIcon::Grab);
                frame
                    .layout
                    .register_rect(format!("{prefix}.title"), title.rect);
                if title.double_clicked() {
                    event = Some(PanelEvent::Expand);
                }

                let caption = ui
                    .add(Label::new(muted_caption((view.caption)(cx), theme)).selectable(false))
                    .on_hover_cursor(CursorIcon::Grab);
                frame
                    .layout
                    .register_rect(format!("{prefix}.lead"), caption.rect);

                ui.add_space(8.0);
                let expand = UiButton::new()
                    .icon(IconId::ChevronDown)
                    .tooltip(spec.expand_tooltip)
                    .show(ui, theme);
                frame
                    .layout
                    .register_rect(format!("{prefix}.collapse"), expand.rect);
                frame
                    .layout
                    .register_rect(format!("{prefix}.expand"), expand.rect);
                if expand.clicked() {
                    event = Some(PanelEvent::Expand);
                }
                let close = UiButton::new()
                    .icon(IconId::Close)
                    // Esc leaves a collapsed card alone.
                    .tooltip(&close_tooltip(spec, false))
                    .paint(ui, theme.text_muted);
                frame
                    .layout
                    .register_rect(format!("{prefix}.close"), close.rect);
                if close.clicked() {
                    event = Some(PanelEvent::Close);
                }
            });
        },
    );
    if event.is_none() && bar.response.double_clicked() {
        event = Some(PanelEvent::Expand);
    }
    output.event = event;
}
