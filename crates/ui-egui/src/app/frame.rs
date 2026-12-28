// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing one frame: the start page or the workspace, its canvas, and the
//! camera (fit, zoom, the scene drawn from the document).

use std::sync::Arc;

use egui::Rect;
use lunarschem_core::Point;
use lunarschem_render::{
    BoundingBox, IndexedScene, LayerPalette, Scene2d, SceneOptions, ViewportRect,
};

use crate::app::LunarSchemUi;
use crate::app::types::{ActiveTool, AppView, ShellLayoutSnapshot};
use crate::canvas::{CanvasToolInput, compute_unoccluded_viewport, draw_canvas};
use crate::components::panel::{DockSides, PanelId};
use crate::home::show_home_page;
use crate::library::component_picker::show_component_picker;
use crate::shell::canvas_menu::show_canvas_menu;
use crate::shell::canvas_windows_ui::show_canvas_windows;
use crate::shell::close_prompt::{show_close_prompt, show_quit_prompt, show_replace_prompt};
use crate::shell::command_palette::show_command_palette;
use crate::shell::covering_tab::{show_beside_tab, show_covering_tab};
use crate::shell::empty_hint::show_empty_canvas_hint;
use crate::shell::panels_ui::{restack_floating, show_docks, show_floating};
use crate::shell::phone::{is_phone, show_phone_dock, show_phone_overlays};
use crate::shell::phone_pages::show_page_tabs;
use crate::shell::pinned_ui::show_pinned;
use crate::shell::preferences_panel::show_preferences_panel;
use crate::shell::status_bar::bottom_edge;
use crate::shell::windows_ui::show_panel_windows;
use crate::shell::{
    show_bottom_nav_pill, show_floating_ribbon, show_history_scrubber, show_status_bar,
    show_top_app_bar,
};
use crate::style::layout::InputMode;
use crate::style::theme::UiTheme;

impl LunarSchemUi {
    /// Build and cache the spatially-indexed [`IndexedScene`] using the active document,
    /// library, and palette, returning a cheap `Arc` clone with zero display-list copying.
    #[must_use]
    pub fn current_indexed_scene(&mut self) -> Arc<IndexedScene> {
        let key = (
            self.session.revision(),
            self.palette_preset,
            self.show_hidden_text,
            self.show_pins,
            self.show_param_labels,
            self.typography.canvas_text_percent,
        );
        if let Some((cached_key, cached_indexed)) = &self.scene_cache
            && *cached_key == key
        {
            return Arc::clone(cached_indexed);
        }
        let palette = LayerPalette::from_preset(self.palette_preset);
        let options = SceneOptions {
            show_hidden_text: self.show_hidden_text,
            show_pins: self.show_pins,
            show_param_labels: self.show_param_labels,
            text_scale_percent: self.typography.canvas_text_percent,
        };
        let scene = self.session.build_evaluated_scene(&palette, &options);
        let resolver = self.session.display_resolver();
        let indexed = Arc::new(
            IndexedScene::build(scene, &self.session.document, &resolver)
                .with_text_scale(options.text_scale()),
        );
        self.scene_cache = Some((key, Arc::clone(&indexed)));
        indexed
    }

    /// Build the current [`Scene2d`] display list using the active document, library, and palette,
    /// evaluating inline `tcleval(...)` / `lua(...)` expressions and caching by revision + view flags.
    #[must_use]
    pub fn current_scene(&mut self) -> Scene2d {
        self.current_indexed_scene().scene.clone()
    }

    /// What a fit of the whole document frames: the drawing, or a blank area on an empty one.
    /// A schematic with only a part or two keeps some sheet around it, so that starting a
    /// design does not zoom one part to the size of the window.
    fn document_fit_bounds(&self, drawn: Option<BoundingBox>) -> Option<BoundingBox> {
        const MIN_SHEET: Point = Point::new(200.0, 150.0);
        let Some(drawn) = drawn else {
            return BoundingBox::from_points(Point::new(-160.0, -120.0), Point::new(160.0, 120.0));
        };
        if self.session.document.as_symbol().is_some() {
            return Some(drawn);
        }
        let center = drawn.center();
        let half_w = drawn.width().max(MIN_SHEET.x) / 2.0;
        let half_h = drawn.height().max(MIN_SHEET.y) / 2.0;
        BoundingBox::from_points(
            Point::new(center.x - half_w, center.y - half_h),
            Point::new(center.x + half_w, center.y + half_h),
        )
    }

