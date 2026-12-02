// SPDX-License-Identifier: GPL-3.0-or-later
//! Floating searchable Component Picker (`Components [A]`) backed by `lib.list`,
//! `lib.search`, and `lib.inspect` with live `L1 render` vector preview and
//! editable pre-placement template parameter overrides.

use std::collections::{BTreeMap, BTreeSet};

use egui::{Align, Area, Id, Key, Layout, Order, Pos2, Rect, RichText, Stroke, TextEdit, Vec2};
use ferroschem_core::{Document, EmptyResolver, SymbolResolver};
use ferroschem_engine::{CatalogEntry, LibraryInfo};
use ferroschem_render::{Camera2d, LayerPalette, Scene2d, SceneOptions, ViewportRect};
use serde::Deserialize;
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::canvas_paint::{paint_item, to_color32};
use crate::icons::{IconId, icon_button, paint_icon};
use crate::theme::UiTheme;
use crate::types::{ActiveTool, AppView, ShellLayoutSnapshot};

const MAX_RECENT_COMPONENTS: usize = 12;

/// Active sidebar filter inside [`ComponentPickerState`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PickerFilter {
    #[default]
    All,
    Favorites,
    Recent,
    Category(String),
    Library(String),
}

#[derive(Debug, Clone, Deserialize)]
struct PinSummaryDto {
    name: String,
    dir: String,
}

#[derive(Debug, Clone)]
struct InspectSummary {
    id: String,
    name: String,
    library: String,
    library_kind: String,
    description: String,
    format: Option<String>,
    pins: Vec<PinSummaryDto>,
}

/// Persistent UI state for the floating Component Picker modal (`[A]`).
#[derive(Debug, Clone, Default)]
pub struct ComponentPickerState {
    pub open: bool,
    pub focus_search_pending: bool,
    pub pinned: bool,
    pub query: String,
    pub filter: PickerFilter,
    pub selected_id: Option<String>,
    pub favorites: BTreeSet<String>,
    pub recent: Vec<String>,
    pub param_drafts: BTreeMap<String, String>,
    param_defaults: BTreeMap<String, String>,
    cached_catalog_key: Option<(u64, String, PickerFilter)>,
    cached_libraries: Vec<LibraryInfo>,
    cached_categories: Vec<String>,
    cached_items: Vec<CatalogEntry>,
    cached_inspect_key: Option<(u64, String)>,
    cached_inspect: Option<InspectSummary>,
}

impl ComponentPickerState {
    /// Toggle a component's membership in `favorites`.
    pub fn toggle_favorite(&mut self, id: &str) {
        if !self.favorites.remove(id) {
            self.favorites.insert(id.to_owned());
        }
    }

    /// Record a placed component at the front of `recent` (MRU, max 12).
    pub fn record_recent(&mut self, id: &str) {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return;
        }
        self.recent.retain(|item| item != trimmed);
        self.recent.insert(0, trimmed.to_owned());
        self.recent.truncate(MAX_RECENT_COMPONENTS);
    }

    /// Replace `favorites` from persisted preferences.
    pub fn set_favorites(&mut self, favs: Vec<String>) {
        self.favorites = favs
            .into_iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
    }

    /// Force cached catalog and inspection payloads to re-query on the next frame.
    pub fn invalidate_cache(&mut self) {
        self.cached_catalog_key = None;
        self.cached_inspect_key = None;
    }

    fn build_placement_overrides(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for (k, draft) in &self.param_drafts {
            let default_val = self.param_defaults.get(k).map(String::as_str).unwrap_or("");
            if k == "name" {
                let trimmed = draft.trim();
                if !trimmed.is_empty() && trimmed != default_val {
                    out.insert(k.clone(), trimmed.to_owned());
                }
            } else if draft != default_val {
                out.insert(k.clone(), draft.clone());
            }
        }
        out
    }
}

