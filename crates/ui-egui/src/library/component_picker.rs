// SPDX-License-Identifier: GPL-3.0-or-later
//! Floating searchable Component Picker (`Components [A]`) backed by `lib.list`,
//! `lib.search`, and `lib.inspect` with live `L1 render` vector preview and
//! editable pre-placement template parameter overrides.

use std::collections::{BTreeMap, BTreeSet};

use egui::{Align, Id, Layout, Rect, RichText, Stroke, TextEdit, Vec2};
use lunarschem_core::{Document, EmptyResolver, SymbolResolver};
use lunarschem_engine::{CatalogEntry, LibraryInfo};
use lunarschem_render::{Camera2d, LayerPalette, Scene2d, SceneOptions, ViewportRect};
use serde::Deserialize;
use serde_json::json;

use crate::app::LunarSchemUi;
use crate::app::tabs::TabSlot;
use crate::app::types::{ActiveTool, AppView, ShellLayoutSnapshot};
use crate::canvas::paint::{paint_item, to_color32};
use crate::components::overlay::Overlay;
use crate::components::search_box::SearchBox;
use crate::components::select_list::{ListRow, SelectList};
use crate::components::sheet::{Sheet, SheetStop};
use crate::components::status::empty_state;
use crate::components::text_access::AcceptSetValue;
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading};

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

