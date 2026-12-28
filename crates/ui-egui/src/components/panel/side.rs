// SPDX-License-Identifier: GPL-3.0-or-later
//! Side cards ([`SideCard`]): their width, content-fit height and scrolled body.

use egui::{Context, Id, ScrollArea, TextStyle, Ui, Vec2};

use super::geometry::PanelEnv;
use super::host::{PanelFrame, PanelView};
use super::spec::{PanelSpec, SideCard};
use super::state::PanelState;
use crate::style::typography::DEFAULT_UI_FONT_SIZE;

/// Canvases narrower than this get side cards in proportion to their width.
const NARROW_CANVAS: f32 = 760.0;
/// Width and height the card frame adds around its content.
pub(super) const CARD_MARGINS: Vec2 = Vec2::new(22.0, 22.0);

fn font_size(ctx: &Context) -> f32 {
    ctx.style()
        .text_styles
        .get(&TextStyle::Body)
        .map_or(DEFAULT_UI_FONT_SIZE, |font| font.size)
}

impl SideCard {
    /// Content width of the expanded card on a canvas `canvas` wide.
    fn expanded_width(&self, ctx: &Context, canvas: f32) -> f32 {
        let target = (font_size(ctx) * self.width_ems).max(self.min_width);
        if canvas < NARROW_CANVAS {
            (canvas * 0.38).max(150.0).min(target)
        } else {
            target
        }
    }
}

/// Outer width of the expanded card: the user's, else the default one, grown to
/// hold content that does not fit it.
pub(super) fn outer_width(
    ctx: &Context,
    window: Id,
    card: &SideCard,
    state: &PanelState,
    env: &PanelEnv,
) -> f32 {
    state.floating_size.map_or_else(
        || {
            let content = default_content_width(ctx, card, env);
            natural_size(ctx, window).map_or(content, |n| n.x.max(content)) + CARD_MARGINS.x
        },
        |size| size.x,
    )
}

/// Width the content is laid out in until the user resizes the card.
pub(super) fn default_content_width(ctx: &Context, card: &SideCard, env: &PanelEnv) -> f32 {
    card.expanded_width(ctx, env.canvas.width())
}

/// What the header and body took when last drawn.
pub(super) fn natural_size(ctx: &Context, window: Id) -> Option<Vec2> {
    ctx.data(|d| d.get_temp(window.with("natural")))
}

/// Remember the size the content wants, for the next frame.
pub(super) fn set_natural_size(ctx: &Context, window: Id, size: Vec2) {
    if natural_size(ctx, window).is_none_or(|old| (old - size).length() > 0.5) {
        ctx.data_mut(|d| d.insert_temp(window.with("natural"), size));
        ctx.request_repaint();
    }
}

/// The body below a separator, scrolled. Returns the size its content wants.
pub(super) fn show_scrolled_body<C>(
    cx: &mut C,
    ui: &mut Ui,
    spec: &PanelSpec,
    view: &PanelView<C>,
    frame: &mut PanelFrame<'_>,
) -> Vec2 {
    ui.separator();
    let output = ScrollArea::vertical()
        .id_salt(format!("{}_scroll", spec.id_prefix))
        .auto_shrink([false, true])
        .show(ui, |ui| (view.body)(cx, ui, frame));
    output.content_size
}
