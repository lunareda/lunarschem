// SPDX-License-Identifier: GPL-3.0-or-later
//! The top bar tab strip: document tabs scroll; New Tab and the panel tabs stay
//! pinned to their right, so many documents never push them out of reach.

use egui::{Align, Layout, TextStyle, Ui, Vec2};

use crate::app::FerroSchemUi;
use crate::app::types::{ShellLayoutSnapshot, WaveformViewMode, primary_mod_label};
use crate::components::panel::{PanelId, PanelLayout, spec as panel_spec};
use crate::style::icons::{IconId, icon_button, icon_label_button, icon_toggle_button};
use crate::style::theme::UiTheme;

/// Room the document tabs always keep.
const DOCUMENTS_FLOOR: f32 = 48.0;
/// Room kept for document tabs before panel tabs drop their labels.
const MIN_DOCUMENTS_WIDTH: f32 = 150.0;

/// Draw the tab strip into `width` points of the top bar.
pub(crate) fn show_tab_strip(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    width: f32,
) {
    let tabs = PanelTabs::new(ui_state);
    let labelled_width = tabs.labelled_width(ui);
    let compact = labelled_width > width - MIN_DOCUMENTS_WIDTH;
    // The pinned part is drawn after the documents, so its width comes from the
    // previous frame.
    let memory = ui.id().with("pinned_width");
    let pinned = ui
        .data(|d| d.get_temp::<f32>(memory))
        .unwrap_or(labelled_width);
    let gap = ui.spacing().item_spacing.x;
    let documents = (width - pinned - gap).max(DOCUMENTS_FLOOR);

    show_document_tabs(ui_state, ui, layout, documents);

    let drawn = ui
        .scope(|ui| {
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
            }
            layout.register_rect("top.tab.new", plus.rect);
            let room = (width - DOCUMENTS_FLOOR - plus.rect.width() - gap * 3.0).max(24.0);
            tabs.show_scrolling(ui_state, ui, theme, layout, compact, room);
        })
        .response
        .rect
        .width();
    if (drawn - pinned).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(memory, drawn));
        ui.ctx().request_repaint();
    }
}

fn show_document_tabs(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    layout: &mut ShellLayoutSnapshot,
    width: f32,
) {
    let mod_key = primary_mod_label();
    let height = ui.available_height();
    let tabs = ui_state.tab_summaries();
    // Scroll to the active tab only when something moved, so that the user can
    // still scroll away from it.
    let memory = ui.id().with("shown_tab");
    let shown = (
        tabs.iter().find(|t| t.active).map(|t| t.id),
        tabs.len(),
        width.round().to_bits(),
    );
    let scroll = ui.data(|d| d.get_temp::<(Option<u64>, usize, u32)>(memory)) != Some(shown);
    ui.data_mut(|d| d.insert_temp(memory, shown));

    ui.allocate_ui_with_layout(
        Vec2::new(width, height),
        Layout::left_to_right(Align::Center),
        |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("top_tabs_scroll")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .max_width(width)
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        let show_close = tabs.len() > 1;
                        let mut switch_to: Option<usize> = None;
                        let mut close_idx: Option<usize> = None;

                        for tab in &tabs {
                            let doc_label = if tab.dirty {
                                format!("{}*", tab.title)
                            } else {
                                tab.title.clone()
                            };
                            let active_is_schematic =
                                tab.active && ui_state.active_panel_tab().is_none();
                            let mut tab_resp = ui.selectable_label(active_is_schematic, doc_label);
                            if let Some(path) = &tab.source_path {
                                tab_resp = tab_resp.on_hover_text(path);
                            }
                            if tab_resp.clicked() {
                                if !tab.active {
                                    switch_to = Some(tab.index);
                                } else if ui_state.active_panel_tab().is_some() {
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
                                layout.register_rect(
                                    format!("top.tab.close.{}", tab.index),
                                    close.rect,
                                );
                                whole = whole.union(close.rect);
                            }
                            if tab.active && scroll {
                                ui.scroll_to_rect(whole, Some(Align::Center));
                            }
                        }
                        if let Some(target) = switch_to {
                            let _ = ui_state.switch_tab(target);
                        }
                        if let Some(target) = close_idx {
                            let _ = ui_state.request_close_tab(target);
                        }
                    });
                });
        },
    );
}

/// Panel tabs: full-tab panels, and Waveforms whenever there is something to
/// show in it.
struct PanelTabs {
    shown: Vec<PanelId>,
    closable: Vec<PanelId>,
}