impl FerroSchemUi {
    /// Open and focus the searchable Component Picker modal.
    pub fn open_component_picker(&mut self) {
        if self.session.document.as_schematic().is_none() {
            return;
        }
        self.view = AppView::Workspace;
        self.component_picker.open = true;
        self.component_picker.focus_search_pending = true;
        if self.component_picker.selected_id.is_none() && !self.place_tool.symbol.is_empty() {
            self.component_picker.selected_id = Some(self.place_tool.symbol.clone());
        }
    }

    /// Close the searchable Component Picker modal without canceling active placement.
    pub fn close_component_picker(&mut self) {
        self.component_picker.open = false;
        self.component_picker.focus_search_pending = false;
    }

    /// Arm [`ActiveTool::Place`] for `symbol_id` with optional pre-placement property overrides.
    pub fn activate_component_placement(
        &mut self,
        symbol_id: &str,
        overrides: &BTreeMap<String, String>,
    ) {
        if self.session.document.as_schematic().is_none() || symbol_id.trim().is_empty() {
            return;
        }
        self.place_tool.symbol = symbol_id.to_owned();
        self.place_tool.prop_overrides = overrides.clone();
        self.set_tool(ActiveTool::Place);
        self.component_picker.record_recent(symbol_id);
        if !self.component_picker.pinned {
            self.close_component_picker();
        }
    }
}

/// Render the floating searchable Component Picker modal when `ui_state.component_picker.open` is true.
pub fn show_component_picker(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.component_picker.open || ui_state.session.document.as_schematic().is_none() {
        return;
    }

    sync_catalog_cache(ui_state);
    ensure_valid_selection(&mut ui_state.component_picker);
    sync_inspect_cache(ui_state);

    let width = (canvas_rect.width() - 32.0).clamp(320.0, 740.0);
    let height = (canvas_rect.height() - 96.0).clamp(300.0, 480.0);
    let pos = Pos2::new(
        canvas_rect.center().x - width * 0.5,
        canvas_rect.top() + 54.0,
    );

    let mut close_requested = false;
    let mut place_symbol: Option<String> = None;
    let mut toggle_fav: Option<String> = None;
    let mut import_requested = false;

    let area_resp = Area::new(Id::new("component_picker_modal"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            theme.card_frame().show(ui, |ui| {
                ui.set_width(width);
                ui.set_height(height);

                // Top bar: Search + Import Library + Pin + Close.
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
                    paint_icon(ui.painter(), icon_rect, IconId::Search, theme.accent);
                    let search_w = (width - 245.0).max(120.0);
                    let search_resp = ui.add(
                        TextEdit::singleline(&mut ui_state.component_picker.query)
                            .hint_text("Search components (res, nmos, sky130, opamp)...")
                            .desired_width(search_w),
                    );
                    if ui_state.component_picker.focus_search_pending {
                        search_resp.request_focus();
                        ui_state.component_picker.focus_search_pending = false;
                    }
                    layout.register_rect("picker.search", search_resp.rect);

                    let import_resp = ui
                        .button("Import Library...")
                        .on_hover_text("Import a symbol or PDK folder");
                    if import_resp.clicked() {
                        import_requested = true;
                    }
                    layout.register_rect("picker.import_library", import_resp.rect);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close_resp =
                            icon_button(ui, IconId::Close, "Close [Esc]", theme.text_muted, true);
                        if close_resp.clicked() {
                            close_requested = true;
                        }
                        layout.register_rect("picker.close", close_resp.rect);

                        let pin_resp = ui
                            .selectable_label(ui_state.component_picker.pinned, "Pin")
                            .on_hover_text("Keep Component Picker open after selecting Place");
                        if pin_resp.clicked() {
                            ui_state.component_picker.pinned = !ui_state.component_picker.pinned;
                        }
                        layout.register_rect("picker.pin", pin_resp.rect);
                    });
                });

                handle_picker_keyboard(ui, &mut ui_state.component_picker, &mut place_symbol);
                ui.separator();

                let body_h = (height - 46.0).max(200.0);
                ui.horizontal_top(|ui| {
                    render_filter_column(ui, &mut ui_state.component_picker, theme, layout, body_h);
                    ui.separator();
                    render_list_column(
                        ui,
                        &mut ui_state.component_picker,
                        theme,
                        layout,
                        body_h,
                        &mut toggle_fav,
                        &mut place_symbol,
                    );
                    ui.separator();
                    render_preview_column(ui, ui_state, theme, layout, body_h, &mut place_symbol);
                });
            });
        });

    layout.component_picker_rect = Some(area_resp.response.rect);

    if let Some(fav_id) = toggle_fav {
        ui_state.component_picker.toggle_favorite(&fav_id);
        ui_state.component_picker.invalidate_cache();
    }
    if import_requested {
        ui_state.request_import_library_folder();
    }
    if let Some(sym_id) = place_symbol {
        let overrides = ui_state.component_picker.build_placement_overrides();
        ui_state.activate_component_placement(&sym_id, &overrides);
    }
    if close_requested {
        ui_state.close_component_picker();
    }
}

