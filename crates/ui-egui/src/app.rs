// SPDX-License-Identifier: GPL-3.0-or-later
//! Top-level [`FerroSchemUi`] controller, read-only history snapshots, and Tier 2
//! headless `egui::Context` verification tests (ADR 0004).

use std::collections::{BTreeMap, BTreeSet};

use egui::{Key, Rect};
use ferroschem_core::{Document, LayerRole, PinDirection, Point};
use ferroschem_engine::Session;
use ferroschem_render::{
    Camera2d, LayerPalette, PalettePreset, Scene2d, SceneOptions, ViewportRect,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::canvas::{Selection, compute_unoccluded_viewport, draw_canvas};
use crate::home::show_home_page;
use crate::samples::{BuiltinSample, builtin_samples};
use crate::shell::{
    show_bottom_nav_pill, show_browser_card, show_floating_ribbon, show_history_scrubber,
    show_inspector_card, show_spice_preview_card, show_top_app_bar,
};
use crate::theme::{UiTheme, UiThemeId};

/// Active top-level page in the FerroSchem UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppView {
    Home,
    #[default]
    Workspace,
}

/// Active left-sidebar tab on the Start/Home page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HomeSection {
    #[default]
    Start,
    Preferences,
    Shortcuts,
    About,
}

/// Active command tab in the floating workspace ribbon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RibbonTab {
    #[default]
    View,
    Inspect,
}

/// Read-only timeline entry rendered in the bottom `History` scrubber bar.
#[derive(Debug, Clone)]
pub struct HistorySnapshot {
    pub label: String,
    pub command_id: String,
    pub document: Document,
    pub document_name: Option<String>,
}

/// Layout rects and registered interactive widget IDs captured on the latest `ui()` frame.
#[derive(Debug, Clone, Default)]
pub struct ShellLayoutSnapshot {
    pub top_bar_rect: Option<Rect>,
    pub history_bar_rect: Option<Rect>,
    pub canvas_rect: Option<Rect>,
    pub unoccluded_rect: Option<ViewportRect>,
    pub ribbon_rect: Option<Rect>,
    pub browser_rect: Option<Rect>,
    pub inspector_rect: Option<Rect>,
    pub nav_pill_rect: Option<Rect>,
    pub registered_controls: BTreeSet<String>,
}

impl ShellLayoutSnapshot {
    pub fn register(&mut self, id: impl Into<String>) {
        self.registered_controls.insert(id.into());
    }
}

/// Net summary entry returned by `Session::execute("net.list", ...)`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UiNetSummary {
    pub name: String,
    pub bus_width: usize,
    pub is_unnamed: bool,
    pub is_global: bool,
    pub global_kind: Option<String>,
    pub is_port: bool,
    pub is_noconn: bool,
    pub wire_count: usize,
    pub device_pin_count: usize,
}

/// Port summary entry returned by `Session::execute("net.list", ...)`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UiPortSummary {
    pub name: String,
    pub direction: PinDirection,
    pub net: String,
    pub instance_index: usize,
}

/// Pin-to-net binding returned by `Session::execute("net.list", ...)`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UiPinNet {
    pub instance_index: usize,
    pub pin_index: usize,
    pub net: String,
}

/// Cached schematic connectivity summary queried through `Session::execute("net.list", ...)`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct UiConnectivityCache {
    pub nets: Vec<UiNetSummary>,
    pub ports: Vec<UiPortSummary>,
    pub wire_to_net: BTreeMap<String, String>,
    pub pin_to_net: Vec<UiPinNet>,
    pub diagnostics: Vec<Value>,
    pub has_shorts: bool,
}

/// Connected pin reference returned by `Session::execute("net.inspect", ...)`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UiPinRef {
    pub instance_index: usize,
    pub instance_name: Option<String>,
    pub pin_index: usize,
    pub pin_name: String,
}

