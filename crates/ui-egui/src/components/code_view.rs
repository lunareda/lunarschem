// SPDX-License-Identifier: GPL-3.0-or-later
//! [`CodeView`]: monospace text in a framed, scrolling box with a line number
//! gutter, read-only or editable.
//!
//! The netlist preview, the simulation log and deck, and the script editor
//! each drew their own box. The netlist had a gutter that drifted when lines
//! wrapped; the script editor numbered wrapped lines correctly; the log had
//! no gutter at all. Here every one numbers the first row of each line.

use std::sync::Arc;

use egui::text::LayoutJob;
use egui::{
    Align2, FontId, Frame, Galley, Id, Margin, Pos2, Rect, Response, Sense, Stroke, TextEdit, Ui,
    Vec2,
};

use crate::components::text_access::AcceptSetValue;
use crate::style::theme::UiTheme;

/// A text layout function, as [`TextEdit::layouter`] takes it.
pub type Layouter<'a> = &'a mut dyn FnMut(&Ui, &str, f32) -> Arc<Galley>;

/// What a [`CodeView`] reports after drawing.
#[derive(Debug)]
pub struct CodeViewResponse {
    /// The text itself: the label, or the text field when editable.
    pub response: Response,
    /// The part of the text that is on screen.
    pub visible_rect: Rect,
    /// The selected characters of an editable text, and where the cursor is on the screen.
    pub cursor: Option<(std::ops::Range<usize>, Rect)>,
    /// The character of an editable text that was right-clicked.
    pub right_clicked: Option<usize>,
}

/// A framed, scrolling code box.
#[must_use]
pub struct CodeView {
    id: Id,
    font: FontId,
    height: f32,
    wrap: bool,
    reveal: Option<usize>,
    hint_text: Option<String>,
    keep_tab: bool,
}

impl CodeView {
    /// What the frame adds to the height of the text: its margins and its lines.
    pub const FRAME_HEIGHT: f32 = 10.0;

    pub fn new(id_salt: impl std::hash::Hash, font: FontId) -> Self {
        Self {
            id: Id::new(id_salt),
            font,
            height: 160.0,
            wrap: false,
            reveal: None,
            hint_text: None,
            keep_tab: false,
        }
    }

    /// Tab stays in the text instead of going to the next control.
    pub fn keep_tab(mut self) -> Self {
        self.keep_tab = true;
        self
    }

    /// Placeholder text shown when an editable buffer is empty.
    pub fn hint_text(mut self, hint: impl Into<String>) -> Self {
        self.hint_text = Some(hint.into());
        self
    }

    /// Height of the scrolling area.
    pub fn height(mut self, height: f32) -> Self {
        self.height = height.max(40.0);
        self
    }

