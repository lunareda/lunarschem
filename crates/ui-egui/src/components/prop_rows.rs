// SPDX-License-Identifier: GPL-3.0-or-later
//! [`PropRows`]: a list of `key  value  remove` rows for editing a property
//! map, shared by the Inspector and the Edit Component dialog.
//!
//! Every row uses the same three columns: the key column is as wide as the
//! longest key (within limits), every value box starts and ends at the same
//! x, and the remove button sits in a fixed column at the right. Values wrap
//! inside their box, in the body font, instead of switching to a different row
//! layout, so a row keeps its shape while the user types. When the panel is too narrow for a
//! useful value column, every row stacks the same way: key and remove button
//! on one line, the value under them at full width.
//!
//! Removing takes two steps: the remove button only arms a confirmation under
//! the row, and the property goes once the user presses Remove there. Keep,
//! Esc, a press anywhere else, or the rows not being drawn for a frame (the
//! selection changed or the panel closed) disarm it.

use egui::{Align, Id, Layout, Pos2, Rect, Response, RichText, TextEdit, TextStyle, Ui, Vec2};

use crate::components::button::{ButtonVariant, UiButton};
use crate::components::text_access::AcceptSetValue;
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;

/// Shortest and longest key column, in characters of the body font.
const KEY_COLUMN_CHARS: (f32, f32) = (6.0, 14.0);
/// Below this many characters of value column, rows stack.
const MIN_VALUE_CHARS: f32 = 12.0;

/// One property row: its key and the draft its value box edits.
pub struct PropRow<'a> {
    pub key: &'a str,
    pub draft: &'a mut String,
    /// Shows the remove button.
    pub removable: bool,
}

/// The empty row at the end that adds a property.
pub struct NewProp<'a> {
    pub key: &'a mut String,
    pub value: &'a mut String,
}

/// What [`PropRows::show`] reports.
pub struct PropRowsResponse {
    /// The value box of each row, in row order.
    pub fields: Vec<Response>,
    /// The row whose removal the user confirmed.
    pub remove: Option<usize>,
    /// The add row's key and value boxes and whether its `+` was pressed.
    pub add: Option<AddResponse>,
    /// Named control rects for automation: `remove.<key>`, `remove_confirm.<key>`,
    /// `remove_keep.<key>`, `new_key`, `new_value`, `add`.
    pub controls: Vec<(String, Rect)>,
}

pub struct AddResponse {
    pub key: Response,
    pub value: Response,
    pub clicked: bool,
}

/// The armed removal, one at a time across the app.
#[derive(Clone)]
struct Armed {
    owner: Id,
    key: String,
    /// The last pass the owning rows were drawn in.
    pass: u64,
}

fn armed_slot() -> Id {
    Id::new("prop_rows.armed_remove")
}

/// See the module docs.
#[must_use]
pub struct PropRows {
    id: Id,
    width: Option<f32>,
}

impl PropRows {
    /// `id_salt` should name the edited object, so that showing another
    /// object's properties never inherits an armed removal.
    pub fn new(id_salt: impl std::hash::Hash) -> Self {
        Self {
            id: Id::new(("prop_rows", id_salt)),
            width: None,
        }
    }

    /// Lay the rows out in at most this width.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn show(
        self,
        ui: &mut Ui,
        theme: &UiTheme,
        rows: &mut [PropRow<'_>],
        new_prop: Option<NewProp<'_>>,
    ) -> PropRowsResponse {
        let pass = ui.ctx().cumulative_pass_nr();
        let mut armed = ui
            .ctx()
            .data(|d| d.get_temp::<Armed>(armed_slot()))
            .filter(|a| a.owner == self.id);
        // Not drawn last pass: the selection changed or the panel was closed.
        if armed.as_ref().is_some_and(|a| a.pass + 1 < pass) {
            armed = None;
        }
        if armed.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            armed = None;
        }
        let press = ui.input(|i| {
            i.pointer
                .any_pressed()
                .then(|| i.pointer.press_origin())
                .flatten()
        });

        let cols = Columns::measure(ui, self.width, rows.iter().map(|r| r.key));
        let mut out = PropRowsResponse {
            fields: Vec::with_capacity(rows.len()),
            remove: None,
            add: None,
            controls: Vec::new(),
        };
        let mut keep_armed_rects: Vec<Rect> = Vec::new();
        let mut toggle: Option<String> = None;
        let mut keep_clicked = false;