impl LunarSchemUi {
    /// Open and focus the searchable Component Picker modal.
    pub fn open_component_picker(&mut self) {
        if self.session.document.as_schematic().is_none() || self.pending_tab_close.is_some() {
            return;
        }
        if self.canvas_window.is_some() {
            self.note_main_window_only("The component picker");
            return;
        }
        self.command_palette_open = false;
        self.command_palette_query.clear();
        self.view = AppView::Workspace;
        self.show_document_view();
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

    /// Replace the symbols that are in the project's folders and may not be loaded: the text
    /// of each file, by the name a sheet uses for it. The picker lists them.
    pub fn set_folder_symbols(&mut self, files: &BTreeMap<String, String>) {
        self.session.set_folder_symbols(files);
        self.component_picker.cached_catalog_key = None;
        self.component_picker.cached_inspect_key = None;
    }

    /// Forget the loaded symbols that `gone` picks, whose files were renamed or deleted, in
    /// every tab that has no part of them.
    pub fn forget_symbols(&mut self, gone: impl Fn(&str) -> bool) {
        self.edited_symbols.retain(|name, _| !gone(name));
        self.session.forget_symbols(&gone);
        for slot in &mut self.tabs {
            if let TabSlot::Inactive(tab) = slot {
                tab.session.forget_symbols(&gone);
            }
        }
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
        if self.place_tool.symbol != symbol_id {
            // Only the same part again is placed as the last one was turned.
            self.place_tool.rot = lunarschem_core::Rotation::default();
            self.place_tool.flip = false;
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
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.component_picker.open || ui_state.session.document.as_schematic().is_none() {
        return;
    }

    sync_catalog_cache(ui_state);
    if crate::shell::phone::is_phone(ctx) {
        show_phone_picker(ui_state, ctx, theme, canvas_rect, layout);
        return;
    }
    ensure_valid_selection(&mut ui_state.component_picker);
    sync_inspect_cache(ui_state);

    let width = (canvas_rect.width() - 32.0).clamp(320.0, 740.0);
    let height = (canvas_rect.height() - 96.0).clamp(300.0, 480.0);
    let mut close_requested = false;
    let mut place_symbol: Option<String> = None;
    let mut toggle_fav: Option<String> = None;
    let mut import_requested = false;
    let mut install_sky130_requested = false;
    let sky130_hint_needed = wants_sky130_pack_hint(ui_state);

    // A pinned picker stays open while parts are placed, so it leaves the
    // canvas usable: no backdrop, and clicks outside it do not close it.
    let overlay = Overlay::top_centre(Id::new("component_picker_modal"), canvas_rect, 54.0, width)
        .backdrop(!ui_state.component_picker.pinned)
        .show(ctx, theme, |ui| {
            ui.set_width(width);
            ui.set_height(height);

            // Top bar: Search + Import Library + Pin + Close.
            ui.horizontal(|ui| {
                let search_w = (width - 250.0).max(130.0);
                let search = SearchBox::new(&mut ui_state.component_picker.query)
                    .hint("Search components (res, nmos, sky130, opamp)...")
                    .width(search_w)
                    .focus_pending(&mut ui_state.component_picker.focus_search_pending)
                    .keep_text_on_escape()
                    .show(ui, theme);
                layout.register_rect("picker.search", search.response.rect);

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

            ui.separator();

            let body_h = (height - 54.0).max(200.0);
            ui.horizontal_top(|ui| {
                render_filter_column(ui, &mut ui_state.component_picker, theme, layout, body_h);
                ui.separator();
                render_list_column(
                    ui,
                    &mut ui_state.component_picker,
                    theme,
                    layout,
                    body_h,
                    &mut PickerListActions {
                        sky130_hint_needed,
                        install_sky130_requested: &mut install_sky130_requested,
                        toggle_fav: &mut toggle_fav,
                        place_symbol: &mut place_symbol,
                    },
                );
                ui.separator();
                render_preview_column(ui, ui_state, theme, layout, body_h, &mut place_symbol);
            });
        });

    layout.component_picker_rect = Some(overlay.rect);

    if let Some(fav_id) = toggle_fav {
        ui_state.component_picker.toggle_favorite(&fav_id);
        ui_state.component_picker.invalidate_cache();
    }
    if import_requested {
        ui_state.request_import_library_folder();
    }
    if install_sky130_requested {
        ui_state.request_install_pdk_pack("sky130-core");
    }
    if let Some(sym_id) = place_symbol {
        let overrides = ui_state.component_picker.build_placement_overrides();
        ui_state.activate_component_placement(&sym_id, &overrides);
    }
    if close_requested || overlay.clicked_outside {
        ui_state.close_component_picker();
    }
}

/// Height of a part row on the phone page.
const PHONE_ROW: f32 = 52.0;

/// On a phone the picker is a page over the whole screen: search, filter
/// chips, recently used parts first, then every part, one 52 pt row each.
/// A tap on a row arms Place with that part and goes back to the canvas.
fn show_phone_picker(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let bounds = crate::shell::phone::sheet_bounds(ctx, canvas_rect, ui_state.keyboard_inset);
    let mut picked: Option<String> = None;
    let mut toggle_fav: Option<String> = None;
    let armed =
        (ui_state.active_tool == ActiveTool::Place).then(|| ui_state.place_tool.symbol.clone());
    let sky130_hint_needed = wants_sky130_pack_hint(ui_state);
    let mut install_sky130_requested = false;
    let picker = &mut ui_state.component_picker;
    let shown = Sheet::new(Id::new("phone_part_picker"), bounds, "Parts")
        .initial(SheetStop::Full)
        .backdrop(true)
        .show(ctx, theme, |ui| {
            let search = SearchBox::new(&mut picker.query)
                .hint("Search parts")
                .focus_pending(&mut picker.focus_search_pending)
                .keep_text_on_escape()
                .show(ui, theme);
            layout.register_rect("picker.search", search.response.rect);
            ui.add_space(4.0);
            phone_quick_parts_strip(ui, armed.as_deref(), layout, &mut picked);
            ui.add_space(4.0);
            phone_filter_chips(ui, picker, layout);
            ui.add_space(4.0);
            if sky130_hint_needed {
                if ui
                    .button("Install optional SkyWater 130A Core Pack...")
                    .clicked()
                {
                    install_sky130_requested = true;
                }
                ui.add_space(4.0);
            }
            egui::ScrollArea::vertical()
                .id_salt("phone_picker_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let rows = phone_rows(picker);
                    if rows.is_empty() {
                        empty_state(
                            ui,
                            "No matching parts",
                            "Try another word or filter.",
                            theme,
                        );
                    }
                    let mut last_section = None;
                    for (section, entry) in rows {
                        if Some(section) != last_section {
                            ui.add_space(6.0);
                            ui.label(muted_caption(section, theme));
                            last_section = Some(section);
                        }
                        let fav = picker.favorites.contains(&entry.id);
                        let on = armed.as_deref() == Some(entry.id.as_str());
                        let (row, star) = phone_part_row(ui, &entry, on, fav, theme);
                        let slug = if section == RECENT { "recent." } else { "" };
                        layout.register_rect(format!("picker.item.{slug}{}", entry.id), row.rect);
                        layout.register_rect(format!("picker.fav.{slug}{}", entry.id), star.rect);
                        if star.clicked() {
                            toggle_fav = Some(entry.id.clone());
                        } else if row.clicked() {
                            picked = Some(entry.id.clone());
                        }
                    }
                    let visible = ui.clip_rect();
                    crate::shell::phone::keep_focused_field_in_view(ui, visible);
                });
        });
    layout.component_picker_rect = Some(shown.rect);
    layout.register_rect("picker.close", shown.close);
    if let Some(id) = toggle_fav {
        ui_state.component_picker.toggle_favorite(&id);
        ui_state.component_picker.invalidate_cache();
    }
    if install_sky130_requested {
        ui_state.request_install_pdk_pack("sky130-core");
    }
    if let Some(id) = picked {
        // A pick sets the part's own defaults; edit them in Properties once placed.
        ui_state.activate_component_placement(&id, &BTreeMap::new());
        ui_state.close_component_picker();
    } else if shown.closed {
        ui_state.close_component_picker();
    }
}

/// The section of recently used parts on the phone page.
const RECENT: &str = "Recently used";

/// The phone page's rows: recently used parts first when nothing is searched
/// or filtered, then the filter's results.
fn phone_rows(picker: &ComponentPickerState) -> Vec<(&'static str, CatalogEntry)> {
    let mut rows = Vec::new();
    let unfiltered = picker.query.trim().is_empty() && picker.filter == PickerFilter::All;
    if unfiltered {
        for id in &picker.recent {
            if let Some(entry) = picker.cached_items.iter().find(|e| &e.id == id) {
                rows.push((RECENT, entry.clone()));
            }
        }
    }
    let heading = if unfiltered { "All parts" } else { "Results" };
    rows.extend(picker.cached_items.iter().map(|e| (heading, e.clone())));
    rows
}

fn phone_quick_parts_strip(
    ui: &mut egui::Ui,
    armed: Option<&str>,
    layout: &mut ShellLayoutSnapshot,
    picked: &mut Option<String>,
) {
    const QUICK_PARTS: &[(&str, &str, &str)] = &[
        ("vsource", "V", "devices/vsource.sym"),
        ("gnd", "GND", "devices/gnd.sym"),
        ("vdd", "VDD", "devices/vdd.sym"),
        ("res", "R", "devices/res.sym"),
        ("capa", "C", "devices/capa.sym"),
        ("ind", "L", "devices/ind.sym"),
        ("diode", "D", "devices/diode.sym"),
        ("nmos", "NMOS", "devices/nmos.sym"),
        ("pmos", "PMOS", "devices/pmos.sym"),
        ("net", "Net", "devices/lab_pin.sym"),
    ];
    egui::ScrollArea::horizontal()
        .id_salt("phone_picker_quick_parts")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for &(slug, label, sym_id) in QUICK_PARTS {
                    let active = armed == Some(sym_id);
                    let btn = ui.selectable_label(active, label);
                    layout.register_rect(format!("picker.quick.{slug}"), btn.rect);
                    if btn.clicked() {
                        *picked = Some(sym_id.to_owned());
                    }
                }
            });
        });
}

