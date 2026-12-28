// SPDX-License-Identifier: GPL-3.0-or-later
//! Interactive editing actions, tool state transitions, selection helpers,
//! and keyboard shortcut dispatch for [`LunarSchemUi`].

use lunarschem_core::{Point, Rotation};
use serde_json::{Value, json};

use crate::app::LunarSchemUi;
use crate::app::types::{ActiveTool, GRID_PRESETS, WireElbowMode};
use crate::canvas::HitTarget;
use crate::shell::command_palette::{
    DOCS_ID, DOWNLOAD_COPY_ID, NEW_LAYOUT_ID, NEW_VERILOG_ID, OPEN_LAYOUT_ID, OPEN_WAVEFORMS_ID,
    RESET_LAYOUT_ID,
};
use crate::shell::native_menu::MAKE_SYMBOL_ID;
use lunarschem_engine::Obstacles;

impl LunarSchemUi {
    /// Switch the active canvas tool (`Select`, `BoxSelect`, `Wire`, `Place`, `Probe`, or `Draw*`).
    pub fn set_tool(&mut self, tool: ActiveTool) {
        let is_schematic = self.session.document.as_schematic().is_some();
        let is_symbol = self.session.document.as_symbol().is_some();
        let allowed = match tool {
            ActiveTool::Select
            | ActiveTool::BoxSelect
            | ActiveTool::Paste
            | ActiveTool::Move
            | ActiveTool::DrawLine
            | ActiveTool::DrawRect
            | ActiveTool::DrawArc
            | ActiveTool::DrawPolygon
            | ActiveTool::DrawText => is_schematic || is_symbol,
            ActiveTool::DrawPin => is_symbol,
            ActiveTool::Wire | ActiveTool::Place | ActiveTool::Probe => is_schematic,
        };
        if !allowed {
            return;
        }
        self.active_tool = tool;
        self.wire_draw.start = None;
        self.wire_draw.elbow_locked = false;
        self.symbol_draw.clear_in_progress();
        if tool != ActiveTool::Move {
            self.drag_move = None;
        }
        if tool != ActiveTool::Paste {
            self.paste_tool = None;
        }
        self.marquee_anchor = None;
        self.probe_diff_drag = None;
        // A part armed again by touch starts at the centre of the view.
        self.place_tool.touch_ghost = None;
        if tool == ActiveTool::Place && self.place_tool.symbol.is_empty() {
            if let Some(first) = self.session.library.symbol_names().first() {
                self.place_tool.symbol = (*first).to_owned();
            } else if let Some(first) = lunarschem_engine::builtin_fundamentals()
                .entries
                .first()
                .map(|e| e.id.as_str())
            {
                self.place_tool.symbol = first.to_owned();
            }
        }
    }

    pub(crate) fn reset_transient_state(&mut self) {
        self.active_tool = ActiveTool::Select;
        self.wire_draw.start = None;
        self.wire_draw.elbow_locked = false;
        self.symbol_draw.clear_in_progress();
        self.paste_tool = None;
        self.drag_move = None;
        self.move_rubberband_override = None;
        self.selected_label = None;
        self.drag_label = None;
        self.marquee_anchor = None;
        self.probe_diff_drag = None;
        self.scene_cache = None;
    }

    /// Execute a symbol/graphic mutating command via `Session::execute`, toast errors,
    /// and trigger revision sync (which also pushes symbol edits to other open tabs).
    pub(crate) fn exec_symbol_command(&mut self, id: &str, params: &Value) -> Result<(), String> {
        self.exec_mutating(id, params)
    }

