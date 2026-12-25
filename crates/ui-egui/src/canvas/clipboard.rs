// SPDX-License-Identifier: GPL-3.0-or-later
//! Interactive clipboard (`Copy`/`Cut`/`Paste`/`Duplicate`), modal `Move [M]`,
//! live D4 rotate/flip (`R`/`X`/`Y`/`Shift+F`), and rubberband mode actions.

use ferroschem_core::{Document, Point, Rotation};
use ferroschem_engine::{RubberbandMode, default_selection_pivot, document_snippet_anchor};
use ferroschem_render::Transform2d;
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::app::types::{ActiveTool, DragMoveState};

/// UI wrapper over [`ferroschem_engine::RubberbandMode`] with ribbon labels & cycling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiRubberbandMode {
    #[default]
    Off,
    Orthogonal,
    Straight,
}

impl UiRubberbandMode {
    #[must_use]
    pub const fn to_engine(self) -> RubberbandMode {
        match self {
            Self::Orthogonal => RubberbandMode::Orthogonal,
            Self::Straight => RubberbandMode::Straight,
            Self::Off => RubberbandMode::Off,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Orthogonal => "orthogonal",
            Self::Straight => "straight",
            Self::Off => "off",
        }
    }

    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Orthogonal => "Ortho",
            Self::Straight => "Straight",
            Self::Off => "Off",
        }
    }

    #[must_use]
    pub const fn cycle(self) -> Self {
        match self {
            Self::Orthogonal => Self::Straight,
            Self::Straight => Self::Off,
            Self::Off => Self::Orthogonal,
        }
    }

    #[must_use]
    pub fn from_slug(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "orthogonal" | "ortho" => Some(Self::Orthogonal),
            "straight" => Some(Self::Straight),
            "off" | "none" => Some(Self::Off),
            _ => None,
        }
    }
}

/// Transient state for interactive `Paste` ghost placement.
#[derive(Debug, Clone)]
pub struct PasteToolState {
    pub snippet: String,
    pub preview_doc: Document,
    pub anchor: Point,
    pub rot: Rotation,
    pub flip: bool,
}

/// Convert a composed `Transform2d(0, rot, flip)` into `(rot_turns, flip_x, flip_y)`
/// arguments expected by `edit.move` and `preview_rubberband_wires`.
#[must_use]
pub const fn d4_to_move_params(rot: Rotation, flip: bool) -> (i32, bool, bool) {
    if flip {
        let q = (4 - rot.quarter_turns()) & 3;
        (q as i32, true, false)
    } else {
        (rot.quarter_turns() as i32, false, false)
    }
}

/// Compose a D4 step (`rot` turns, `flip_x`, `flip_y`) onto an existing `(rot, flip)` state.
#[must_use]
pub const fn compose_d4_op(
    cur_rot: Rotation,
    cur_flip: bool,
    rot_turns: i32,
    flip_x: bool,
    flip_y: bool,
) -> (Rotation, bool) {
    let cur = Transform2d::new(Point::new(0.0, 0.0), cur_rot, cur_flip);
    let step = if flip_x {
        Transform2d::new(Point::new(0.0, 0.0), Rotation::Deg0, true)
    } else if flip_y {
        Transform2d::new(Point::new(0.0, 0.0), Rotation::Deg180, true)
    } else {
        Transform2d::new(
            Point::new(0.0, 0.0),
            Rotation::Deg0.rotate_quarter_turns(rot_turns),
            false,
        )
    };
    let next = step.compose(cur);
    (next.rot, next.flip)
}

impl FerroSchemUi {
    /// Copy the active selection to the workspace clipboard (and OS clipboard if `ctx` provided).
    pub fn copy_selection(&mut self, ctx: Option<&egui::Context>) -> Result<(), String> {
        let res = self.session.execute("edit.copy", &json!({})).map_err(|e| {
            self.report_error(e.to_string());
            e.to_string()
        })?;
        if let Some(snippet) = res.get("snippet").and_then(|v| v.as_str()) {
            self.clipboard_snippet = Some(snippet.to_owned());
            if let Some(c) = ctx {
                c.copy_text(snippet.to_owned());
            }
        }
        self.sync_from_revision();
        Ok(())
    }

