// SPDX-License-Identifier: GPL-3.0-or-later
//! The questions asked before work could be lost: when a tab with unsaved changes is closed, when the
//! app quits, and when a file is saved over changes that another program made.

use egui::{Context, Id, RichText, Ui};

use crate::app::LunarSchemUi;
use crate::app::quitting::QuitReason;
use crate::app::tabs::PendingTabClose;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::layout_checks::editing::SaveTo;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title};

/// Draw the question while [`LunarSchemUi::pending_tab_close`] is set, and act
/// on the answer.
pub(crate) fn show_close_prompt(
    ui_state: &mut LunarSchemUi,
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

/// Most document names listed before "and N more".
const MAX_LISTED: usize = 6;

/// List documents by name, one per line.
pub(crate) fn document_list(ui: &mut Ui, theme: &UiTheme, names: &[String]) {
    for name in names.iter().take(MAX_LISTED) {
        ui.label(format!("• {name}"));
    }
    if names.len() > MAX_LISTED {
        let more = format!("and {} more", names.len() - MAX_LISTED);
        ui.label(muted_caption(more, theme));
    }
}

/// Ask about all unsaved work while the app is to quit, and act on the answer.
pub(crate) fn show_quit_prompt(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    enter: bool,
) {
    let Some(reason) = ui_state.quit_question() else {
        return;
    };
    let unsaved = ui_state.unsaved_documents();
    if unsaved.is_empty() {
        // Saved since: the host quits without a question.
        return;
    }
    let one = unsaved.len() == 1;
    let names: Vec<String> = unsaved
        .into_iter()
        .map(|document| format!("{} ({})", document.name, document.kind))
        .collect();
    let (before, cancel) = match reason {
        QuitReason::User => ("quitting", "Cancel keeps LunarSchem open."),
        QuitReason::Update => (
            "restarting for the update",
            "Cancel keeps LunarSchem open and the update ready.",
        ),
    };
    let outcome = Dialog::new(
        DialogButton::id(if one { "Save" } else { "Save All" }, "modal.quit.save"),
        DialogButton::id("Cancel", "modal.quit.cancel"),
    )
    .danger(DialogButton::id(
        "Quit Without Saving",
        "modal.quit.discard",
    ))
    .enter(enter)
    .show_modal(ctx, theme, Id::new("quit_modal"), layout, |ui| {
        ui.label(panel_title("Unsaved Changes", theme));
        ui.separator();
        let what = if one {
            "this document".to_owned()
        } else {
            format!("these {} documents", names.len())
        };
        ui.label(RichText::new(format!("Save changes to {what} before {before}?")).strong());
        ui.add_space(4.0);
        document_list(ui, theme, &names);
        ui.add_space(4.0);
        let note = format!("Quitting without saving loses these changes. {cancel}");
        ui.label(muted_caption(note, theme));
    });
    match outcome {
        Some(DialogOutcome::Primary) => ui_state.save_and_quit(),
        Some(DialogOutcome::Cancel) => ui_state.cancel_quit(),
        Some(DialogOutcome::Extra) => ui_state.quit_without_saving(),
        None => return,
    }
    ctx.request_repaint();
}

/// Draw the question while [`LunarSchemUi::pending_replace`] is set, and act on the answer. Enter picks
/// another file, or cancels where there is no other: neither loses anything.
pub(crate) fn show_replace_prompt(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(pending) = ui_state.pending_replace.clone() else {
        return;
    };
    let enter = std::mem::take(&mut ui_state.dialog_enter);
    let one = pending.files.len() == 1;
    let cancel = DialogButton::id("Cancel", "modal.replace_file.cancel");
    let dialog = if pending.save_as {
        let save_as = DialogButton::id("Save As...", "modal.replace_file.save_as");
        Dialog::new(save_as, cancel)
    } else {
        Dialog::without_primary(cancel)
    };
    let outcome = dialog
        .danger(DialogButton::id(
            if one { "Replace File" } else { "Replace Files" },
            "modal.replace_file.replace",
        ))
        .enter(enter)
        .show_modal(ctx, theme, Id::new("pending_replace_modal"), layout, |ui| {
            let title = if pending.stored {
                "Name in Use"
            } else {
                "File Changed"
            };
            ui.label(panel_title(title, theme));
            ui.separator();
            let changed = match pending.files.as_slice() {
                [file] if pending.stored => {
                    format!("Another design is saved in this browser as \"{file}\".")
                }
                [file] => format!("\"{file}\" was changed by another program since you opened it."),
                _ => {
                    "These files were changed by another program since you opened them.".to_owned()
                }
            };
            ui.label(RichText::new(changed).strong());
            ui.add_space(4.0);
            if !one {
                document_list(ui, theme, &pending.files);
                ui.add_space(4.0);
            }
            let what = if one { "the file" } else { "the files" };
            let note = if pending.stored {
                "Replacing it deletes that design.".to_owned()
            } else {
                format!("Replacing {what} loses those changes.")
            };
            ui.label(muted_caption(note, theme));
        });
    let to = match outcome {
        Some(DialogOutcome::Primary) => SaveTo::Picked,
        Some(DialogOutcome::Extra) => SaveTo::Over,
        // Closing several tabs and quitting stop here too.
        Some(DialogOutcome::Cancel) => return ui_state.stop_closing_tabs(),
        None => return,
    };
    ui_state.pending_replace = None;
    ui_state.save_after_question(pending, to);
    ctx.request_repaint();
}

/// Ask the host to save the document. Its tab closes when the host reports that
/// the file was written, so a save that fails or is cancelled loses nothing.
pub(crate) fn save(ui_state: &mut LunarSchemUi, pending: &PendingTabClose) {
    // Dismiss first: cancelling a question withdraws the intent to close.
    ui_state.cancel_pending_tab_close();
    ui_state.save_tab(pending.tab_id, true);
}
