// SPDX-License-Identifier: GPL-3.0-or-later
//! The automatic fit of the document into the canvas left free by the overlays.
//!
//! A floating bar drawn for the first time does not yet know its size, and a
//! canvas that has just changed size can rewrap a bar a frame later. A fit therefore stays pending,
//! following the free rectangle, until two frames agree on it or the third
//! one has been drawn. Anything the user does with the camera ends it by
//! clearing `pending_fit`.

use egui::Rect;
use ferroschem_render::{BoundingBox, ViewportRect};

use crate::app::FerroSchemUi;

/// egui sizes a new bar in one frame and lays it out by that size in the next
/// ones. Waiting longer would let a late fit
/// move the view under an edit.
const MAX_SETTLE_FRAMES: u8 = 3;

/// What the pending fit saw in the last frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FitSettle {
    viewport: ViewportRect,
    frames: u8,
}

fn same_viewport(a: ViewportRect, b: ViewportRect) -> bool {
    [a.x - b.x, a.y - b.y, a.width - b.width, a.height - b.height]
        .iter()
        .all(|d| d.abs() < 0.5)
}

impl FerroSchemUi {
    /// Run once per workspace frame, after the overlays have been drawn and
    /// before [`Self::last_layout`] is replaced by this frame's.
    pub(crate) fn auto_fit(
        &mut self,
        ctx: &egui::Context,
        bounds: BoundingBox,
        canvas: Rect,
        viewport: ViewportRect,
    ) {
        // A dock changing sides moves the canvas without resizing it.
        let canvas_changed = self.fitted_canvas.is_none_or(|fitted| {
            let moved = fitted.min - canvas.min;
            let resized = fitted.size() - canvas.size();
            moved.abs().max_elem() > 8.0 || resized.abs().max_elem() > 8.0
        });
        if self.refit_on_viewport_change && canvas_changed {
            self.pending_fit = true;
            // Count again from a canvas that changed after a fit.
            if self.fitted_canvas.is_some() {
                self.fit_settle = None;
            }
        }
        if !self.pending_fit {
            self.fit_settle = None;
            return;
        }

        let last = self.fit_settle;
        let frames = last.map_or(1, |s| s.frames.saturating_add(1));
        let settled = last.is_some_and(|s| same_viewport(s.viewport, viewport));
        self.camera.fit_to_bounds(&bounds, viewport, 36.0);
        self.fitted_canvas = Some(canvas);
        if settled || frames >= MAX_SETTLE_FRAMES {
            self.pending_fit = false;
            self.fit_settle = None;
        } else {
            self.fit_settle = Some(FitSettle { viewport, frames });
        }
        ctx.request_repaint();
    }
}
