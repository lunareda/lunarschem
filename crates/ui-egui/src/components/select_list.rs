// SPDX-License-Identifier: GPL-3.0-or-later
//! [`SelectList`]: a list of rows with one selected, driven by mouse or keys.
//!
//! The component picker had arrow keys; the command palette and the signal
//! list had none, and none of them scrolled to the selected row. The shared
//! list moves the selection with Up and Down, reports Enter and double click
//! as "activate", scrolls the selection into view, and gives every row a
//! leading slot (a star, a dot), a badge and a trailing caption.

use egui::{
    Align, Align2, CornerRadius, CursorIcon, Key, Response, Sense, TextStyle, Ui, Vec2, WidgetInfo,
    WidgetType,
};

use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;

/// One row of a [`SelectList`].
#[derive(Debug, Clone)]
pub struct ListRow<'a> {
    pub label: &'a str,
    /// Muted text on the right, such as a category or a shortcut.
    pub trailing: Option<&'a str>,
    pub enabled: bool,
    /// Leave room for an icon before the label, and draw this one if set.
    pub icon_slot: bool,
    pub icon: Option<IconId>,
    /// A muted group label drawn above the first row of each group.
    pub section: Option<&'a str>,
}

impl<'a> ListRow<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            trailing: None,
            enabled: true,
            icon_slot: false,
            icon: None,
            section: None,
        }
    }

    /// An icon before the label. `None` keeps the space, so labels line up.
    #[must_use]
    pub fn icon(mut self, icon: Option<IconId>) -> Self {
        self.icon_slot = true;
        self.icon = icon;
        self
    }

    #[must_use]
    pub fn section(mut self, label: &'a str) -> Self {
        self.section = Some(label);
        self
    }

    #[must_use]
    pub fn trailing(mut self, text: &'a str) -> Self {
        self.trailing = Some(text);
        self
    }

    #[must_use]
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// What a [`SelectList`] reports after drawing.
#[derive(Debug, Default)]
pub struct ListResponse {
    /// The selected row changed to this index.
    pub selected: Option<usize>,
    /// This row was double clicked, or Enter pressed with it selected.
    pub activated: Option<usize>,
    /// Each row's response, by index.
    pub rows: Vec<Response>,
}

/// Rows with `selected` as the current one. Keys act only while `keyboard`
/// is true, so two lists on one screen do not both move.
#[must_use]
pub struct SelectList {
    selected: Option<usize>,
    keyboard: bool,
    activate_on_click: bool,
}

impl SelectList {
    pub fn new(selected: Option<usize>) -> Self {
        Self {
            selected,
            keyboard: false,
            activate_on_click: false,
        }
    }

    /// Up, Down and Enter drive this list.
    pub fn keyboard(mut self, on: bool) -> Self {
        self.keyboard = on;
        self
    }

    /// A single click activates a row, as in a menu.
    pub fn activate_on_click(mut self) -> Self {
        self.activate_on_click = true;
        self
    }