    /// The part of the canvas that no panel or bar covers, or the whole one.
    fn clear_canvas(&self) -> Option<ViewportRect> {
        self.last_layout.unoccluded_rect.or_else(|| {
            let r = self.last_layout.canvas_rect?;
            ViewportRect::new(
                f64::from(r.left()),
                f64::from(r.top()),
                f64::from(r.width().max(1.0)),
                f64::from(r.height().max(1.0)),
            )
        })
    }

    /// Fit the active design inside the latest unoccluded canvas rectangle (or full viewport).
    pub fn fit_to_view(&mut self) {
        let indexed = self.current_indexed_scene();
        let Some(bounds) = self.document_fit_bounds(indexed.scene.bounds) else {
            return;
        };
        let Some(vp) = self.clear_canvas() else {
            self.pending_fit = true;
            self.refit_on_viewport_change = true;
            return;
        };
        // A pending automatic fit goes on: the rectangle used here may be one
        // measured before the overlays settled.
        self.camera.fit_to_bounds(&bounds, vp, 36.0);
        self.refit_on_viewport_change = true;
        self.fitted_canvas = self.last_layout.canvas_rect;
    }

    /// The area that the selected items take.
    fn selection_bounds(&self) -> Option<BoundingBox> {
        use lunarschem_render::{HasBounds, instance_world_bounds};
        let sel = &self.session.selection;
        let resolver = self.session.display_resolver();
        let mut bounds: Option<BoundingBox> = None;
        let graphics = match &self.session.document {
            lunarschem_core::Document::Schematic(sch) => {
                for &idx in &sel.instances {
                    if let Some(inst) = sch.instances.get(idx) {
                        bounds =
                            BoundingBox::union_opt(bounds, instance_world_bounds(inst, &resolver));
                    }
                }
                for &idx in &sel.wires {
                    if let Some(w) = sch.wires.get(idx) {
                        bounds = BoundingBox::union_opt(bounds, w.bounds());
                    }
                }
                &sch.graphics
            }
            lunarschem_core::Document::Symbol(sym) => {
                for &idx in &sel.pins {
                    if let Some(p) = sym.pins.get(idx) {
                        bounds = BoundingBox::union_opt(bounds, HasBounds::bounds(p));
                    }
                }
                &sym.graphics
            }
        };
        for &idx in &sel.lines {
            if let Some(item) = graphics.lines.get(idx) {
                bounds = BoundingBox::union_opt(bounds, item.bounds());
            }
        }
        for &idx in &sel.rects {
            if let Some(item) = graphics.rects.get(idx) {
                bounds = BoundingBox::union_opt(bounds, item.bounds());
            }
        }
        for &idx in &sel.arcs {
            if let Some(item) = graphics.arcs.get(idx) {
                bounds = BoundingBox::union_opt(bounds, item.bounds());
            }
        }
        for &idx in &sel.polygons {
            if let Some(item) = graphics.polygons.get(idx) {
                bounds = BoundingBox::union_opt(bounds, item.bounds());
            }
        }
        for &idx in &sel.texts {
            if let Some(item) = graphics.texts.get(idx) {
                bounds = BoundingBox::union_opt(bounds, item.bounds());
            }
        }
        bounds
    }

    /// Show the whole drawing when a part of the selection is out of sight.
    pub(crate) fn bring_selection_in_view(&mut self) {
        let visible = self.clear_canvas();
        let visible = visible.and_then(|vp| self.camera.visible_world_bounds(vp));
        let hidden = self.selection_bounds().zip(visible).is_some_and(|(s, v)| {
            s.min.x < v.min.x || s.min.y < v.min.y || s.max.x > v.max.x || s.max.y > v.max.y
        });
        if hidden {
            self.fit_to_view();
        }
    }

