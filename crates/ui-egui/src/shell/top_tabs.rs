// SPDX-License-Identifier: GPL-3.0-or-later
//! The top bar tab strip: document tabs, file tabs, then panel tabs, in one scrolling
//! row, with New Tab kept at its right end. The mouse wheel scrolls the row,
//! and once the tabs no longer fit, a dropdown beside New Tab lists them all.
//! On a phone the same tabs sit in that dropdown only, since a strip that
//! scrolls sideways is hard to use with a finger.
//!
//! A document tab's menu closes it, the others, those to its left or right,
//! the saved ones or all, and copies its path.

use egui::{Align, Layout, Ui, Vec2};

use crate::app::document_panels::document_bound;
use crate::app::file_tabs::FileTab;
use crate::app::tab_close::TabCloseScope;
use crate::app::tabs::TabSummary;
use crate::app::types::{HostRuntimeKind, ShellLayoutSnapshot, primary_mod_label};
use crate::app::{AppView, LunarSchemUi};
use crate::components::menu::{dropdown_max_height, mark_menu_open};
use crate::components::panel::{PanelId, PanelLayout, PanelPlacement, spec as panel_spec};
use crate::style::icons::{IconId, icon_button, icon_label_button, paint_icon};
use crate::style::theme::UiTheme;

/// Width of the New Tab button.
const NEW_TAB_WIDTH: f32 = 22.0;
/// The phone's tab list is never narrower than this.
const LIST_MIN_WIDTH: f32 = 160.0;
/// The list never takes more than this, nor three quarters of the screen.
const LIST_MAX_WIDTH: f32 = 300.0;
/// Room the tabs keep even when the bar has none to give.
const TABS_FLOOR: f32 = 48.0;

/// Draw the tab strip into `width` points of the top bar.
pub(crate) fn show_tab_strip(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    width: f32,
) {
    // New Tab stays in reach, so the tabs scroll in what it leaves, and so
    // does the list of every tab once they overflow (known from last frame).
    let overflow_memory = ui.id().with("tabs_overflow");
    let overflow = ui.data(|d| d.get_temp::<bool>(overflow_memory)) == Some(true);
    let gap = ui.spacing().item_spacing.x;
    let buttons = if overflow {
        2.0 * (NEW_TAB_WIDTH + gap)
    } else {
        NEW_TAB_WIDTH + gap
    };
    let room = (width - buttons).max(TABS_FLOOR);
    let height = ui.available_height();
    let overflows = ui
        .allocate_ui_with_layout(
            Vec2::new(room, height),
            Layout::left_to_right(Align::Center),
            |ui| show_tabs(ui_state, ui, theme, layout, room),
        )
        .inner;
    ui.data_mut(|d| d.insert_temp(overflow_memory, overflows));
    if overflow {
        show_tab_list_button(ui_state, ui, theme, layout);
    }
    show_new_tab_button(ui_state, ui, theme, layout);
}

/// The dropdown of every open tab, for when the strip cannot show them all.
fn show_tab_list_button(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let anchor = ui.max_rect();
    let button = egui::Button::new("")
        .min_size(Vec2::new(NEW_TAB_WIDTH, NEW_TAB_WIDTH))
        .frame(false);
    let menu = egui::menu::menu_custom_button(ui, button, |ui| {
        show_tab_list(ui_state, ui, theme, layout, anchor);
    });
    let rect = menu.response.on_hover_text("All open tabs").rect;
    paint_icon(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), Vec2::splat(14.0)),
        IconId::ChevronDown,
        theme.text_primary,
    );
    layout.register_rect("top.tab.overflow", rect);
}

