// SPDX-License-Identifier: GPL-3.0-or-later
//! Preferences > Updates (ADR 0036).

use egui::{CursorIcon, RichText};
use lunarschem_engine::app_update::{AppUpdates, CURRENT_VERSION, UpdateStatus};
use serde_json::json;

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::home::pages::opened_ago;
use crate::shell::update_notice::{PAGE_CHECK, update_on_page};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading};

/// How the last check ended and when it was. The answer of an earlier start of the app is not kept, only
/// its time.
fn last_check(updates: &AppUpdates, now: u64) -> String {
    let Some(ago) = updates.last_checked().and_then(|at| opened_ago(at, now)) else {
        return String::new();
    };
    match updates.last_answer() {
        Some(Ok(None)) => format!("Up to date, checked {ago}."),
        Some(Ok(Some(newer))) => format!("{newer} is available, checked {ago}."),
        Some(Err(message)) => format!("The check {ago} did not work: {message}"),
        None => format!("Last checked {ago}."),
    }
}

pub(crate) fn render_prefs_updates(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let updates = ui_state.app_updates().clone();
    ui.label(section_heading(
        format!("LunarSchem {CURRENT_VERSION}"),
        theme,
    ));
    ui.add_space(6.0);
    if !updates.supported() {
        // The host says why, as the answer to a check.
        ui.label(muted_caption(
            "This version of LunarSchem does not install updates. The web app loads the \
             newest version when the page is reloaded.",
            theme,
        ));
        return;
    }

    let mut auto = updates.auto_check();
    let toggle = ui.checkbox(
        &mut auto,
        RichText::new("Check for updates automatically").color(theme.text_primary),
    );
    layout.register_rect("prefs.updates.auto_check", toggle.rect);
    if toggle.changed() {
        ui_state.run_update_command("app.update.auto_check", &json!({ "enabled": auto }));
    }
    ui.label(muted_caption(
        "Once a day LunarSchem reads the list of the newest release from GitHub. It sends \
         nothing about you or your designs, and downloads or installs nothing until you \
         choose Update. Every update is checked against LunarSchem's signature first.",
        theme,
    ));
    ui.add_space(8.0);

    let status = updates.status();
    let busy = matches!(
        status,
        UpdateStatus::Checking { .. }
            | UpdateStatus::Downloading { .. }
            | UpdateStatus::Installing { .. }
    );
    ui.horizontal_wrapped(|ui| {
        let check = ui
            .add_enabled(!busy, egui::Button::new("Check Now"))
            .on_hover_cursor(CursorIcon::PointingHand);
        layout.register_rect(PAGE_CHECK, check.rect);
        if check.clicked() {
            ui_state.check_for_updates();
        }
        let text = match &status {
            UpdateStatus::Checking { .. } => "Checking...".to_owned(),
            UpdateStatus::Available { offer } => format!("{} is available.", offer.version),
            UpdateStatus::Downloading { offer, .. } => format!("Downloading {}...", offer.version),
            UpdateStatus::Ready { offer } => format!("{} is ready to install.", offer.version),
            // A check that failed is told below, with its time.
            UpdateStatus::Failed { message, .. }
                if updates.last_answer() != Some(Err(message.clone())) =>
            {
                message.clone()
            }
            _ => last_check(&updates, (ui_state.clock)()),
        };
        if !text.is_empty() {
            ui.label(muted_caption(text, theme));
        }
    });

    update_on_page(ui_state, ui, theme, &status, layout);

    if let Some(skipped) = updates.skipped() {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(muted_caption(
                format!("Version {skipped} is skipped."),
                theme,
            ));
            let forget = ui
                .small_button("Offer It Again")
                .on_hover_cursor(CursorIcon::PointingHand);
            layout.register_rect("prefs.updates.unskip", forget.rect);
            if forget.clicked() {
                updates.set_skipped(None);
                ui_state.check_for_updates();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lunarschem_engine::app_update::CheckFound;

    #[test]
    fn the_page_keeps_the_answer_of_the_last_check_with_its_time() {
        let updates = AppUpdates::default();
        assert_eq!(last_check(&updates, 1_000), "");
        // From an earlier start of the app.
        updates.set_last_checked(Some(1_000));
        assert_eq!(last_check(&updates, 1_300), "Last checked 5 min ago.");
        let latest = CURRENT_VERSION.to_owned();
        updates.check_finished(Ok(CheckFound::UpToDate { latest }));
        updates.dismiss();
        assert_eq!(
            last_check(&updates, 1_300),
            "Up to date, checked 5 min ago."
        );
        updates.check_finished(Err("There is no connection.".to_owned()));
        assert_eq!(
            last_check(&updates, 1_010),
            "The check just now did not work: There is no connection."
        );
    }
}
