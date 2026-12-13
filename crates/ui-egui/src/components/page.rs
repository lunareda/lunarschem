// SPDX-License-Identifier: GPL-3.0-or-later
//! [`Page`] and [`page_header`]: what a form or a floating window becomes on
//! a phone ([the mobile plan](../../../../plan/mobile-browser-layout.md),
//! section 3): the whole screen below the top bar, with a title row that has
//! Back on the left and the page's own actions on the right.

use egui::{
    Align, Context, CursorIcon, Id, Label, Layout, Rect, Response, Sense, TextStyle, Ui, Vec2,
};

use super::overlay::Overlay;
use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;
use crate::style::typography::panel_title;

/// Height of a page's title row, and of what is tapped in it.
pub const PAGE_HEADER_HEIGHT: f32 = 44.0;
/// Width of the Back button.
const BACK_WIDTH: f32 = 72.0;

/// What became of one frame of a [`page_header`].
pub struct PageHeader<R> {
    pub inner: R,
    /// The Back button.
    pub back: Response,
    /// The whole row.
    pub rect: Rect,
}

/// A page's title row: Back, the icon and title, then `actions` laid out from
/// the right edge, given the width the row leaves them.
pub fn page_header<R>(
    ui: &mut Ui,
    theme: &UiTheme,
    title: &str,
    icon: Option<IconId>,
    actions: impl FnOnce(&mut Ui, f32) -> R,
) -> PageHeader<R> {
    let width = ui.available_width();
    let row = ui.allocate_ui_with_layout(
        Vec2::new(width, PAGE_HEADER_HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_size(Vec2::new(width, PAGE_HEADER_HEIGHT));
            let back = back_button(ui, theme);
            if let Some(icon) = icon {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(ui.painter(), rect, icon, theme.accent);
            }
            let title = ui.add(Label::new(panel_title(title, theme)).truncate());
            let room = (width - back.rect.width() - title.rect.width() - 40.0).max(0.0);
            let inner = ui
                .with_layout(Layout::right_to_left(Align::Center), |ui| actions(ui, room))
                .inner;
            (back, inner)
        },
    );
    let (back, inner) = row.inner;
    PageHeader {
        inner,
        back,
        rect: row.response.rect,
    }
}

/// A chevron and "Back", 44 pt tall.
fn back_button(ui: &mut Ui, theme: &UiTheme) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(BACK_WIDTH, PAGE_HEADER_HEIGHT), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        if response.hovered() || response.is_pointer_button_down_on() {
            let visuals = ui.style().interact(&response);
            ui.painter()
                .rect_filled(rect.shrink(4.0), 6.0, visuals.bg_fill);
        }
        let icon = Rect::from_center_size(
            egui::pos2(rect.left() + 14.0, rect.center().y),
            Vec2::splat(18.0),
        );
        paint_icon(ui.painter(), icon, IconId::ChevronLeft, theme.accent);
        let font = TextStyle::Button.resolve(ui.style());
        ui.painter().text(
            egui::pos2(icon.right() + 2.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Back",
            font,
            theme.accent,
        );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Back"));
    response
}

/// A page over all of its bounds, with a [`page_header`] above the caller's
/// body. Nothing behind it takes input.
#[must_use]
pub struct Page<'a> {
    id: Id,
    bounds: Rect,
    title: &'a str,
    icon: Option<IconId>,
}

/// What became of one frame of a [`Page`].
pub struct PageResponse<R> {
    pub inner: R,
    /// The whole page.
    pub rect: Rect,
    /// The Back button, to register for tests.
    pub back_rect: Rect,
    /// Back was pressed.
    pub back: bool,
}

impl<'a> Page<'a> {
    pub fn new(id: Id, bounds: Rect, title: &'a str) -> Self {
        Self {
            id,
            bounds,
            title,
            icon: None,
        }
    }

    pub fn icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Draw the page. `actions` fills the right of the title row.
    pub fn show<R>(
        self,
        ctx: &Context,
        theme: &UiTheme,
        actions: impl FnOnce(&mut Ui, f32),
        body: impl FnOnce(&mut Ui) -> R,
    ) -> PageResponse<R> {
        let shown = Overlay::bottom(self.id, self.bounds, self.bounds.height())
            .backdrop(true)
            .show(ctx, theme, |ui| {
                let header = page_header(ui, theme, self.title, self.icon, actions);
                ui.separator();
                let inner = body(ui);
                (header.back, inner)
            });
        let (back, inner) = shown.inner;
        PageResponse {
            inner,
            rect: shown.rect,
            back_rect: back.rect,
            back: back.clicked(),
        }
    }
}
