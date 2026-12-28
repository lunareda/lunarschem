// SPDX-License-Identifier: GPL-3.0-or-later
//! The question asked at start-up when unsaved work from an app that stopped
//! before it was saved is found (ADR 0035).

use egui::{Context, Id, RichText};

use crate::app::LunarSchemUi;
use crate::app::kept_history::RecoveryAnswer;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::shell::close_prompt::document_list;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title};

/// Draw the question while [`LunarSchemUi::recovery_offer`] waits for an answer.
pub(crate) fn show_recovery_prompt(
    ui_state: &mut LunarSchemUi,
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
        ui.label(RichText::new(closed_before(names.len())).strong());
        ui.add_space(4.0);
        document_list(ui, theme, &names);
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

/// What happened to `count` documents, in words.
fn closed_before(count: usize) -> String {
    let what = if count == 1 {
        "1 document with unsaved edits was".to_owned()
    } else {
        format!("{count} documents with unsaved edits were")
    };
    format!("LunarSchem closed before {what} saved.")
}

#[cfg(test)]
mod tests {
    use super::closed_before;

    #[test]
    fn one_document_was_saved_and_several_were() {
        assert!(closed_before(1).ends_with("1 document with unsaved edits was saved."));
        assert!(closed_before(2).ends_with("2 documents with unsaved edits were saved."));
    }
}
