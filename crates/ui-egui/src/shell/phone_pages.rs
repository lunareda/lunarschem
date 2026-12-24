// SPDX-License-Identifier: GPL-3.0-or-later
//! The strip of page tabs under a phone's top bar ([the mobile
//! plan](../../../../plan/mobile-browser-layout.md), section 3). On a phone
//! the floating windows are pages of their own; while any is open, the strip
//! names the canvas first and then each page, so the user can switch between
//! them and close one. Hidden pages keep their state.

use egui::{Context, CursorIcon, Rect, Response, Sense, Ui, Vec2};

use crate::app::FerroSchemUi;
use crate::app::file_tabs::FileTab;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::panel::{PanelId, spec};
use crate::style::icons::{IconId, paint_icon};
use crate::style::layout::{SIDEWAYS_BAR_HEIGHT, SizeClass};
use crate::style::theme::UiTheme;

/// Height of the strip.
pub(crate) const PAGE_TABS_HEIGHT: f32 = 44.0;
/// Width of the close mark's hit area at the right end of a page's tab.
const CLOSE_WIDTH: f32 = 34.0;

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
    if pages.is_empty() && ui_state.file_tabs().is_empty() {
        return;
    }
    let shown = ui_state.active_panel_tab();
    let front = ui_state.active_file_tab().map(FileTab::id);
    let canvas_shown = shown.is_none() && front.is_none();
    let files: Vec<(u64, IconId, String)> = ui_state
        .file_tabs()
        .iter()
        .map(|tab| (tab.id(), tab.icon(), ui_state.file_tab_label(tab)))
        .collect();
    let strip = egui::TopBottomPanel::top("phone_page_tabs")
        // Held sideways, the strip is as short as the top bar.
        .exact_height(if SizeClass::sideways_ctx(ctx) {
            SIDEWAYS_BAR_HEIGHT
        } else {
            PAGE_TABS_HEIGHT
        })
        .frame(
            theme
                .bar_frame()
                .inner_margin(egui::Margin::symmetric(6, 2)),
        )
        .show(ctx, |ui| {
            // Every tab fills the strip's height, so tabs and close marks share one row.
            let height = ui.available_height();
            egui::ScrollArea::horizontal()
                .id_salt("phone_page_tabs_scroll")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let canvas = tab(
                            ui,
                            theme,
                            IconId::Grid,
                            "Canvas",
                            canvas_shown,
                            false,
                            height,
                        );
                        layout.register_rect("phone.pages.canvas", canvas.tab.rect);
                        if canvas.tab.clicked() && !canvas_shown {
                            ui_state.show_document_view();
                        }
                        for (index, (id, icon, name)) in files.iter().enumerate() {
                            let selected = front == Some(*id);
                            let file = tab(ui, theme, *icon, name, selected, true, height);
                            layout
                                .register_rect(format!("phone.pages.file.{index}"), file.tab.rect);
                            if selected {
                                ui.scroll_to_rect(file.tab.rect, None);
                            }
                            if file.close.is_some_and(|close| close.clicked()) {
                                ui_state.request_close_file_tab(*id);
                            } else if file.tab.clicked() && !selected {
                                ui_state.show_file_tab(*id);
                            }
                        }
                        for id in pages {
                            page_tab(ui_state, ui, theme, layout, id, shown == Some(id), height);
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
    height: f32,
) {
    let spec = spec(id);
    let prefix = spec.id_prefix;
    let shown = tab(
        ui,
        theme,
        spec.icon,
        spec.short_title,
        selected,
        true,
        height,
    );
    layout.register_rect(format!("phone.pages.{prefix}"), shown.tab.rect);
    if selected {
        // Only scrolls when the tab is out of view, so the canvas tab stays put when all fit.
        ui.scroll_to_rect(shown.tab.rect, None);
    }
    if let Some(close) = shown.close {
        layout.register_rect(format!("phone.pages.{prefix}.close"), close.rect);
        if close.clicked() {
            ui_state.close_panel(id);
            return;
        }
    }
    if shown.tab.clicked() && !selected {
        ui_state.open_panel(id);
    }
}

/// One tab and, for a page, the close mark inside it.
struct Tab {
    tab: Response,
    close: Option<Response>,
}

/// A tab `height` tall: its icon, its title and, when `closable`, a close mark
/// at its right end, all centred on one row inside one rounded box.
fn tab(
    ui: &mut Ui,
    theme: &UiTheme,
    icon: IconId,
    title: &str,
    selected: bool,
    closable: bool,
    height: f32,
) -> Tab {
    const PAD: f32 = 10.0;
    const ICON: f32 = 16.0;
    const GAP: f32 = 6.0;
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text_color = if selected {
        ui.visuals().strong_text_color()
    } else {
        theme.text_primary
    };
    let galley = ui
        .painter()
        .layout_no_wrap(title.to_owned(), font, text_color);
    let close_w = if closable { CLOSE_WIDTH } else { 0.0 };
    let width = PAD + ICON + GAP + galley.size().x + if closable { 2.0 } else { PAD } + close_w;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, title)
    });
    let close = closable.then(|| {
        let close_rect =
            Rect::from_min_max(egui::pos2(rect.right() - close_w, rect.top()), rect.max);
        let close = ui
            .interact(close_rect, response.id.with("close"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let name = format!("Close {title}");
        close.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
        close
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let body = rect.shrink2(Vec2::new(0.0, 3.0));
        if selected {
            painter.rect_filled(body, 8.0, ui.visuals().selection.bg_fill);
        } else if response.hovered() || response.is_pointer_button_down_on() {
            painter.rect_filled(body, 8.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let mid = rect.center().y;
        let icon_rect = Rect::from_center_size(
            egui::pos2(rect.left() + PAD + ICON * 0.5, mid),
            Vec2::splat(ICON),
        );
        paint_icon(painter, icon_rect, icon, text_color);
        let text_pos = egui::pos2(rect.left() + PAD + ICON + GAP, mid - galley.size().y * 0.5);
        painter.galley(text_pos, galley, text_color);
        if let Some(close) = &close {
            let mark_rect = close.rect;
            if close.hovered() || close.is_pointer_button_down_on() {
                let visuals = ui.style().interact(close);
                painter.rect_filled(
                    Rect::from_center_size(mark_rect.center(), Vec2::splat(26.0)),
                    6.0,
                    visuals.bg_fill,
                );
            }
            let mark = Rect::from_center_size(mark_rect.center(), Vec2::splat(12.0));
            paint_icon(painter, mark, IconId::Close, theme.text_muted);
        }
    }
    Tab {
        tab: response,
        close,
    }
}