/// The phone's tab list: one button that names the tab on screen and opens
/// a list of every open document and page, with New Tab after it.
pub(crate) fn show_tab_menu(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    width: f32,
) {
    // With no room for both, New Tab goes: the File menu has New Schematic too.
    let beside_new = width - NEW_TAB_WIDTH - ui.spacing().item_spacing.x;
    let new_tab = beside_new >= TABS_FLOOR;
    let room = if new_tab { beside_new } else { width };
    let height = ui.available_height();
    ui.allocate_ui_with_layout(
        Vec2::new(room, height),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_max_width(room);
            let anchor = ui.max_rect();
            let tabs = ui_state.tab_summaries();
            let pages = page_count(ui_state);
            let title = shown_title(ui_state, &tabs);
            let label = if tabs.len() + pages > 1 {
                format!("{title}  {}", tabs.len() + pages)
            } else {
                title
            };
            // The arrow is painted: the app's font has no triangle, which showed
            // as an empty box on a phone. The blank shortcut text keeps its room.
            let button = egui::Button::new(label)
                .truncate()
                .shortcut_text("    ")
                .fill(theme.accent.gamma_multiply(0.35));
            let menu = egui::menu::menu_custom_button(ui, button, |ui| {
                show_tab_list(ui_state, ui, theme, layout, anchor);
            });
            let rect = menu.response.on_hover_text("Open files and pages").rect;
            let arrow = egui::Rect::from_center_size(
                egui::pos2(
                    rect.right() - ui.spacing().button_padding.x - 7.0,
                    rect.center().y,
                ),
                Vec2::splat(14.0),
            );
            paint_icon(ui.painter(), arrow, IconId::ChevronDown, theme.text_primary);
            layout.register_rect("top.tab.menu", rect);
            layout.register_rect("top.tab.active", rect);
        },
    );
    if new_tab {
        show_new_tab_button(ui_state, ui, theme, layout);
    }
}

/// The list of every open document and page, one to a row, then the close
/// actions for the document shown, which a finger cannot reach by right-click.
fn show_tab_list(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    anchor: egui::Rect,
) {
    mark_menu_open(ui.ctx());
    let tabs = ui_state.tab_summaries();
    let rows = tabs.len() + page_count(ui_state) + 2;
    let before = shown_state(ui_state);
    // As wide as its rows, and tall enough to show them all
    // unless there are many: a popup is laid out in the size it
    // had last frame, so the scroll area is told the height.
    ui.set_min_width(LIST_MIN_WIDTH);
    ui.set_max_width((ui.ctx().screen_rect().width() * 0.75).min(LIST_MAX_WIDTH));
    let max_height = dropdown_max_height(ui.ctx(), anchor);
    let memory = ui.id().with("tab_list_height");
    let row = ui.spacing().interact_size.y + ui.spacing().item_spacing.y + 6.0;
    let wanted = ui
        .data(|d| d.get_temp::<f32>(memory))
        .unwrap_or(row * rows as f32)
        .min(max_height);
    let shown = egui::ScrollArea::vertical()
        .id_salt("top_tab_list_scroll")
        .max_height(max_height)
        .min_scrolled_height(wanted)
        .show(ui, |ui| {
            show_document_tabs(ui_state, ui, theme, layout, &tabs, Mode::List);
            show_file_tabs(ui_state, ui, theme, layout, Mode::List);
            show_single_panel_tabs(ui_state, ui, theme, layout, Mode::List);
        });
    let content = shown.content_size.y;
    ui.data_mut(|d| d.insert_temp(memory, content));
    layout.register_rect("top.tab.list", shown.inner_rect);
    let row = ui_state.tab_row();
    if row.len() > 1 {
        // A gap, not a separator: a separator spans the widest the list may be.
        ui.add_space(6.0);
        let front = ui_state.active_file_tab().map(FileTab::id);
        let active = front
            .and_then(|file| row.iter().position(|(id, _)| *id == file))
            .unwrap_or_else(|| ui_state.active_tab_index());
        for (scope, label) in [
            (TabCloseScope::Others, "Close Others"),
            (TabCloseScope::Saved, "Close Saved"),
            (TabCloseScope::All, "Close All"),
        ] {
            let mut others = row.iter().enumerate();
            let any = others.any(|(other, (_, dirty))| scope.includes(other, *dirty, active));
            // In a row of its own, as the tabs are: a menu stretches a bare
            // button to its full width, which moved the list under the finger.
            let button = ui
                .horizontal(|ui| ui.add_enabled(any, egui::Button::new(label)))
                .inner;
            layout.register_rect(format!("top.tab.list.{}", scope.id()), button.rect);
            if button.clicked() {
                ui_state.close_tabs_in_scope(active, scope);
                ui.close_menu();
            }
        }
    }
    // Picking or closing a tab is done with the list.
    if shown_state(ui_state) != before {
        ui.close_menu();
    }
}