fn handle_picker_keyboard(
    ui: &egui::Ui,
    picker: &mut ComponentPickerState,
    place_symbol: &mut Option<String>,
) {
    let down = ui.input(|i| i.key_pressed(Key::ArrowDown));
    let up = ui.input(|i| i.key_pressed(Key::ArrowUp));
    let enter = ui.input(|i| i.key_pressed(Key::Enter));

    if (down || up) && !picker.cached_items.is_empty() {
        let cur = picker
            .selected_id
            .as_deref()
            .and_then(|id| picker.cached_items.iter().position(|e| e.id == id))
            .unwrap_or(0);
        let next = if down {
            (cur + 1).min(picker.cached_items.len().saturating_sub(1))
        } else {
            cur.saturating_sub(1)
        };
        if let Some(item) = picker.cached_items.get(next) {
            picker.selected_id = Some(item.id.clone());
        }
    }
    if enter && let Some(id) = picker.selected_id.clone() {
        *place_symbol = Some(id);
    }
}

fn render_filter_column(
    ui: &mut egui::Ui,
    picker: &mut ComponentPickerState,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    body_h: f32,
) {
    ui.allocate_ui_with_layout(
        Vec2::new(142.0, body_h),
        Layout::top_down(Align::LEFT),
        |ui| {
            egui::ScrollArea::vertical()
                .id_salt("picker_filters_scroll")
                .max_height(body_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let all_resp = ui.selectable_label(picker.filter == PickerFilter::All, "All");
                    if all_resp.clicked() {
                        picker.filter = PickerFilter::All;
                    }
                    layout.register_rect("picker.filter.all", all_resp.rect);

                    let fav_label = format!("Favorites ({})", picker.favorites.len());
                    let fav_resp =
                        ui.selectable_label(picker.filter == PickerFilter::Favorites, fav_label);
                    if fav_resp.clicked() {
                        picker.filter = PickerFilter::Favorites;
                    }
                    layout.register_rect("picker.filter.favorites", fav_resp.rect);

                    let rec_label = format!("Recent ({})", picker.recent.len());
                    let rec_resp =
                        ui.selectable_label(picker.filter == PickerFilter::Recent, rec_label);
                    if rec_resp.clicked() {
                        picker.filter = PickerFilter::Recent;
                    }
                    layout.register_rect("picker.filter.recent", rec_resp.rect);

                    ui.add_space(6.0);
                    ui.label(RichText::new("Categories").small().color(theme.text_muted));
                    for cat in picker.cached_categories.clone() {
                        let active = picker.filter == PickerFilter::Category(cat.clone());
                        let resp = ui.selectable_label(active, &cat);
                        if resp.clicked() {
                            picker.filter = PickerFilter::Category(cat.clone());
                        }
                        layout.register_rect(format!("picker.filter.cat.{cat}"), resp.rect);
                    }

                    ui.add_space(6.0);
                    ui.label(RichText::new("Libraries").small().color(theme.text_muted));
                    for lib in picker.cached_libraries.clone() {
                        let active = picker.filter == PickerFilter::Library(lib.name.clone());
                        let label = format!("{} ({})", lib.name, lib.symbol_count);
                        let resp = ui.selectable_label(active, label);
                        if resp.clicked() {
                            picker.filter = PickerFilter::Library(lib.name.clone());
                        }
                        layout.register_rect(format!("picker.filter.lib.{}", lib.name), resp.rect);
                    }
                });
        },
    );
}

