// SPDX-License-Identifier: GPL-3.0-or-later
//! The top bar tab strip: document tabs, then panel tabs, in one scrolling
//! row, with New Tab kept at its right end.

use egui::{Align, Layout, Ui, Vec2};

use crate::app::document_panels::document_bound;
use crate::app::tabs::TabSummary;
use crate::app::types::{ShellLayoutSnapshot, primary_mod_label};
use crate::app::{AppView, FerroSchemUi};
use crate::components::panel::{PanelId, PanelLayout, PanelPlacement, spec as panel_spec};
use crate::style::icons::{IconId, icon_button, icon_label_button};
use crate::style::theme::UiTheme;

/// Width of the New Tab button.
const NEW_TAB_WIDTH: f32 = 22.0;
/// Room the tabs keep even when the bar has none to give.
const TABS_FLOOR: f32 = 48.0;

/// Draw the tab strip into `width` points of the top bar.
pub(crate) fn show_tab_strip(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    width: f32,
) {
    // New Tab stays in reach, so the tabs scroll in what it leaves.
    let room = (width - NEW_TAB_WIDTH - ui.spacing().item_spacing.x).max(TABS_FLOOR);
    let height = ui.available_height();
    ui.allocate_ui_with_layout(
        Vec2::new(room, height),
        Layout::left_to_right(Align::Center),
        |ui| show_tabs(ui_state, ui, theme, layout, room),
    );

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

fn show_tabs(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    width: f32,
) {
    let tabs = ui_state.tab_summaries();
    // Scroll to the selected tab only when something moved, so that the user
    // can still scroll away from it.
    let memory = ui.id().with("shown_tab");
    let shown = (
        ui_state.active_tab_id(),
        ui_state
            .active_panel_tab()
            .map(|id| panel_spec(id).id_prefix),
        tabs.len()
            + ui_state.panels.full_tabs(ui_state.has_schematic()).count()
            + ui_state.pinned_panels().len(),
        width.round().to_bits(),
    );
    let scroll = ui.data(|d| d.get_temp(memory)) != Some(shown);
    ui.data_mut(|d| d.insert_temp(memory, shown));

    egui::ScrollArea::horizontal()
        .id_salt("top_tabs_scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .max_width(width)
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                show_document_tabs(ui_state, ui, theme, layout, &tabs, scroll);
                show_single_panel_tabs(ui_state, ui, theme, layout, scroll);
            });
        });
}

fn show_document_tabs(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    tabs: &[TabSummary],
    scroll: bool,
) {
    let mod_key = primary_mod_label();
    let panel_tab = ui_state.active_panel_tab();
    // A lone blank tab has nothing to close; any other tab can be closed,
    // and closing the last one leaves a blank schematic.
    let show_close = tabs.len() > 1 || !ui_state.is_active_blank();
    let mut switch_to: Option<usize> = None;
    let mut close_idx: Option<usize> = None;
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
        let selected = tab.active && panel_tab.is_none() && !on_home;
        let mut tab_resp = ui.selectable_label(selected, doc_label);
        if let Some(path) = &tab.source_path {
            tab_resp = tab_resp.on_hover_text(path);
        }
        tab_resp.context_menu(|ui| {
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
            } else if on_home {
                // Back to the document as it was left.
            } else if panel_tab.is_some() {
                ui_state.change_panels(PanelLayout::show_documents);
            } else {
                ui_state.clear_selection();
            }
        }
        let visible = tab_resp.rect.intersect(ui.clip_rect());
        layout.register_rect(format!("top.tab.{}", tab.index), visible);
        if tab.active {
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
        if selected && scroll {
            ui.scroll_to_rect(whole, Some(Align::Center));
        }
        for panel in document_panel_tabs(ui_state, tab) {
            show_panel_tab_button(ui_state, ui, theme, layout, &panel, scroll);
        }
    }
    if let Some(target) = switch_to {
        let _ = ui_state.switch_tab(target);
    }
    if let Some(target) = close_idx {
        let _ = ui_state.request_close_tab(target);
    }
    if let Some(tab_id) = to_window {
        let _ = ui_state.move_tab_to_window(tab_id);
    }
    if let Some(tab_id) = to_main {
        let _ = ui_state.return_tab_to_main(tab_id);
    }
}

/// The tabs of panels that are not bound to a document, after all documents.
fn show_single_panel_tabs(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    scroll: bool,
) {
    let panels: Vec<PanelId> = ui_state
        .panels
        .full_tabs(ui_state.has_schematic())
        .filter(|&id| !document_bound(id))
        .collect();
    for id in panels {
        let panel = PanelTab { id, document: None };
        show_panel_tab_button(ui_state, ui, theme, layout, &panel, scroll);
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
fn document_panel_tabs(ui_state: &FerroSchemUi, tab: &TabSummary) -> Vec<PanelTab> {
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
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    panel: &PanelTab,
    scroll: bool,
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
    if selected && scroll {
        ui.scroll_to_rect(resp.rect.union(close.rect), Some(Align::Center));
    }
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