/// A row of chips for the filters, scrolled sideways.
fn phone_filter_chips(
    ui: &mut egui::Ui,
    picker: &mut ComponentPickerState,
    layout: &mut ShellLayoutSnapshot,
) {
    let mut chips = vec![
        (
            PickerFilter::All,
            "All".to_owned(),
            "picker.filter.all".to_owned(),
        ),
        (
            PickerFilter::Recent,
            format!("Recent ({})", picker.recent.len()),
            "picker.filter.recent".to_owned(),
        ),
        (
            PickerFilter::Favorites,
            format!("Favorites ({})", picker.favorites.len()),
            "picker.filter.favorites".to_owned(),
        ),
    ];
    chips.extend(picker.cached_categories.iter().map(|cat| {
        (
            PickerFilter::Category(cat.clone()),
            cat.clone(),
            format!("picker.filter.cat.{cat}"),
        )
    }));
    chips.extend(picker.cached_libraries.iter().map(|lib| {
        (
            PickerFilter::Library(lib.name.clone()),
            lib.name.clone(),
            format!("picker.filter.lib.{}", lib.name),
        )
    }));
    egui::ScrollArea::horizontal()
        .id_salt("phone_picker_chips")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (filter, label, id) in chips {
                    let chip = ui.selectable_label(picker.filter == filter, label);
                    layout.register_rect(id, chip.rect);
                    if chip.clicked() {
                        picker.filter = filter;
                    }
                }
            });
        });
}