    /// Cut the active selection to the workspace clipboard (and OS clipboard if `ctx` provided).
    pub fn cut_selection(&mut self, ctx: Option<&egui::Context>) -> Result<(), String> {
        let res = self.session.execute("edit.cut", &json!({})).map_err(|e| {
            self.report_error(e.to_string());
            e.to_string()
        })?;
        if let Some(snippet) = res.get("snippet").and_then(|v| v.as_str()) {
            self.clipboard_snippet = Some(snippet.to_owned());
            if let Some(c) = ctx {
                c.copy_text(snippet.to_owned());
            }
        }
        self.sync_from_revision();
        Ok(())
    }

    /// Enter interactive `Paste` ghost mode using `explicit_snippet` or workspace clipboard.
    pub fn begin_paste(&mut self, explicit_snippet: Option<&str>) -> Result<(), String> {
        let snippet = explicit_snippet
            .map(str::to_owned)
            .or_else(|| self.clipboard_snippet.clone())
            .or_else(|| self.session.clipboard_snippet().map(str::to_owned))
            .ok_or_else(|| {
                let msg = "Clipboard is empty".to_owned();
                self.report_error(msg.clone());
                msg
            })?;

        let parsed = ferroschem_engine::parse_clipboard_snippet(&snippet).map_err(|e| {
            let msg = format!("Clipboard does not contain a valid FerroSchem snippet: {e}");
            self.report_error(msg.clone());
            msg
        })?;

        let kinds_match = matches!(
            (&self.session.document, &parsed),
            (Document::Schematic(_), Document::Schematic(_))
                | (Document::Symbol(_), Document::Symbol(_))
        );
        if !kinds_match {
            let msg = "Clipboard snippet kind does not match active document".to_owned();
            self.report_error(msg.clone());
            return Err(msg);
        }

        let anchor = document_snippet_anchor(&parsed, &self.session.display_resolver());
        self.paste_tool = Some(PasteToolState {
            snippet,
            preview_doc: parsed,
            anchor,
            rot: Rotation::Deg0,
            flip: false,
        });
        self.wire_draw.start = None;
        self.symbol_draw.clear_in_progress();
        self.drag_move = None;
        self.marquee_anchor = None;
        self.active_tool = ActiveTool::Paste;
        Ok(())
    }

    /// Commit an active `Paste` ghost at `pos`. Keeps `Paste` active when `keep_tool` (`Shift`).
    pub fn commit_paste_at(&mut self, pos: Point, keep_tool: bool) {
        let Some(ps) = self.paste_tool.clone() else {
            return;
        };
        let (rot_turns, flip_x, _) = d4_to_move_params(ps.rot, ps.flip);
        let res = self.session.execute(
            "edit.paste",
            &json!({
                "snippet": ps.snippet,
                "pos": [pos.x, pos.y],
                "rot": rot_turns,
                "flip": flip_x,
                "renumber": true,
                "snap": self.session.snap_to_grid,
            }),
        );
        match res {
            Ok(_) => {
                self.sync_from_revision();
                if !keep_tool {
                    self.paste_tool = None;
                    self.active_tool = ActiveTool::Select;
                }
            }
            Err(err) => {
                self.report_error(err.to_string());
            }
        }
    }

    /// Duplicate the active selection in place with `+2*grid` offset and auto-renumbering.
    pub fn duplicate_selection(&mut self) -> Result<(), String> {
        self.session
            .execute(
                "edit.duplicate",
                &json!({
                    "renumber": true,
                    "snap": self.session.snap_to_grid,
                }),
            )
            .map_err(|e| {
                self.report_error(e.to_string());
                e.to_string()
            })?;
        self.sync_from_revision();
        Ok(())
    }

    /// Rubberband mode effective for the currently active drag/modal move.
    #[must_use]
    pub fn active_move_rubberband(&self) -> UiRubberbandMode {
        self.move_rubberband_override
            .unwrap_or(self.rubberband_mode)
    }

    /// Step the default rubberband mode (`U`) and say which one is now set.
    pub(crate) fn cycle_rubberband_mode(&mut self) {
        self.rubberband_mode = self.rubberband_mode.cycle();
        let text = format!("Rubberband: {}", self.rubberband_mode.short_label());
        self.toasts.push_in(
            self.active_tab_id,
            "rubberband",
            crate::components::toast::Severity::Info,
            text,
        );
    }