fn render_list_column(
    ui: &mut egui::Ui,
    picker: &mut ComponentPickerState,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    body_h: f32,
    toggle_fav: &mut Option<String>,
    place_symbol: &mut Option<String>,
) {
    ui.allocate_ui_with_layout(
        Vec2::new(220.0, body_h),
        Layout::top_down(Align::LEFT),
        |ui| {
            ui.label(
                RichText::new(format!("Results ({})", picker.cached_items.len()))
                    .small()
                    .color(theme.text_muted),
            );
            egui::ScrollArea::vertical()
                .id_salt("picker_items_scroll")
                .max_height((body_h - 22.0).max(100.0))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if picker.cached_items.is_empty() {
                        ui.label(
                            RichText::new("No matching components.")
                                .small()
                                .color(theme.text_muted),
                        );
                        return;
                    }
                    for entry in &picker.cached_items {
                        let selected = picker.selected_id.as_deref() == Some(entry.id.as_str());
                        let is_fav = picker.favorites.contains(&entry.id);
                        ui.horizontal(|ui| {
                            let star_label = if is_fav { "★" } else { "☆" };
                            let star_color = if is_fav {
                                theme.accent
                            } else {
                                theme.text_muted
                            };
                            let fav_resp = ui
                                .button(RichText::new(star_label).color(star_color))
                                .on_hover_text("Toggle favorite");
                            if fav_resp.clicked() {
                                *toggle_fav = Some(entry.id.clone());
                            }
                            layout.register_rect(format!("picker.fav.{}", entry.id), fav_resp.rect);

                            let row_resp = ui.selectable_label(
                                selected,
                                format!("{}  [{}]", entry.name, entry.category),
                            );
                            if row_resp.clicked() {
                                picker.selected_id = Some(entry.id.clone());
                            }
                            if row_resp.double_clicked() {
                                picker.selected_id = Some(entry.id.clone());
                                *place_symbol = Some(entry.id.clone());
                            }
                            layout
                                .register_rect(format!("picker.item.{}", entry.id), row_resp.rect);
                        });
                    }
                });
        },
    );
}