    /// Wrap long lines instead of scrolling sideways.
    pub fn wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }

    /// Scroll so the character at this index is in view, as after a jump to a line.
    pub fn reveal(mut self, char_index: Option<usize>) -> Self {
        self.reveal = char_index;
        self
    }

    /// Show `text`, coloured by `job` when given. The text can be selected and copied.
    pub fn show_read_only(
        self,
        ui: &mut Ui,
        theme: &UiTheme,
        text: &str,
        job: Option<LayoutJob>,
    ) -> CodeViewResponse {
        let font = self.font.clone();
        let wrap = self.wrap;
        self.framed(ui, theme, |ui, gutter_w, _| {
            let wrap_width = if wrap {
                (ui.available_width() - gutter_w).max(40.0)
            } else {
                f32::INFINITY
            };
            let mut job = job.unwrap_or_else(|| {
                LayoutJob::simple(
                    text.to_owned(),
                    font.clone(),
                    theme.text_primary,
                    wrap_width,
                )
            });
            job.wrap.max_width = wrap_width;
            let galley = ui.fonts(|f| f.layout_job(job));
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (gutter, _) = ui.allocate_exact_size(Vec2::new(gutter_w, 1.0), Sense::hover());
                let galley_for_numbers = Arc::clone(&galley);
                let response = ui.add(egui::Label::new(galley).selectable(true));
                paint_gutter(
                    ui,
                    theme,
                    &font,
                    gutter,
                    &galley_for_numbers,
                    response.rect.min,
                );
                response
            })
            .inner
        })
    }

    /// Edit `text` in the box. `layouter` colours it; `edit_id` keeps focus and
    /// the cursor across frames.
    pub fn show_editable(
        mut self,
        ui: &mut Ui,
        theme: &UiTheme,
        text: &mut String,
        edit_id: Id,
        layouter: Option<Layouter<'_>>,
    ) -> CodeViewResponse {
        let font = self.font.clone();
        let reveal = self.reveal;
        let hint_text = self.hint_text.take();
        let keep_tab = self.keep_tab;
        let mut cursor = None;
        let mut right_clicked = None;
        let mut shown = self.framed(ui, theme, |ui, gutter_w, box_h| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (gutter, _) = ui.allocate_exact_size(Vec2::new(gutter_w, 1.0), Sense::hover());
                let mut edit = TextEdit::multiline(text)
                    .id(edit_id)
                    .frame(false)
                    .lock_focus(keep_tab)
                    .font(font.clone())
                    .desired_width(f32::INFINITY)
                    // A click below the last line puts the cursor there.
                    .min_size(Vec2::new(0.0, box_h))
                    .desired_rows(1);
                if let Some(hint) = hint_text {
                    edit = edit.hint_text(hint);
                }
                if let Some(layouter) = layouter {
                    edit = edit.layouter(layouter);
                }
                let output = edit.show(ui);
                paint_gutter(ui, theme, &font, gutter, &output.galley, output.galley_pos);
                if let Some(index) = reveal {
                    let at = output
                        .galley
                        .pos_from_ccursor(egui::text::CCursor::new(index))
                        .translate(output.galley_pos.to_vec2());
                    ui.scroll_to_rect(at.expand(4.0), Some(egui::Align::Center));
                }
                cursor = output.cursor_range.map(|range| {
                    let [first, last] = range.sorted_cursors();
                    let at = output.galley.pos_from_cursor(&range.primary);
                    let at = at.translate(output.galley_pos.to_vec2());
                    (first.ccursor.index..last.ccursor.index, at)
                });
                let pointer = output.response.interact_pointer_pos();
                right_clicked = pointer
                    .filter(|_| output.response.secondary_clicked())
                    .map(|at| output.galley.cursor_from_pos(at - output.galley_pos))
                    .map(|cursor| cursor.ccursor.index);
                output.response.accept_set_value(ui, text)
            })
            .inner
        });
        shown.cursor = cursor;
        shown.right_clicked = right_clicked;
        shown
    }

    fn framed(
        self,
        ui: &mut Ui,
        theme: &UiTheme,
        content: impl FnOnce(&mut Ui, f32, f32) -> Response,
    ) -> CodeViewResponse {
        let Self {
            id,
            font,
            height,
            wrap,
            reveal: _,
            hint_text: _,
            keep_tab: _,
        } = self;
        let mut out = None;
        Frame::new()
            .fill(theme.surface_base)
            .stroke(Stroke::new(1.0_f32, theme.border_subtle))
            .corner_radius(egui::CornerRadius::same(4))
            .inner_margin(Margin::symmetric(6, 4))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let scroll = if wrap {
                    egui::ScrollArea::vertical()
                } else {
                    egui::ScrollArea::both()
                };
                scroll
                    .id_salt(id)
                    .auto_shrink([false, false])
                    .min_scrolled_height(height)
                    .max_height(height)
                    .show_viewport(ui, |ui, viewport| {
                        let gutter_w = gutter_width(ui, &font);
                        let response = content(ui, gutter_w, viewport.height());
                        let visible_rect = response.rect.intersect(ui.clip_rect());
                        out = Some(CodeViewResponse {
                            response,
                            visible_rect,
                            cursor: None,
                            right_clicked: None,
                        });
                    });
            });
        out.unwrap_or_else(|| {
            let response = ui.allocate_response(Vec2::ZERO, Sense::hover());
            CodeViewResponse {
                visible_rect: response.rect,
                response,
                cursor: None,
                right_clicked: None,
            }
        })
    }
}

/// Room for four digits; longer files push the text a little.
fn gutter_width(ui: &Ui, font: &FontId) -> f32 {
    let digit = ui.fonts(|f| f.glyph_width(font, '0'));
    digit * 4.0 + 8.0
}

/// Number the first row of every logical line, and draw the gutter's edge.
fn paint_gutter(
    ui: &Ui,
    theme: &UiTheme,
    font: &FontId,
    gutter: Rect,
    galley: &Galley,
    origin: Pos2,
) {
    let bottom = (origin.y + galley.size().y).max(gutter.bottom());
    ui.painter().line_segment(
        [
            Pos2::new(gutter.right() - 1.0, gutter.top()),
            Pos2::new(gutter.right() - 1.0, bottom),
        ],
        Stroke::new(1.0_f32, theme.border_subtle),
    );
    let clip = ui.clip_rect();
    for (line_no, rel_y) in line_starts(galley) {
        let y = origin.y + rel_y;
        if y > clip.bottom() || y + font.size * 1.5 < clip.top() {
            continue;
        }
        ui.painter().text(
            Pos2::new(gutter.right() - 5.0, y),
            Align2::RIGHT_TOP,
            line_no.to_string(),
            font.clone(),
            theme.text_muted,
        );
    }
}

/// The 1-based number and the top of the first row of each logical line.
pub fn line_starts(galley: &Galley) -> Vec<(usize, f32)> {
    let mut out = Vec::new();
    let mut line_no = 1usize;
    for (idx, row) in galley.rows.iter().enumerate() {
        let starts_line = idx == 0
            || galley
                .rows
                .get(idx - 1)
                .is_some_and(|prev| prev.ends_with_newline);
        if starts_line {
            out.push((line_no, row.rect.min.y));
            line_no += 1;
        }
    }
    out
}