    /// Commit any pin or graphic primitive creation emitted in the current frame.
    pub(crate) fn commit_draw_commits(&mut self, commits: crate::canvas::draw::SymbolDrawCommits) {
        if let Some((pos, dir)) = commits.pin {
            let name = crate::inspector::symbol::next_unique_pin_name(self);
            let _ = self.exec_symbol_command(
                "sym.pin.add",
                &json!({
                    "name": name,
                    "dir": dir.as_str(),
                    "pos": [pos.x, pos.y],
                    "snap": false,
                }),
            );
        }
        if let Some((a, b, layer)) = commits.line {
            let _ = self.exec_symbol_command(
                "gfx.line.add",
                &json!({
                    "a": [a.x, a.y],
                    "b": [b.x, b.y],
                    "layer": layer_role_param(layer),
                    "snap": false,
                }),
            );
        }
        if let Some((a, b, layer)) = commits.rect {
            let _ = self.exec_symbol_command(
                "gfx.rect.add",
                &json!({
                    "a": [a.x, a.y],
                    "b": [b.x, b.y],
                    "layer": layer_role_param(layer),
                    "snap": false,
                }),
            );
        }
        if let Some((center, radius, start_angle, arc_angle, layer)) = commits.arc {
            let _ = self.exec_symbol_command(
                "gfx.arc.add",
                &json!({
                    "center": [center.x, center.y],
                    "radius": radius,
                    "start_angle": start_angle,
                    "arc_angle": arc_angle,
                    "layer": layer_role_param(layer),
                    "snap": false,
                }),
            );
        }
        if let Some((points, closed, layer)) = commits.polygon {
            let pts_json: Vec<Value> = points.iter().map(|p| json!([p.x, p.y])).collect();
            let _ = self.exec_symbol_command(
                "gfx.polygon.add",
                &json!({
                    "points": pts_json,
                    "closed": closed,
                    "layer": layer_role_param(layer),
                    "snap": false,
                }),
            );
        }
        if let Some((text, pos, scale, layer)) = commits.text {
            let final_text = if text.trim().is_empty() {
                "TEXT".to_owned()
            } else {
                text
            };
            let _ = self.exec_symbol_command(
                "gfx.text.add",
                &json!({
                    "text": final_text,
                    "pos": [pos.x, pos.y],
                    "xscale": scale,
                    "yscale": scale,
                    "layer": layer_role_param(layer),
                    "snap": false,
                }),
            );
        }
    }

    /// Commit one interactive wire segment pair via `sch.wire.add`.
    ///
    /// Passes `"snap": false` because interactive snapping (pin, wire endpoint/body,
    /// or grid) has already been resolved by the canvas before commit.
    ///
    /// The path keeps off the parts it would cross: where the L asked for would
    /// run through a body or over another pin, the other corner or a path round
    /// the parts is drawn instead, as one undo step. A straight wire through a part
    /// is drawn up to it and on from it, which puts the part in series.
    pub fn commit_wire(&mut self, a: Point, b: Point, elbow: WireElbowMode) {
        let pieces = {
            let resolver = self.session.display_resolver();
            Obstacles::of(&self.session.document, &resolver).draw(
                a,
                b,
                elbow,
                self.session.grid_spacing,
            )
        };
        let Some(pieces) = pieces else {
            self.report_error(
                "No clear way for this wire without touching another pin. Draw it in steps."
                    .to_owned(),
            );
            return;
        };
        let add = |a: Point, b: Point, route: &str| {
            json!({
                "a": [a.x, a.y],
                "b": [b.x, b.y],
                "route": route,
                "split": true,
                "snap": false,
            })
        };
        let one_corner = match pieces.as_slice() {
            [path] => WireElbowMode::of_path(path),
            _ => None,
        };
        let res = match one_corner {
            Some(mode) => self
                .session
                .execute("sch.wire.add", &add(a, b, mode.as_route_str())),
            None => {
                let commands: Vec<Value> = pieces
                    .iter()
                    .flat_map(|path| path.windows(2))
                    .map(|w| json!({ "id": "sch.wire.add", "params": add(w[0], w[1], "direct") }))
                    .collect();
                self.session.execute(
                    "edit.batch",
                    &json!({ "label": "Add wire", "commands": commands }),
                )
            }
        };
        if let Err(err) = res {
            self.report_error(err.to_string());
        } else {
            self.sync_from_revision();
        }
    }

    /// Commit one interactive symbol placement via `sch.instance.place`.
    pub fn commit_place(&mut self, pos: Point) {
        if self.place_tool.symbol.is_empty() {
            return;
        }
        let mut params = json!({
            "symbol": self.place_tool.symbol,
            "pos": [pos.x, pos.y],
            "rot": self.place_tool.rot.quarter_turns(),
            "flip": self.place_tool.flip,
            "snap": self.session.snap_to_grid,
            "name_in_use": "next",
        });
        let mut props_obj = serde_json::Map::new();
        for (k, v) in &self.place_tool.prop_overrides {
            let trimmed = v.trim();
            if trimmed.is_empty() && k == "name" {
                continue;
            }
            props_obj.insert(k.clone(), Value::String(v.clone()));
        }
        if !props_obj.is_empty()
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert("props".to_owned(), Value::Object(props_obj));
        }

