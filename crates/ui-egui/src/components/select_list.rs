// SPDX-License-Identifier: GPL-3.0-or-later
//! [`SelectList`]: a list of rows with one selected, driven by mouse or keys.
//!
//! The component picker had arrow keys; the command palette and the signal
//! list had none, and none of them scrolled to the selected row. The shared
//! list moves the selection with Up and Down, reports Enter and double click
//! as "activate", scrolls the selection into view, and gives every row a
//! leading slot (a star, a dot), a badge and a trailing caption.

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Galley, Key, Response, Sense,
    TextStyle, Ui, Vec2, WidgetInfo, WidgetType,
};
use std::sync::Arc;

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
    /// How deep the row is in a tree.
    pub depth: usize,
    pub icon: Option<IconId>,
    /// A muted group label drawn above the first row of each group.
    pub section: Option<&'a str>,
    /// Allow pointer drags to originate on this row (e.g. file-tree drag-and-drop).
    pub draggable: bool,
}

impl<'a> ListRow<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            trailing: None,
            enabled: true,
            icon_slot: false,
            depth: 0,
            icon: None,
            section: None,
            draggable: false,
        }
    }

    /// An icon before the label. `None` keeps the space, so labels line up.
    #[must_use]
    pub fn icon(mut self, icon: Option<IconId>) -> Self {
        self.icon_slot = true;
        self.icon = icon;
        self
    }

    /// Indent the row as one `depth` levels down in a tree.
    #[must_use]
    pub fn depth(mut self, depth: usize) -> Self {
        self.depth = depth;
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

    #[must_use]
    pub fn draggable(mut self, draggable: bool) -> Self {
        self.draggable = draggable;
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
    let sense = if row.draggable && row.enabled {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), sense);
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
        let indent = 14.0 * row.depth.min(12) as f32;
        let mut label_x = 6.0 + indent;
        if row.icon_slot {
            let side = (height - 6.0).max(8.0);
            if let Some(icon) = row.icon {
                let icon_rect = egui::Rect::from_center_size(
                    rect.left_center() + Vec2::new(6.0 + indent + side / 2.0, 0.0),
                    Vec2::splat(side),
                );
                paint_icon(&painter, icon_rect, icon, text_color);
            }
            label_x += side + 6.0;
        }
        let room = (rect.width() - label_x - ROW_PAD).max(0.0);
        let small = TextStyle::Small.resolve(ui.style());
        let widths = RowWidths::fit(
            room,
            single_line(ui, row.label, font.clone(), text_color, f32::INFINITY)
                .size()
                .x,
            row.trailing.map(|t| {
                single_line(ui, t, small.clone(), theme.text_muted, f32::INFINITY)
                    .size()
                    .x
            }),
        );
        let label = single_line(ui, row.label, font, text_color, widths.label);
        painter.galley(
            egui::pos2(
                rect.left() + label_x,
                rect.center().y - label.size().y / 2.0,
            ),
            label,
            text_color,
        );
        if let (Some(trailing), Some(width)) = (row.trailing, widths.trailing) {
            let galley = single_line(ui, trailing, small, theme.text_muted, width);
            let pos = Align2::RIGHT_CENTER
                .anchor_size(rect.right_center() - Vec2::new(ROW_PAD, 0.0), galley.size())
                .min;
            painter.galley(pos, galley, theme.text_muted);
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Room kept at the right end of a row.
const ROW_PAD: f32 = 6.0;
/// Space between the label and the trailing text.
const TRAILING_GAP: f32 = 10.0;
/// A trailing text squeezed narrower than this is left out.
const TRAILING_MIN: f32 = 28.0;

/// How wide the label and the trailing text of a row may be drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
struct RowWidths {
    label: f32,
    /// `None` when the trailing text is left out.
    trailing: Option<f32>,
}

impl RowWidths {
    /// Share `room` between a label and a trailing text of the given natural
    /// widths. The label comes first: the trailing text is shortened, then
    /// left out, before the label is; the two never overlap.
    fn fit(room: f32, label: f32, trailing: Option<f32>) -> Self {
        let Some(trailing) = trailing else {
            return Self {
                label: room,
                trailing: None,
            };
        };
        let left = room - label.min(room) - TRAILING_GAP;
        if left >= trailing.min(TRAILING_MIN) {
            Self {
                label: label.min(room),
                trailing: Some(left.min(trailing)),
            }
        } else {
            Self {
                label: room,
                trailing: None,
            }
        }
    }
}

/// `text` on one line, cut with an ellipsis where it is wider than `width`.
fn single_line(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    ui.fonts(|f| f.layout_job(job))
}

#[cfg(test)]
mod tests;
