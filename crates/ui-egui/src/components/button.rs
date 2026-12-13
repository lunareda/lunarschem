// SPDX-License-Identifier: GPL-3.0-or-later
//! [`UiButton`] and the one painting function shared with the icon button helpers.

use egui::{
    Color32, CornerRadius, CursorIcon, Pos2, Rect, Response, Sense, Stroke, StrokeKind, TextStyle,
    Ui, Vec2, WidgetInfo, WidgetType,
};

use crate::style::icons::{IconId, icon_label_button, paint_icon};
use crate::style::theme::UiTheme;

/// Visual weight of a [`UiButton`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    /// The default action: filled with the selection colour.
    Primary,
    /// Filled and outlined even when idle.
    Secondary,
    /// Background only on hover, press or selection.
    #[default]
    Ghost,
    /// A ghost button tinted with the theme's danger colour.
    Danger,
}

/// Builder for a button with an optional icon and an optional label.
#[derive(Debug, Clone, Copy, Default)]
#[must_use]
pub struct UiButton<'a> {
    icon: Option<IconId>,
    label: Option<&'a str>,
    variant: ButtonVariant,
    selected: Option<bool>,
    disabled: bool,
    tooltip: Option<&'a str>,
}

impl<'a> UiButton<'a> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Make the button a toggle that is currently on or off.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.disabled = !enabled;
        self
    }

    pub fn tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }

    /// Draw the button with colours taken from `theme`.
    pub fn show(self, ui: &mut Ui, theme: &UiTheme) -> Response {
        let color = match self.variant {
            ButtonVariant::Primary | ButtonVariant::Secondary | ButtonVariant::Ghost => {
                theme.text_primary
            }
            ButtonVariant::Danger => theme.danger,
        };
        self.paint(ui, color)
    }

    /// Shared painting for every button form, with an explicit content colour.
    pub(crate) fn paint(self, ui: &mut Ui, color: Color32) -> Response {
        // `add_enabled` rather than a child scope, so wrapping rows still wrap.
        ui.add_enabled(!self.disabled, move |ui: &mut Ui| {
            self.paint_enabled_state(ui, color)
        })
    }

    fn paint_enabled_state(self, ui: &mut Ui, color: Color32) -> Response {
        // A selected button sits on an accent tint, where only the primary text
        // colour stays readable. Danger buttons keep their warning colour.
        let color = if self.selected == Some(true) && self.variant != ButtonVariant::Danger {
            ui.visuals().text_color()
        } else {
            color
        };
        let galley = self.label.map(|label| {
            ui.painter().layout_no_wrap(
                label.to_owned(),
                TextStyle::Button.resolve(ui.style()),
                color,
            )
        });
        // Icon-only buttons are a square, or slightly wider when they toggle.
        let size = match (&galley, self.icon, self.selected) {
            (None, _, None) => Vec2::splat(22.0),
            (None, _, Some(_)) => Vec2::new(24.0, 22.0),
            (Some(text), Some(_), _) => {
                Vec2::new(text.size().x + 28.0, (text.size().y + 6.0).max(22.0))
            }
            (Some(text), None, _) => Vec2::new(
                text.size().x + ui.spacing().button_padding.x * 2.0,
                (text.size().y + ui.spacing().button_padding.y * 2.0)
                    .max(ui.spacing().interact_size.y),
            ),
        };
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| {
            let name = self.label.or(self.tooltip).unwrap_or_default();
            let enabled = ui.is_enabled();
            match self.selected {
                Some(on) => WidgetInfo::selected(WidgetType::Button, enabled, on, name),
                None => WidgetInfo::labeled(WidgetType::Button, enabled, name),
            }
        });
        if ui.is_rect_visible(rect) {
            let primary = self.variant == ButtonVariant::Primary;
            let selected = self.selected.unwrap_or(primary);
            let active = response.hovered() || response.is_pointer_button_down_on();
            let filled = self.variant == ButtonVariant::Secondary;
            let square = galley.is_none() && self.selected.is_none();
            if square {
                let visuals = ui.style().interact(&response);
                if active || filled {
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(4), visuals.bg_fill);
                }
            } else if selected || active || filled {
                let visuals = ui.style().interact_selectable(&response, selected);
                let stroke: Stroke = visuals.bg_stroke;
                ui.painter().rect(
                    rect,
                    CornerRadius::same(5),
                    visuals.bg_fill,
                    stroke,
                    StrokeKind::Inside,
                );
            }
            // egui fades what a disabled widget paints, icon and label alike.
            match (galley, self.icon) {
                (None, Some(icon)) => {
                    let inset = if square { 3.0 } else { 4.0 };
                    paint_icon(ui.painter(), rect.shrink(inset), icon, color);
                }
                (Some(text), Some(icon)) => {
                    let icon_rect = Rect::from_min_size(
                        Pos2::new(rect.left() + 5.0, rect.center().y - 7.0),
                        Vec2::splat(14.0),
                    );
                    paint_icon(ui.painter(), icon_rect, icon, color);
                    let pos = Pos2::new(
                        icon_rect.right() + 5.0,
                        rect.center().y - text.size().y * 0.5,
                    );
                    ui.painter().galley(pos, text, color);
                }
                (Some(text), None) => {
                    let pos = rect.center() - text.size() * 0.5;
                    ui.painter().galley(pos, text, color);
                }
                (None, None) => {}
            }
        }
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        match self.tooltip {
            // egui keeps an open tooltip while the pointer rests in the button,
            // even once a dialog covers it: ask for it only while hovered.
            Some(tip) if response.hovered() => response.on_hover_text(tip),
            Some(tip) => response.on_disabled_hover_text(tip),
            None => response,
        }
    }
}