/// How many page tabs are open beside the documents.
fn page_count(ui_state: &LunarSchemUi) -> usize {
    ui_state.panels.full_tabs(ui_state.has_schematic()).count()
        + ui_state.pinned_panels().len()
        + ui_state.file_tabs().len()
}

/// The name of what is on screen: a page, the start page or the document.
fn shown_title(ui_state: &LunarSchemUi, tabs: &[TabSummary]) -> String {
    if ui_state.view == AppView::Home {
        return "Home".to_owned();
    }
    if let Some(tab) = ui_state.active_file_tab() {
        return ui_state.file_tab_label(tab);
    }
    if let Some(id) = ui_state.active_panel_tab() {
        return panel_spec(id).short_title.to_owned();
    }
    tabs.iter()
        .find(|tab| tab.active)
        .map_or_else(String::new, |tab| {
            if tab.dirty {
                format!("{}*", tab.title)
            } else {
                tab.title.clone()
            }
        })
}

/// The tab in front of the document: its file, or its panel.
type Covering = (Option<u64>, Option<&'static str>);

fn covering(ui_state: &LunarSchemUi) -> Covering {
    (
        ui_state.active_file_tab().map(FileTab::id),
        ui_state
            .active_panel_tab()
            .map(|id| panel_spec(id).id_prefix),
    )
}

/// What a pick in the tab list changes, to close the list after one.
fn shown_state(ui_state: &LunarSchemUi) -> (u64, Covering, usize, usize, AppView) {
    (
        ui_state.active_tab_id(),
        covering(ui_state),
        ui_state.tab_summaries().len(),
        page_count(ui_state),
        ui_state.view,
    )
}

fn show_new_tab_button(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let mod_key = primary_mod_label();
    let plus = icon_button(
        ui,
        IconId::Plus,
        &format!("New Tab [{mod_key}N]"),
        theme.text_primary,
        true,
    );
    if plus.clicked() {
        ui_state.open_new_tab();
        ui_state.view = AppView::Workspace;
    }
    layout.register_rect("top.tab.new", plus.rect);
}

/// Where tabs are drawn: in the scrolling strip, or one to a row in the
/// phone's tab list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// The strip, scrolled to the selected tab when it changes.
    Strip {
        scroll: bool,
    },
    List,
}

impl Mode {
    fn scroll(self) -> bool {
        matches!(self, Self::Strip { scroll: true })
    }

    /// Draw one tab: inline in the strip, as its own row in the list.
    fn row<R>(self, ui: &mut Ui, indent: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
        match self {
            Self::Strip { .. } => add(ui),
            Self::List => {
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    add(ui)
                })
                .inner
            }
        }
    }
}

/// Indent of a document's own page tabs in the list.
const LIST_INDENT: f32 = 18.0;

/// Bring a tab into the strip's view, or the start of its name when the tab is
/// wider than the strip.
fn scroll_to_tab(ui: &Ui, tab: egui::Rect) {
    let align = if tab.width() > ui.clip_rect().width() {
        Align::Min
    } else {
        Align::Center
    };
    ui.scroll_to_rect(tab, Some(align));
}