/// Detailed net inspection payload returned by `Session::execute("net.inspect", ...)`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UiNetDetails {
    pub name: String,
    pub bus_width: usize,
    pub signals: Vec<String>,
    pub is_unnamed: bool,
    pub is_global: bool,
    pub global_kind: Option<String>,
    pub is_port: bool,
    pub is_noconn: bool,
    pub wire_indices: Vec<usize>,
    pub device_pins: Vec<UiPinRef>,
    pub label_instances: Vec<usize>,
}

/// Complete framework-hosted `egui` viewer state shared by desktop (`eframe`),
/// web (`wasm32`), and Tier 2 headless `egui::Context` tests.
pub struct FerroSchemUi {
    pub session: Session,
    pub view: AppView,
    pub home_section: HomeSection,
    pub ribbon_tab: RibbonTab,
    pub theme_id: UiThemeId,
    pub palette_preset: PalettePreset,
    pub camera: Camera2d,
    pub show_grid: bool,
    pub show_pins: bool,
    pub show_hidden_text: bool,
    pub grid_spacing: f64,
    pub hidden_layers: Vec<LayerRole>,
    pub layer_drag_target: Option<bool>,
    pub browser_collapsed: bool,
    pub inspector_collapsed: bool,
    pub show_ai_features: bool,
    pub selection: Selection,
    pub hovered_world: Option<Point>,
    pub connectivity: Option<UiConnectivityCache>,
    pub selected_net: Option<String>,
    pub inspected_net: Option<UiNetDetails>,
    pub spice_preview: Option<String>,
    pub show_spice_preview: bool,
    pub recent_docs: Vec<String>,
    pub history: Vec<HistorySnapshot>,
    pub history_cursor: usize,
    pub last_layout: ShellLayoutSnapshot,
    pending_fit: bool,
    refit_on_viewport_change: bool,
    fitted_canvas_size: Option<(f32, f32)>,
}

impl Default for FerroSchemUi {
    fn default() -> Self {
        Self::new()
    }
}

impl FerroSchemUi {
    /// Construct a viewer initialized with the first curated built-in sample in Workspace view.
    #[must_use]
    pub fn new() -> Self {
        let mut ui = Self::empty();
        if let Some(first) = builtin_samples().first() {
            ui.load_sample(first);
        }
        ui
    }

    /// Construct a viewer starting on the Start/Home gallery page.
    #[must_use]
    pub fn new_on_home() -> Self {
        let mut ui = Self::new();
        ui.view = AppView::Home;
        ui
    }

    fn empty() -> Self {
        let session = Session::new();
        let initial_snap = HistorySnapshot {
            label: "Empty".to_owned(),
            command_id: "session.init".to_owned(),
            document: session.document.clone(),
            document_name: None,
        };
        Self {
            session,
            view: AppView::Workspace,
            home_section: HomeSection::Start,
            ribbon_tab: RibbonTab::View,
            theme_id: UiThemeId::FerroDark,
            palette_preset: PalettePreset::DarkIc,
            camera: Camera2d::default(),
            show_grid: true,
            show_pins: true,
            show_hidden_text: false,
            grid_spacing: 20.0,
            hidden_layers: Vec::new(),
            layer_drag_target: None,
            browser_collapsed: false,
            inspector_collapsed: false,
            show_ai_features: false,
            selection: Selection::None,
            hovered_world: None,
            connectivity: None,
            selected_net: None,
            inspected_net: None,
            spice_preview: None,
            show_spice_preview: false,
            recent_docs: Vec::new(),
            history: vec![initial_snap],
            history_cursor: 0,
            last_layout: ShellLayoutSnapshot::default(),
            pending_fit: true,
            refit_on_viewport_change: true,
            fitted_canvas_size: None,
        }
    }

    /// Load a built-in [`BuiltinSample`] (registering its symbols and fitting the view).
    pub fn load_sample(&mut self, sample: &BuiltinSample) {
        for &(sym_name, sym_text) in sample.symbols {
            let _ = self.register_symbol_text(sym_name, sym_text);
        }
        let _ = self.load_document_text(sample.doc_name, sample.text);
    }

