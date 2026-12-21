// SPDX-License-Identifier: GPL-3.0-or-later
//! The question asked before a tab with unsaved changes is closed.

use egui::{Context, Id, RichText};

use crate::app::FerroSchemUi;
use crate::app::tabs::PendingTabClose;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title};

/// Draw the question while [`FerroSchemUi::pending_tab_close`] is set, and act
/// on the answer.
pub(crate) fn show_close_prompt(
    ui_state: &mut FerroSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    // A Close Others/All asks about its tabs with changes one after another.
    ui_state.ask_next_tab_close();
    // Only an open prompt takes the press of Enter; taking it first swallowed Enter for every
    // dialog drawn after this one (issue #11).
    let Some(pending) = ui_state.pending_tab_close.clone() else {
        return;
    };
    let enter = std::mem::take(&mut ui_state.dialog_enter);
    let outcome = Dialog::new(
        DialogButton::id("Save", "modal.close_tab.save"),
        DialogButton::id("Cancel", "modal.close_tab.cancel"),
    )
    .danger(DialogButton::id(
        "Discard Changes",
        "modal.close_tab.discard",
    ))
    .enter(enter)
    .show_modal(
        ctx,
        theme,
        Id::new("pending_tab_close_modal"),
        layout,
        |ui| {
            ui.label(panel_title("Unsaved Changes", theme));
            ui.separator();
            ui.label(
                RichText::new(format!(
                    "Save changes to \"{}\" before closing?",
                    pending.title
                ))
                .strong(),
            );
            ui.add_space(4.0);
            ui.label(muted_caption(
                "Your unsaved edits will be lost if you discard them.",
                theme,
            ));
        },
    );
    match outcome {
        Some(DialogOutcome::Primary) => save(ui_state, &pending),
        Some(DialogOutcome::Cancel) => ui_state.stop_closing_tabs(),
        Some(DialogOutcome::Extra) => {
            let _ = ui_state.confirm_discard_pending_tab_close();
        }
        None => return,
    }
    ctx.request_repaint();
}

/// Ask the host to save the document. Its tab closes when the host reports that
/// the file was written, so a save that fails or is cancelled loses nothing.
fn save(ui_state: &mut FerroSchemUi, pending: &PendingTabClose) {
    // Dismiss first: cancelling a question withdraws the intent to close.
    ui_state.cancel_pending_tab_close();
    ui_state.save_tab(pending.tab_id, true);
}
