// SPDX-License-Identifier: GPL-3.0-or-later
//! [`Segmented`]: one choice out of a few, drawn as a row of joined pills.
//!
//! It replaces the loops of `selectable_label` that every panel used to write
//! for itself. One look for every switcher: the picked option sits on the
//! selection tint with an accent bar under it, an option may carry a count
//! badge, and Left or Right moves the choice while an option has focus.

use egui::{
    CornerRadius, CursorIcon, Key, Pos2, Rect, Response, Sense, Stroke, StrokeKind, TextStyle, Ui,
    Vec2, WidgetInfo, WidgetType,
};

use crate::style::theme::UiTheme;

/// One option of a [`Segmented`] row.
#[derive(Debug, Clone)]
pub struct Segment<T> {
    pub value: T,
    pub label: String,
    pub badge: Option<usize>,
    pub tooltip: Option<String>,
}

impl<T> Segment<T> {
    pub fn new(value: T, label: impl Into<String>) -> Self {
        Self {
            value,
            label: label.into(),
            badge: None,
            tooltip: None,
        }
    }

    /// A count shown after the label, left out when it is zero.
    #[must_use]
    pub fn badge(mut self, count: usize) -> Self {
        self.badge = (count > 0).then_some(count);
        self
    }

    #[must_use]
    pub fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
}

/// What a [`Segmented`] row reports after drawing.
#[derive(Debug)]
pub struct SegmentedResponse<T> {
    /// The option pressed, or chosen with the arrow keys, this frame. Set
    /// even when it was already the current one.
    pub picked: Option<T>,
    /// Each option with its response, in the order given, for callers that
    /// register rects or add context menus.
    pub options: Vec<(T, Response)>,
}

impl<T: PartialEq> SegmentedResponse<T> {
    /// The pick, only when it differs from `current`.
    pub fn changed_from(&self, current: &T) -> Option<&T> {
        self.picked.as_ref().filter(|picked| *picked != current)
    }

    /// The response of one option.
    pub fn response(&self, value: &T) -> Option<&Response> {
        self.options
            .iter()
            .find(|(v, _)| v == value)
            .map(|(_, response)| response)
    }
}

/// A row of joined options with one of them current.
#[must_use]
pub struct Segmented<T> {
    segments: Vec<Segment<T>>,
    current: Option<T>,
    wrap: bool,
}

impl<T: Clone + PartialEq> Segmented<T> {
    /// `current` may match no option; then none is drawn as picked.
    pub fn new(current: Option<T>) -> Self {
        Self {
            segments: Vec::new(),
            current,
            wrap: true,
        }
    }

    pub fn option(mut self, value: T, label: impl Into<String>) -> Self {
        self.segments.push(Segment::new(value, label));
        self
    }

    pub fn options<L: Into<String>>(mut self, options: impl IntoIterator<Item = (T, L)>) -> Self {
        self.segments.extend(
            options
                .into_iter()
                .map(|(value, label)| Segment::new(value, label)),
        );
        self
    }

    pub fn segment(mut self, segment: Segment<T>) -> Self {
        self.segments.push(segment);
        self
    }

    pub fn segments(mut self, segments: impl IntoIterator<Item = Segment<T>>) -> Self {
        self.segments.extend(segments);
        self
    }

    /// Keep every option on one line instead of wrapping in a narrow panel.
    pub fn single_line(mut self) -> Self {
        self.wrap = false;
        self
    }

    pub fn show(self, ui: &mut Ui, theme: &UiTheme) -> SegmentedResponse<T> {
        let Self {
            segments,
            current,
            wrap,
        } = self;
        let mut options: Vec<(T, Response)> = Vec::with_capacity(segments.len());
        let draw = |ui: &mut Ui, options: &mut Vec<(T, Response)>| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for segment in &segments {
                let selected = current.as_ref() == Some(&segment.value);
                let response = paint_segment(ui, segment, selected, theme);
                options.push((segment.value.clone(), response));
            }
        };
        if wrap {
            ui.horizontal_wrapped(|ui| draw(ui, &mut options));
        } else {
            ui.horizontal(|ui| draw(ui, &mut options));
        }

        let mut picked = options
            .iter()
            .find(|(_, response)| response.clicked())
            .map(|(value, _)| value.clone());
        if picked.is_none() {
            picked = arrow_pick(ui, &options);
        }
        SegmentedResponse { picked, options }
    }
}

