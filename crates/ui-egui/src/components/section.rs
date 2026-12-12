// SPDX-License-Identifier: GPL-3.0-or-later
//! [`Section`]: a titled part of a panel that folds open and shut.
//!
//! Panels used to fold their parts with a selectable label and a flag. The
//! shared header has a chevron that shows the state, the title with an
//! optional count, and a slot on the right for small actions.

use egui::{CursorIcon, Layout, Rect, Response, Sense, Ui, Vec2};

use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;

/// What a [`Section`] reports after drawing its header.
#[derive(Debug)]
pub struct SectionResponse<R> {
    /// The header row; a click on it folds or opens the section.
    pub header: Response,
    /// The open state was flipped this frame.
    pub toggled: bool,
    /// What the body returned, when it was drawn.
    pub body: Option<R>,
}

/// A foldable part of a panel, open while `*open` is true.
#[must_use]
pub struct Section<'a> {
    title: &'a str,
    open: &'a mut bool,
    count: Option<usize>,
}

impl<'a> Section<'a> {
    pub fn new(title: &'a str, open: &'a mut bool) -> Self {
        Self {
            title,
            open,
            count: None,
        }
    }

    /// A count shown after the title.
    pub fn count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }

    /// Draw the header with `actions` on its right, then `body` when open.
    pub fn show<R>(
        self,
        ui: &mut Ui,
        theme: &UiTheme,
        actions: impl FnOnce(&mut Ui),
        body: impl FnOnce(&mut Ui) -> R,
    ) -> SectionResponse<R> {
        let open_after = self.header(ui, theme, actions);
        let body = open_after.0.then(|| body(ui));
        SectionResponse {
            header: open_after.1,
            toggled: open_after.2,
            body,
        }
    }

    /// Draw only the header, for a caller that draws the body itself while
    /// the section is open.
    pub fn show_header(
        self,
        ui: &mut Ui,
        theme: &UiTheme,
        actions: impl FnOnce(&mut Ui),
    ) -> SectionResponse<()> {
        let (open, header, toggled) = self.header(ui, theme, actions);
        SectionResponse {
            header,
            toggled,
            body: open.then_some(()),
        }
    }

    fn header(
        self,
        ui: &mut Ui,
        theme: &UiTheme,
        actions: impl FnOnce(&mut Ui),
    ) -> (bool, Response, bool) {
        let Self { title, open, count } = self;
        let height = ui.spacing().interact_size.y.max(20.0);
        let width = ui.available_width();
        let (row, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        // Actions first, from the right, so the header click leaves them alone.
        let mut actions_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row)
                .layout(Layout::right_to_left(egui::Align::Center)),
        );
        actions(&mut actions_ui);
        let actions_left = actions_ui.min_rect().left().min(row.right());
        let title_rect = Rect::from_min_max(row.min, egui::pos2(actions_left - 4.0, row.max.y));
        let header = ui
            .interact(title_rect, ui.id().with(("section", title)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        header.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, *open, title)
        });
        let toggled = header.clicked();
        if toggled {
            *open = !*open;
        }
        if ui.is_rect_visible(title_rect) {
            if header.hovered() {
                ui.painter().rect_filled(
                    title_rect,
                    egui::CornerRadius::same(4),
                    ui.visuals().widgets.hovered.weak_bg_fill,
                );
            }
            let icon = if *open {
                IconId::ChevronDown
            } else {
                IconId::ChevronRight
            };
            let icon_rect = Rect::from_center_size(
                egui::pos2(title_rect.left() + 9.0, title_rect.center().y),
                Vec2::splat(12.0),
            );
            paint_icon(ui.painter(), icon_rect, icon, theme.text_muted);
            let text = match count {
                Some(n) => format!("{title} ({n})"),
                None => title.to_owned(),
            };
            let font = egui::TextStyle::Button.resolve(ui.style());
            ui.painter().text(
                egui::pos2(icon_rect.right() + 6.0, title_rect.center().y),
                egui::Align2::LEFT_CENTER,
                text,
                font,
                theme.text_primary,
            );
        }
        (*open, header, toggled)
    }
}