/// One part row: name, then category and library, with a star at the end.
/// Returns the row and the star.
fn phone_part_row(
    ui: &mut egui::Ui,
    entry: &CatalogEntry,
    on: bool,
    favorite: bool,
    theme: &UiTheme,
) -> (egui::Response, egui::Response) {
    let width = ui.available_width().max(120.0);
    let (rect, row) = ui.allocate_exact_size(Vec2::new(width, PHONE_ROW), egui::Sense::click());
    let star_rect = Rect::from_min_max(egui::pos2(rect.right() - PHONE_ROW, rect.top()), rect.max);
    let star = ui.interact(star_rect, row.id.with("star"), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        let fill = if on {
            Some(visuals.selection.bg_fill)
        } else if row.hovered() || row.is_pointer_button_down_on() {
            Some(visuals.widgets.hovered.weak_bg_fill)
        } else {
            None
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, 6.0, fill);
        }
        let painter = ui.painter_at(rect);
        let text = visuals.text_color();
        let body = egui::TextStyle::Body.resolve(ui.style());
        let small = egui::TextStyle::Small.resolve(ui.style());
        painter.text(
            rect.left_center() + Vec2::new(10.0, -9.0),
            egui::Align2::LEFT_CENTER,
            &entry.name,
            body,
            text,
        );
        let detail = if entry.library.is_empty() {
            entry.category.clone()
        } else {
            format!("{} · {}", entry.category, entry.library)
        };
        painter.text(
            rect.left_center() + Vec2::new(10.0, 11.0),
            egui::Align2::LEFT_CENTER,
            detail,
            small,
            theme.text_muted,
        );
        let (mark, colour) = if favorite {
            ("★", theme.accent)
        } else {
            ("☆", theme.text_muted)
        };
        painter.text(
            star_rect.center(),
            egui::Align2::CENTER_CENTER,
            mark,
            egui::TextStyle::Body.resolve(ui.style()),
            colour,
        );
    }
    (row, star)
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
                    let fixed = [
                        (
                            PickerFilter::All,
                            "All".to_owned(),
                            "picker.filter.all".to_owned(),
                        ),
                        (
                            PickerFilter::Favorites,
                            format!("Favorites ({})", picker.favorites.len()),
                            "picker.filter.favorites".to_owned(),
                        ),
                        (
                            PickerFilter::Recent,
                            format!("Recent ({})", picker.recent.len()),
                            "picker.filter.recent".to_owned(),
                        ),
                    ];
                    filter_list(ui, picker, theme, layout, &fixed);

                    ui.add_space(6.0);
                    ui.label(section_heading("Categories", theme));
                    let cats: Vec<_> = picker
                        .cached_categories
                        .iter()
                        .map(|cat| {
                            (
                                PickerFilter::Category(cat.clone()),
                                cat.clone(),
                                format!("picker.filter.cat.{cat}"),
                            )
                        })
                        .collect();
                    filter_list(ui, picker, theme, layout, &cats);

                    ui.add_space(6.0);
                    ui.label(section_heading("Libraries", theme));
                    let libs: Vec<_> = picker
                        .cached_libraries
                        .iter()
                        .map(|lib| {
                            (
                                PickerFilter::Library(lib.name.clone()),
                                format!("{} ({})", lib.name, lib.symbol_count),
                                format!("picker.filter.lib.{}", lib.name),
                            )
                        })
                        .collect();
                    filter_list(ui, picker, theme, layout, &libs);
                });
        },
    );
}

/// One group of filters; picking a row sets the picker's filter.
fn filter_list(
    ui: &mut egui::Ui,
    picker: &mut ComponentPickerState,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    filters: &[(PickerFilter, String, String)],
) {
    let rows: Vec<ListRow<'_>> = filters
        .iter()
        .map(|(_, label, _)| ListRow::new(label))
        .collect();
    let current = filters.iter().position(|(f, _, _)| *f == picker.filter);
    let list = SelectList::new(current).show(ui, theme, &rows, |_, _| {});
    if let Some((filter, _, _)) = list.selected.and_then(|i| filters.get(i)) {
        picker.filter = filter.clone();
    }
    for ((_, _, id), resp) in filters.iter().zip(&list.rows) {
        layout.register_rect(id.clone(), resp.rect);
    }
}

fn wants_sky130_pack_hint(ui_state: &LunarSchemUi) -> bool {
    if ui_state.is_pdk_pack_installed("sky130-core") {
        return false;
    }
    let q = ui_state.component_picker.query.trim().to_ascii_lowercase();
    q.contains("sky130") || q.contains("nfet_01v8") || q.contains("pfet_01v8")
}

struct PickerListActions<'a> {
    sky130_hint_needed: bool,
    install_sky130_requested: &'a mut bool,
    toggle_fav: &'a mut Option<String>,
    place_symbol: &'a mut Option<String>,
}