    /// Draw `rows`. `leading` draws an optional slot before each label.
    pub fn show(
        self,
        ui: &mut Ui,
        theme: &UiTheme,
        rows: &[ListRow<'_>],
        mut leading: impl FnMut(&mut Ui, usize),
    ) -> ListResponse {
        let mut out = ListResponse::default();
        let mut current = self.selected.filter(|&i| i < rows.len());
        if self.keyboard && !rows.is_empty() {
            let (down, up, enter) = ui.input(|i| {
                (
                    i.key_pressed(Key::ArrowDown),
                    i.key_pressed(Key::ArrowUp),
                    i.key_pressed(Key::Enter),
                )
            });
            let moved = if down {
                Some(next_enabled(rows, current, 1))
            } else if up {
                Some(next_enabled(rows, current, -1))
            } else {
                None
            };
            if let Some(Some(next)) = moved
                && Some(next) != current
            {
                current = Some(next);
                out.selected = Some(next);
            }
            if enter {
                out.activated = current
                    .or_else(|| next_enabled(rows, None, 1))
                    .filter(|&i| rows.get(i).is_some_and(|r| r.enabled));
            }
        }
        let scroll_to = out.selected;
        let mut last_section = None;
        for (index, row) in rows.iter().enumerate() {
            if row.section.is_some() && row.section != last_section {
                if let Some(section) = row.section {
                    ui.add_space(if index == 0 { 0.0 } else { 4.0 });
                    ui.label(
                        egui::RichText::new(section)
                            .text_style(TextStyle::Small)
                            .color(theme.text_muted),
                    );
                }
                last_section = row.section;
            }
            let is_selected = current == Some(index);
            let response = ui
                .add_enabled_ui(row.enabled, |ui| {
                    ui.horizontal(|ui| {
                        leading(ui, index);
                        paint_row(ui, row, is_selected, theme)
                    })
                    .inner
                })
                .inner;
            if scroll_to == Some(index) {
                response.scroll_to_me(Some(Align::Center));
            }
            if response.clicked() {
                if current != Some(index) {
                    out.selected = Some(index);
                }
                if self.activate_on_click {
                    out.activated = Some(index);
                }
            }
            if response.double_clicked() {
                out.activated = Some(index);
            }
            out.rows.push(response);
        }
        out
    }
}

/// The next enabled row in `step`'s direction, stopping at the ends.
fn next_enabled(rows: &[ListRow<'_>], from: Option<usize>, step: isize) -> Option<usize> {
    let len = rows.len() as isize;
    let mut index = match from {
        Some(i) => i as isize + step,
        None if step > 0 => 0,
        None => len - 1,
    };
    while (0..len).contains(&index) {
        let i = index as usize;
        if rows.get(i).is_some_and(|r| r.enabled) {
            return Some(i);
        }
        index += step;
    }
    from
}

/// One row on its own, for lists where several rows can be selected at once.
pub fn list_row(ui: &mut Ui, row: &ListRow<'_>, selected: bool, theme: &UiTheme) -> Response {
    paint_row(ui, row, selected, theme)
}

fn paint_row(ui: &mut Ui, row: &ListRow<'_>, selected: bool, theme: &UiTheme) -> Response {
    let height = ui.spacing().interact_size.y;
    let width = ui.available_width().max(40.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            row.label,
        )
    });
    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        if selected {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), visuals.selection.bg_fill);
        } else if response.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(4),
                visuals.widgets.hovered.weak_bg_fill,
            );
        }
        let text_color = if ui.is_enabled() {
            visuals.text_color()
        } else {
            theme.text_muted
        };
        let font = TextStyle::Button.resolve(ui.style());
        let painter = ui.painter_at(rect);
        let mut label_x = 6.0;
        if row.icon_slot {
            let side = (height - 6.0).max(8.0);
            if let Some(icon) = row.icon {
                let icon_rect = egui::Rect::from_center_size(
                    rect.left_center() + Vec2::new(6.0 + side / 2.0, 0.0),
                    Vec2::splat(side),
                );
                paint_icon(&painter, icon_rect, icon, text_color);
            }
            label_x += side + 6.0;
        }
        painter.text(
            rect.left_center() + Vec2::new(label_x, 0.0),
            Align2::LEFT_CENTER,
            row.label,
            font.clone(),
            text_color,
        );
        if let Some(trailing) = row.trailing {
            let small = TextStyle::Small.resolve(ui.style());
            painter.text(
                rect.right_center() - Vec2::new(6.0, 0.0),
                Align2::RIGHT_CENTER,
                trailing,
                small,
                theme.text_muted,
            );
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, RawInput};

    use super::*;

    fn press(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn arrows_skip_disabled_rows_and_enter_activates() {
        let ctx = egui::Context::default();
        let rows = [
            ListRow::new("Wire"),
            ListRow::new("Probe").enabled(false),
            ListRow::new("Zoom"),
        ];
        let run = |selected, events| {
            let mut out = ListResponse::default();
            let _ = ctx.run(
                RawInput {
                    events,
                    ..RawInput::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        out = SelectList::new(selected).keyboard(true).show(
                            ui,
                            &UiTheme::default(),
                            &rows,
                            |_, _| {},
                        );
                    });
                },
            );
            out
        };
        assert_eq!(run(Some(0), vec![press(Key::ArrowDown)]).selected, Some(2));
        assert_eq!(run(Some(2), vec![press(Key::ArrowDown)]).selected, None);
        assert_eq!(run(Some(2), vec![press(Key::Enter)]).activated, Some(2));
        assert_eq!(run(None, vec![press(Key::Enter)]).activated, Some(0));
    }
}