    /// Fit the currently selected items inside the unoccluded viewport (falls back to `fit_to_view`).
    pub fn fit_selection(&mut self) {
        let Some((bounds, vp)) = self.selection_bounds().zip(self.clear_canvas()) else {
            self.fit_to_view();
            return;
        };
        let padded = bounds.pad(24.0);
        self.camera.fit_to_bounds(&padded, vp, 40.0);
        self.pending_fit = false;
        self.refit_on_viewport_change = false;
        self.fitted_canvas = self.last_layout.canvas_rect;
    }

    /// Zoom around the center of the unoccluded viewport.
    pub fn zoom_center(&mut self, factor: f64) {
        self.pending_fit = false;
        self.refit_on_viewport_change = false;
        if let Some(vp) = self.last_layout.unoccluded_rect {
            self.camera.zoom_at_screen_point(factor, vp.center());
        } else {
            self.camera.set_zoom(self.camera.zoom * factor);
        }
    }

    /// Keep the sessions on the compact helper badge setting: a session that never had it set
    /// (a new tab or file) takes the app's, and a value set on the active session by a command
    /// (an agent, a script) becomes the app's.
    fn sync_compact_helpers(&mut self) {
        match self.session.compact_helpers_setting() {
            Some(v) if v != self.compact_helpers => self.set_compact_helpers(v),
            Some(_) => {}
            None => {
                let v = self.compact_helpers;
                let _ = self
                    .session
                    .execute("view.compact_helpers", &serde_json::json!({ "enabled": v }));
            }
        }
    }

    /// Show helper blocks as compact badges, or in full, in every open tab.
    pub fn set_compact_helpers(&mut self, enabled: bool) {
        self.compact_helpers = enabled;
        let params = serde_json::json!({ "enabled": enabled });
        let _ = self.session.execute("view.compact_helpers", &params);
        for slot in &mut self.tabs {
            if let crate::app::tabs::TabSlot::Inactive(tab) = slot {
                let _ = tab.session.execute("view.compact_helpers", &params);
            }
        }
    }