        let res = self.session.execute("sch.instance.place", &params);
        if let Err(err) = res {
            self.report_error(err.to_string());
        } else {
            self.component_picker.record_recent(&self.place_tool.symbol);
            self.sync_from_revision();
        }
    }

    /// By touch: drop the part waiting on the canvas, then put the next one
    /// of the same part a little to the right, so a row of parts goes quickly.
    pub fn drop_touch_ghost(&mut self) {
        let Some(pos) = self.place_tool.touch_ghost else {
            return;
        };
        let before = self.session.revision();
        self.commit_place(pos);
        if self.session.revision() != before {
            let step = self.grid_spacing.max(1.0) * 4.0;
            self.place_tool.touch_ghost = Some(Point::new(pos.x + step, pos.y));
        }
    }

    /// Commit a drag-move of the current selection via `edit.move`.
    pub fn commit_move_selection(&mut self, dx: f64, dy: f64) {
        self.commit_move_transform(dx, dy, Rotation::Deg0, false);
    }

    /// Toggle grid snap via `doc.grid.set`.
    pub fn toggle_grid_snap(&mut self) {
        let next = !self.session.snap_to_grid;
        let _ = self
            .session
            .execute("doc.grid.set", &json!({ "snap": next }));
        self.sync_from_revision();
    }

    /// Set schematic grid spacing via `doc.grid.set`.
    pub fn set_grid_spacing(&mut self, spacing: f64) {
        let res = self
            .session
            .execute("doc.grid.set", &json!({ "spacing": spacing }));
        if let Err(err) = res {
            self.report_error(err.to_string());
        } else {
            self.sync_from_revision();
        }
    }

    /// Step grid spacing coarser (`]`) or finer (`[`) across [`GRID_PRESETS`].
    pub fn step_grid_spacing(&mut self, coarser: bool) {
        let cur = self.grid_spacing;
        let next = if coarser {
            GRID_PRESETS
                .iter()
                .copied()
                .find(|&p| p > cur + 1e-6)
                .or_else(|| GRID_PRESETS.last().copied())
        } else {
            GRID_PRESETS
                .iter()
                .rev()
                .copied()
                .find(|&p| p < cur - 1e-6)
                .or_else(|| GRID_PRESETS.first().copied())
        };
        if let Some(spacing) = next {
            self.set_grid_spacing(spacing);
        }
    }

    /// Advance grid spacing through [`GRID_PRESETS`], wrapping cleanly back to the finest step.
    pub fn cycle_grid_spacing(&mut self) {
        let cur = self.grid_spacing;
        let next = GRID_PRESETS
            .iter()
            .copied()
            .find(|&p| p > cur + 1e-6)
            .or_else(|| GRID_PRESETS.first().copied())
            .unwrap_or(10.0);
        self.set_grid_spacing(next);
    }

    /// Clear transient canvas interaction tools and stale popup dialogs after
    /// an undo, redo, scrub, or snapshot restore while preserving the camera.
    pub(crate) fn after_history_navigation(&mut self) {
        self.wire_draw.start = None;
        self.wire_draw.elbow_locked = false;
        self.symbol_draw.clear_in_progress();
        self.drag_move = None;
        self.move_rubberband_override = None;
        self.selected_label = None;
        self.drag_label = None;
        self.paste_tool = None;
        self.marquee_anchor = None;
        self.probe_diff_drag = None;
        self.selected_net = None;
        self.inspected_net = None;
        self.source_editor_draft = None;
        self.component_dialog = None;
        self.source_dialog = None;
        self.directive_dialog = None;
        self.subcircuit_dialog = None;
        self.sync_from_revision();
        if self.panel_open_here(crate::components::panel::PanelId::FindReplace)
            && !self.find_replace.query.is_empty()
        {
            self.run_find_query();
        }
    }

    /// Scrub non-destructively to history snapshot `idx` via `edit.history.goto`
    /// while preserving the current camera zoom and pan.
    pub fn scrub_history(&mut self, idx: usize) {
        if self
            .session
            .execute("edit.history.goto", &json!({ "index": idx }))
            .is_ok()
        {
            self.after_history_navigation();
        }
    }

    /// Non-destructively restore snapshot `idx` as a new edit at the tip of history.
    pub fn restore_history_snapshot(&mut self, idx: usize) -> Result<(), String> {
        self.exec_history_mutating("edit.history.restore", &json!({ "index": idx }))
    }

    /// Recover the most recently overwritten history branch (`edit.history.restore_branch`).
    pub fn restore_archived_history_branch(&mut self) -> Result<(), String> {
        self.exec_history_mutating("edit.history.restore_branch", &Value::Null)
    }

    /// Set or clear a named bookmark on history snapshot `idx`.
    pub fn bookmark_history_snapshot(
        &mut self,
        idx: usize,
        name: Option<&str>,
    ) -> Result<(), String> {
        self.exec_mutating(
            "edit.history.bookmark",
            &json!({ "index": idx, "name": name }),
        )
    }

    /// Drop every history step of the active tab but the current one via
    /// `edit.history.clear`; the document stays as it is.
    pub fn clear_history(&mut self) -> Result<(), String> {
        self.exec_mutating("edit.history.clear", &Value::Null)?;
        self.forget_kept_history_of_active();
        Ok(())
    }

    /// Undo the active sheet's latest edit via `edit.undo`. Does nothing when there is none.
    pub fn undo(&mut self) -> Result<(), String> {
        if !self.session.history().can_undo() {
            return Ok(());
        }
        self.exec_history_mutating("edit.undo", &Value::Null)
    }

    /// Redo one undone step on the active sheet via `edit.redo`. Does nothing when there is none.
    pub fn redo(&mut self) -> Result<(), String> {
        if !self.session.history().can_redo() {
            return Ok(());
        }
        self.exec_history_mutating("edit.redo", &Value::Null)
    }

    /// Undo or redo in the document in front: a layout in its tab, else the sheet.
    pub(crate) fn step_history(&mut self, redo: bool) {
        if self.front_layout().is_some() {
            self.undo_layout(redo);
        } else if self.front_source().is_some() {
            self.digital.step = Some(redo);
        } else {
            let _ = if redo { self.redo() } else { self.undo() };
        }
    }

    /// The step [`Self::step_history`] would take, if there is one.
    pub(crate) fn step_label(&self, redo: bool) -> Option<&str> {
        if self.front_source().is_some() {
            // The text field keeps the steps, and does nothing when there is none.
            return Some("typing");
        }
        if self.front_layout().is_some() {
            let editor = &self.session.loaded_layout()?.editor;
            return if redo {
                editor.redo_label()
            } else {
                editor.undo_label()
            };
        }
        let history = self.session.history();
        let step = if redo {
            history.entries().get(history.cursor() + 1)
        } else {
            history.current().filter(|_| history.can_undo())
        };
        step.map(|step| step.label.as_ref())
    }

    fn exec_history_mutating(&mut self, id: &str, params: &Value) -> Result<(), String> {
        self.session.execute(id, params).map(|_| ()).map_err(|e| {
            self.report_error(e.to_string());
            e.to_string()
        })?;
        self.after_history_navigation();
        Ok(())
    }

    /// Apply a single canvas/browser click hit via `sel.set` / `sel.clear`.
    pub fn select_hit(&mut self, hit: HitTarget, add_toggle: bool) {
        let mode = if add_toggle { "toggle" } else { "replace" };
        match hit {
            HitTarget::None => {
                if !add_toggle {
                    self.clear_selection();
                }
            }
            HitTarget::Instance(idx) => {
                self.selected_label = None;
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "instances": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::InstanceLabel(inst_idx, lbl_idx) => {
                let _ = self.session.execute(
                    "sel.set",
                    &json!({ "instances": [inst_idx], "mode": "replace" }),
                );
                self.selected_label = Some((inst_idx, lbl_idx));
                self.select_net(None);
            }
            HitTarget::Wire(idx) => {
                self.selected_label = None;
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "wires": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::Pin(idx) => {
                self.selected_label = None;
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "pins": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::Line(idx) => {
                self.selected_label = None;
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "lines": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::Rect(idx) => {
                self.selected_label = None;
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "rects": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::Arc(idx) => {
                self.selected_label = None;
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "arcs": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::Polygon(idx) => {
                self.selected_label = None;
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "polygons": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::Text(idx) => {
                self.selected_label = None;
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "texts": [idx], "mode": mode }));
                self.select_net(None);
            }
        }
    }

    /// Apply a world-space marquee box selection via `sel.box`.
    pub fn select_box(&mut self, a: Point, b: Point, crossing: bool, add_toggle: bool) {
        self.selected_label = None;
        let mode = if add_toggle { "add" } else { "replace" };
        let _ = self.session.execute(
            "sel.box",
            &json!({ "min": [a.x, a.y], "max": [b.x, b.y], "crossing": crossing, "mode": mode }),
        );
        self.select_net(None);
    }

    pub fn clear_selection(&mut self) {
        self.selected_label = None;
        let _ = self.session.execute("sel.clear", &Value::Null);
    }

    pub fn select_all(&mut self) {
        self.selected_label = None;
        let _ = self.session.execute("sel.all", &Value::Null);
        self.select_net(None);
    }

    /// Delete the current selection via `edit.delete`.
    pub fn delete_selection(&mut self) -> Result<(), String> {
        self.exec_mutating("edit.delete", &Value::Null)
    }

    /// Rotate selected instances by `turns` quarter-turns via `sch.instance.rotate`.
    pub fn rotate_selected_instances(&mut self, turns: i32) -> Result<(), String> {
        self.exec_mutating("sch.instance.rotate", &json!({ "turns": turns }))
    }

    /// Flip selected instances across `"x"` or `"y"` via `sch.instance.flip`.
    pub fn flip_selected_instances(&mut self, axis: &str) -> Result<(), String> {
        self.exec_mutating("sch.instance.flip", &json!({ "axis": axis }))
    }

    /// Update or insert a property via `sch.prop.set`.
    pub fn set_property(&mut self, target: Value, key: &str, value: &str) -> Result<(), String> {
        self.exec_mutating(
            "sch.prop.set",
            &json!({ "target": target, "key": key, "value": value }),
        )?;
        if key == "value"
            && let Some(idx) = target.get("index").and_then(Value::as_u64)
            && target.get("kind").and_then(Value::as_str) == Some("instance")
            && self.sim_ui.mode != lunarschem_sim::AnalysisMode::Auto
        {
            let resolver = self.session.resolver();
            let is_analysis_cmd = self
                .session
                .document
                .as_schematic()
                .and_then(|s| s.instances.get(idx as usize))
                .is_some_and(|inst| {
                    crate::sim::analysis::is_netlist_command_instance(inst, &resolver)
                        && crate::sim::analysis::contains_analysis_directive(value)
                });
            if is_analysis_cmd {
                self.sim_ui.mode = lunarschem_sim::AnalysisMode::Auto;
                let _ = self.apply_sim_config_drafts();
                self.toasts.push(
                    crate::components::toast::Severity::Info,
                    "Switched simulation to Schematic (Auto) to use updated directive.",
                );
            }
        }
        Ok(())
    }

    /// Open the appropriate editor after double-clicking or double-tapping a canvas item.
    pub fn open_properties_for_selection(&mut self) {
        if self.double_click_popup_editor
            && self.session.selection.instances.len() == 1
            && let Some(&idx) = self.session.selection.instances.first()
            && let Some(sch) = self.session.document.as_schematic()
            && let Some(inst) = sch.instances.get(idx)
        {
            let resolver = self.session.resolver();
            if crate::sim::analysis::is_source_instance(inst, &resolver).is_some() {
                self.open_source_dialog(idx);
                return;
            }
            if crate::sim::analysis::is_directive_text_instance(inst, &resolver) {
                self.open_directive_dialog(Some(idx));
                return;
            }
            self.open_component_dialog(idx);
            return;
        }
        self.open_panel(crate::components::panel::PanelId::Inspector);
    }

    /// Remove a property via `sch.prop.remove`.
    pub fn remove_property(&mut self, target: Value, key: &str) -> Result<(), String> {
        self.exec_mutating("sch.prop.remove", &json!({ "target": target, "key": key }))
    }

    fn exec_mutating(&mut self, id: &str, params: &Value) -> Result<(), String> {
        self.session.execute(id, params).map(|_| ()).map_err(|e| {
            self.report_error(e.to_string());
            e.to_string()
        })?;
        self.sync_from_revision();
        Ok(())
    }

    /// Toggle the `Search commands [Ctrl/Cmd+K]` palette.
    pub fn toggle_command_palette(&mut self) {
        if self.question_open() {
            return;
        }
        if self.canvas_window.is_some() {
            self.note_main_window_only("Command search");
            return;
        }
        self.command_palette_open = !self.command_palette_open;
        if self.command_palette_open {
            self.close_component_picker();
            self.command_palette_focus_pending = true;
            self.command_palette_query.clear();
        }
    }

    /// Whether the palette may list and run `id`: nothing AI-related exists
    /// while AI features are off.
    pub(crate) fn offers_command(&self, id: &str) -> bool {
        self.show_ai_features || !id.starts_with("ai.")
    }

    /// Execute a command chosen from `Search commands [Ctrl/Cmd+K]`.
    pub fn execute_palette_command(&mut self, id: &str) {
        if !self.offers_command(id) {
            self.report_error(format!("AI features are off: `{id}` is not available."));
            return;
        }
        if id == RESET_LAYOUT_ID {
            self.reset_panel_layout();
            return;
        }
        match id {
            DOWNLOAD_COPY_ID => return self.download_copy(),
            NEW_LAYOUT_ID => return self.new_layout(),
            NEW_VERILOG_ID => return self.new_verilog_file(),
            MAKE_SYMBOL_ID => {
                if let Some(tab) = self.front_module_source() {
                    self.make_symbol_of_source(tab);
                }
                return;
            }
            OPEN_LAYOUT_ID => return self.request_open_layout(),
            OPEN_WAVEFORMS_ID => return self.request_open_waveforms(),
            DOCS_ID => {
                self.docs.open_next = Some(crate::app::docs::DocsPage::Home);
                return;
            }
            _ => {}
        }
        if id == crate::shell::command_palette::PREFERENCES_ID {
            self.preferences_open = true;
            return;
        }
        if id == crate::shell::command_palette::SHORTCUTS_ID {
            self.shortcuts_overlay_open = true;
            return;
        }
        if id == crate::shell::command_palette::ASSISTANT_ID {
            self.open_panel(crate::PanelId::Assistant);
            return;
        }
        if id == crate::shell::command_palette::CHAT_HISTORY_ID {
            self.open_panel(crate::PanelId::Assistant);
            if !self.assistant.history.open {
                self.toggle_chat_history();
            }
            return;
        }
        if self.front_layout().is_some() && matches!(id, "edit.undo" | "edit.redo") {
            self.undo_layout(id == "edit.redo");
            return;
        }
        if self.front_source().is_some() && matches!(id, "edit.undo" | "edit.redo") {
            self.digital.step = Some(id == "edit.redo");
            return;
        }
        // These work from a panel tab. Anything else acts on, or opens over, the
        // document, so show it first.
        let works_in_tab = [
            "sim.",
            "script.",
            "netlist.",
            "ai.",
            "project.",
            "workspace.",
        ]
        .iter()
        .any(|prefix| id.starts_with(prefix))
            && id != "sim.behavioral.place";
        if !works_in_tab {
            self.show_document_view();
        }
        let res = match id {
            "edit.undo" => self.undo(),
            "edit.redo" => self.redo(),
            "edit.delete" => self.delete_selection(),
            "sel.all" => {
                self.select_all();
                Ok(())
            }
            "sel.clear" => {
                self.clear_selection();
                Ok(())
            }
            "hier.ascend" => self.ascend_hierarchy(),
            "hier.descend" if self.selected_hdl_block().is_some() => {
                let name = self.selected_hdl_block().unwrap_or_default();
                self.open_hdl_block_source(&name);
                Ok(())
            }
            "netlist.spice" => {
                self.open_netlist_preview(crate::app::types::NetlistExportFormat::Spice);
                Ok(())
            }
            "netlist.verilog" => {
                self.open_netlist_preview(crate::app::types::NetlistExportFormat::Verilog);
                Ok(())
            }
            "netlist.vhdl" => {
                self.open_netlist_preview(crate::app::types::NetlistExportFormat::Vhdl);
                Ok(())
            }
            "sch.instance.rotate" | "edit.rotate" => {
                self.rotate_active_op_or_selection(1);
                Ok(())
            }
            "sch.instance.flip" | "edit.flip" => {
                self.flip_active_op_or_selection("x");
                Ok(())
            }
            "edit.copy" => self.copy_selection(None),
            "edit.cut" => self.cut_selection(None),
            "edit.paste" => self.begin_paste(None),
            "edit.duplicate" => self.duplicate_selection(),
            "doc.find" | "doc.replace" => {
                self.open_find_replace(id == "doc.replace");
                Ok(())
            }
            "erc.run" => {
                self.run_erc();
                Ok(())
            }
            "net.highlight.clear" => {
                self.clear_highlighted_nets();
                Ok(())
            }
            "lib.list" | "lib.search" => {
                self.open_component_picker();
                Ok(())
            }
            "script.eval" => {
                self.open_script_console();
                Ok(())
            }
            "workspace.quick_open" => {
                self.toggle_quick_open();
                Ok(())
            }
            "workspace.open" => {
                self.request_open_workspace();
                Ok(())
            }
            "workspace.new" => {
                self.open_new_workspace_dialog();
                Ok(())
            }
            "workspace.add_folder" => {
                self.request_add_workspace_folder();
                Ok(())
            }
            "workspace.search_files" => {
                self.open_workspace_search();
                Ok(())
            }
            "workspace.check" => {
                crate::workspace::panel::run_workspace_check(self);
                Ok(())
            }
            "workspace.clean" => {
                if let Some(root) = self.workspace_ui.root.clone() {
                    self.platform_requests
                        .push(crate::app::tabs::PlatformRequest::WorkspaceClean { root });
                }
                Ok(())
            }
            "workspace.lock" => {
                if let Some(root) = self.workspace_ui.root.clone() {
                    self.platform_requests
                        .push(crate::app::tabs::PlatformRequest::WorkspaceWriteLock { root });
                }
                Ok(())
            }
            "workspace.close" => {
                self.close_window_workspace();
                Ok(())
            }
            other => self
                .session
                .execute(other, &Value::Null)
                .map(|_| ())
                .map_err(|e| e.to_string()),
        };
        if let Err(err) = res {
            self.report_error(err);
        } else {
            self.sync_from_revision();
        }
    }

    pub(crate) fn resolve_highlight_net_target(&self) -> Option<String> {
        let conn = self.connectivity.as_ref()?;
        if self.hovered_hit != HitTarget::None {
            let resolver = self.session.display_resolver();
            if let Some(net) = crate::canvas::probe::resolve_hit_net(
                self.hovered_hit,
                self.hovered_world.unwrap_or_else(|| Point::new(0.0, 0.0)),
                &self.session.document,
                &resolver,
                conn,
            ) {
                return Some(net);
            }
        }
        if let Some(&wi) = self.session.selection.wires.first()
            && let Some(net) = conn.wire_to_net.get(&wi.to_string())
        {
            return Some(net.clone());
        }
        self.selected_net.clone()
    }
}

fn layer_role_param(layer: lunarschem_core::LayerRole) -> String {
    match layer {
        lunarschem_core::LayerRole::Wire => "wire".to_owned(),
        lunarschem_core::LayerRole::Text => "text".to_owned(),
        lunarschem_core::LayerRole::SymbolBody => "symbol_body".to_owned(),
        lunarschem_core::LayerRole::Pin => "pin".to_owned(),
        lunarschem_core::LayerRole::PinAnnotation => "pin_annotation".to_owned(),
        lunarschem_core::LayerRole::NetAnnotation => "net_annotation".to_owned(),
        lunarschem_core::LayerRole::SimAnnotation => "sim_annotation".to_owned(),
        lunarschem_core::LayerRole::Custom(n) => format!("custom:{n}"),
    }
}
