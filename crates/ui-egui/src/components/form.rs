// SPDX-License-Identifier: GPL-3.0-or-later
//! [`Form`] rows with aligned labels, and [`DraftField`], a text field that
//! commits when it loses focus.
//!
//! Inspector rows, symbol rows and the simulation and axis grids each lined
//! up labels their own way, with fixed widths that broke at large font sizes.
//! A form sizes its label column from the font, and a draft field commits on
//! Enter or blur and can show an error under itself.

use egui::{Grid, Id, Response, RichText, TextEdit, Ui};

use crate::components::status::{Tone, inline_message};
use crate::style::theme::UiTheme;

/// A two-column grid: a label, then the control.
#[must_use]
pub struct Form {
    id: Id,
}

impl Form {
    pub fn new(id_salt: impl std::hash::Hash) -> Self {
        Self {
            id: Id::new(id_salt),
        }
    }

    pub fn show<R>(self, ui: &mut Ui, rows: impl FnOnce(&mut FormRows<'_>) -> R) -> R {
        // Labels take at least eight characters of the current font.
        let label_w =
            ui.fonts(|f| f.glyph_width(&egui::TextStyle::Body.resolve(ui.style()), 'n')) * 8.0;
        Grid::new(self.id)
            .num_columns(2)
            .min_col_width(label_w)
            .spacing([8.0, 4.0])
            .show(ui, |ui| rows(&mut FormRows { ui }))
            .inner
    }
}

/// Adds rows to a [`Form`].
pub struct FormRows<'a> {
    ui: &'a mut Ui,
}

impl FormRows<'_> {
    /// One labelled row. Returns what the control returned.
    pub fn row<R>(&mut self, label: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
        self.ui.label(label);
        let out = self.ui.horizontal(control).inner;
        self.ui.end_row();
        out
    }

    /// A row with a single-line text field.
    pub fn text(&mut self, label: &str, value: &mut String) -> Response {
        self.row(label, |ui| {
            let width = ui.available_width().clamp(80.0, 220.0);
            ui.add(
                TextEdit::singleline(value)
                    .margin(crate::style::INPUT_MARGIN)
                    .desired_width(width),
            )
        })
    }

    /// The form's own `Ui`, for a row that needs more.
    pub fn ui(&mut self) -> &mut Ui {
        self.ui
    }
}

/// What a [`DraftField`] reports after drawing.
#[derive(Debug)]
pub struct DraftResponse {
    pub response: Response,
    /// The draft differs from the value and the field was left, or Enter pressed.
    pub commit: bool,
}

/// A text field over a draft of `value`. The draft is committed by the caller
/// when [`DraftResponse::commit`] is set.
#[must_use]
pub struct DraftField<'a> {
    draft: &'a mut String,
    value: &'a str,
    width: Option<f32>,
    hint: Option<&'a str>,
    error: Option<&'a str>,
}

impl<'a> DraftField<'a> {
    pub fn new(draft: &'a mut String, value: &'a str) -> Self {
        Self {
            draft,
            value,
            width: None,
            hint: None,
            error: None,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = Some(hint);
        self
    }

    /// A message shown under the field in the danger colour.
    pub fn error(mut self, error: Option<&'a str>) -> Self {
        self.error = error;
        self
    }

    pub fn show(self, ui: &mut Ui, theme: &UiTheme) -> DraftResponse {
        let Self {
            draft,
            value,
            width,
            hint,
            error,
        } = self;
        // At least twelve characters, so a large font still shows a value.
        let char_w = ui.fonts(|f| f.glyph_width(&egui::TextStyle::Body.resolve(ui.style()), 'n'));
        let width = width
            .unwrap_or(116.0)
            .max(char_w * 12.0)
            .min(ui.available_width().max(60.0));
        let mut edit = TextEdit::singleline(draft)
            .margin(crate::style::INPUT_MARGIN)
            .desired_width(width);
        if let Some(hint) = hint {
            edit = edit.hint_text(RichText::new(hint).color(theme.text_muted));
        }
        let response = ui.add(edit);
        let commit = response.lost_focus() && draft.as_str() != value;
        if let Some(error) = error {
            inline_message(ui, error, Tone::Danger, theme);
        }
        DraftResponse { response, commit }
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Key, Modifiers, RawInput};

    use super::*;

    #[test]
    fn a_draft_commits_on_enter_only_when_it_changed() {
        let ctx = egui::Context::default();
        let value = "10k";
        let mut draft = value.to_owned();
        let frame = |draft: &mut String, events: Vec<Event>, focus: bool| {
            let mut commit = false;
            let _ = ctx.run(
                RawInput {
                    events,
                    ..RawInput::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let out = DraftField::new(draft, value).show(ui, &UiTheme::default());
                        if focus {
                            out.response.request_focus();
                        }
                        commit = out.commit;
                    });
                },
            );
            commit
        };
        let enter = || Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&mut draft, Vec::new(), true);
        assert!(!frame(&mut draft, vec![enter()], false), "unchanged");
        frame(&mut draft, Vec::new(), true);
        frame(&mut draft, vec![Event::Text("0".into())], false);
        assert_eq!(draft, "10k0");
        assert!(frame(&mut draft, vec![enter()], false));
    }
}