        for (idx, row) in rows.iter_mut().enumerate() {
            let is_armed = armed.as_ref().is_some_and(|a| a.key == row.key);
            let (field, trash) = cols.row(ui, theme, row, is_armed);
            out.fields.push(field);
            if let Some(trash) = trash {
                out.controls
                    .push((format!("remove.{}", row.key), trash.rect));
                if trash.clicked() {
                    toggle = Some(row.key.to_owned());
                }
                if is_armed {
                    keep_armed_rects.push(trash.rect);
                }
            }
            if is_armed {
                let (strip, yes, keep) = confirm_strip(ui, theme, &cols, row.key);
                keep_armed_rects.push(strip);
                out.controls
                    .push((format!("remove_confirm.{}", row.key), yes.rect));
                out.controls
                    .push((format!("remove_keep.{}", row.key), keep.rect));
                if yes.clicked() {
                    out.remove = Some(idx);
                }
                keep_clicked |= keep.clicked();
            }
            ui.add_space(2.0);
        }
        if let Some(new_prop) = new_prop {
            ui.add_space(2.0);
            out.add = Some(cols.add_row(ui, theme, new_prop, &mut out.controls));
        }

        // A press anywhere but on the armed row's buttons disarms.
        let pressed_elsewhere =
            press.is_some_and(|p| !keep_armed_rects.iter().any(|r| r.contains(p)));
        if out.remove.is_some() || keep_clicked || pressed_elsewhere {
            armed = None;
        }
        if let Some(key) = toggle {
            let same = armed.as_ref().is_some_and(|a| a.key == key);
            armed = (!same).then_some(Armed {
                owner: self.id,
                key,
                pass,
            });
        }
        ui.ctx().data_mut(|d| match armed {
            Some(mut a) => {
                a.pass = pass;
                d.insert_temp(armed_slot(), a);
            }
            None => {
                // Only clear a slot this list owns; another list may hold it.
                if d.get_temp::<Armed>(armed_slot())
                    .is_some_and(|a| a.owner == self.id)
                {
                    d.remove::<Armed>(armed_slot());
                }
            }
        });
        out
    }
}

/// Column widths for one frame.
struct Columns {
    width: f32,
    key_w: f32,
    trash_w: f32,
    gap: f32,
    /// Inner width of a value box (without its margin).
    value_w: f32,
    margin_x: f32,
    stacked: bool,
}

