// SPDX-License-Identifier: GPL-3.0-or-later
//! Preferences > Updates (ADR 0036).

use egui::{CursorIcon, RichText};
use lunarschem_engine::app_update::{CURRENT_VERSION, UpdateStatus};
use serde_json::json;

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading};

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
        layout.register_rect("prefs.updates.check", check.rect);
        if check.clicked() {
            ui_state.check_for_updates();
        }
        let text = match &status {
            UpdateStatus::Checking { .. } => "Checking...".to_owned(),
            UpdateStatus::UpToDate { .. } => "Up to date.".to_owned(),
            UpdateStatus::Available { offer } => format!("{} is available.", offer.version),
            UpdateStatus::Downloading { offer, .. } => format!("Downloading {}...", offer.version),
            UpdateStatus::Ready { offer } => format!("{} is ready to install.", offer.version),
            UpdateStatus::Failed { message, .. } => message.clone(),
            _ => String::new(),
        };
        if !text.is_empty() {
            ui.label(muted_caption(text, theme));
        }
    });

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