    /// Enter keyboard modal Move mode (`M`) for the current selection.
    pub fn begin_modal_move(&mut self) -> bool {
        self.move_rubberband_override = None;
        self.begin_modal_move_inner()
    }

    /// Enter keyboard modal Move mode with a one-shot rubberband mode for this gesture only.
    pub fn begin_modal_move_with_rubberband(&mut self, mode: UiRubberbandMode) -> bool {
        self.move_rubberband_override = Some(mode);
        if !self.begin_modal_move_inner() {
            self.move_rubberband_override = None;
            return false;
        }
        true
    }

    fn begin_modal_move_inner(&mut self) -> bool {
        if self.session.selection.is_empty() {
            return false;
        }
        let anchor = self.hovered_world.unwrap_or_else(|| {
            let resolver = self.session.display_resolver();
            default_selection_pivot(
                &self.session.document,
                &resolver,
                &self.session.selection,
                self.session.snap_to_grid,
                self.session.grid_spacing,
            )
        });
        self.wire_draw.start = None;
        self.symbol_draw.clear_in_progress();
        self.marquee_anchor = None;
        self.paste_tool = None;
        self.drag_label = None;
        self.drag_move = Some(DragMoveState {
            start_world: anchor,
            current_world: anchor,
            rot: Rotation::Deg0,
            flip: false,
            modal: true,
        });
        self.active_tool = ActiveTool::Move;
        true
    }

    /// Commit a drag-move or modal `Move` along with any live `R`/`X`/`Y` transform and rubberband.
    pub fn commit_move_transform(&mut self, dx: f64, dy: f64, rot: Rotation, flip: bool) {
        let rubberband = self
            .move_rubberband_override
            .take()
            .unwrap_or(self.rubberband_mode);
        let (rot_turns, flip_x, flip_y) = d4_to_move_params(rot, flip);
        let res = self.session.execute(
            "edit.move",
            &json!({
                "dx": dx,
                "dy": dy,
                "snap": self.session.snap_to_grid,
                "rubberband": rubberband.as_str(),
                "rot": rot_turns,
                "flip_x": flip_x,
                "flip_y": flip_y,
            }),
        );
        if let Err(err) = res {
            self.report_error(err.to_string());
        } else {
            self.sync_from_revision();
        }
    }

    /// Commit a drag-reposition of a single component label via `sch.instance.move_label`.
    pub fn commit_label_move(
        &mut self,
        instance_idx: usize,
        label_index: usize,
        dx: f64,
        dy: f64,
        snap: bool,
    ) {
        let step = (self.grid_spacing * 0.5).max(2.5);
        let res = self.session.execute(
            "sch.instance.move_label",
            &json!({
                "instance": instance_idx,
                "label_index": label_index,
                "dx": dx,
                "dy": dy,
                "snap": snap,
                "grid": step,
            }),
        );
        if let Err(err) = res {
            self.report_error(err.to_string());
        } else {
            self.selected_label = Some((instance_idx, label_index));
            self.sync_from_revision();
        }
    }

    /// Reset moved component label positions for `instance_idx` (one label or all).
    pub fn reset_instance_labels(&mut self, instance_idx: usize, label_index: Option<usize>) {
        let params = match label_index {
            Some(li) => json!({ "instance": instance_idx, "label_index": li }),
            None => json!({ "instance": instance_idx }),
        };
        if let Err(err) = self.session.execute("sch.instance.reset_labels", &params) {
            self.report_error(err.to_string());
        } else {
            if label_index.is_none()
                || self.selected_label == label_index.map(|li| (instance_idx, li))
            {
                self.selected_label = None;
            }
            self.sync_from_revision();
        }
    }

    /// Show or hide specific symbol labels on `instance_idx` without altering properties.
    pub fn set_instance_label_visibility(
        &mut self,
        instance_idx: usize,
        label_indices: &[usize],
        visible: bool,
    ) {
        let params = json!({
            "instance": instance_idx,
            "label_indices": label_indices,
            "visible": visible,
        });
        if let Err(err) = self
            .session
            .execute("sch.instance.set_label_visibility", &params)
        {
            self.report_error(err.to_string());
        } else {
            if !visible
                && let Some((si, li)) = self.selected_label
                && si == instance_idx
                && label_indices.contains(&li)
            {
                self.selected_label = None;
            }
            self.sync_from_revision();
        }
    }

