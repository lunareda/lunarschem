// SPDX-License-Identifier: GPL-3.0-or-later
//! [`DocsLink`]: a quiet link to a page of the documentation. Muted text with an arrow after it,
//! which opens the page in the browser and shows its address while the pointer is on it.

use egui::{CursorIcon, Pos2, Rect, Response, Sense, TextStyle, Ui, Vec2, WidgetInfo, WidgetType};

use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;

const ICON: f32 = 13.0;
const GAP: f32 = 5.0;

#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub struct DocsLink {
    label: &'static str,
    url: String,
}

impl DocsLink {
    pub fn new(label: &'static str, url: String) -> Self {
        Self { label, url }
    }

    pub fn show(&self, ui: &mut Ui, theme: &UiTheme) -> Response {
        let font = TextStyle::Button.resolve(ui.style());
        let text =
            ui.painter()
                .layout_no_wrap(self.label.to_owned(), font, egui::Color32::PLACEHOLDER);
        let height = text.size().y.max(ui.spacing().interact_size.y);
        let size = Vec2::new(text.size().x + GAP + ICON, height);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Link, ui.is_enabled(), self.label));
        if ui.is_rect_visible(rect) {
            let color = if response.hovered() || response.has_focus() {
                theme.text_primary
            } else {
                theme.text_muted
            };
            let at = Pos2::new(rect.left(), rect.center().y - text.size().y * 0.5);
            let icon = Rect::from_center_size(
                Pos2::new(rect.right() - ICON * 0.5, rect.center().y),
                Vec2::splat(ICON),
            );
            ui.painter().galley(at, text, color);
            paint_icon(ui.painter(), icon, IconId::ExternalLink, color);
        }
        if response.clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(&self.url));
        }
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(&self.url)
    }
}