/// An icon button with its label, or with the label as its tooltip.
pub(crate) fn tool_button(
    ui: &mut Ui,
    icons_only: bool,
    icon: IconId,
    label: &str,
    selected: bool,
    theme: &UiTheme,
) -> Response {
    if icons_only {
        UiButton::new()
            .icon(icon)
            .tooltip(label)
            .selected(selected)
            .paint(ui, theme.text_primary)
    } else {
        icon_label_button(ui, icon, label, selected, theme.text_primary)
    }
}

/// A button for a phone's bottom dock or action bar: its icon above its label,
/// filling `size`, so a finger finds it.
pub(crate) fn stacked_button(
    ui: &mut Ui,
    size: Vec2,
    icon: IconId,
    label: &str,
    selected: bool,
    enabled: bool,
    theme: &UiTheme,
) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, selected, label));
        if ui.is_rect_visible(rect) {
            let active = response.hovered() || response.is_pointer_button_down_on();
            if selected || active {
                let visuals = ui.style().interact_selectable(&response, selected);
                ui.painter().rect(
                    rect.shrink(2.0),
                    CornerRadius::same(8),
                    visuals.bg_fill,
                    visuals.bg_stroke,
                    StrokeKind::Inside,
                );
            }
            let color = if selected {
                ui.visuals().text_color()
            } else {
                theme.text_primary
            };
            let font = TextStyle::Small.resolve(ui.style());
            let text = ui.painter().layout_no_wrap(label.to_owned(), font, color);
            let gap = 3.0;
            let icon_size = 20.0;
            let top = rect.center().y - (icon_size + gap + text.size().y) * 0.5;
            let icon_rect = Rect::from_center_size(
                Pos2::new(rect.center().x, top + icon_size * 0.5),
                Vec2::splat(icon_size),
            );
            paint_icon(ui.painter(), icon_rect, icon, color);
            let pos = Pos2::new(
                rect.center().x - text.size().x * 0.5,
                icon_rect.bottom() + gap,
            );
            ui.painter().galley(pos, text, color);
        }
        response.on_hover_cursor(CursorIcon::PointingHand)
    })
    .inner
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, PointerButton, RawInput, output::OutputEvent};

    use super::*;

    /// Click the button and return what it reports to assistive technology.
    fn click_info(button: UiButton<'static>) -> Option<WidgetInfo> {
        let ctx = egui::Context::default();
        let frame = |events: Vec<Event>| {
            let input = RawInput {
                events,
                ..RawInput::default()
            };
            ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    button.show(ui, &UiTheme::default());
                });
            })
        };
        frame(Vec::new());
        frame(Vec::new());
        // Inside the first widget of the central panel.
        let pos = Pos2::new(14.0, 14.0);
        let press = |pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        frame(press(true));
        frame(press(false))
            .platform_output
            .events
            .into_iter()
            .find_map(|event| match event {
                OutputEvent::Clicked(info) => Some(info),
                _ => None,
            })
    }

    #[test]
    fn buttons_report_their_name_and_state() -> Result<(), &'static str> {
        let labelled =
            click_info(UiButton::new().label("Copy").tooltip("Copy all")).ok_or("no click")?;
        assert_eq!(labelled.label.as_deref(), Some("Copy"));
        assert_eq!(labelled.selected, None);
        assert!(labelled.enabled);

        let toggle = click_info(
            UiButton::new()
                .icon(IconId::Close)
                .tooltip("Close")
                .selected(true),
        )
        .ok_or("no click")?;
        assert_eq!(toggle.label.as_deref(), Some("Close"));
        assert_eq!(toggle.selected, Some(true));
        Ok(())
    }
}