    /// Render one immediate-mode UI frame into `ctx`.
    pub fn ui(&mut self, ctx: &egui::Context) {
        self.panels.set_os_windows(!ctx.embed_viewports());
        self.panels.set_phone(is_phone(ctx));
        // Layout commands, from a panel or an agent, reach the programs the host allows.
        self.lend_layout_tool_host();
        self.begin_layout_frame(ctx);
        self.run_native_commands(ctx);
        self.settle_docs_links(ctx);
        self.settle_document_panels();
        self.settle_layouts();
        self.sync_workspace_tab();
        self.sync_from_revision();
        self.sync_compact_helpers();
        self.save_chat_progress();

        self.input_mode = ctx.input(|i| self.input_mode.after(&i.raw.events));
        self.input_mode.store(ctx);
        self.typography.touch = self.input_mode == InputMode::Touch;

        let theme = UiTheme::from_id(self.theme_id);
        theme.apply(ctx);
        self.typography.apply(ctx);
        // egui does not paint the part of a bar's frame that is taller than the
        // bar; without this the window's dark clear colour shows there.
        ctx.layer_painter(egui::LayerId::background()).rect_filled(
            ctx.screen_rect(),
            0.0,
            theme.surface_base,
        );

        self.handle_keyboard_shortcuts(ctx);
        // Decided before drawing, so that closing one dialog does not pass the
        // same press of Enter on to the next.
        let covered = self.question_open()
            || self.path_question_open()
            || self.model_import.is_open()
            || self.workspace_ui.dialog.is_some()
            || self.source_dialog.is_some()
            || self.directive_dialog.is_some()
            || self.subcircuit_dialog.is_some()
            || self.component_dialog.is_some()
            || self.workspace_ui.trust_prompt.is_some()
            || self.command_palette_open
            || self.shortcuts_overlay_open
            || self.workspace_ui.quick_open.open
            || (self.component_picker.open && !self.component_picker.pinned);
        self.front_dialog = self.front_axis_dialog().filter(|_| !covered);

        let mut layout = ShellLayoutSnapshot::default();
        match self.view {
            AppView::Home => {
                // Home shares the schematic view's top bar (phase 6).
                show_top_app_bar(self, ctx, &theme, &mut layout);
                show_home_page(self, ctx, &theme, &mut layout);
                crate::workspace::quick_open::show_quick_open(
                    self,
                    ctx,
                    &theme,
                    ctx.screen_rect(),
                    &mut layout,
                );
                show_command_palette(self, ctx, &theme, ctx.screen_rect(), &mut layout);
                let toast_bounds = layout.canvas_rect.unwrap_or_else(|| ctx.screen_rect());
                self.show_main_toasts(ctx, &theme, toast_bounds, &mut layout);
            }
            AppView::Workspace => {
                self.home_ui.visible = false;
                self.show_workspace(ctx, &theme, &mut layout);
            }
        }
        // Over every other dialog, so it is drawn after them, but Enter is its own.
        let path_enter = self.path_question_open() && std::mem::take(&mut self.dialog_enter);
        let quit_enter = self.quit_question().is_some() && std::mem::take(&mut self.dialog_enter);
        show_close_prompt(self, ctx, &theme, &mut layout);
        show_replace_prompt(self, ctx, &theme, &mut layout);
        crate::shell::recovery_prompt::show_recovery_prompt(self, ctx, &theme, &mut layout);
        crate::shell::update_notice::show_update_notice(self, ctx, &theme, &mut layout);
        crate::library::model_import_dialog::show_model_import(self, ctx, &theme, &mut layout);
        crate::workspace::dialogs::show_workspace_dialog(self, ctx, &theme, &mut layout);
        crate::inspector::source_dialog::show_source_dialog(self, ctx, &theme, &mut layout);
        crate::sim::directive_dialog::show_directive_dialog(self, ctx, &theme, &mut layout);
        crate::shell::subcircuit_dialog::show_subcircuit_dialog(self, ctx, &theme, &mut layout);
        crate::inspector::component_dialog::show_component_dialog(self, ctx, &theme, &mut layout);
        crate::home::workspace::show_trust_prompt(self, ctx, &theme, &mut layout);
        show_quit_prompt(self, ctx, &theme, &mut layout, quit_enter);
        crate::shell::path_question::show_path_question(self, ctx, &theme, &mut layout, path_enter);
        if std::mem::take(&mut self.suppress_tab_focus) {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
                m.stop_text_input();
            });
        }
        self.remember_for_escape(ctx);
        self.last_layout = layout;
        // Last, so that their bodies see this frame's main window.
        show_panel_windows(self, ctx, &theme);
        show_canvas_windows(self, ctx, &theme);
    }

    fn show_workspace(
        &mut self,
        ctx: &egui::Context,
        theme: &UiTheme,
        layout: &mut ShellLayoutSnapshot,
    ) {
        self.follow_press(ctx);
        self.sync_side_docks();
        show_top_app_bar(self, ctx, theme, layout);
        // A phone shows the floating windows as pages, with a strip of tabs
        // between them and the canvas (the plan, section 3).
        let phone = is_phone(ctx);
        if phone {
            show_page_tabs(self, ctx, theme, layout);
        }
        if self.document_covered() {
            let below_top_bar = ctx.available_rect();
            show_docks(self, ctx, theme, layout);
            // Overlays drawn over the tab are kept inside its space.
            show_beside_tab(self, ctx, theme, layout);
            let bounds = show_covering_tab(self, ctx, theme, layout);
            if !phone {
                show_floating(self, ctx, theme, PanelId::Workspace, bounds, layout);
            }
            show_floating(self, ctx, theme, PanelId::ScriptConsole, bounds, layout);
            show_floating(self, ctx, theme, PanelId::Digital, bounds, layout);
            show_floating(self, ctx, theme, PanelId::LayoutChecks, bounds, layout);
            // Not over the layout's own tab, which shows the same view.
            if self
                .active_file_tab()
                .is_none_or(|tab| tab.layout().is_none())
            {
                show_floating(self, ctx, theme, PanelId::Layout, bounds, layout);
            }
            show_pinned(self, ctx, theme, bounds, layout);
            restack_floating(self, ctx);
            show_command_palette(self, ctx, theme, bounds, layout);
            crate::shell::shortcuts_overlay::show_shortcuts_overlay(
                self,
                ctx,
                theme,
                below_top_bar,
                layout,
            );
            crate::workspace::quick_open::show_quick_open(self, ctx, theme, bounds, layout);
            show_preferences_panel(self, ctx, theme, below_top_bar, layout);
            self.show_main_toasts(ctx, theme, bounds, layout);
            return;
        }

        // A phone has the tool dock at the bottom instead of the toolbar card,
        // the zoom pill, the status bar and the side cards (the plan, section 3).
        if phone {
            show_phone_dock(self, ctx, theme, layout);
        } else if self.status_bar {
            show_status_bar(self, ctx, theme, layout);
        }
        if !phone && self.show_history_bar {
            show_history_scrubber(self, ctx, theme, layout);
        }
        let docked = show_docks(self, ctx, theme, layout);
        show_beside_tab(self, ctx, theme, layout);

        let (canvas_rect_captured, indexed) = self.show_canvas(ctx, docked, layout);
        self.collapse_side_cards_when_narrow(canvas_rect_captured.width(), phone);

        show_empty_canvas_hint(self, ctx, theme, canvas_rect_captured, layout);
        if !phone {
            show_floating_ribbon(self, ctx, theme, canvas_rect_captured, layout);
        }
        // Drafts follow the selection even while the Inspector is collapsed.
        self.sync_inspector_drafts();
        if !phone {
            for id in [PanelId::Workspace, PanelId::Browser, PanelId::Inspector] {
                show_floating(self, ctx, theme, id, canvas_rect_captured, layout);
            }
        }
        // The Assistant comes first so that other panels can keep clear of it.
        show_floating(
            self,
            ctx,
            theme,
            PanelId::Assistant,
            canvas_rect_captured,
            layout,
        );
        if phone {
            show_phone_overlays(self, ctx, theme, canvas_rect_captured, layout);
        } else if self.status_bar {
            layout.nav_pill_rect = Some(bottom_edge(canvas_rect_captured));
        } else {
            show_bottom_nav_pill(self, ctx, theme, canvas_rect_captured, layout);
        }
        let canvas = canvas_rect_captured;
        show_floating(self, ctx, theme, PanelId::Netlist, canvas, layout);
        if !phone {
            // On a phone these two are sheets.
            show_floating(self, ctx, theme, PanelId::FindReplace, canvas, layout);
            show_floating(self, ctx, theme, PanelId::Erc, canvas, layout);
            show_floating(self, ctx, theme, PanelId::History, canvas, layout);
        }
        show_floating(self, ctx, theme, PanelId::SimSetup, canvas, layout);
        show_floating(self, ctx, theme, PanelId::ScriptConsole, canvas, layout);
        show_floating(self, ctx, theme, PanelId::Digital, canvas, layout);
        show_floating(self, ctx, theme, PanelId::LayoutChecks, canvas, layout);
        show_floating(self, ctx, theme, PanelId::Layout, canvas, layout);
        show_pinned(self, ctx, theme, canvas, layout);
        show_canvas_menu(self, ctx, theme, layout);
        show_command_palette(self, ctx, theme, canvas_rect_captured, layout);
        // Shortcuts and Preferences sit over the whole window below the top bar,
        // not only the space left between docked panels, so they stay centred
        // and keep their wide layout when side panels are open.
        let screen = ctx.screen_rect();
        let below_top_bar = egui::Rect::from_min_max(
            egui::pos2(screen.left(), canvas_rect_captured.top()),
            screen.max,
        );
        crate::shell::shortcuts_overlay::show_shortcuts_overlay(
            self,
            ctx,
            theme,
            below_top_bar,
            layout,
        );
        crate::workspace::quick_open::show_quick_open(
            self,
            ctx,
            theme,
            canvas_rect_captured,
            layout,
        );
        show_preferences_panel(self, ctx, theme, below_top_bar, layout);
        show_component_picker(self, ctx, theme, canvas_rect_captured, layout);
        show_floating(self, ctx, theme, PanelId::Waveforms, canvas, layout);
        restack_floating(self, ctx);
        self.show_main_toasts(ctx, theme, canvas_rect_captured, layout);

        let (left_w, side_w) = self.side_card_insets(canvas_rect_captured, layout);
        let right_w = side_w + self.assistant_inset(layout);
        self.fit_canvas(ctx, layout, canvas_rect_captured, &indexed, left_w, right_w);
    }

    /// Draw the active document's canvas into the rest of the window and carry
    /// out what was done on it. Returns the canvas and the scene drawn.
    pub(crate) fn show_canvas(
        &mut self,
        ctx: &egui::Context,
        docked: DockSides,
        layout: &mut ShellLayoutSnapshot,
    ) -> (Rect, Arc<IndexedScene>) {
        let op_badges = self.compute_op_badges();
        let show_op_badges = self.sim_ui.show_op_badges;
        let indexed = self.current_indexed_scene();
        let mut canvas_rect_captured = Rect::NOTHING;
        let mut canvas_out = crate::canvas::CanvasOutput::default();
        let (selection_color, highlight_colors) = self.canvas_accents();
        let active_rb = self.active_move_rubberband();
        let resolver = self.session.display_resolver();
        let active_hier_path = self.session.hier_path();

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                canvas_rect_captured = ui.available_rect_before_wrap();
                canvas_out = draw_canvas(
                    ui,
                    &indexed,
                    &mut self.camera,
                    &self.session.document,
                    &resolver,
                    &self.hidden_layers,
                    self.show_grid,
                    CanvasToolInput {
                        active_tool: self.active_tool,
                        snap_to_grid: self.session.snap_to_grid,
                        grid_spacing: self.grid_spacing,
                        navigation: self.navigation,
                        selection: &self.session.selection,
                        selected_label: self.selected_label,
                        marquee_anchor: &mut self.marquee_anchor,
                        wire_draw: &mut self.wire_draw,
                        place_tool: &self.place_tool,
                        paste_tool: self.paste_tool.as_ref(),
                        rubberband_mode: active_rb,
                        symbol_draw: &mut self.symbol_draw,
                        drag_move: &mut self.drag_move,
                        drag_label: &mut self.drag_label,
                        probe_diff_drag: &mut self.probe_diff_drag,
                        connectivity: self.connectivity.as_ref(),
                        highlighted_nets: self.session.highlighted_nets(),
                        selected_net: self.selected_net.as_deref(),
                        op_badges: &op_badges,
                        show_op_badges,
                        erc_panel: &self.erc_panel,
                        active_hier_path: &active_hier_path,
                        docked,
                        selection_color,
                        highlight_colors,
                    },
                );
                layout.register("canvas.viewport");
            });

        self.hovered_world = canvas_out.hovered_world;
        self.hovered_hit = canvas_out.hovered_hit;
        self.last_canvas_stats = canvas_out.perf_stats;
        if canvas_out.panned || canvas_out.zoomed {
            self.pending_fit = false;
            self.refit_on_viewport_change = false;
        }
        if let Some((hit, shift)) = canvas_out.clicked_hit {
            self.select_hit(hit, shift);
        }
        if let Some(hit) = canvas_out.select_for_drag {
            self.select_hit(hit, false);
        }
        if let Some(idx) = canvas_out.descend_instance {
            match self.session.classify_instance_drill(idx) {
                lunarschem_core::InstanceDrillKind::Leaf => {
                    self.open_panel(PanelId::Inspector);
                }
                lunarschem_core::InstanceDrillKind::Subcircuit
                | lunarschem_core::InstanceDrillKind::HdlBlock
                | lunarschem_core::InstanceDrillKind::MissingSchematic => {
                    let inst_name = self
                        .session
                        .document
                        .as_schematic()
                        .and_then(|sch| sch.instances.get(idx))
                        .and_then(|inst| inst.instance_name())
                        .map(str::to_owned);
                    if let Some(name) = inst_name
                        && let Err(err) = self.descend_hierarchy(&name)
                    {
                        self.report_error(err);
                    }
                }
            }
        }
        if let Some(menu) = canvas_out.canvas_menu {
            self.canvas_menu = Some(menu);
            self.canvas_menu_of = None;
        }
        if canvas_out.show_properties {
            self.open_properties_for_selection();
        }
        if let Some(probe_req) = canvas_out.probe_request {
            self.handle_probe_request(probe_req);
        }
        if let Some((a, b, crossing, shift)) = canvas_out.marquee_box {
            self.select_box(a, b, crossing, shift);
        }
        if let Some((a, b, elbow)) = canvas_out.wire_commit {
            self.commit_wire(a, b, elbow);
        }
        if let Some(lens) = canvas_out.lens {
            layout.register_rect("canvas.lens", lens);
        }
        if let Some(pos) = canvas_out.place_ghost {
            self.place_tool.touch_ghost = Some(pos);
        }
        if let Some(pos) = canvas_out.place_commit {
            self.commit_place(pos);
        }
        if let Some((pos, keep_tool)) = canvas_out.paste_commit {
            self.commit_paste_at(pos, keep_tool);
        }
        self.commit_draw_commits(canvas_out.draw_commits);
        if let Some((dx, dy, rot, flip)) = canvas_out.move_commit {
            self.commit_move_transform(dx, dy, rot, flip);
        }
        if let Some((inst_idx, lbl_idx, dx, dy)) = canvas_out.label_move_commit {
            self.commit_label_move(inst_idx, lbl_idx, dx, dy, self.session.snap_to_grid);
        }
        if canvas_out.cancel_tool_step {
            if self.wire_draw.start.is_some() {
                self.wire_draw.start = None;
            } else if self.symbol_draw.has_in_progress() {
                self.symbol_draw.clear_in_progress();
            } else {
                self.set_tool(ActiveTool::Select);
            }
        }
        layout.canvas_rect = Some(canvas_rect_captured);
        (canvas_rect_captured, indexed)
    }

    /// Fit the document into the part of the canvas the overlays leave free,
    /// if a fit is due. Call after the overlays are drawn.
    pub(crate) fn fit_canvas(
        &mut self,
        ctx: &egui::Context,
        layout: &mut ShellLayoutSnapshot,
        canvas_rect_captured: Rect,
        indexed: &IndexedScene,
        left_w: f32,
        right_w: f32,
    ) {
        // A phone has neither the ribbon nor the pill, and no height to spare.
        let no_overlay = if is_phone(ctx) { 8.0 } else { 52.0 };
        let top_inset = layout.ribbon_rect.map_or(no_overlay, |r| {
            (r.bottom() - canvas_rect_captured.top()) + 8.0
        });
        let bottom_inset = layout.nav_pill_rect.map_or(no_overlay, |r| {
            (canvas_rect_captured.bottom() - r.top()) + 8.0
        });
        layout.unoccluded_rect = compute_unoccluded_viewport(
            canvas_rect_captured,
            top_inset,
            bottom_inset,
            left_w,
            right_w,
        );

        let fit_bounds = self.document_fit_bounds(indexed.scene.bounds);
        if let (Some(fit_bounds), Some(vp)) = (fit_bounds, layout.unoccluded_rect) {
            self.auto_fit(ctx, fit_bounds, canvas_rect_captured, vp);
        }
    }
}