impl PanelTabs {
    fn new(ui_state: &FerroSchemUi) -> Self {
        let has_schematic = ui_state.session.document.as_schematic().is_some();
        let closable: Vec<PanelId> = ui_state.panels.full_tabs(has_schematic).collect();
        let has_waveforms =
            ui_state.session.sim_dataset().is_some() || ui_state.panels.waveforms.open;
        let shown = PanelId::ALL
            .into_iter()
            .filter(|&id| closable.contains(&id) || (id == PanelId::Waveforms && has_waveforms))
            .collect();
        Self { shown, closable }
    }

    /// Width of the pinned part with every label spelled out.
    fn labelled_width(&self, ui: &Ui) -> f32 {
        let font = TextStyle::Button.resolve(ui.style());
        let gap = ui.spacing().item_spacing.x;
        let icon = 24.0 + gap;
        self.shown.iter().fold(icon, |total, &id| {
            let text = ui.painter().layout_no_wrap(
                panel_spec(id).short_title.to_owned(),
                font.clone(),
                egui::Color32::WHITE,
            );
            let close = if self.closable.contains(&id) {
                icon
            } else {
                0.0
            };
            total + text.size().x + 16.0 + 2.0 * ui.spacing().button_padding.x + gap + close
        })
    }

    /// The tabs in `room` points, scrolling when there are more than fit.
    fn show_scrolling(
        &self,
        ui_state: &mut FerroSchemUi,
        ui: &mut Ui,
        theme: &UiTheme,
        layout: &mut ShellLayoutSnapshot,
        compact: bool,
        room: f32,
    ) {
        if self.shown.is_empty() {
            return;
        }
        // Bring the active tab into view when it or the room changes.
        let memory = ui.id().with("shown_panel_tab");
        let shown = (
            ui_state
                .active_panel_tab()
                .map(|id| panel_spec(id).id_prefix),
            self.shown.len(),
            room.round().to_bits(),
        );
        let scroll = ui.data(|d| d.get_temp(memory)) != Some(shown);
        ui.data_mut(|d| d.insert_temp(memory, shown));
        let height = ui.available_height();
        ui.allocate_ui_with_layout(
            Vec2::new(room, height),
            Layout::left_to_right(Align::Center),
            |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("top_panel_tabs_scroll")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .max_width(room)
                    .min_scrolled_width(room)
                    .show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            self.show(ui_state, ui, theme, layout, compact, scroll);
                        });
                    });
            },
        );
    }

    /// `compact` leaves only icons, with a close button on the active tab alone.
    fn show(
        &self,
        ui_state: &mut FerroSchemUi,
        ui: &mut Ui,
        theme: &UiTheme,
        layout: &mut ShellLayoutSnapshot,
        compact: bool,
        scroll: bool,
    ) {
        ui.separator();
        for &id in &self.shown {
            let spec = panel_spec(id);
            let active = ui_state.active_panel_tab() == Some(id);
            let unread = ui_state.waveform_ui.unread_probes;
            let label = if id == PanelId::Waveforms && unread > 0 && !active {
                format!("{} (+{unread})", spec.short_title)
            } else {
                spec.short_title.to_owned()
            };
            let color = if active {
                theme.accent
            } else {
                theme.text_primary
            };
            let mut resp = if compact {
                icon_toggle_button(ui, spec.icon, &label, active, color)
            } else {
                icon_label_button(ui, spec.icon, &label, active, color)
            };
            if id == PanelId::Waveforms {
                if !compact {
                    resp = resp
                        .on_hover_text("Switch between Schematic and Full-Tab Waveforms [Shift+W]");
                }
                layout.register_rect("top.tab.waveforms", resp.rect.intersect(ui.clip_rect()));
            }
            let visible = resp.rect.intersect(ui.clip_rect());
            layout.register_rect(format!("{}.top_tab", spec.id_prefix), visible);
            let mut whole = resp.rect;
            if resp.clicked() {
                if active {
                    ui_state.change_panels(PanelLayout::show_documents);
                } else if id == PanelId::Waveforms {
                    ui_state.set_waveform_mode(WaveformViewMode::FullPage);
                } else {
                    ui_state.open_panel(id);
                }
            }
            if self.closable.contains(&id) && (active || !compact) {
                let close = icon_button(ui, IconId::Close, "Close", theme.text_muted, true);
                let visible = close.rect.intersect(ui.clip_rect());
                layout.register_rect(format!("{}.top_tab.close", spec.id_prefix), visible);
                whole = whole.union(close.rect);
                if close.clicked() {
                    ui_state.close_panel(id);
                }
            }
            if active && scroll {
                ui.scroll_to_rect(whole, Some(Align::Center));
            }
        }
    }
}