    /// Register a symbol definition into `session.library` via `Session::execute`.
    pub fn register_symbol_text(&mut self, name: &str, text: &str) -> Result<(), String> {
        self.session
            .execute(
                "lib.register_symbol",
                &json!({ "name": name, "text": text }),
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Register a subcircuit schematic into `session.library` via `Session::execute`.
    pub fn register_schematic_text(&mut self, name: &str, text: &str) -> Result<(), String> {
        self.session
            .execute(
                "lib.register_schematic",
                &json!({ "name": name, "text": text }),
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Load a schematic or symbol document via `doc.load`, append a history snapshot, and fit.
    pub fn load_document_text(&mut self, name: &str, text: &str) -> Result<(), String> {
        self.session
            .execute("doc.load", &json!({ "name": name, "text": text }))
            .map_err(|e| e.to_string())?;
        self.selection = Selection::None;
        self.selected_net = None;
        self.inspected_net = None;
        self.spice_preview = None;
        self.show_spice_preview = false;
        self.refresh_connectivity();
        self.pending_fit = true;
        self.refit_on_viewport_change = true;
        self.push_recent(name);
        self.push_history_snapshot(format!("Load {name}"), "doc.load");
        Ok(())
    }

    /// Descend into a hierarchical subcircuit instance by name.
    pub fn descend_hierarchy(&mut self, instance_name: &str) -> Result<(), String> {
        self.session
            .execute("hier.descend", &json!({ "instance": instance_name }))
            .map_err(|e| e.to_string())?;
        self.selection = Selection::None;
        self.selected_net = None;
        self.inspected_net = None;
        self.spice_preview = None;
        self.show_spice_preview = false;
        self.refresh_connectivity();
        self.pending_fit = true;
        self.refit_on_viewport_change = true;
        self.push_history_snapshot(format!("Descend {instance_name}"), "hier.descend");
        Ok(())
    }

    /// Ascend back to the parent schematic sheet.
    pub fn ascend_hierarchy(&mut self) -> Result<(), String> {
        self.session
            .execute("hier.ascend", &json!({}))
            .map_err(|e| e.to_string())?;
        self.selection = Selection::None;
        self.selected_net = None;
        self.inspected_net = None;
        self.spice_preview = None;
        self.show_spice_preview = false;
        self.refresh_connectivity();
        self.pending_fit = true;
        self.refit_on_viewport_change = true;
        self.push_history_snapshot("Ascend", "hier.ascend");
        Ok(())
    }

    /// Scrub read-only to history snapshot `idx` without mutating or truncating history.
    pub fn scrub_history(&mut self, idx: usize) {
        let Some(snap) = self.history.get(idx).cloned() else {
            return;
        };
        self.history_cursor = idx;
        self.session.document = snap.document;
        self.session.document_name = snap.document_name;
        self.selection = Selection::None;
        self.selected_net = None;
        self.inspected_net = None;
        self.spice_preview = None;
        self.show_spice_preview = false;
        self.refresh_connectivity();
        self.pending_fit = true;
        self.refit_on_viewport_change = true;
    }

    /// Query `Session::execute("net.list", ...)` to refresh cached schematic connectivity.
    pub fn refresh_connectivity(&mut self) {
        if self.session.document.as_schematic().is_none() {
            self.connectivity = None;
            return;
        }
        self.connectivity = self
            .session
            .execute("net.list", &Value::Null)
            .ok()
            .and_then(|val| serde_json::from_value::<UiConnectivityCache>(val).ok());
    }

    /// Select a net by name and inspect its membership via `Session::execute("net.inspect", ...)`.
    pub fn select_net(&mut self, name: Option<String>) {
        self.selected_net = name.clone();
        self.inspected_net = match name {
            Some(ref net_name) => self
                .session
                .execute("net.inspect", &json!({ "name": net_name }))
                .ok()
                .and_then(|val| serde_json::from_value::<UiNetDetails>(val).ok()),
            None => None,
        };
    }

    /// Generate a SPICE netlist preview via `Session::execute("netlist.spice", ...)`.
    pub fn generate_spice_preview(&mut self) {
        match self.session.execute("netlist.spice", &json!({})) {
            Ok(val) => {
                self.spice_preview = val.get("spice").and_then(Value::as_str).map(str::to_owned);
            }
            Err(err) => {
                self.spice_preview = Some(format!("* Error generating SPICE netlist:\n* {err}"));
            }
        }
        self.show_spice_preview = true;
    }

    /// Switch the outer UI chrome theme without altering the schematic canvas palette.
    pub fn set_theme(&mut self, id: UiThemeId) {
        self.theme_id = id;
    }

    /// Cycle through built-in UI chrome themes.
    pub fn cycle_theme(&mut self) {
        let all = UiThemeId::all();
        let cur = all.iter().position(|&t| t == self.theme_id).unwrap_or(0);
        let next = all.get((cur + 1) % all.len()).copied().unwrap_or_default();
        self.theme_id = next;
    }

    /// Switch the schematic canvas palette independently of the UI chrome theme.
    pub fn set_palette(&mut self, preset: PalettePreset) {
        self.palette_preset = preset;
    }

    /// Build the current [`Scene2d`] display list using the active document, library, and palette.
    #[must_use]
    pub fn current_scene(&self) -> Scene2d {
        let palette = LayerPalette::from_preset(self.palette_preset);
        let hier_path = self.session.hier_path();
        Scene2d::from_document_with_resolver(
            &self.session.document,
            &palette,
            &SceneOptions {
                show_hidden_text: self.show_hidden_text,
                show_pins: self.show_pins,
            },
            &self.session.library,
            self.session.document_name.as_deref(),
            &hier_path,
        )
    }

    /// Fit the active design inside the latest unoccluded canvas rectangle (or full viewport).
    pub fn fit_to_view(&mut self) {
        let scene = self.current_scene();
        let Some(bounds) = scene.bounds else {
            return;
        };
        let Some(vp) = self.last_layout.unoccluded_rect.or_else(|| {
            self.last_layout.canvas_rect.and_then(|r| {
                ViewportRect::new(
                    f64::from(r.left()),
                    f64::from(r.top()),
                    f64::from(r.width().max(1.0)),
                    f64::from(r.height().max(1.0)),
                )
            })
        }) else {
            self.pending_fit = true;
            self.refit_on_viewport_change = true;
            return;
        };
        self.camera.fit_to_bounds(&bounds, vp, 36.0);
        self.pending_fit = false;
        self.refit_on_viewport_change = true;
        self.fitted_canvas_size = self
            .last_layout
            .canvas_rect
            .map(|r| (r.width(), r.height()));
    }

    /// Zoom around the center of the unoccluded viewport.
    pub fn zoom_center(&mut self, factor: f64) {
        self.refit_on_viewport_change = false;
        if let Some(vp) = self.last_layout.unoccluded_rect {
            self.camera.zoom_at_screen_point(factor, vp.center());
        } else {
            self.camera.set_zoom(self.camera.zoom * factor);
        }
    }

    /// Render one immediate-mode UI frame into `ctx`.
    pub fn ui(&mut self, ctx: &egui::Context) {
        let theme = UiTheme::from_id(self.theme_id);
        theme.apply(ctx);

        self.handle_keyboard_shortcuts(ctx);

        let mut layout = ShellLayoutSnapshot::default();
        match self.view {
            AppView::Home => show_home_page(self, ctx, &theme, &mut layout),
            AppView::Workspace => self.show_workspace(ctx, &theme, &mut layout),
        }
        self.last_layout = layout;
    }

    fn show_workspace(
        &mut self,
        ctx: &egui::Context,
        theme: &UiTheme,
        layout: &mut ShellLayoutSnapshot,
    ) {
        show_top_app_bar(self, ctx, theme, layout);
        show_history_scrubber(self, ctx, theme, layout);

        let scene = self.current_scene();
        let mut canvas_rect_captured = Rect::NOTHING;
        let mut clicked_sel = None;
        let mut hovered_world = None;
        let mut user_navigated = false;

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                canvas_rect_captured = ui.available_rect_before_wrap();
                let out = draw_canvas(
                    ui,
                    &scene,
                    &mut self.camera,
                    &self.session.document,
                    &self.session.library,
                    &self.hidden_layers,
                    self.show_grid,
                    self.grid_spacing,
                    self.selection,
                );
                hovered_world = out.hovered_world;
                clicked_sel = out.clicked_selection;
                user_navigated = out.panned || out.zoomed;
                layout.register("canvas.viewport");
            });

        self.hovered_world = hovered_world;
        if user_navigated {
            self.refit_on_viewport_change = false;
        }
        if let Some(sel) = clicked_sel {
            self.selection = sel;
            self.select_net(None);
        }
        layout.canvas_rect = Some(canvas_rect_captured);

        show_floating_ribbon(self, ctx, theme, canvas_rect_captured, layout);
        let left_w = show_browser_card(self, ctx, theme, canvas_rect_captured, layout);
        let right_w = show_inspector_card(self, ctx, theme, canvas_rect_captured, layout);
        show_bottom_nav_pill(self, ctx, theme, canvas_rect_captured, layout);
        show_spice_preview_card(self, ctx, theme, canvas_rect_captured, layout);

        let top_inset = layout
            .ribbon_rect
            .map_or(52.0, |r| (r.bottom() - canvas_rect_captured.top()) + 8.0);
        let bottom_inset = layout
            .nav_pill_rect
            .map_or(52.0, |r| (canvas_rect_captured.bottom() - r.top()) + 8.0);
        layout.unoccluded_rect = compute_unoccluded_viewport(
            canvas_rect_captured,
            top_inset,
            bottom_inset,
            left_w,
            right_w,
        );

        let curr_canvas_size = (canvas_rect_captured.width(), canvas_rect_captured.height());
        let canvas_resized = match self.fitted_canvas_size {
            Some((pw, ph)) => {
                (pw - curr_canvas_size.0).abs() > 8.0 || (ph - curr_canvas_size.1).abs() > 8.0
            }
            None => true,
        };

        if (self.pending_fit || (self.refit_on_viewport_change && canvas_resized))
            && let (Some(bounds), Some(vp)) = (scene.bounds, layout.unoccluded_rect)
        {
            self.camera.fit_to_bounds(&bounds, vp, 36.0);
            self.pending_fit = false;
            self.fitted_canvas_size = Some(curr_canvas_size);
            ctx.request_repaint();
        }
    }

    fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let (fit, grid, esc, zoom_in, zoom_out) = ctx.input(|i| {
            (
                i.key_pressed(Key::F),
                i.key_pressed(Key::G),
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals),
                i.key_pressed(Key::Minus),
            )
        });
        if esc {
            self.view = match self.view {
                AppView::Home => AppView::Workspace,
                AppView::Workspace => AppView::Home,
            };
        }
        if self.view == AppView::Workspace {
            if fit {
                self.fit_to_view();
            }
            if grid {
                self.show_grid = !self.show_grid;
            }
            if zoom_in {
                self.zoom_center(1.25);
            }
            if zoom_out {
                self.zoom_center(0.8);
            }
        }
    }

