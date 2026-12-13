// SPDX-License-Identifier: GPL-3.0-or-later
//! The strip of page tabs under a phone's top bar ([the mobile
//! plan](../../../../plan/mobile-browser-layout.md), section 3). On a phone
//! the floating windows are pages of their own; while any is open, the strip
//! names the canvas first and then each page, so the user can switch between
//! them and close one. Hidden pages keep their state.

use egui::{Align, Context, CursorIcon, Rect, Response, Sense, Ui, Vec2};

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::panel::{PanelId, spec};
use crate::style::icons::{IconId, icon_label_button, paint_icon};
use crate::style::theme::UiTheme;

/// Height of the strip.
pub(crate) const PAGE_TABS_HEIGHT: f32 = 44.0;
/// Size of the close button beside a page's tab.
const CLOSE_SIZE: Vec2 = Vec2::new(36.0, 44.0);

/// The pages open for the active document, in the order the strip shows them.
pub(crate) fn open_pages(ui_state: &FerroSchemUi) -> Vec<PanelId> {
    ui_state
        .panels
        .full_tabs(ui_state.has_schematic())
        .collect()
}

/// Draw the strip below the top bar while a page is open. Call before the
/// page or the canvas, which take the space below it.
pub(crate) fn show_page_tabs(
    ui_state: &mut FerroSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let pages = open_pages(ui_state);
    if pages.is_empty() {
        return;
    }
    let shown = ui_state.active_panel_tab();
    let strip = egui::TopBottomPanel::top("phone_page_tabs")
        .exact_height(PAGE_TABS_HEIGHT)
        .frame(theme.bar_frame())
        .show(ctx, |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("phone_page_tabs_scroll")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        let canvas = icon_label_button(
                            ui,
                            IconId::Grid,
                            "Canvas",
                            shown.is_none(),
                            theme.text_primary,
                        );
                        layout.register_rect("phone.pages.canvas", canvas.rect);
                        if canvas.clicked() && shown.is_some() {
                            ui_state.show_document_view();
                        }
                        for id in pages {
                            page_tab(ui_state, ui, theme, layout, id, shown == Some(id));
                        }
                    });
                });
        });
    layout.register_rect("phone.pages", strip.response.rect);
}

fn page_tab(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    id: PanelId,
    selected: bool,
) {
    let spec = spec(id);
    let prefix = spec.id_prefix;
    ui.add_space(6.0);
    let tab = icon_label_button(
        ui,
        spec.icon,
        spec.short_title,
        selected,
        theme.text_primary,
    );
    layout.register_rect(format!("phone.pages.{prefix}"), tab.rect);
    if selected {
        ui.scroll_to_rect(tab.rect, Some(Align::Center));
    }
    let close = close_button(ui, theme, spec.short_title);
    layout.register_rect(format!("phone.pages.{prefix}.close"), close.rect);
    if close.clicked() {
        ui_state.close_panel(id);
    } else if tab.clicked() && !selected {
        ui_state.open_panel(id);
    }
}

/// A close mark with a 44 pt tall hit area.
fn close_button(ui: &mut Ui, theme: &UiTheme, title: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(CLOSE_SIZE, Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        if response.hovered() || response.is_pointer_button_down_on() {
            let visuals = ui.style().interact(&response);
            ui.painter()
                .rect_filled(rect.shrink2(Vec2::new(4.0, 8.0)), 6.0, visuals.bg_fill);
        }
        let mark = Rect::from_center_size(rect.center(), Vec2::splat(14.0));
        paint_icon(ui.painter(), mark, IconId::Close, theme.text_muted);
    }
    let name = format!("Close {title}");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
    response
}