/// Left or Right while an option has focus picks its neighbour.
fn arrow_pick<T: Clone>(ui: &Ui, options: &[(T, Response)]) -> Option<T> {
    let focused = options.iter().position(|(_, r)| r.has_focus())?;
    let (left, right) = ui.input(|i| {
        (
            i.key_pressed(Key::ArrowLeft),
            i.key_pressed(Key::ArrowRight),
        )
    });
    let next = match (left, right) {
        (true, false) => focused.checked_sub(1)?,
        (false, true) => focused + 1,
        _ => return None,
    };
    let (value, response) = options.get(next)?;
    response.request_focus();
    Some(value.clone())
}

fn paint_segment<T>(
    ui: &mut Ui,
    segment: &Segment<T>,
    selected: bool,
    theme: &UiTheme,
) -> Response {
    let text_color = if selected {
        ui.visuals().text_color()
    } else {
        theme.text_muted
    };
    let font = TextStyle::Button.resolve(ui.style());
    let text = match segment.badge {
        Some(count) => format!("{}  {count}", segment.label),
        None => segment.label.clone(),
    };
    let galley = ui.painter().layout_no_wrap(text, font, text_color);
    let pad = ui.spacing().button_padding;
    let size = Vec2::new(
        galley.size().x + pad.x * 2.0,
        (galley.size().y + pad.y * 2.0).max(ui.spacing().interact_size.y),
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            &segment.label,
        )
    });
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered() || response.has_focus();
        let radius = CornerRadius::same(5);
        if selected {
            let fill = ui.visuals().selection.bg_fill;
            ui.painter()
                .rect(rect, radius, fill, Stroke::NONE, StrokeKind::Inside);
            let bar = Rect::from_min_max(
                Pos2::new(rect.left() + 6.0, rect.bottom() - 2.0),
                Pos2::new(rect.right() - 6.0, rect.bottom()),
            );
            ui.painter()
                .rect_filled(bar, CornerRadius::same(1), theme.accent);
        } else if hovered {
            let fill = ui.visuals().widgets.hovered.weak_bg_fill;
            ui.painter().rect_filled(rect, radius, fill);
        }
        ui.painter()
            .galley(rect.center() - galley.size() * 0.5, galley, text_color);
    }
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    match &segment.tooltip {
        Some(tip) => response.on_hover_text(tip.as_str()),
        None => response,
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, PointerButton, RawInput};

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Lang {
        Lua,
        Tcl,
        Python,
    }

    fn row(ctx: &egui::Context, current: Lang, events: Vec<Event>) -> SegmentedResponse<Lang> {
        let mut out = None;
        let _ = ctx.run(
            RawInput {
                events,
                ..RawInput::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    out = Some(
                        Segmented::new(Some(current))
                            .option(Lang::Lua, "Lua")
                            .option(Lang::Tcl, "Tcl")
                            .segment(Segment::new(Lang::Python, "Python").badge(2))
                            .show(ui, &UiTheme::default()),
                    );
                });
            },
        );
        out.unwrap_or(SegmentedResponse {
            picked: None,
            options: Vec::new(),
        })
    }

    #[test]
    fn a_click_picks_and_the_arrows_move_the_choice() -> Result<(), &'static str> {
        let ctx = egui::Context::default();
        let first = row(&ctx, Lang::Lua, Vec::new());
        let tcl = first
            .response(&Lang::Tcl)
            .ok_or("no Tcl option")?
            .rect
            .center();
        let press = |pressed| Event::PointerButton {
            pos: tcl,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        row(&ctx, Lang::Lua, vec![Event::PointerMoved(tcl), press(true)]);
        let clicked = row(&ctx, Lang::Lua, vec![press(false)]);
        assert_eq!(clicked.changed_from(&Lang::Lua), Some(&Lang::Tcl));

        // Focus the Tcl option, then Right moves to Python.
        clicked
            .response(&Lang::Tcl)
            .ok_or("no Tcl option")?
            .request_focus();
        row(&ctx, Lang::Tcl, Vec::new());
        let key = Event::Key {
            key: Key::ArrowRight,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let moved = row(&ctx, Lang::Tcl, vec![key]);
        assert_eq!(moved.picked, Some(Lang::Python));
        Ok(())
    }
}
