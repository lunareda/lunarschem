// SPDX-License-Identifier: GPL-3.0-or-later
//! A card's header row outside the panel host: optional icon, title, an actions
//! slot and an optional fold chevron. Used by the Home menu card.

use egui::{Align, Layout, Rect, Ui};

use crate::components::button::UiButton;
use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;
use crate::style::typography::panel_title;

/// Builder for a card header.
pub struct CardHeader<'a> {
    title: &'a str,
    icon: Option<IconId>,
    fold: Option<bool>,
}

/// What the header reported this frame.
pub struct CardHeaderResponse<R> {
    pub inner: R,
    /// The fold chevron was clicked.
    pub fold_clicked: bool,
    /// Where the fold chevron is (empty without one).
    pub fold_rect: Rect,
}

impl<'a> CardHeader<'a> {
    #[must_use]
    pub fn new(title: &'a str) -> Self {
        Self {
            title,
            icon: None,
            fold: None,
        }
    }

    #[must_use]
    pub fn icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Show a fold chevron; `folded` picks its direction (left folds, right unfolds).
    #[must_use]
    pub fn fold(mut self, folded: bool) -> Self {
        self.fold = Some(folded);
        self
    }

    /// Draw the header; `actions` adds buttons on the right, before the chevron.
    pub fn show<R>(
        self,
        ui: &mut Ui,
        theme: &UiTheme,
        actions: impl FnOnce(&mut Ui) -> R,
    ) -> CardHeaderResponse<R> {
        let mut fold_clicked = false;
        let mut fold_rect = Rect::NOTHING;
        let row = ui.horizontal(|ui| {
            if let Some(icon) = self.icon {
                let (rect, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
                paint_icon(ui.painter(), rect, icon, theme.text_muted);
            }
            if !self.title.is_empty() {
                ui.label(panel_title(self.title, theme));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(folded) = self.fold {
                    let (icon, tip) = if folded {
                        (IconId::ChevronRight, "Expand menu")
                    } else {
                        (IconId::ChevronLeft, "Collapse menu")
                    };
                    let resp = UiButton::new().icon(icon).tooltip(tip).show(ui, theme);
                    fold_clicked = resp.clicked();
                    fold_rect = resp.rect;
                }
                actions(ui)
            })
            .inner
        });
        CardHeaderResponse {
            inner: row.inner,
            fold_clicked,
            fold_rect,
        }
    }
}