/// Draw the scrolling strip; whether its tabs are wider than `width`.
fn show_tabs(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    width: f32,
) -> bool {
    let tabs = ui_state.tab_summaries();
    // Scroll to the selected tab only when something moved, so that the user
    // can still scroll away from it.
    let memory = ui.id().with("shown_tab");
    let shown = (
        ui_state.active_tab_id(),
        covering(ui_state),
        tabs.len() + page_count(ui_state),
        width.round().to_bits(),
    );
    let scroll = ui.data(|d| d.get_temp(memory)) != Some(shown);
    ui.data_mut(|d| d.insert_temp(memory, shown));

    let shown = egui::ScrollArea::horizontal()
        .id_salt("top_tabs_scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .max_width(width)
        .show(ui, |ui| {
            // A mouse wheel only scrolls up and down: it scrolls the row too.
            let wheel = ui.input(|i| i.smooth_scroll_delta);
            if wheel.x == 0.0 && wheel.y != 0.0 && ui.rect_contains_pointer(ui.clip_rect()) {
                ui.scroll_with_delta(Vec2::new(wheel.y, 0.0));
            }
            ui.horizontal_centered(|ui| {
                let mode = Mode::Strip { scroll };
                show_document_tabs(ui_state, ui, theme, layout, &tabs, mode);
                show_file_tabs(ui_state, ui, theme, layout, mode);
                show_single_panel_tabs(ui_state, ui, theme, layout, mode);
            });
        });
    shown.content_size.x > shown.inner_rect.width() + 1.0
}

fn show_document_tabs(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    tabs: &[TabSummary],
    mode: Mode,
) {
    let mod_key = primary_mod_label();
    let covered = ui_state.document_covered();
    // A lone blank tab has nothing to close; any other tab can be closed,
    // and closing the last one leaves a blank schematic.
    let show_close = tabs.len() > 1 || !ui_state.is_active_blank();
    let mut switch_to: Option<usize> = None;
    let mut close_idx: Option<usize> = None;
    let mut close_scope: Option<(usize, TabCloseScope)> = None;
    let row = ui_state.tab_row();
    let web = ui_state.env_status.runtime == HostRuntimeKind::WebWasm;
    let mut reveal: Option<String> = None;
    let mut to_window: Option<u64> = None;
    let mut to_main: Option<u64> = None;
    let windows = ui_state.panels.os_windows();
    for tab in tabs {
        let in_window = ui_state.in_canvas_window(tab.id);
        let doc_label = if tab.dirty {
            format!("{}*", tab.title)
        } else {
            tab.title.clone()
        };
        let on_home = ui_state.view == AppView::Home;
        let selected = tab.active && !covered && !on_home;
        mode.row(ui, 0.0, |ui| {
            let mut tab_resp = ui.selectable_label(selected, doc_label);
            if let Some(path) = &tab.source_path {
                tab_resp = tab_resp.on_hover_text(path);
            }
            tab_resp.context_menu(|ui| {
                mark_menu_open(ui.ctx());
                if ui
                    .add_enabled(show_close, egui::Button::new("Close"))
                    .clicked()
                {
                    close_idx = Some(tab.index);
                    ui.close_menu();
                }
                if let Some(scope) = close_items(ui, &row, tab.index) {
                    close_scope = Some((tab.index, scope));
                }
                ui.separator();
                path_items(ui, tab.source_path.as_deref(), web, &mut reveal);
                if in_window {
                    if ui.button("Back to Main Window").clicked() {
                        to_main = Some(tab.id);
                        ui.close_menu();
                    }
                } else if ui
                    .add_enabled(windows, egui::Button::new("Move to New Window"))
                    .clicked()
                {
                    to_window = Some(tab.id);
                    ui.close_menu();
                }
            });
            if tab_resp.clicked() {
                if on_home {
                    // From Home a tab goes back to its document.
                    ui_state.view = AppView::Workspace;
                }
                if !tab.active {
                    switch_to = Some(tab.index);
                } else if covered {
                    ui_state.change_panels(PanelLayout::show_documents);
                } else if !on_home {
                    // From Home the document comes back as it was left.
                    ui_state.clear_selection();
                }
            }
            let visible = tab_resp.rect.intersect(ui.clip_rect());
            layout.register_rect(format!("top.tab.{}", tab.index), visible);
            // In the phone's list the list's own button stands for it.
            if tab.active && mode != Mode::List {
                layout.register_rect("top.tab.active", visible);
            }
            let mut whole = tab_resp.rect;
            if in_window {
                let front = icon_button(
                    ui,
                    IconId::NewWindow,
                    &format!("{} is in its own window: bring it to the front", tab.title),
                    theme.accent,
                    true,
                );
                if front.clicked() {
                    switch_to = Some(tab.index);
                }
                layout.register_rect(format!("top.tab.window.{}", tab.index), front.rect);
                whole = whole.union(front.rect);
            }
            if show_close {
                let close = icon_button(
                    ui,
                    IconId::Close,
                    &format!("Close {} [{mod_key}W]", tab.title),
                    ui.visuals().weak_text_color(),
                    true,
                );
                if close.clicked() {
                    close_idx = Some(tab.index);
                }
                layout.register_rect(format!("top.tab.close.{}", tab.index), close.rect);
                whole = whole.union(close.rect);
            }
            if selected && mode.scroll() {
                scroll_to_tab(ui, whole);
            }
        });
        for panel in document_panel_tabs(ui_state, tab) {
            show_panel_tab_button(ui_state, ui, theme, layout, &panel, mode);
        }
    }
    if let Some(target) = switch_to {
        let _ = ui_state.switch_tab(target);
    }
    if let Some(target) = close_idx {
        let _ = ui_state.request_close_tab(target);
    }
    if let Some((index, scope)) = close_scope {
        ui_state.close_tabs_in_scope(index, scope);
    }
    ui_state.reveal_file(reveal);
    if let Some(tab_id) = to_window {
        let _ = ui_state.move_tab_to_window(tab_id);
    }
    if let Some(tab_id) = to_main {
        let _ = ui_state.return_tab_to_main(tab_id);
    }
}

/// The menu rows that close several tabs, for the tab at `index` of the `row`.
fn close_items(ui: &mut Ui, row: &[(u64, bool)], index: usize) -> Option<TabCloseScope> {
    let mut chosen = None;
    for (scope, label) in TabCloseScope::MENU {
        let mut others = row.iter().enumerate();
        let any = others.any(|(other, (_, dirty))| scope.includes(other, *dirty, index));
        if ui.add_enabled(any, egui::Button::new(label)).clicked() {
            chosen = Some(scope);
            ui.close_menu();
        }
    }
    chosen
}

/// The menu rows for the file of a tab. `reveal` gets the path to show in the file manager.
fn path_items(ui: &mut Ui, path: Option<&str>, web: bool, reveal: &mut Option<String>) {
    let copy = egui::Button::new("Copy Path");
    if ui.add_enabled(path.is_some(), copy).clicked() {
        ui.ctx().copy_text(path.unwrap_or_default().to_owned());
        ui.close_menu();
    }
    let show = egui::Button::new("Reveal in File Manager");
    if !web && ui.add_enabled(path.is_some(), show).clicked() {
        *reveal = path.map(str::to_owned);
        ui.close_menu();
    }
}

/// The tabs of layouts, waveform files and sources, after all documents.
fn show_file_tabs(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    mode: Mode,
) {
    if ui_state.file_tabs().is_empty() {
        return;
    }
    let mod_key = primary_mod_label();
    let on_home = ui_state.view == AppView::Home;
    let front = ui_state.active_file_tab().map(FileTab::id);
    let beside = ui_state.beside();
    let phone = ui_state.panels.phone();
    let web = ui_state.env_status.runtime == HostRuntimeKind::WebWasm;
    let row = ui_state.tab_row();
    let documents = row.len().saturating_sub(ui_state.file_tabs().len());
    let mut close_scope = None;
    let mut reveal: Option<String> = None;
    let mut show = None;
    let mut to_side = None;
    let mut close = None;
    for (index, tab) in ui_state.file_tabs().iter().enumerate() {
        let selected = [front, beside].contains(&Some(tab.id())) && !on_home;
        mode.row(ui, 0.0, |ui| {
            let resp = icon_label_button(
                ui,
                tab.icon(),
                &ui_state.file_tab_label(tab),
                selected,
                theme.text_primary,
            )
            .on_hover_text(tab.tooltip());
            resp.context_menu(|ui| {
                mark_menu_open(ui.ctx());
                if ui.button("Close").clicked() {
                    close = Some(tab.id());
                    ui.close_menu();
                }
                let place = documents + index;
                if let Some(scope) = close_items(ui, &row, place) {
                    close_scope = Some((place, scope));
                }
                ui.separator();
                if !phone && LunarSchemUi::can_be_beside(tab) {
                    let on = beside == Some(tab.id());
                    let label = if on { "Show Alone" } else { "Show Beside" };
                    if ui.button(label).clicked() {
                        to_side = Some((tab.id(), !on));
                        ui.close_menu();
                    }
                }
                path_items(ui, tab.path.as_deref(), web, &mut reveal);
            });
            if resp.clicked() && (!selected || beside.is_some()) {
                show = Some(tab.id());
            }
            layout.register_rect(
                format!("top.file.{index}"),
                resp.rect.intersect(ui.clip_rect()),
            );
            let x = icon_button(
                ui,
                IconId::Close,
                &format!("Close {} [{mod_key}W]", tab.name()),
                theme.text_muted,
                true,
            );
            if x.clicked() {
                close = Some(tab.id());
            }
            layout.register_rect(
                format!("top.file.close.{index}"),
                x.rect.intersect(ui.clip_rect()),
            );
            if selected && mode.scroll() {
                scroll_to_tab(ui, resp.rect.union(x.rect));
            }
        });
    }
    if let Some((id, on)) = to_side {
        ui_state.toggle_beside(id, on);
    }
    if let Some(id) = show {
        ui_state.show_file_tab(id);
    }
    if let Some(id) = close {
        ui_state.request_close_file_tab(id);
    }
    if let Some((index, scope)) = close_scope {
        ui_state.close_tabs_in_scope(index, scope);
    }
    ui_state.reveal_file(reveal);
}

/// The tabs of panels that are not bound to a document, after all documents.
fn show_single_panel_tabs(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    mode: Mode,
) {
    let panels: Vec<PanelId> = ui_state
        .panels
        .full_tabs(ui_state.has_schematic())
        .filter(|&id| !document_bound(id))
        .collect();
    for id in panels {
        let panel = PanelTab { id, document: None };
        show_panel_tab_button(ui_state, ui, theme, layout, &panel, mode);
    }
}

/// A panel tab in the strip: a document's own, or the single one of a panel
/// that is not bound to a document.
struct PanelTab {
    id: PanelId,
    /// The document's tab, for a document's own panel tab.
    document: Option<(TabSummary, u64)>,
}

/// The panel tabs that stand directly after the document `tab`.
fn document_panel_tabs(ui_state: &LunarSchemUi, tab: &TabSummary) -> Vec<PanelTab> {
    PanelId::ALL
        .into_iter()
        .filter_map(|id| {
            let panel = ui_state.document_panel_of(tab.id, id)?;
            (panel.placement() == PanelPlacement::FullTab).then(|| PanelTab {
                id,
                document: Some((tab.clone(), panel.key())),
            })
        })
        .collect()
}

fn show_panel_tab_button(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    panel: &PanelTab,
    mode: Mode,
) {
    let mod_key = primary_mod_label();
    let id = panel.id;
    let spec = panel_spec(id);
    let document = panel.document.as_ref();
    // The active document's tabs, and the single ones, keep the plain ids.
    let active = document.is_none_or(|(tab, _)| tab.active);
    let suffix = document
        .filter(|(tab, _)| !tab.active)
        .map_or_else(String::new, |(tab, _)| format!(".{}", tab.id));
    let selected = active && ui_state.active_panel_tab() == Some(id);
    let hint = if id == PanelId::Waveforms && active {
        " [Shift+W]"
    } else {
        ""
    };
    let tooltip = match document {
        Some((tab, _)) => {
            let name = format!("{} of {}{hint}", spec.short_title, tab.title);
            tab.source_path
                .as_ref()
                .map_or(name.clone(), |path| format!("{name}\n{path}"))
        }
        None => spec.short_title.to_owned(),
    };
    let indent = if document.is_some() { LIST_INDENT } else { 0.0 };
    let (resp, close) = mode.row(ui, indent, |ui| {
        let resp = icon_label_button(
            ui,
            spec.icon,
            spec.short_title,
            selected,
            theme.text_primary,
        )
        .on_hover_text(tooltip);
        let visible = resp.rect.intersect(ui.clip_rect());
        if id == PanelId::Waveforms && active {
            layout.register_rect("top.tab.waveforms", visible);
        }
        layout.register_rect(format!("{}.top_tab{suffix}", spec.id_prefix), visible);
        let close = icon_button(
            ui,
            IconId::Close,
            &format!("Close {} [{mod_key}W]", spec.short_title),
            theme.text_muted,
            true,
        );
        layout.register_rect(
            format!("{}.top_tab.close{suffix}", spec.id_prefix),
            close.rect.intersect(ui.clip_rect()),
        );
        if selected && mode.scroll() {
            scroll_to_tab(ui, resp.rect.union(close.rect));
        }
        (resp, close)
    });
    if resp.clicked() && !selected {
        if let Some((tab, _)) = document.filter(|(tab, _)| !tab.active) {
            let _ = ui_state.switch_tab(tab.index);
        }
        ui_state.open_panel(id);
    }
    if close.clicked() {
        match document.filter(|(tab, _)| !tab.active) {
            // Closing another document's tab changes nothing on screen.
            Some((_, key)) => {
                ui_state.close_pinned(*key);
            }
            None => ui_state.close_panel(id),
        }
    }
}
