// SPDX-License-Identifier: GPL-3.0-or-later
//! [`Dialog`]: the error line and buttons every dialog ends with, and the
//! blocking form of a dialog.
//!
//! The buttons are always in one order: primary, cancel, then the rest.
//! A blocking dialog is drawn with [`Dialog::show_modal`]; a dialog in a window
//! of its own calls [`Dialog::footer`] as the last thing in that window.

use egui::{Context, Event, Id, Key, RichText, Ui};

use crate::app::types::ShellLayoutSnapshot;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::overlay::Overlay;
use crate::style::theme::UiTheme;

/// One button of a [`Dialog`].
#[derive(Debug, Clone, Copy)]
pub struct DialogButton<'a> {
    pub label: &'a str,
    /// Control id recorded in the layout.
    pub id: Option<&'a str>,
}

impl<'a> DialogButton<'a> {
    #[must_use]
    pub const fn new(label: &'a str) -> Self {
        Self { label, id: None }
    }

    #[must_use]
    pub const fn id(label: &'a str, id: &'a str) -> Self {
        Self {
            label,
            id: Some(id),
        }
    }
}

/// What the user asked of a dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogOutcome {
    Primary,
    Cancel,
    /// The button after primary and cancel.
    Extra,
}

/// The end of a dialog: an inline error and its buttons.
#[derive(Debug, Clone, Copy)]
#[must_use]
pub struct Dialog<'a> {
    primary: Option<DialogButton<'a>>,
    cancel: DialogButton<'a>,
    extra: Option<(DialogButton<'a>, ButtonVariant)>,
    error: Option<&'a str>,
    enter: bool,
}

impl<'a> Dialog<'a> {
    pub fn new(primary: DialogButton<'a>, cancel: DialogButton<'a>) -> Self {
        Self {
            primary: Some(primary),
            ..Self::without_primary(cancel)
        }
    }

    /// A question whose only safe answer is Cancel, which Enter then means.
    pub fn without_primary(cancel: DialogButton<'a>) -> Self {
        Self {
            primary: None,
            cancel,
            extra: None,
            error: None,
            enter: false,
        }
    }

    /// A further button. It is never triggered by Enter.
    pub fn extra(mut self, button: DialogButton<'a>) -> Self {
        self.extra = Some((button, ButtonVariant::Secondary));
        self
    }

    /// A further button that destroys something.
    pub fn danger(mut self, button: DialogButton<'a>) -> Self {
        self.extra = Some((button, ButtonVariant::Danger));
        self
    }

    pub fn error(mut self, error: Option<&'a str>) -> Self {
        self.error = error;
        self
    }

    /// Enter was pressed for this dialog.
    pub fn enter(mut self, enter: bool) -> Self {
        self.enter = enter;
        self
    }

    pub fn footer(
        self,
        ui: &mut Ui,
        theme: &UiTheme,
        layout: &mut ShellLayoutSnapshot,
    ) -> Option<DialogOutcome> {
        if let Some(error) = self.error {
            ui.add_space(4.0);
            ui.label(RichText::new(error).small().color(theme.danger));
        }
        ui.add_space(8.0);
        let mut clicked = None;
        ui.horizontal_wrapped(|ui| {
            let mut button = |ui: &mut Ui, button: DialogButton<'_>, variant, outcome| {
                let response = UiButton::new()
                    .label(button.label)
                    .variant(variant)
                    .show(ui, theme);
                if let Some(id) = button.id {
                    layout.register_rect(id, response.rect);
                }
                if response.clicked() {
                    clicked = Some(outcome);
                }
            };
            if let Some(primary) = self.primary {
                button(ui, primary, ButtonVariant::Primary, DialogOutcome::Primary);
            }
            let mut danger_extra = None;
            if let Some((extra, variant)) = self.extra {
                if variant == ButtonVariant::Danger {
                    danger_extra = Some((extra, variant));
                } else {
                    button(ui, extra, variant, DialogOutcome::Extra);
                }
            }
            button(
                ui,
                self.cancel,
                ButtonVariant::Secondary,
                DialogOutcome::Cancel,
            );
            if let Some((extra, variant)) = danger_extra {
                ui.add_space(16.0);
                button(ui, extra, variant, DialogOutcome::Extra);
            }
        });
        // Enter means the primary button, whatever has keyboard focus.
        if self.enter {
            return Some(match self.primary {
                Some(_) => DialogOutcome::Primary,
                None => DialogOutcome::Cancel,
            });
        }
        clicked
    }

    /// Draw a blocking dialog in the middle of the screen: `body`, then the
    /// footer. A click outside does nothing.
    pub fn show_modal(
        self,
        ctx: &Context,
        theme: &UiTheme,
        id: Id,
        layout: &mut ShellLayoutSnapshot,
        body: impl FnOnce(&mut Ui),
    ) -> Option<DialogOutcome> {
        let screen = ctx.screen_rect();
        // Room for the frame and a margin on each side.
        let max_width = (screen.width() - 48.0).clamp(160.0, 440.0);
        Overlay::centred(id, screen)
            .backdrop(true)
            .show(ctx, theme, |ui| {
                ui.set_min_width(max_width.min(320.0));
                ui.set_max_width(max_width);
                body(ui);
                self.footer(ui, theme, layout)
            })
            .inner
    }
}

/// The keys a blocking dialog answers to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DialogKeys {
    pub enter: bool,
    pub escape: bool,
}

/// Take the keyboard from everything behind a blocking dialog. Call before
/// anything is drawn or reads input.
///
/// Tab still moves between the dialog's buttons and Space presses the focused
/// one. Enter is removed so that it cannot press a focused button.
pub fn take_keys(ctx: &Context) -> DialogKeys {
    ctx.input_mut(|input| {
        let mut keys = DialogKeys::default();
        input.events.retain(|event| match event {
            Event::Key {
                key,
                pressed,
                repeat,
                ..
            } => {
                // A held Enter must not answer a dialog it did not open.
                // Esc only ever keeps things as they are.
                keys.enter |= *pressed && !*repeat && *key == Key::Enter;
                keys.escape |= *pressed && *key == Key::Escape;
                matches!(key, Key::Tab | Key::Space)
            }
            Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut => false,
            _ => true,
        });
        keys
    })
}
