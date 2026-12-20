// SPDX-License-Identifier: GPL-3.0-or-later
//! The question asked at start-up when unsaved work from an app that stopped
//! before it was saved is found (ADR 0035).

use egui::{Context, Id, RichText};

use crate::app::FerroSchemUi;
use crate::app::kept_history::RecoveryAnswer;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title};

/// Most document names listed before "and N more".
const MAX_LISTED: usize = 6;

/// Draw the question while [`FerroSchemUi::recovery_offer`] waits for an answer.
pub(crate) fn show_recovery_prompt(
    ui_state: &mut FerroSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(offer) = ui_state.recovery_offer() else {
        return;
    };
    if offer.answer.is_some() {
        return;
    }
    let names = offer.names.clone();
    let enter = std::mem::take(&mut ui_state.dialog_enter);
    let outcome = Dialog::new(
        DialogButton::id("Recover", "modal.recovery.recover"),
        DialogButton::id("Not Now", "modal.recovery.later"),
    )
    .danger(DialogButton::id("Discard", "modal.recovery.discard"))
    .enter(enter)
    .show_modal(ctx, theme, Id::new("recovery_modal"), layout, |ui| {
        ui.label(panel_title("Recover Unsaved Work", theme));
        ui.separator();
        let noun = if names.len() == 1 {
            "1 document"
        } else {
            &format!("{} documents", names.len())
        };
        ui.label(
            RichText::new(format!(
                "FerroSchem closed before {noun} with unsaved edits were saved."
            ))
            .strong(),
        );
        ui.add_space(4.0);
        for name in names.iter().take(MAX_LISTED) {
            ui.label(format!("• {name}"));
        }
        if names.len() > MAX_LISTED {
            ui.label(muted_caption(
                format!("and {} more", names.len() - MAX_LISTED),
                theme,
            ));
        }
        ui.add_space(4.0);
        ui.label(muted_caption(
            "Recovered documents open as unsaved; save them to keep the edits. Not Now asks \
             again at the next start.",
            theme,
        ));
    });
    let answer = match outcome {
        Some(DialogOutcome::Primary) => RecoveryAnswer::Recover,
        Some(DialogOutcome::Cancel) => RecoveryAnswer::Later,
        Some(DialogOutcome::Extra) => RecoveryAnswer::Discard,
        None => return,
    };
    ui_state.answer_recovery(answer);
    ctx.request_repaint();
}
