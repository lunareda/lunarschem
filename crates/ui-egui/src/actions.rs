// SPDX-License-Identifier: GPL-3.0-or-later
//! Interactive editing actions, tool state transitions, selection helpers,
//! and keyboard shortcut dispatch for [`FerroSchemUi`].

use egui::Key;
use ferroschem_core::{Point, Rotation};
use serde_json::{Value, json};

use crate::app::FerroSchemUi;
use crate::canvas::HitTarget;
use crate::types::{ActiveTool, AppView, GRID_PRESETS, RibbonTab, WireElbowMode};

impl FerroSchemUi {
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
        if matches!(
            tool,
            ActiveTool::BoxSelect
                | ActiveTool::Wire
                | ActiveTool::Place
                | ActiveTool::Paste
                | ActiveTool::Move
                | ActiveTool::DrawPin
                | ActiveTool::DrawLine
                | ActiveTool::DrawRect
                | ActiveTool::DrawArc
                | ActiveTool::DrawPolygon
                | ActiveTool::DrawText
        ) {
            self.ribbon_tab = RibbonTab::Edit;
        } else if tool == ActiveTool::Probe {
            self.ribbon_tab = RibbonTab::Simulate;
        }
        if tool == ActiveTool::Place && self.place_tool.symbol.is_empty() {
            if let Some(first) = self.session.library.symbol_names().first() {
                self.place_tool.symbol = (*first).to_owned();
            } else if let Some(first) = ferroschem_engine::builtin_fundamentals()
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
    pub(crate) fn commit_draw_commits(&mut self, commits: crate::canvas_draw::SymbolDrawCommits) {
        if let Some((pos, dir)) = commits.pin {
            let name = crate::symbol_inspector::next_unique_pin_name(self);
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
    pub fn commit_wire(&mut self, a: Point, b: Point, elbow: WireElbowMode) {
        let res = self.session.execute(
            "sch.wire.add",
            &json!({
                "a": [a.x, a.y],
                "b": [b.x, b.y],
                "route": elbow.as_route_str(),
                "split": true,
                "snap": false,
            }),
        );
        if let Err(err) = res {
            self.last_command_error = Some(err.to_string());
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
            self.last_command_error = Some(err.to_string());
        } else {
            self.component_picker.record_recent(&self.place_tool.symbol);
            self.sync_from_revision();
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
            self.last_command_error = Some(err.to_string());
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

    /// Scrub non-destructively to history snapshot `idx` via `edit.history.goto`
    /// while preserving the current camera zoom and pan.
    pub fn scrub_history(&mut self, idx: usize) {
        if self
            .session
            .execute("edit.history.goto", &json!({ "index": idx }))
            .is_ok()
        {
            self.wire_draw.start = None;
            self.wire_draw.elbow_locked = false;
            self.drag_move = None;
            self.marquee_anchor = None;
            self.selected_net = None;
            self.inspected_net = None;
            self.sync_from_revision();
        }
    }

    /// Undo the active sheet's latest edit via `edit.undo`.
    pub fn undo(&mut self) -> Result<(), String> {
        self.exec_mutating("edit.undo", &Value::Null)
    }

    /// Redo one undone step on the active sheet via `edit.redo`.
    pub fn redo(&mut self) -> Result<(), String> {
        self.exec_mutating("edit.redo", &Value::Null)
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
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "instances": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::Wire(idx) => {
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "wires": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::Pin(idx) => {
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "pins": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::Line(idx) => {
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "lines": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::Rect(idx) => {
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "rects": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::Arc(idx) => {
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "arcs": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::Polygon(idx) => {
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "polygons": [idx], "mode": mode }));
                self.select_net(None);
            }
            HitTarget::Text(idx) => {
                let _ = self
                    .session
                    .execute("sel.set", &json!({ "texts": [idx], "mode": mode }));
                self.select_net(None);
            }
        }
    }

    /// Apply a world-space marquee box selection via `sel.box`.
    pub fn select_box(&mut self, a: Point, b: Point, crossing: bool, add_toggle: bool) {
        let mode = if add_toggle { "add" } else { "replace" };
        let _ = self.session.execute(
            "sel.box",
            &json!({ "min": [a.x, a.y], "max": [b.x, b.y], "crossing": crossing, "mode": mode }),
        );
        self.select_net(None);
    }

    pub fn clear_selection(&mut self) {
        let _ = self.session.execute("sel.clear", &Value::Null);
    }

    pub fn select_all(&mut self) {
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
        )
    }

    /// Remove a property via `sch.prop.remove`.
    pub fn remove_property(&mut self, target: Value, key: &str) -> Result<(), String> {
        self.exec_mutating("sch.prop.remove", &json!({ "target": target, "key": key }))
    }

    fn exec_mutating(&mut self, id: &str, params: &Value) -> Result<(), String> {
        self.session.execute(id, params).map(|_| ()).map_err(|e| {
            self.last_command_error = Some(e.to_string());
            e.to_string()
        })?;
        self.sync_from_revision();
        Ok(())
    }

    /// Toggle the `Search commands [S]` palette.
    pub fn toggle_command_palette(&mut self) {
        self.command_palette_open = !self.command_palette_open;
        if self.command_palette_open {
            self.command_palette_focus_pending = true;
            self.command_palette_query.clear();
        }
    }

    /// Execute a command chosen from `Search commands [S]`.
    pub fn execute_palette_command(&mut self, id: &str) {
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
            "netlist.spice" => {
                self.open_netlist_preview(crate::types::NetlistExportFormat::Spice);
                Ok(())
            }
            "netlist.verilog" => {
                self.open_netlist_preview(crate::types::NetlistExportFormat::Verilog);
                Ok(())
            }
            "netlist.vhdl" => {
                self.open_netlist_preview(crate::types::NetlistExportFormat::Vhdl);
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
            other => self
                .session
                .execute(other, &Value::Null)
                .map(|_| ())
                .map_err(|e| e.to_string()),
        };
        if let Err(err) = res {
            self.last_command_error = Some(err);
        } else {
            self.sync_from_revision();
        }
    }

    pub(crate) fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context) {
        if self.view == AppView::Workspace
            && self.waveform_ui.mode != crate::types::WaveformViewMode::FullPage
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::Backtick))
        {
            self.toggle_script_console();
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.pending_tab_close.is_some() {
                self.cancel_pending_tab_close();
                return;
            }
            if self.component_picker.open {
                self.close_component_picker();
                return;
            }
            if self.command_palette_open {
                self.command_palette_open = false;
                self.command_palette_query.clear();
                return;
            }
            if self.view == AppView::Workspace
                && self.script_console.open
                && !self.script_console.collapsed
                && self.script_console.editor_has_focus
            {
                self.script_console.open = false;
                self.script_console.editor_has_focus = false;
                return;
            }
            if self.view == AppView::Workspace && self.netlist_preview.open {
                self.netlist_preview.open = false;
                return;
            }
            if self.view == AppView::Workspace && self.find_replace.open {
                self.find_replace.open = false;
                return;
            }
            if self.view == AppView::Workspace && self.erc_panel.open {
                self.erc_panel.open = false;
                return;
            }
        }
        if ctx.wants_keyboard_input() {
            return;
        }

        let (cmd, shift, esc) = ctx.input(|i| {
            (
                i.modifiers.command,
                i.modifiers.shift,
                i.key_pressed(Key::Escape),
            )
        });

        if cmd {
            if ctx.input(|i| i.key_pressed(Key::N)) {
                self.open_new_tab();
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::O)) {
                self.request_open_file();
                return;
            }
        }

        if self.view == AppView::Workspace && cmd {
            if ctx.input(|i| i.key_pressed(Key::C)) && !self.session.selection.is_empty() {
                let _ = self.copy_selection(Some(ctx));
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::X)) && !self.session.selection.is_empty() {
                let _ = self.cut_selection(Some(ctx));
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::V)) {
                let pasted = ctx.input(|i| {
                    i.events.iter().find_map(|ev| match ev {
                        egui::Event::Paste(text) => Some(text.clone()),
                        _ => None,
                    })
                });
                let _ = self.begin_paste(pasted.as_deref());
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::D)) && !self.session.selection.is_empty() {
                let _ = self.duplicate_selection();
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::F)) {
                self.open_find_replace(false);
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::H)) {
                self.open_find_replace(true);
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::S)) {
                if shift {
                    self.request_save_as();
                } else {
                    self.request_save();
                }
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::W)) {
                let idx = self.active_tab_index();
                let _ = self.request_close_tab(idx);
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::Z)) {
                let _ = if shift { self.redo() } else { self.undo() };
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::Y)) {
                let _ = self.redo();
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::A)) {
                self.select_all();
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::Num0)) {
                self.fit_to_view();
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals)) {
                self.zoom_center(1.25);
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::Minus)) {
                self.zoom_center(0.8);
                return;
            }
        }

        if esc {
            if self.view == AppView::Workspace {
                if self.sim_ui.drawer_open {
                    self.sim_ui.drawer_open = false;
                } else if self.wire_draw.start.is_some() {
                    self.wire_draw.start = None;
                } else if self.symbol_draw.has_in_progress() {
                    self.symbol_draw.clear_in_progress();
                } else if self.active_tool != ActiveTool::Select {
                    self.set_tool(ActiveTool::Select);
                } else if !self.session.selection.is_empty() || self.selected_net.is_some() {
                    self.clear_selection();
                    self.select_net(None);
                } else if self.script_console.open && !self.script_console.collapsed {
                    self.script_console.open = false;
                    self.script_console.editor_has_focus = false;
                }
            } else {
                self.view = AppView::Workspace;
            }
            return;
        }

        if self.view != AppView::Workspace {
            return;
        }

        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, Key::W)) {
            let next = if self.waveform_ui.mode == crate::types::WaveformViewMode::FullPage {
                crate::types::WaveformViewMode::Closed
            } else {
                crate::types::WaveformViewMode::FullPage
            };
            self.set_waveform_mode(next);
            return;
        }

        let (
            fit,
            grid,
            grid_finer,
            grid_coarser,
            zoom_in,
            zoom_out,
            search,
            add_comp,
            box_select,
            wire,
            shift_held,
            place,
            probe,
            draw_line,
            draw_text,
            modal_move,
            highlight_key,
            flip_shift_f,
            run_sim,
            space,
            rot,
            flip_x,
            flip_y,
            backspace,
            del,
        ) = ctx.input(|i| {
            (
                i.key_pressed(Key::F),
                i.key_pressed(Key::G),
                i.key_pressed(Key::OpenBracket),
                i.key_pressed(Key::CloseBracket),
                i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals),
                i.key_pressed(Key::Minus),
                i.key_pressed(Key::S),
                i.key_pressed(Key::A),
                i.key_pressed(Key::B),
                i.key_pressed(Key::W),
                i.modifiers.shift,
                i.key_pressed(Key::I),
                i.key_pressed(Key::P),
                i.key_pressed(Key::L),
                i.key_pressed(Key::T),
                i.key_pressed(Key::M),
                i.key_pressed(Key::K),
                i.key_pressed(Key::F) && i.modifiers.shift,
                i.key_pressed(Key::F5),
                i.key_pressed(Key::Space),
                i.key_pressed(Key::R),
                i.key_pressed(Key::X),
                i.key_pressed(Key::Y),
                i.key_pressed(Key::Backspace),
                i.key_pressed(Key::Delete),
            )
        });

        if wire && shift_held {
            let next = if self.waveform_ui.mode == crate::types::WaveformViewMode::FullPage {
                crate::types::WaveformViewMode::Closed
            } else {
                crate::types::WaveformViewMode::FullPage
            };
            self.set_waveform_mode(next);
            return;
        }

        if self.waveform_ui.mode == crate::types::WaveformViewMode::FullPage {
            if fit {
                self.waveform_ui.reset_all_zoom();
            }
            if backspace {
                self.waveform_ui.undo_zoom();
            }
            if run_sim {
                self.trigger_run_sim();
            }
            if search {
                self.toggle_command_palette();
            }
            return;
        }

        if search {
            self.toggle_command_palette();
        }
        if add_comp {
            self.open_component_picker();
        }
        if box_select {
            self.set_tool(ActiveTool::BoxSelect);
        }
        if wire && !shift_held {
            self.set_tool(ActiveTool::Wire);
        }
        if place {
            self.set_tool(ActiveTool::Place);
        }
        if probe {
            if self.session.document.as_symbol().is_some() {
                self.set_tool(ActiveTool::DrawPin);
            } else {
                self.set_tool(ActiveTool::Probe);
            }
        }
        if draw_line {
            self.set_tool(ActiveTool::DrawLine);
        }
        if draw_text {
            self.set_tool(ActiveTool::DrawText);
        }
        if run_sim {
            self.trigger_run_sim();
        }
        if space && self.active_tool == ActiveTool::Wire {
            self.wire_draw.elbow = self.wire_draw.elbow.toggle();
            self.wire_draw.elbow_locked = true;
        }
        if fit && !shift_held {
            self.fit_to_view();
        }
        if modal_move {
            self.begin_modal_move();
        }
        if highlight_key {
            if shift_held {
                self.clear_highlighted_nets();
            } else if let Some(net_name) = self.resolve_highlight_net_target() {
                self.toggle_highlight_net(&net_name);
            }
        }
        if grid {
            self.show_grid = !self.show_grid;
        }
        if grid_finer {
            self.step_grid_spacing(false);
        }
        if grid_coarser {
            self.step_grid_spacing(true);
        }
        if zoom_in {
            self.zoom_center(1.25);
        }
        if zoom_out {
            self.zoom_center(0.8);
        }
        if rot {
            self.rotate_active_op_or_selection(1);
        }
        if flip_x || flip_shift_f {
            self.flip_active_op_or_selection("x");
        }
        if flip_y {
            self.flip_active_op_or_selection("y");
        }
        if (del || backspace) && !self.session.selection.is_empty() {
            let _ = self.delete_selection();
        }
    }
    pub(crate) fn resolve_highlight_net_target(&self) -> Option<String> {
        let conn = self.connectivity.as_ref()?;
        if self.hovered_hit != HitTarget::None {
            let resolver = self.session.resolver();
            if let Some(net) = crate::canvas_probe::resolve_hit_net(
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

fn layer_role_param(layer: ferroschem_core::LayerRole) -> String {
    match layer {
        ferroschem_core::LayerRole::Wire => "wire".to_owned(),
        ferroschem_core::LayerRole::Text => "text".to_owned(),
        ferroschem_core::LayerRole::SymbolBody => "symbol_body".to_owned(),
        ferroschem_core::LayerRole::Pin => "pin".to_owned(),
        ferroschem_core::LayerRole::PinAnnotation => "pin_annotation".to_owned(),
        ferroschem_core::LayerRole::NetAnnotation => "net_annotation".to_owned(),
        ferroschem_core::LayerRole::SimAnnotation => "sim_annotation".to_owned(),
        ferroschem_core::LayerRole::Custom(n) => format!("custom:{n}"),
    }
}