fn render_list_column(
    ui: &mut egui::Ui,
    picker: &mut ComponentPickerState,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    body_h: f32,
    actions: &mut PickerListActions<'_>,
) {
    let PickerListActions {
        sky130_hint_needed,
        install_sky130_requested,
        toggle_fav,
        place_symbol,
    } = actions;
    ui.allocate_ui_with_layout(
        Vec2::new(220.0, body_h),
        Layout::top_down(Align::LEFT),
        |ui| {
            ui.label(section_heading(
                format!("Results ({})", picker.cached_items.len()),
                theme,
            ));
            if *sky130_hint_needed {
                if ui
                    .button("Install SkyWater 130A Pack...")
                    .on_hover_text("Download optional Apache-2.0 sky130_fd_pr symbols & models")
                    .clicked()
                {
                    **install_sky130_requested = true;
                }
                ui.add_space(4.0);
            }
            egui::ScrollArea::vertical()
                .id_salt("picker_items_scroll")
                .max_height((body_h - 28.0).max(100.0))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if picker.cached_items.is_empty() {
                        empty_state(
                            ui,
                            "No matching components",
                            "Try another word or filter.",
                            theme,
                        );
                        return;
                    }
                    let labels: Vec<String> = picker
                        .cached_items
                        .iter()
                        .map(|e| format!("{}  [{}]", e.name, e.category))
                        .collect();
                    let rows: Vec<ListRow<'_>> = labels.iter().map(|l| ListRow::new(l)).collect();
                    let current = picker
                        .selected_id
                        .as_deref()
                        .and_then(|id| picker.cached_items.iter().position(|e| e.id == id));
                    let items = &picker.cached_items;
                    let favorites = &picker.favorites;
                    let list = SelectList::new(current).keyboard(true).show(
                        ui,
                        theme,
                        &rows,
                        |ui, index| {
                            let Some(entry) = items.get(index) else {
                                return;
                            };
                            let is_fav = favorites.contains(&entry.id);
                            let (star_label, star_color) = if is_fav {
                                ("★", theme.accent)
                            } else {
                                ("☆", theme.text_muted)
                            };
                            let fav_resp = ui
                                .button(RichText::new(star_label).color(star_color))
                                .on_hover_text("Toggle favorite");
                            if fav_resp.clicked() {
                                **toggle_fav = Some(entry.id.clone());
                            }
                            layout.register_rect(format!("picker.fav.{}", entry.id), fav_resp.rect);
                        },
                    );
                    for (entry, resp) in picker.cached_items.iter().zip(&list.rows) {
                        layout.register_rect(format!("picker.item.{}", entry.id), resp.rect);
                    }
                    if let Some(entry) = list.selected.and_then(|i| picker.cached_items.get(i)) {
                        picker.selected_id = Some(entry.id.clone());
                    }
                    if let Some(entry) = list.activated.and_then(|i| picker.cached_items.get(i)) {
                        picker.selected_id = Some(entry.id.clone());
                        **place_symbol = Some(entry.id.clone());
                    }
                });
        },
    );
}

fn render_preview_column(
    ui: &mut egui::Ui,
    ui_state: &mut LunarSchemUi,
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
                ui.label(muted_caption(
                    "Select a component to inspect & place.",
                    theme,
                ));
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
                        ..SceneOptions::default()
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
                ui.label(section_heading(&inspect.name, theme));
                ui.label(muted_caption(
                    format!("{} · {}", inspect.library, inspect.library_kind),
                    theme,
                ));
            });
            if !inspect.description.is_empty() {
                ui.label(muted_caption(&inspect.description, theme));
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
                ui.label(muted_caption(
                    format!("Pins ({}): {}", inspect.pins.len(), pin_names.join(", ")),
                    theme,
                ));
            }

            ui.separator();
            ui.label(section_heading("Pre-placement Parameters", theme));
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
                                ui.label(RichText::new(label).color(theme.text_muted));
                                let resp = ui
                                    .add(
                                        TextEdit::singleline(val)
                                            .margin(crate::style::INPUT_MARGIN)
                                            .desired_width((preview_w - 110.0).max(80.0)),
                                    )
                                    .accept_set_value(ui, val);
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

fn sync_catalog_cache(ui_state: &mut LunarSchemUi) {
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
        let picker = &mut ui_state.component_picker;
        // While somebody types, the best match is the one Enter places, not a part that
        // was chosen for fewer letters and still matches further down.
        let typed = picker
            .cached_catalog_key
            .as_ref()
            .is_some_and(|(_, before, _)| *before != key.1);
        if typed && !key.1.is_empty() {
            picker.selected_id = filtered.first().map(|e| e.id.clone());
        }
        picker.cached_items = filtered;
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

fn sync_inspect_cache(ui_state: &mut LunarSchemUi) {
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
