// SPDX-License-Identifier: GPL-3.0-or-later
//! [`SearchBox`]: the one filter field, with a search icon and a clear button.
//!
//! Every panel used to build its own: a bare text field, sometimes an icon,
//! sometimes a "Clear" button. This one has all of it: the icon, a clear
//! button that shows only when there is text, a pending focus request, Enter
//! reported as an event, and Esc that first clears the text.

use egui::{Key, Rect, Response, TextEdit, Ui, Vec2};

use crate::style::icons::{IconId, icon_button, paint_icon};
use crate::style::theme::UiTheme;

/// What a [`SearchBox`] reports after drawing.
#[derive(Debug)]
pub struct SearchResponse {
    /// The text field itself.
    pub response: Response,
    /// The whole box, icon and clear button included.
    pub rect: Rect,
    /// The query changed this frame, by typing, the clear button or Esc.
    pub changed: bool,
    /// Enter was pressed in the field.
    pub submitted: bool,
}

/// A single-line filter field bound to `query`.
#[must_use]
pub struct SearchBox<'a> {
    query: &'a mut String,
    hint: &'a str,
    width: Option<f32>,
    focus: Option<&'a mut bool>,
    clear_on_escape: bool,
}

impl<'a> SearchBox<'a> {
    pub fn new(query: &'a mut String) -> Self {
        Self {
            query,
            hint: "Search...",
            width: None,
            focus: None,
            clear_on_escape: true,
        }
    }

    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }

    /// Total width, icon and clear button included. Defaults to the space left.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Focus the field when `*pending` is true, then clear the flag.
    pub fn focus_pending(mut self, pending: &'a mut bool) -> Self {
        self.focus = Some(pending);
        self
    }

    /// Leave Esc to the overlay around the box, which closes on it.
    pub fn keep_text_on_escape(mut self) -> Self {
        self.clear_on_escape = false;
        self
    }

    pub fn show(self, ui: &mut Ui, theme: &UiTheme) -> SearchResponse {
        let Self {
            query,
            hint,
            width,
            focus,
            clear_on_escape,
        } = self;
        let total = width.unwrap_or_else(|| ui.available_width()).max(80.0);
        let inner = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
            paint_icon(ui.painter(), icon_rect, IconId::Search, theme.text_muted);
            let clear_room = if query.is_empty() { 0.0 } else { 26.0 };
            let field_w = (total - 20.0 - clear_room).max(40.0);
            let response = ui.add(
                TextEdit::singleline(query)
                    .margin(crate::style::INPUT_MARGIN)
                    .hint_text(hint)
                    .desired_width(field_w),
            );
            if let Some(pending) = focus
                && *pending
            {
                response.request_focus();
                *pending = false;
            }
            let mut changed = response.changed();
            let submitted = (response.has_focus() || response.lost_focus())
                && ui.input(|i| i.key_pressed(Key::Enter));
            // egui drops focus on Esc; a box with text clears it and keeps focus.
            if clear_on_escape
                && !query.is_empty()
                && (response.has_focus() || response.lost_focus())
                && ui.input(|i| i.key_pressed(Key::Escape))
            {
                query.clear();
                response.request_focus();
                changed = true;
            }
            if !query.is_empty()
                && icon_button(ui, IconId::Close, "Clear", theme.text_muted, true).clicked()
            {
                query.clear();
                response.request_focus();
                changed = true;
            }
            (response, changed, submitted)
        });
        let (response, changed, submitted) = inner.inner;
        SearchResponse {
            response,
            rect: inner.response.rect,
            changed,
            submitted,
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, RawInput};

    use super::*;

    fn frame(
        ctx: &egui::Context,
        query: &mut String,
        focus: &mut bool,
        events: Vec<Event>,
    ) -> bool {
        let mut changed = false;
        let _ = ctx.run(
            RawInput {
                events,
                ..RawInput::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    changed = SearchBox::new(query)
                        .focus_pending(focus)
                        .show(ui, &UiTheme::default())
                        .changed;
                });
            },
        );
        changed
    }

    #[test]
    fn esc_clears_the_text_and_keeps_the_focus() {
        let ctx = egui::Context::default();
        let mut query = String::new();
        let mut focus = true;
        frame(&ctx, &mut query, &mut focus, Vec::new());
        assert!(!focus, "the pending focus is taken");
        frame(
            &ctx,
            &mut query,
            &mut focus,
            vec![Event::Text("nmos".into())],
        );
        assert_eq!(query, "nmos");
        let esc = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert!(frame(&ctx, &mut query, &mut focus, vec![esc]));
        assert!(query.is_empty());
        frame(&ctx, &mut query, &mut focus, vec![Event::Text("r".into())]);
        assert_eq!(query, "r", "the field still has focus after Esc");
    }
}
