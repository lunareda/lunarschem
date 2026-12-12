// SPDX-License-Identifier: GPL-3.0-or-later
//! [`UiButton`] and the one painting function shared with the icon button helpers.

use egui::{
    Color32, CornerRadius, CursorIcon, Pos2, Rect, Response, Sense, Stroke, StrokeKind, TextStyle,
    Ui, Vec2, WidgetInfo, WidgetType,
};

use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;

/// Visual weight of a [`UiButton`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonVariant {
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
            ButtonVariant::Secondary | ButtonVariant::Ghost => theme.text_primary,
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
            let selected = self.selected.unwrap_or(false);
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
            let tint = if self.disabled {
                color.linear_multiply(0.4)
            } else {
                color
            };
            match (galley, self.icon) {
                (None, Some(icon)) => {
                    let inset = if square { 3.0 } else { 4.0 };
                    paint_icon(ui.painter(), rect.shrink(inset), icon, tint);
                }
                (Some(text), Some(icon)) => {
                    let icon_rect = Rect::from_min_size(
                        Pos2::new(rect.left() + 5.0, rect.center().y - 7.0),
                        Vec2::splat(14.0),
                    );
                    paint_icon(ui.painter(), icon_rect, icon, tint);
                    let pos = Pos2::new(
                        icon_rect.right() + 5.0,
                        rect.center().y - text.size().y * 0.5,
                    );
                    ui.painter().galley(pos, text, tint);
                }
                (Some(text), None) => {
                    let pos = rect.center() - text.size() * 0.5;
                    ui.painter().galley(pos, text, tint);
                }
                (None, None) => {}
            }
        }
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        match self.tooltip {
            Some(tip) => response.on_hover_text(tip).on_disabled_hover_text(tip),
            None => response,
        }
    }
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
    fn a_selected_button_draws_its_label_in_the_text_colour() {
        let ctx = egui::Context::default();
        let theme = UiTheme::default();
        theme.apply(&ctx);
        for (selected, expected) in [(true, theme.text_primary), (false, theme.accent)] {
            let out = ctx.run(RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    UiButton::new()
                        .label("Grid")
                        .selected(selected)
                        .paint(ui, theme.accent);
                });
            });
            let colors: Vec<Color32> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => t.galley.job.sections.first().map(|s| s.format.color),
                    _ => None,
                })
                .collect();
            assert_eq!(colors, [expected], "selected: {selected}");
        }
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