    fn push_recent(&mut self, name: &str) {
        self.recent_docs.retain(|existing| existing != name);
        self.recent_docs.insert(0, name.to_owned());
        self.recent_docs.truncate(12);
    }

    fn push_history_snapshot(&mut self, label: impl Into<String>, command_id: impl Into<String>) {
        let snap = HistorySnapshot {
            label: label.into(),
            command_id: command_id.into(),
            document: self.session.document.clone(),
            document_name: self.session.document_name.clone(),
        };
        if self.history.len() == 1
            && self
                .history
                .first()
                .is_some_and(|s| s.command_id == "session.init")
        {
            self.history.clear();
        }
        self.history.push(snap);
        self.history_cursor = self.history.len().saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};

    use super::*;

    fn run_frame(
        ui_state: &mut FerroSchemUi,
        ctx: &egui::Context,
        input: RawInput,
    ) -> egui::FullOutput {
        ctx.run(input, |ctx| {
            ui_state.ui(ctx);
        })
    }

    fn default_input(width: f32, height: f32) -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(width, height))),
            ..RawInput::default()
        }
    }

    #[test]
    fn home_view_renders_and_opens_builtin_sample_into_workspace() {
        let ctx = egui::Context::default();
        let mut app = FerroSchemUi::new_on_home();

        let output = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        assert!(!output.shapes.is_empty());
        assert!(app.last_layout.registered_controls.contains("home.back"));
        assert!(
            app.last_layout
                .registered_controls
                .contains("home.sample.rc_lowpass")
        );

        let sample = builtin_samples().get(1).copied();
        assert!(sample.is_some());
        if let Some(s) = sample {
            app.load_sample(&s);
            app.view = AppView::Workspace;
        }
        let ws_out = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        assert!(!ws_out.shapes.is_empty());
        assert_eq!(app.session.document_name.as_deref(), Some("divider.fsch"));
    }

    #[test]
    fn workspace_shell_registers_controls_and_emits_non_empty_shapes() {
        let ctx = egui::Context::default();
        let mut app = FerroSchemUi::new();
        let output = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

        assert!(!output.shapes.is_empty());
        for required in [
            "top.home",
            "top.tab.active",
            "top.theme",
            "ribbon.tab.view",
            "ribbon.tab.inspect",
            "browser.toggle",
            "inspector.toggle",
            "nav.fit",
            "nav.grid",
            "history.first",
            "history.last",
            "canvas.viewport",
        ] {
            assert!(
                app.last_layout.registered_controls.contains(required),
                "missing expected control `{required}`"
            );
        }
    }

    #[test]
    fn toggling_floating_browser_and_inspector_never_resizes_canvas() {
        let ctx = egui::Context::default();
        let mut app = FerroSchemUi::new();

        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        let rect_open = app.last_layout.canvas_rect;
        let unoccluded_open = app.last_layout.unoccluded_rect;

        app.browser_collapsed = true;
        app.inspector_collapsed = true;
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        let rect_collapsed = app.last_layout.canvas_rect;
        let unoccluded_collapsed = app.last_layout.unoccluded_rect;

        assert_eq!(rect_open, rect_collapsed);
        assert!(
            unoccluded_collapsed.map(|v| v.width) > unoccluded_open.map(|v| v.width),
            "collapsing floating cards should widen the unoccluded viewport without shifting canvas_rect"
        );
    }

    #[test]
    fn fit_frames_design_inside_unoccluded_canvas_rect() -> Result<(), &'static str> {
        let ctx = egui::Context::default();
        let mut app = FerroSchemUi::new();
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        app.fit_to_view();

        let vp = app
            .last_layout
            .unoccluded_rect
            .ok_or("expected unoccluded rect")?;
        let bounds = app.current_scene().bounds.ok_or("expected sample bounds")?;
        let visible = app
            .camera
            .visible_world_bounds(vp)
            .ok_or("expected visible world")?;

        assert!(visible.contains(bounds.min));
        assert!(visible.contains(bounds.max));
        Ok(())
    }

    #[test]
    fn canvas_click_selection_never_steals_keyboard_focus() -> Result<(), &'static str> {
        let ctx = egui::Context::default();
        let mut app = FerroSchemUi::new();

        // Warm-up frame so layout and camera fit settle.
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

        // Click directly on resistor R1 at (40, -40) in rc_lowpass.sch.
        let r1_screen = app.camera.world_to_screen(Point::new(40.0, -40.0));
        let click_pos = Pos2::new(r1_screen.x as f32, r1_screen.y as f32);

        let mut press_input = default_input(1280.0, 800.0);
        press_input.events.push(Event::PointerMoved(click_pos));
        press_input.events.push(Event::PointerButton {
            pos: click_pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        });
        run_frame(&mut app, &ctx, press_input);

        let mut release_input = default_input(1280.0, 800.0);
        release_input.events.push(Event::PointerMoved(click_pos));
        release_input.events.push(Event::PointerButton {
            pos: click_pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        });
        run_frame(&mut app, &ctx, release_input);

        assert!(matches!(app.selection, Selection::Instance(_)));
        assert_eq!(ctx.memory(|m| m.focused()), None);
        Ok(())
    }

    #[test]
    fn theme_and_canvas_palette_switch_independently() {
        let ctx = egui::Context::default();
        let mut app = FerroSchemUi::new();

        app.set_theme(UiThemeId::FerroLight);
        app.set_palette(PalettePreset::DarkIc);
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        assert!(!ctx.style().visuals.dark_mode);
        assert_eq!(
            app.current_scene().background,
            LayerPalette::from_preset(PalettePreset::DarkIc).background
        );

        app.set_theme(UiThemeId::Gruvbox);
        app.set_palette(PalettePreset::Paper);
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        assert!(ctx.style().visuals.dark_mode);
        assert_eq!(
            app.current_scene().background,
            LayerPalette::from_preset(PalettePreset::Paper).background
        );
    }

    #[test]
    fn history_scrubber_navigates_snapshots_read_only() {
        let ctx = egui::Context::default();
        let mut app = FerroSchemUi::new();
        if let Some(second) = builtin_samples().get(1) {
            app.load_sample(second);
        }
        assert_eq!(app.history.len(), 2);
        assert_eq!(app.history_cursor, 1);

        app.scrub_history(0);
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        assert_eq!(app.history_cursor, 0);
        assert_eq!(app.history.len(), 2);
        assert_eq!(app.session.document_name.as_deref(), Some("rc_lowpass.sch"));

        app.scrub_history(1);
        assert_eq!(app.session.document_name.as_deref(), Some("divider.fsch"));
    }

    #[test]
    fn ai_controls_absent_when_show_ai_features_is_false() {
        let ctx = egui::Context::default();
        let mut app = FerroSchemUi::new();
        assert!(!app.show_ai_features);
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        assert!(
            !app.last_layout
                .registered_controls
                .contains("top.ai_assistant")
        );

        app.show_ai_features = true;
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        assert!(
            app.last_layout
                .registered_controls
                .contains("top.ai_assistant")
        );
    }

    #[test]
    fn browser_and_inspector_display_extracted_nets_and_spice_preview() -> Result<(), &'static str>
    {
        let ctx = egui::Context::default();
        let mut app = FerroSchemUi::new();
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

        let conn = app
            .connectivity
            .as_ref()
            .ok_or("expected cached connectivity for rc_lowpass.sch")?;
        assert!(!conn.has_shorts);
        let names: Vec<&str> = conn.nets.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, vec!["0", "VIN", "VOUT"]);

        for net_name in ["0", "VIN", "VOUT"] {
            assert!(
                app.last_layout
                    .registered_controls
                    .contains(&format!("browser.net.{net_name}")),
                "missing browser net control `{net_name}`"
            );
        }

        app.select_net(Some("VOUT".to_owned()));
        app.generate_spice_preview();
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

        assert!(
            app.last_layout
                .registered_controls
                .contains("inspector.net.details")
        );
        assert!(
            app.last_layout
                .registered_controls
                .contains("spice_preview.close")
        );
        assert_eq!(ctx.memory(|m| m.focused()), None);

        let spice = app
            .spice_preview
            .as_deref()
            .ok_or("expected generated SPICE preview text")?;
        assert!(spice.contains("R1 VIN VOUT 10k m=1"));
        assert!(spice.contains("C1 VOUT 0 100p m=1"));
        Ok(())
    }
}
