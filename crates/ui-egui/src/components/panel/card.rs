// SPDX-License-Identifier: GPL-3.0-or-later
//! The collapsed title card of a floating panel.

use egui::{CursorIcon, Label, Order, Sense, TextWrapMode, Ui, UiBuilder, Vec2};

use super::geometry::{PanelEnv, clamp_pos_in_canvas, default_collapsed_pos};
use super::host::{
    InstanceTitle, PanelEvent, PanelFrame, PanelInstance, PanelOutput, PanelView, close_tooltip,
    show_instance_title,
};
use super::press::{before_egui_moves, dragged_to, latched_press};
use super::spec::PanelSpec;
use super::state::PanelState;
use crate::components::button::UiButton;
use crate::style::icons::{IconId, paint_icon};
use crate::style::typography::{muted_caption, panel_title};

/// Widest a document title gets on a collapsed card.
const CARD_TITLE_WIDTH: f32 = 220.0;

#[allow(clippy::too_many_arguments)]
pub(super) fn show_card<C>(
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