impl Columns {
    fn measure<'k>(ui: &Ui, width: Option<f32>, keys: impl Iterator<Item = &'k str>) -> Self {
        let body = TextStyle::Body.resolve(ui.style());
        let char_w = ui.fonts(|f| f.glyph_width(&body, 'n')).max(1.0);
        let widest = ui.fonts(|f| {
            keys.map(|k| {
                f.layout_no_wrap(k.to_owned(), body.clone(), egui::Color32::PLACEHOLDER)
                    .size()
                    .x
            })
            .fold(0.0_f32, f32::max)
        });
        let width = width
            .unwrap_or_else(|| ui.available_width())
            .min(ui.available_width())
            .max(120.0);
        let key_w = widest.clamp(KEY_COLUMN_CHARS.0 * char_w, KEY_COLUMN_CHARS.1 * char_w);
        let trash_w = 24.0;
        let gap = ui.spacing().item_spacing.x.max(4.0);
        let margin_x = crate::style::INPUT_MARGIN.sum().x;
        let wide_value = width - key_w - trash_w - 2.0 * gap - margin_x;
        let stacked = wide_value < MIN_VALUE_CHARS * char_w;
        let value_w = if stacked {
            width - margin_x
        } else {
            wide_value
        };
        Self {
            width,
            key_w,
            trash_w,
            gap,
            value_w: value_w.max(24.0),
            margin_x,
            stacked,
        }
    }

    /// Height of a one-line value box, which the key and remove button centre on.
    fn line_h(ui: &Ui) -> f32 {
        let body = TextStyle::Body.resolve(ui.style());
        ui.fonts(|f| f.row_height(&body)) + crate::style::INPUT_MARGIN.sum().y
    }

    fn row(
        &self,
        ui: &mut Ui,
        theme: &UiTheme,
        row: &mut PropRow<'_>,
        armed: bool,
    ) -> (Response, Option<Response>) {
        let line_h = Self::line_h(ui);
        let removable = row.removable;
        let mut trash = None;
        let mut draw_trash = |ui: &mut Ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(self.trash_w, line_h),
                Layout::centered_and_justified(egui::Direction::LeftToRight),
                |ui| {
                    if removable {
                        let color = if armed {
                            theme.danger
                        } else {
                            theme.text_muted
                        };
                        trash = Some(icon_button(
                            ui,
                            IconId::Trash,
                            "Remove property",
                            color,
                            true,
                        ));
                    }
                },
            );
        };
        let field = if self.stacked {
            ui.horizontal(|ui| {
                ui.set_width(self.width);
                key_label(
                    ui,
                    theme,
                    row.key,
                    self.width - self.trash_w - self.gap,
                    line_h,
                    false,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| draw_trash(ui));
            });
            value_box(ui, row, self.value_w)
        } else {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = self.gap;
                key_label(ui, theme, row.key, self.key_w, line_h, true);
                let field = value_box(ui, row, self.value_w);
                draw_trash(ui);
                field
            })
            .inner
        };
        (field, trash)
    }

    fn add_row(
        &self,
        ui: &mut Ui,
        theme: &UiTheme,
        new_prop: NewProp<'_>,
        controls: &mut Vec<(String, Rect)>,
    ) -> AddResponse {
        let NewProp { key, value } = new_prop;
        let can_add = !key.trim().is_empty();
        let line_h = Self::line_h(ui);
        let key_box = |ui: &mut Ui, key: &mut String, w: f32| {
            ui.add(
                TextEdit::singleline(key)
                    .margin(crate::style::INPUT_MARGIN)
                    .hint_text(RichText::new("key").color(theme.text_muted))
                    .desired_width(w),
            )
            .accept_set_value(ui, key)
        };
        let value_edit = |ui: &mut Ui, value: &mut String, w: f32| {
            ui.add(
                TextEdit::singleline(value)
                    .margin(crate::style::INPUT_MARGIN)
                    .hint_text(RichText::new("value").color(theme.text_muted))
                    .desired_width(w),
            )
            .accept_set_value(ui, value)
        };
        let plus = |ui: &mut Ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(self.trash_w, line_h),
                Layout::centered_and_justified(egui::Direction::LeftToRight),
                |ui| icon_button(ui, IconId::Plus, "Add property", theme.accent, can_add),
            )
            .inner
        };
        let (key_resp, value_resp, add_btn) = if self.stacked {
            let (k, b) = ui
                .horizontal(|ui| {
                    let k = key_box(
                        ui,
                        key,
                        self.width - self.trash_w - self.gap - self.margin_x,
                    );
                    (k, plus(ui))
                })
                .inner;
            (k, value_edit(ui, value, self.value_w), b)
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = self.gap;
                let k = key_box(ui, key, (self.key_w - self.margin_x).max(24.0));
                let v = value_edit(ui, value, self.value_w);
                (k, v, plus(ui))
            })
            .inner
        };
        controls.push(("new_key".to_owned(), key_resp.rect));
        controls.push(("new_value".to_owned(), value_resp.rect));
        controls.push(("add".to_owned(), add_btn.rect));
        AddResponse {
            clicked: add_btn.clicked(),
            key: key_resp,
            value: value_resp,
        }
    }
}

/// The key, in a column `w` wide, cut short with the full key on hover.
fn key_label(ui: &mut Ui, theme: &UiTheme, key: &str, w: f32, h: f32, right: bool) {
    let layout = if right {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    };
    ui.allocate_ui_with_layout(Vec2::new(w.max(8.0), h), layout, |ui| {
        ui.set_min_size(Vec2::new(w.max(8.0), h));
        ui.add(egui::Label::new(RichText::new(key).color(theme.text_muted)).truncate())
            .on_hover_text(key);
    });
}

/// A wrapping value box in the body font that grows with its text.
fn value_box(ui: &mut Ui, row: &mut PropRow<'_>, inner_w: f32) -> Response {
    let draft = &mut *row.draft;
    ui.add(
        TextEdit::multiline(draft)
            .font(TextStyle::Body)
            .margin(crate::style::INPUT_MARGIN)
            .desired_rows(1)
            .desired_width(inner_w),
    )
    .accept_set_value(ui, draft)
}

/// "Remove <key>?" with Remove and Keep, under the value column.
fn confirm_strip(
    ui: &mut Ui,
    theme: &UiTheme,
    cols: &Columns,
    key: &str,
) -> (Rect, Response, Response) {
    let indent = if cols.stacked {
        0.0
    } else {
        cols.key_w + cols.gap
    };
    let inner = ui.horizontal_wrapped(|ui| {
        ui.add_space(indent);
        ui.label(
            RichText::new(format!("Remove {key}?"))
                .small()
                .color(theme.warning),
        );
        let yes = UiButton::new()
            .label("Remove")
            .variant(ButtonVariant::Danger)
            .show(ui, theme);
        let keep = UiButton::new().label("Keep").show(ui, theme);
        (yes, keep)
    });
    let (yes, keep) = inner.inner;
    let strip = Rect::from_min_max(
        Pos2::new(
            inner.response.rect.left() + indent,
            inner.response.rect.top(),
        ),
        inner.response.rect.max,
    );
    (strip, yes, keep)
}

#[cfg(test)]
mod tests;