fn render_preview_column(
    ui: &mut egui::Ui,
    ui_state: &mut FerroSchemUi,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    body_h: f32,
    place_symbol: &mut Option<String>,
) {
    let preview_w = ui.available_width().max(180.0);
    ui.allocate_ui_with_layout(
        Vec2::new(preview_w, body_h),
        Layout::top_down(Align::LEFT),
        |ui| {
            let Some(inspect) = ui_state.component_picker.cached_inspect.clone() else {
                ui.label(
                    RichText::new("Select a component to inspect & place.")
                        .small()
                        .color(theme.text_muted),
                );
                return;
            };

            // Live L1 vector symbol preview rendered via Scene2d + paint_item.
            let (preview_rect, _) =
                ui.allocate_exact_size(Vec2::new(preview_w, 128.0), egui::Sense::hover());
            let palette = LayerPalette::from_preset(ui_state.palette_preset);
            ui.painter().rect(
                preview_rect,
                4.0,
                to_color32(palette.background),
                Stroke::new(1.0_f32, theme.border_subtle),
                egui::StrokeKind::Inside,
            );
            let resolver = ui_state.session.resolver();
            if let Some(sym) = resolver.resolve_symbol(&inspect.id) {
                let doc = Document::Symbol(sym.clone());
                let scene = Scene2d::from_document_with_resolver(
                    &doc,
                    &palette,
                    &SceneOptions {
                        show_hidden_text: false,
                        show_pins: true,
                    },
                    &EmptyResolver,
                    None,
                    "",
                );
                if let Some(bounds) = scene.bounds {
                    let mut cam = Camera2d::default();
                    let vp = ViewportRect::new(
                        f64::from(preview_rect.left()),
                        f64::from(preview_rect.top()),
                        f64::from(preview_rect.width().max(1.0)),
                        f64::from(preview_rect.height().max(1.0)),
                    );
                    if let Some(vp) = vp {
                        cam.fit_to_bounds(&bounds, vp, 16.0);
                        let clipped = ui.painter_at(preview_rect);
                        for item in &scene.items {
                            paint_item(&clipped, item, &cam);
                        }
                    }
                }
            }
            layout.register_rect("picker.preview", preview_rect);

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&inspect.name).strong());
                ui.label(
                    RichText::new(format!("{} · {}", inspect.library, inspect.library_kind))
                        .small()
                        .color(theme.text_muted),
                );
            });
            if !inspect.description.is_empty() {
                ui.label(
                    RichText::new(&inspect.description)
                        .small()
                        .color(theme.text_muted),
                );
            }
            if let Some(fmt) = &inspect.format {
                ui.label(
                    RichText::new(format!("SPICE: {fmt}"))
                        .small()
                        .monospace()
                        .color(theme.text_muted),
                );
            }
            if !inspect.pins.is_empty() {
                let pin_names: Vec<String> = inspect
                    .pins
                    .iter()
                    .map(|p| format!("{} ({})", p.name, p.dir))
                    .collect();
                ui.label(
                    RichText::new(format!(
                        "Pins ({}): {}",
                        inspect.pins.len(),
                        pin_names.join(", ")
                    ))
                    .small()
                    .color(theme.text_muted),
                );
            }

            ui.separator();
            ui.label(RichText::new("Pre-placement Parameters").small().strong());
            let param_h = (body_h - 280.0).max(56.0);
            egui::ScrollArea::vertical()
                .id_salt("picker_params_scroll")
                .max_height(param_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let keys: Vec<String> = ui_state
                        .component_picker
                        .param_drafts
                        .keys()
                        .cloned()
                        .collect();
                    for key in keys {
                        if let Some(val) = ui_state.component_picker.param_drafts.get_mut(&key) {
                            ui.horizontal(|ui| {
                                let label = if key == "name" {
                                    "name (auto)".to_owned()
                                } else {
                                    key.clone()
                                };
                                ui.label(RichText::new(label).small().color(theme.text_muted));
                                let resp = ui.add(
                                    TextEdit::singleline(val)
                                        .desired_width((preview_w - 110.0).max(80.0)),
                                );
                                layout.register_rect(format!("picker.param.{key}"), resp.rect);
                            });
                        }
                    }
                });

            ui.add_space(4.0);
            let place_btn = ui.button(RichText::new("Place [Enter]").strong().color(theme.accent));
            if place_btn.clicked() {
                *place_symbol = Some(inspect.id);
            }
            layout.register_rect("picker.place", place_btn.rect);
        },
    );
}

