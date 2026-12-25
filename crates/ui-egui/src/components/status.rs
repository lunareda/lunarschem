// SPDX-License-Identifier: GPL-3.0-or-later
//! Small status widgets: [`badge`], [`status_dot`], [`empty_state`] and
//! [`inline_message`]. They use only the theme's status colours, so a Stale
//! badge in the waveform viewer and one in the netlist look the same.

use egui::{Color32, CornerRadius, Response, RichText, Sense, Ui, Vec2};

use crate::style::theme::UiTheme;

/// How serious a status is. Picks the theme colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Neutral,
    Info,
    Success,
    Warning,
    Danger,
}

impl Tone {
    pub fn color(self, theme: &UiTheme) -> Color32 {
        match self {
            Tone::Neutral => theme.text_muted,
            Tone::Info => theme.info,
            Tone::Success => theme.success,
            Tone::Warning => theme.warning,
            Tone::Danger => theme.danger,
        }
    }
}

/// A short label in a tinted pill, such as "Stale" or "2 pending".
pub fn badge(ui: &mut Ui, text: &str, tone: Tone, theme: &UiTheme) -> Response {
    let color = tone.color(theme);
    let font = egui::TextStyle::Small.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let size = galley.size() + Vec2::new(10.0, 4.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text));
    if ui.is_rect_visible(rect) {
        let fill = color.gamma_multiply(0.16);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme.pill_rounding), fill);
        ui.painter()
            .galley(rect.center() - galley.size() * 0.5, galley, color);
    }
    response
}

/// A filled dot in the tone's colour, for a one-glance state.
pub fn status_dot(ui: &mut Ui, tone: Tone, theme: &UiTheme) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter()
            .circle_filled(rect.center(), 4.0, tone.color(theme));
    }
    response
}

/// What a panel shows when it has nothing to list: a title and one line on
/// how to fill it.
pub fn empty_state(ui: &mut Ui, title: &str, hint: &str, theme: &UiTheme) {
    ui.add_space(8.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(title).strong().color(theme.text_primary));
        if !hint.is_empty() {
            ui.label(RichText::new(hint).small().color(theme.text_muted));
        }
    });
    ui.add_space(8.0);
}

/// One line of status text in the tone's colour, such as a field's error.
pub fn inline_message(ui: &mut Ui, text: &str, tone: Tone, theme: &UiTheme) -> Response {
    ui.label(RichText::new(text).small().color(tone.color(theme)))
}
