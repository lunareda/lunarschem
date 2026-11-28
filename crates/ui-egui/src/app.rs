// SPDX-License-Identifier: GPL-3.0-or-later
//! Top-level [`FerroSchemUi`] controller synchronizing with `L2 ferroschem-engine`
//! (`SelectionSet`, bounded `History`, and monotonic `Session::revision()`).

use std::collections::{BTreeMap, BTreeSet};

use egui::{Key, Rect};
use ferroschem_core::{Document, LayerRole, PinDirection, Point};
use ferroschem_engine::{SelectionSet, Session};
use ferroschem_render::{
    Camera2d, LayerPalette, PalettePreset, Scene2d, SceneOptions, ViewportRect,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::canvas::{HitTarget, compute_unoccluded_viewport, draw_canvas};
use crate::command_palette::show_command_palette;
use crate::home::show_home_page;
use crate::inspector::show_inspector_card;
use crate::samples::{BuiltinSample, builtin_samples};
use crate::shell::{
    show_bottom_nav_pill, show_browser_card, show_floating_ribbon, show_history_scrubber,
    show_spice_preview_card, show_top_app_bar,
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

/// Complete framework-hosted `egui` viewer & editor state shared by desktop (`eframe`),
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
    pub hovered_world: Option<Point>,
    pub marquee_anchor: Option<Point>,
    pub command_palette_open: bool,
    pub command_palette_focus_pending: bool,
    pub command_palette_query: String,
    pub inspector_prop_drafts: BTreeMap<String, String>,
    pub inspector_new_key: String,
    pub inspector_new_value: String,
    pub connectivity: Option<UiConnectivityCache>,
    pub selected_net: Option<String>,
    pub inspected_net: Option<UiNetDetails>,
    pub spice_preview: Option<String>,
    pub show_spice_preview: bool,
    pub recent_docs: Vec<String>,
    pub last_command_error: Option<String>,
    pub last_layout: ShellLayoutSnapshot,
    cached_revision: Option<u64>,
    inspector_draft_key: Option<(u64, SelectionSet)>,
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
        Self {
            session: Session::new(),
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
            hovered_world: None,
            marquee_anchor: None,
            command_palette_open: false,
            command_palette_focus_pending: false,
            command_palette_query: String::new(),
            inspector_prop_drafts: BTreeMap::new(),
            inspector_new_key: String::new(),
            inspector_new_value: String::new(),
            connectivity: None,
            selected_net: None,
            inspected_net: None,
            spice_preview: None,
            show_spice_preview: false,
            recent_docs: Vec::new(),
            last_command_error: None,
            last_layout: ShellLayoutSnapshot::default(),
            cached_revision: None,
            inspector_draft_key: None,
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

    /// Create a fresh empty schematic document via `doc.load`.
    pub fn new_schematic(&mut self) {
        let _ = self.load_document_text("Untitled.fsch", "(ferroschem_sch (version 1))\n");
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

    /// Load a schematic or symbol document via `doc.load`, sync connectivity, and fit.
    pub fn load_document_text(&mut self, name: &str, text: &str) -> Result<(), String> {
        self.session
            .execute("doc.load", &json!({ "name": name, "text": text }))
            .map_err(|e| e.to_string())?;
        self.selected_net = None;
        self.inspected_net = None;
        self.spice_preview = None;
        self.show_spice_preview = false;
        self.cached_revision = None;
        self.sync_from_revision();
        self.pending_fit = true;
        self.refit_on_viewport_change = true;
        self.push_recent(name);
        Ok(())
    }

    /// Descend into a hierarchical subcircuit instance by name.
    pub fn descend_hierarchy(&mut self, instance_name: &str) -> Result<(), String> {
        self.session
            .execute("hier.descend", &json!({ "instance": instance_name }))
            .map_err(|e| e.to_string())?;
        self.selected_net = None;
        self.inspected_net = None;
        self.spice_preview = None;
        self.show_spice_preview = false;
        self.sync_from_revision();
        self.pending_fit = true;
        self.refit_on_viewport_change = true;
        Ok(())
    }

    /// Ascend back to the parent schematic sheet.
    pub fn ascend_hierarchy(&mut self) -> Result<(), String> {
        self.session
            .execute("hier.ascend", &json!({}))
            .map_err(|e| e.to_string())?;
        self.selected_net = None;
        self.inspected_net = None;
        self.spice_preview = None;
        self.show_spice_preview = false;
        self.sync_from_revision();
        self.pending_fit = true;
        self.refit_on_viewport_change = true;
        Ok(())
    }

    /// Scrub non-destructively to history snapshot `idx` via `edit.history.goto`.
    pub fn scrub_history(&mut self, idx: usize) {
        if self
            .session
            .execute("edit.history.goto", &json!({ "index": idx }))
            .is_ok()
        {
            self.selected_net = None;
            self.inspected_net = None;
            self.sync_from_revision();
            self.pending_fit = true;
            self.refit_on_viewport_change = true;
        }
    }

    /// Undo the active sheet's latest edit via `edit.undo`.
    pub fn undo(&mut self) -> Result<(), String> {
        self.session
            .execute("edit.undo", &Value::Null)
            .map(|_| ())
            .map_err(|e| {
                self.last_command_error = Some(e.to_string());
                e.to_string()
            })?;
        self.sync_from_revision();
        Ok(())
    }

    /// Redo one undone step on the active sheet via `edit.redo`.
    pub fn redo(&mut self) -> Result<(), String> {
        self.session
            .execute("edit.redo", &Value::Null)
            .map(|_| ())
            .map_err(|e| {
                self.last_command_error = Some(e.to_string());
                e.to_string()
            })?;
        self.sync_from_revision();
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
        }
    }

    /// Apply a world-space marquee box selection via `sel.box`.
    pub fn select_box(&mut self, a: Point, b: Point, crossing: bool, add_toggle: bool) {
        let mode = if add_toggle { "add" } else { "replace" };
        let _ = self.session.execute(
            "sel.box",
            &json!({
                "min": [a.x, a.y],
                "max": [b.x, b.y],
                "crossing": crossing,
                "mode": mode,
            }),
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
        self.session
            .execute("edit.delete", &Value::Null)
            .map(|_| ())
            .map_err(|e| {
                self.last_command_error = Some(e.to_string());
                e.to_string()
            })?;
        self.sync_from_revision();
        Ok(())
    }

    /// Rotate selected instances by `turns` quarter-turns via `sch.instance.rotate`.
    pub fn rotate_selected_instances(&mut self, turns: i32) -> Result<(), String> {
        self.session
            .execute("sch.instance.rotate", &json!({ "turns": turns }))
            .map(|_| ())
            .map_err(|e| {
                self.last_command_error = Some(e.to_string());
                e.to_string()
            })?;
        self.sync_from_revision();
        Ok(())
    }

    /// Flip selected instances across `"x"` or `"y"` via `sch.instance.flip`.
    pub fn flip_selected_instances(&mut self, axis: &str) -> Result<(), String> {
        self.session
            .execute("sch.instance.flip", &json!({ "axis": axis }))
            .map(|_| ())
            .map_err(|e| {
                self.last_command_error = Some(e.to_string());
                e.to_string()
            })?;
        self.sync_from_revision();
        Ok(())
    }

    /// Update or insert a property via `sch.prop.set`.
    pub fn set_property(&mut self, target: Value, key: &str, value: &str) -> Result<(), String> {
        self.session
            .execute(
                "sch.prop.set",
                &json!({ "target": target, "key": key, "value": value }),
            )
            .map(|_| ())
            .map_err(|e| {
                self.last_command_error = Some(e.to_string());
                e.to_string()
            })?;
        self.sync_from_revision();
        Ok(())
    }

    /// Remove a property via `sch.prop.remove`.
    pub fn remove_property(&mut self, target: Value, key: &str) -> Result<(), String> {
        self.session
            .execute("sch.prop.remove", &json!({ "target": target, "key": key }))
            .map(|_| ())
            .map_err(|e| {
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
                self.generate_spice_preview();
                Ok(())
            }
            "sch.instance.rotate" => self.rotate_selected_instances(1),
            "sch.instance.flip" => self.flip_selected_instances("x"),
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

    /// Keep `inspector_prop_drafts` synchronized with the active single selection & revision.
    pub fn sync_inspector_drafts(&mut self) {
        let key = (self.session.revision(), self.session.selection.clone());
        if self.inspector_draft_key.as_ref() == Some(&key) {
            return;
        }
        self.inspector_draft_key = Some(key);
        self.inspector_prop_drafts.clear();

        let props = match (&self.session.document, &self.session.selection) {
            (Document::Schematic(sch), sel) if sel.len() == 1 => {
                if let Some(&idx) = sel.instances.first() {
                    sch.instances.get(idx).map(|i| &i.props)
                } else if let Some(&idx) = sel.wires.first() {
                    sch.wires.get(idx).map(|w| &w.props)
                } else {
                    None
                }
            }
            (Document::Symbol(sym), sel) if sel.len() == 1 => sel
                .pins
                .first()
                .and_then(|&idx| sym.pins.get(idx).map(|p| &p.props)),
            _ => None,
        };
        if let Some(p) = props {
            for (k, v) in p.iter() {
                self.inspector_prop_drafts
                    .insert(k.to_owned(), v.to_owned());
            }
        }
    }

    /// Re-query connectivity and open SPICE preview whenever `Session::revision()` changes.
    pub fn sync_from_revision(&mut self) {
        let rev = self.session.revision();
        if self.cached_revision == Some(rev) {
            return;
        }
        self.cached_revision = Some(rev);
        self.grid_spacing = self.session.grid_spacing;
        self.refresh_connectivity();
        if let Some(net_name) = self.selected_net.clone() {
            self.select_net(Some(net_name));
        }
        if self.show_spice_preview {
            self.generate_spice_preview();
        }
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
        if self.inspected_net.is_none() {
            self.selected_net = None;
        }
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
        self.sync_from_revision();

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
        let mut clicked_hit = None;
        let mut marquee_box = None;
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
                    &self.session.selection,
                    &mut self.marquee_anchor,
                );
                hovered_world = out.hovered_world;
                clicked_hit = out.clicked_hit;
                marquee_box = out.marquee_box;
                user_navigated = out.panned || out.zoomed;
                layout.register("canvas.viewport");
            });

        self.hovered_world = hovered_world;
        if user_navigated {
            self.refit_on_viewport_change = false;
        }
        if let Some((hit, shift)) = clicked_hit {
            self.select_hit(hit, shift);
        }
        if let Some((a, b, crossing, shift)) = marquee_box {
            self.select_box(a, b, crossing, shift);
        }
        layout.canvas_rect = Some(canvas_rect_captured);

        show_floating_ribbon(self, ctx, theme, canvas_rect_captured, layout);
        let left_w = show_browser_card(self, ctx, theme, canvas_rect_captured, layout);
        let right_w = show_inspector_card(self, ctx, theme, canvas_rect_captured, layout);
        show_bottom_nav_pill(self, ctx, theme, canvas_rect_captured, layout);
        show_spice_preview_card(self, ctx, theme, canvas_rect_captured, layout);
        show_command_palette(self, ctx, theme, canvas_rect_captured, layout);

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
        if ctx.input(|i| i.key_pressed(Key::Escape)) && self.command_palette_open {
            self.command_palette_open = false;
            self.command_palette_query.clear();
            return;
        }
        if ctx.wants_keyboard_input() {
            return;
        }

        let (
            cmd,
            shift,
            fit,
            grid,
            esc,
            zoom_in,
            zoom_out,
            search,
            rot,
            flip_x,
            flip_y,
            del,
            z,
            y,
            a,
        ) = ctx.input(|i| {
            (
                i.modifiers.command,
                i.modifiers.shift,
                i.key_pressed(Key::F),
                i.key_pressed(Key::G),
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals),
                i.key_pressed(Key::Minus),
                i.key_pressed(Key::S),
                i.key_pressed(Key::R),
                i.key_pressed(Key::X),
                i.key_pressed(Key::Y),
                i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace),
                i.key_pressed(Key::Z),
                i.key_pressed(Key::Y),
                i.key_pressed(Key::A),
            )
        });

        if self.view == AppView::Workspace && cmd {
            if z && shift {
                let _ = self.redo();
                return;
            }
            if z {
                let _ = self.undo();
                return;
            }
            if y {
                let _ = self.redo();
                return;
            }
            if a {
                self.select_all();
                return;
            }
        }

        if esc {
            if self.view == AppView::Workspace
                && (!self.session.selection.is_empty() || self.selected_net.is_some())
            {
                self.clear_selection();
                self.select_net(None);
            } else {
                self.view = match self.view {
                    AppView::Home => AppView::Workspace,
                    AppView::Workspace => AppView::Home,
                };
            }
            return;
        }

        if self.view == AppView::Workspace {
            if search {
                self.toggle_command_palette();
            }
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
            if rot && !self.session.selection.instances.is_empty() {
                let _ = self.rotate_selected_instances(1);
            }
            if flip_x && !self.session.selection.instances.is_empty() {
                let _ = self.flip_selected_instances("x");
            }
            if flip_y && !self.session.selection.instances.is_empty() {
                let _ = self.flip_selected_instances("y");
            }
            if del && !self.session.selection.is_empty() {
                let _ = self.delete_selection();
            }
        }
    }

    fn push_recent(&mut self, name: &str) {
        self.recent_docs.retain(|existing| existing != name);
        self.recent_docs.insert(0, name.to_owned());
        self.recent_docs.truncate(12);
    }
}