fn sync_catalog_cache(ui_state: &mut FerroSchemUi) {
    let rev = ui_state.session.revision();
    let key = (
        rev,
        ui_state.component_picker.query.trim().to_owned(),
        ui_state.component_picker.filter.clone(),
    );
    if ui_state.component_picker.cached_catalog_key.as_ref() == Some(&key) {
        return;
    }

    if let Ok(list_val) = ui_state
        .session
        .execute("lib.list", &json!({ "limit": 1000 }))
    {
        ui_state.component_picker.cached_libraries =
            serde_json::from_value(list_val["libraries"].clone()).unwrap_or_default();
        ui_state.component_picker.cached_categories =
            serde_json::from_value(list_val["categories"].clone()).unwrap_or_default();

        let all_items: Vec<CatalogEntry> =
            serde_json::from_value(list_val["items"].clone()).unwrap_or_default();
        let query = key.1.as_str();
        let searched: Vec<CatalogEntry> = if query.is_empty() {
            all_items
        } else {
            ui_state
                .session
                .execute("lib.search", &json!({ "query": query, "limit": 200 }))
                .ok()
                .and_then(|v| serde_json::from_value::<Vec<CatalogEntry>>(v["items"].clone()).ok())
                .unwrap_or_default()
        };

        let filtered = match &key.2 {
            PickerFilter::All => searched,
            PickerFilter::Favorites => searched
                .into_iter()
                .filter(|e| ui_state.component_picker.favorites.contains(&e.id))
                .collect(),
            PickerFilter::Recent => {
                let mut by_id: BTreeMap<String, CatalogEntry> =
                    searched.into_iter().map(|e| (e.id.clone(), e)).collect();
                let mut ordered = Vec::new();
                for rec_id in &ui_state.component_picker.recent {
                    if let Some(entry) = by_id.remove(rec_id) {
                        ordered.push(entry);
                    }
                }
                ordered
            }
            PickerFilter::Category(cat) => searched
                .into_iter()
                .filter(|e| e.category.eq_ignore_ascii_case(cat))
                .collect(),
            PickerFilter::Library(lib) => searched
                .into_iter()
                .filter(|e| e.library.eq_ignore_ascii_case(lib))
                .collect(),
        };
        ui_state.component_picker.cached_items = filtered;
    }
    ui_state.component_picker.cached_catalog_key = Some(key);
}

fn ensure_valid_selection(picker: &mut ComponentPickerState) {
    let selected_valid = picker
        .selected_id
        .as_deref()
        .is_some_and(|id| picker.cached_items.iter().any(|e| e.id == id));
    if !selected_valid {
        picker.selected_id = picker.cached_items.first().map(|e| e.id.clone());
    }
}

fn sync_inspect_cache(ui_state: &mut FerroSchemUi) {
    let Some(sel_id) = ui_state.component_picker.selected_id.clone() else {
        ui_state.component_picker.cached_inspect = None;
        ui_state.component_picker.cached_inspect_key = None;
        ui_state.component_picker.param_drafts.clear();
        ui_state.component_picker.param_defaults.clear();
        return;
    };
    let key = (ui_state.session.revision(), sel_id.clone());
    if ui_state.component_picker.cached_inspect_key.as_ref() == Some(&key) {
        return;
    }

    if let Ok(val) = ui_state
        .session
        .execute("lib.inspect", &json!({ "id": sel_id }))
    {
        let defaults: BTreeMap<String, String> =
            serde_json::from_value(val["template_defaults"].clone()).unwrap_or_default();
        let pins: Vec<PinSummaryDto> =
            serde_json::from_value(val["pins"].clone()).unwrap_or_default();
        let summary = InspectSummary {
            id: val["id"].as_str().unwrap_or(&sel_id).to_owned(),
            name: val["name"].as_str().unwrap_or(&sel_id).to_owned(),
            library: val["library"].as_str().unwrap_or("").to_owned(),
            library_kind: val["library_kind"].as_str().unwrap_or("").to_owned(),
            description: val["description"].as_str().unwrap_or("").to_owned(),
            format: val["format"].as_str().map(str::to_owned),
            pins,
        };
        let symbol_changed = ui_state
            .component_picker
            .cached_inspect
            .as_ref()
            .is_none_or(|prev| prev.id != summary.id);
        if symbol_changed {
            ui_state.component_picker.param_defaults = defaults.clone();
            ui_state.component_picker.param_drafts = defaults;
        }
        ui_state.component_picker.cached_inspect = Some(summary);
    }
    ui_state.component_picker.cached_inspect_key = Some(key);
}
