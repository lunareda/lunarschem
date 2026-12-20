// SPDX-License-Identifier: GPL-3.0-or-later
//! Pointer, touch and keyboard input for the layout view: pan, zoom, box-zoom, pinch, rulers,
//! shape selection and shortcuts.

use egui::{Key, PointerButton, Rect, Response, Ui, Vec2};
use ferroschem_layout_view::{BBox, hit_test_display, layer_looks, snap_display};

use super::{LayoutView, LayoutViewState, MIN_BOX_ZOOM_PX, PAN_STEP};
use crate::controls::Tool;

impl LayoutView<'_> {
    pub(super) fn follow_input(
        &self,
        ui: &Ui,
        response: &Response,
        rect: Rect,
        state: &mut LayoutViewState,
    ) {
        let shift = ui.input(|i| i.modifiers.shift);
        // During a pinch egui still reports the first finger as a primary drag; the pinch below
        // pans the view itself, so that drag must not pan it again.
        let pinching = ui.input(|i| i.multi_touch().is_some());
        let box_zoom_drag = response.dragged_by(PointerButton::Secondary)
            || (shift && response.dragged_by(PointerButton::Primary));

        if box_zoom_drag {
            if state.box_zoom_start.is_none() {
                state.box_zoom_start =
                    ui.input(|i| i.pointer.press_origin().or(i.pointer.interact_pos()));
            }
        } else if let Some(start) = state.box_zoom_start.take()
            && let Some(end) = ui.input(|i| i.pointer.interact_pos())
        {
            let drag = Rect::from_two_pos(start, end);
            if drag.width().max(drag.height()) >= MIN_BOX_ZOOM_PX && state.scale > 0.0 {
                let (x0, y1) = state.to_layout(rect, drag.left_top());
                let (x1, y0) = state.to_layout(rect, drag.right_bottom());
                state.fit_to(
                    BBox {
                        x0: x0.min(x1),
                        y0: y0.min(y1),
                        x1: x0.max(x1),
                        y1: y0.max(y1),
                    },
                    rect,
                    1.0,
                );
            }
        } else if !pinching
            && (response.dragged_by(PointerButton::Primary)
                || response.dragged_by(PointerButton::Middle))
        {
            let d = response.drag_delta();
            state.center.0 -= f64::from(d.x) / state.scale;
            state.center.1 += f64::from(d.y) / state.scale;
        }

        if state.ruler.active && state.scale > 0.0 {
            state.snap_preview = response.hover_pos().and_then(|p| {
                let pt = state.to_layout(rect, p);
                let cache = state.cache.as_ref()?;
                snap_display(
                    &cache.list,
                    &cache.index,
                    &state.hidden,
                    pt,
                    10.0 / state.scale,
                )
            });
        } else {
            state.snap_preview = None;
        }

        if response.clicked_by(PointerButton::Primary)
            && !shift
            && !pinching
            && state.scale > 0.0
            && let Some(p) = response.interact_pointer_pos()
        {
            let raw = state.to_layout(rect, p);
            if state.ruler.active {
                let pt = state.snap_preview.unwrap_or(raw);
                if let Some(start) = state.ruler.draft_start.take() {
                    state.ruler.push(start, pt);
                } else {
                    state.ruler.draft_start = Some(pt);
                }
            } else if state.analysis.section.active {
                let section = &mut state.analysis.section;
                match section.draft_start.take() {
                    Some(start) => section.line = Some((start, raw)),
                    None => section.draft_start = Some(raw),
                }
            } else if state.analysis.net_tool {
                state.analysis.net_seed = Some(raw);
            } else if let Some(cache) = &state.cache {
                let looks = layer_looks(self.layout, self.styles);
                state.selected = hit_test_display(
                    self.layout,
                    &cache.list,
                    &cache.index,
                    &looks,
                    &state.hidden,
                    raw,
                    6.0 / state.scale,
                );
            }
        }

        if response.double_clicked()
            && !state.ruler.active
            && !state.analysis.net_tool
            && !state.analysis.section.active
        {
            state.highlight = None;
            state.fit_pending = true;
        }

        if let Some(touch) = ui.input(|i| i.multi_touch())
            && rect.contains(touch.center_pos)
            && state.scale > 0.0
        {
            let before = state.to_layout(rect, touch.center_pos);
            let factor = f64::from(touch.zoom_delta);
            if factor.is_finite() && (factor - 1.0).abs() > 1e-6 {
                state.scale = (state.scale * factor).clamp(1e-9, 1e4);
            }
            let after = state.to_layout(rect, touch.center_pos);
            state.center.0 += before.0 - after.0;
            state.center.1 += before.1 - after.1;
            state.center.0 -= f64::from(touch.translation_delta.x) / state.scale;
            state.center.1 += f64::from(touch.translation_delta.y) / state.scale;
        } else if response.hovered() {
            let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            // About 1.2 times a wheel notch, as on the schematic canvas.
            let factor = f64::from(zoom) * (f64::from(scroll) / 500.0).exp();
            if (factor - 1.0).abs() > 1e-6
                && let Some(p) = response.hover_pos()
            {
                let before = state.to_layout(rect, p);
                state.scale = (state.scale * factor).clamp(1e-9, 1e4);
                let after = state.to_layout(rect, p);
                state.center.0 += before.0 - after.0;
                state.center.1 += before.1 - after.1;
            }
        }

        if (response.hovered() || response.has_focus()) && !ui.ctx().wants_keyboard_input() {
            self.follow_keys(ui, rect, state);
        }
    }

    fn follow_keys(&self, ui: &Ui, rect: Rect, state: &mut LayoutViewState) {
        // Esc is taken only when there is something to cancel, so a host can still use it.
        if state.has_escape_work()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            state.cancel_interaction();
        }
        ui.input(|i| {
            // Shortcuts with Cmd, Ctrl or Alt belong to the host application.
            if i.modifiers.command || i.modifiers.ctrl || i.modifiers.alt {
                return;
            }
            if i.key_pressed(Key::F) {
                state.fit_pending = true;
            }
            if i.key_pressed(Key::G) {
                state.show_grid = !state.show_grid;
            }
            if i.key_pressed(Key::M) {
                state.show_markers = !state.show_markers;
            }
            if i.key_pressed(Key::R) {
                state.toggle_tool(Tool::Ruler);
                state.snap_preview = None;
            }
            if i.key_pressed(Key::N) {
                state.toggle_tool(Tool::Net);
            }
            if i.key_pressed(Key::X) {
                state.toggle_tool(Tool::Section);
            }
            if i.key_pressed(Key::K) {
                state.ruler.clear();
            }
            if i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals) {
                state.zoom_by(1.25);
            }
            if i.key_pressed(Key::Minus) {
                state.zoom_by(0.8);
            }
            if i.key_pressed(Key::ArrowLeft) {
                state.pan_by(rect.size(), Vec2::new(-PAN_STEP, 0.0));
            }
            if i.key_pressed(Key::ArrowRight) {
                state.pan_by(rect.size(), Vec2::new(PAN_STEP, 0.0));
            }
            if i.key_pressed(Key::ArrowUp) {
                state.pan_by(rect.size(), Vec2::new(0.0, PAN_STEP));
            }
            if i.key_pressed(Key::ArrowDown) {
                state.pan_by(rect.size(), Vec2::new(0.0, -PAN_STEP));
            }
            if i.key_pressed(Key::Num0) {
                state.max_depth = Some(0);
            }
            if i.key_pressed(Key::Num1) {
                state.max_depth = Some(1);
            }
            if i.key_pressed(Key::Num2) {
                state.max_depth = Some(2);
            }
            if i.key_pressed(Key::F2) {
                state.max_depth = None;
            }
        });
    }
}