    /// Restore all individually hidden symbol labels on `instance_idx`.
    pub fn show_all_instance_labels(&mut self, instance_idx: usize) {
        let params = json!({
            "instance": instance_idx,
            "all": true,
            "visible": true,
        });
        if let Err(err) = self
            .session
            .execute("sch.instance.set_label_visibility", &params)
        {
            self.report_error(err.to_string());
        } else {
            self.sync_from_revision();
        }
    }

    /// Rotate active `Place` / `Paste` / `Move` ghost or committed selection by `turns` 90° CW steps.
    pub fn rotate_active_op_or_selection(&mut self, turns: i32) {
        if self.active_tool == ActiveTool::Place {
            self.place_tool.rot = self.place_tool.rot.rotate_quarter_turns(turns);
        } else if self.active_tool == ActiveTool::Paste
            && let Some(ps) = self.paste_tool.as_mut()
        {
            let (nr, nf) = compose_d4_op(ps.rot, ps.flip, turns, false, false);
            ps.rot = nr;
            ps.flip = nf;
        } else if let Some(dm) = self.drag_move.as_mut() {
            let (nr, nf) = compose_d4_op(dm.rot, dm.flip, turns, false, false);
            dm.rot = nr;
            dm.flip = nf;
        } else if !self.session.selection.is_empty() {
            if let Err(err) = self
                .session
                .execute("edit.rotate", &json!({ "quarter_turns": turns }))
            {
                self.report_error(err.to_string());
            } else {
                self.sync_from_revision();
            }
        }
    }

    /// Flip active `Place` / `Paste` / `Move` ghost or committed selection along `"x"` or `"y"`.
    pub fn flip_active_op_or_selection(&mut self, axis: &str) {
        let flip_x = axis == "x";
        let flip_y = axis == "y";
        if self.active_tool == ActiveTool::Place {
            let q = if flip_x {
                (4 - self.place_tool.rot.quarter_turns()) % 4
            } else {
                (6 - self.place_tool.rot.quarter_turns()) % 4
            };
            self.place_tool.rot = Rotation::from_quarter_turns(q).unwrap_or(Rotation::Deg0);
            self.place_tool.flip = !self.place_tool.flip;
        } else if self.active_tool == ActiveTool::Paste
            && let Some(ps) = self.paste_tool.as_mut()
        {
            let (nr, nf) = compose_d4_op(ps.rot, ps.flip, 0, flip_x, flip_y);
            ps.rot = nr;
            ps.flip = nf;
        } else if let Some(dm) = self.drag_move.as_mut() {
            let (nr, nf) = compose_d4_op(dm.rot, dm.flip, 0, flip_x, flip_y);
            dm.rot = nr;
            dm.flip = nf;
        } else if !self.session.selection.is_empty() {
            if let Err(err) = self.session.execute("edit.flip", &json!({ "axis": axis })) {
                self.report_error(err.to_string());
            } else {
                self.sync_from_revision();
            }
        }
    }

    /// Highlight or toggle-off the net at the current hover/selection, or highlight `explicit_net`.
    pub fn toggle_highlight_net(&mut self, net_name: &str) {
        let already = self.session.highlighted_nets().contains_key(net_name);
        let res = if already {
            self.session
                .execute("net.highlight.remove", &json!({ "net": net_name }))
        } else {
            self.session
                .execute("net.highlight.add", &json!({ "net": net_name }))
        };
        if let Err(err) = res {
            self.report_error(err.to_string());
        } else {
            self.sync_from_revision();
        }
    }

    /// Clear all highlighted nets on the active sheet.
    pub fn clear_highlighted_nets(&mut self) {
        let _ = self.session.execute("net.highlight.clear", &json!({}));
        self.sync_from_revision();
    }

    /// Highlight the nets where converters join Verilog or VHDL blocks to the analog circuit.
    pub fn highlight_boundary_nets(&mut self) {
        let _ = self.session.execute("net.highlight.boundary", &json!({}));
        self.sync_from_revision();
    }
}
