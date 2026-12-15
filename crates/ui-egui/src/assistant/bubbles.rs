// SPDX-License-Identifier: GPL-3.0-or-later
//! Chat bubbles for the AI panel: the user's messages on the right, answers on
//! the left, and tool calls as small muted lines between them. Both the model
//! chat and a coding assistant's conversation draw with these, so they look alike.
//! Answers are Markdown (see [`markdown`]); the user's own text stays plain.

use egui::{Align, CornerRadius, Frame, Layout, Margin, Response, RichText, Stroke, Ui};

use crate::assistant::markdown;
use crate::style::theme::UiTheme;

/// Spacing for the normal or the compact panel.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BubbleStyle {
    pub compact: bool,
}

impl BubbleStyle {
    const fn margin(self) -> Margin {
        if self.compact {
            Margin::symmetric(7, 4)
        } else {
            Margin::symmetric(10, 7)
        }
    }

    /// Width the margins and the outline take beside the text.
    fn side_space(self) -> f32 {
        self.margin().sum().x + 2.0
    }

    pub(crate) const fn gap(self) -> f32 {
        if self.compact { 3.0 } else { 8.0 }
    }

    fn text(self, text: &str) -> RichText {
        let rich = RichText::new(text);
        if self.compact { rich.small() } else { rich }
    }
}

/// Widest a bubble gets, as a share of the panel's width.
const BUBBLE_SHARE: f32 = 0.86;

/// Text broken into lines no wider than `width`. A label in a row does not wrap by
/// itself, and a bubble needs its text's real width to fit around it.
fn wrapped(ui: &Ui, text: RichText, width: f32) -> std::sync::Arc<egui::Galley> {
    egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        width.max(1.0),
        egui::TextStyle::Body,
    )
}

/// The user's message, on the right in the accent colour.
pub(crate) fn user_bubble(ui: &mut Ui, text: &str, theme: &UiTheme, style: BubbleStyle) {
    let max = ui.available_width() * BUBBLE_SHARE;
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        Frame::new()
            .fill(theme.accent.gamma_multiply(0.18))
            .stroke(Stroke::new(1.0_f32, theme.accent.gamma_multiply(0.45)))
            .corner_radius(CornerRadius::same(theme.card_rounding))
            .inner_margin(style.margin())
            .show(ui, |ui| {
                let text = style.text(text).color(theme.text_primary);
                ui.add(egui::Label::new(wrapped(
                    ui,
                    text,
                    max - style.side_space(),
                )));
            });
    });
}

/// An answer, on the left, with its Markdown formatted. `footer` draws small
/// actions (Copy, Retry) under it; those act on the raw text.
pub(crate) fn answer_bubble(
    ui: &mut Ui,
    text: &str,
    theme: &UiTheme,
    style: BubbleStyle,
    footer: impl FnOnce(&mut Ui),
) -> Response {
    let max = ui.available_width() * BUBBLE_SHARE;
    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
        Frame::new()
            .fill(theme.surface_elevated)
            .stroke(Stroke::new(1.0_f32, theme.border_subtle))
            .corner_radius(CornerRadius::same(theme.card_rounding))
            .inner_margin(style.margin())
            .show(ui, |ui| {
                // The bubble sits in a row, so its own parts are stacked here.
                ui.vertical(|ui| {
                    let width = max - style.side_space();
                    markdown::show(ui, text, theme, style.compact, width);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        footer(ui);
                    });
                });
            })
            .response
    })
    .inner
}

/// One tool the model or assistant used, as a small line under its answer.
pub(crate) fn tool_line(ui: &mut Ui, text: &str, failed: bool, theme: &UiTheme) {
    let color = if failed {
        theme.danger
    } else {
        theme.text_muted
    };
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(RichText::new(text).small().color(color));
    });
}

/// A small text button for bubble footers.
pub(crate) fn footer_button(ui: &mut Ui, label: &str, theme: &UiTheme) -> Response {
    ui.add(
        egui::Button::new(RichText::new(label).small().color(theme.text_muted))
            .frame(false)
            .small(),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}
