// SPDX-License-Identifier: GPL-3.0-or-later
//! The update notice (ADR 0036): a card in the bottom right corner (across the
//! bottom on a phone) that offers a new version, shows the download, and asks
//! to restart. It never covers the work: Later puts it away until something
//! changes, and an automatic check that finds nothing shows nothing. While
//! Preferences > Updates is open, that page shows the same instead of the card.

use egui::{Context, Id, RichText, Ui};
use lunarschem_engine::app_update::{CURRENT_VERSION, UpdateFinish, UpdateOffer, UpdateStatus};
use serde_json::json;

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::app::updates::notice_key;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::overlay::Overlay;
use crate::components::toast::Severity;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title};

/// Widest the card gets.
const CARD_WIDTH: f32 = 380.0;
/// Tallest the release notes get before they scroll.
const NOTES_HEIGHT: f32 = 180.0;
/// Room kept below the card for the status bar.
const BOTTOM_ROOM: f32 = 28.0;

/// The page's button that checks for updates: registered in a frame that shows the page.
pub(crate) const PAGE_CHECK: &str = "prefs.updates.check";

/// What a button on the card asked for.
enum Action {
    Run(&'static str),
    Later,
    Close,
    Open(String),
    Copy(String),
}

/// Draw the notice for the current update state.
pub(crate) fn show_update_notice(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui_state.share_app_updates();
    let updates = ui_state.app_updates().clone();
    let status = updates.status();
    // Short answers to a check the user asked for are messages.
    match &status {
        UpdateStatus::UpToDate { manual: true, .. } => {
            ui_state.toasts.push(
                Severity::Success,
                format!("LunarSchem {CURRENT_VERSION} is up to date."),
            );
            updates.dismiss();
            return;
        }
        UpdateStatus::Unsupported { message } => {
            ui_state.toasts.push(Severity::Info, message.clone());
            updates.dismiss();
            return;
        }
        _ => {}
    }
    // Preferences covers the corner, so its page has the buttons then.
    if layout.registered_controls.contains(PAGE_CHECK) {
        return;
    }
    let shown = matches!(
        status,
        UpdateStatus::Checking { manual: true }
            | UpdateStatus::Available { .. }
            | UpdateStatus::Downloading { .. }
            | UpdateStatus::Ready { .. }
            | UpdateStatus::Installing { .. }
            | UpdateStatus::Handed { .. }
            | UpdateStatus::Failed { manual: true, .. }
    );
    if !shown || ui_state.update_notice.hidden.as_deref() == Some(notice_key(&status).as_str()) {
        return;
    }

    let screen = ctx.screen_rect();
    let mut bounds = screen;
    let bottom = layout
        .nav_pill_rect
        .map_or(screen.bottom() - BOTTOM_ROOM, |r| r.top() - 4.0);
    bounds.max.y = (bottom - ui_state.keyboard_inset).max(screen.top() + 120.0);
    let width = CARD_WIDTH.min(screen.width() - 24.0).max(200.0);
    let mut notes_open = ui_state.update_notice.notes_open;
    let shown = Overlay::corner(Id::new("update_notice"), bounds, 12.0).show(ctx, theme, |ui| {
        ui.set_width(width);
        card_body(ui, theme, &status, &mut notes_open, true, layout)
    });
    layout.register_rect("update.notice", shown.rect);
    ui_state.update_notice.notes_open = notes_open;
    if matches!(
        status,
        UpdateStatus::Checking { .. } | UpdateStatus::Downloading { .. }
    ) {
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }

    take_action(ui_state, ctx, &status, shown.inner);
}

/// The same on Preferences > Updates, without the frame. That page itself tells of a check.
pub(crate) fn update_on_page(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    status: &UpdateStatus,
    layout: &mut ShellLayoutSnapshot,
) {
    if status.offer().is_none() {
        return;
    }
    ui.add_space(8.0);
    let mut notes_open = ui_state.update_notice.notes_open;
    let action = theme
        .card_frame()
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            card_body(ui, theme, status, &mut notes_open, false, layout)
        })
        .inner;
    ui_state.update_notice.notes_open = notes_open;
    if matches!(status, UpdateStatus::Downloading { .. }) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    }
    let ctx = ui.ctx().clone();
    take_action(ui_state, &ctx, status, action);
}

fn take_action(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    status: &UpdateStatus,
    action: Option<Action>,
) {
    match action {
        Some(Action::Run(id)) => ui_state.run_update_command(id, &json!({})),
        Some(Action::Later) => ui_state.update_notice.hidden = Some(notice_key(status)),
        Some(Action::Close) => ui_state.app_updates().dismiss(),
        Some(Action::Open(url)) => ctx.open_url(egui::OpenUrl::new_tab(url)),
        Some(Action::Copy(text)) => {
            ctx.copy_text(text);
            ui_state
                .toasts
                .push(Severity::Success, "Copied the command.".to_owned());
        }
        None => {}
    }
}

/// `later`: whether it can be put away, as the card can and the page cannot.
fn card_body(
    ui: &mut Ui,
    theme: &UiTheme,
    status: &UpdateStatus,
    notes_open: &mut bool,
    later: bool,
    layout: &mut ShellLayoutSnapshot,
) -> Option<Action> {
    let mut action = None;
    let mut button = |ui: &mut Ui, label: &str, id: &str, variant: ButtonVariant, act: Action| {
        let resp = UiButton::new()
            .label(label)
            .variant(variant)
            .show(ui, theme);
        layout.register_rect(id, resp.rect);
        if resp.clicked() {
            action = Some(act);
        }
    };
    match status {
        UpdateStatus::Checking { .. } => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking for updates...");
            });
        }
        UpdateStatus::Available { offer } => {
            heading(
                ui,
                theme,
                &format!("LunarSchem {} is available", offer.version),
            );
            version_line(ui, theme, offer);
            notes(ui, theme, offer, notes_open);
            if let Some(reason) = &offer.manual_reason {
                ui.label(muted_caption(reason.as_str(), theme));
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if offer.finish == UpdateFinish::Manual {
                    if let Some(page) = &offer.release_page {
                        button(
                            ui,
                            "Release Page",
                            "update.release_page",
                            ButtonVariant::Primary,
                            Action::Open(page.clone()),
                        );
                    }
                } else {
                    button(
                        ui,
                        "Update",
                        "update.download",
                        ButtonVariant::Primary,
                        Action::Run("app.update.download"),
                    );
                }
                if later {
                    button(
                        ui,
                        "Later",
                        "update.later",
                        ButtonVariant::Secondary,
                        Action::Later,
                    );
                }
                button(
                    ui,
                    "Skip This Version",
                    "update.skip",
                    ButtonVariant::Ghost,
                    Action::Run("app.update.skip"),
                );
            });
        }
        UpdateStatus::Downloading {
            offer,
            received,
            total,
        } => {
            heading(
                ui,
                theme,
                &format!("Downloading LunarSchem {}", offer.version),
            );
            let fraction = if *total > 0 {
                (*received as f32 / *total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            ui.add(egui::ProgressBar::new(fraction).text(format!(
                "{} of {}",
                megabytes(*received),
                megabytes(*total)
            )));
            ui.add_space(6.0);
            button(
                ui,
                "Cancel",
                "update.cancel",
                ButtonVariant::Secondary,
                Action::Run("app.update.cancel"),
            );
        }
        UpdateStatus::Ready { offer } => {
            heading(ui, theme, &format!("LunarSchem {} is ready", offer.version));
            let (text, label) = match offer.finish {
                UpdateFinish::RunInstaller => (
                    "LunarSchem closes and the installer runs; Windows asks for permission. \
                     It asks about unsaved changes first.",
                    "Install Now",
                ),
                UpdateFinish::OpenInstaller => (
                    "The package opens in your system's software installer.",
                    "Open Installer",
                ),
                _ => (
                    "LunarSchem restarts to finish. It asks about unsaved changes first.",
                    "Restart Now",
                ),
            };
            ui.label(muted_caption(text, theme));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                button(
                    ui,
                    label,
                    "update.install",
                    ButtonVariant::Primary,
                    Action::Run("app.update.install"),
                );
                if later {
                    button(
                        ui,
                        "Later",
                        "update.later",
                        ButtonVariant::Secondary,
                        Action::Later,
                    );
                }
            });
        }
        UpdateStatus::Installing { offer } => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("Installing LunarSchem {}...", offer.version));
            });
        }
        UpdateStatus::Handed {
            offer,
            opened,
            command,
        } => {
            heading(ui, theme, &format!("Install LunarSchem {}", offer.version));
            let text = if *opened {
                "The package was opened in your software installer. If nothing opened, run \
                 this in a terminal:"
            } else {
                "No software installer could be opened. Run this in a terminal:"
            };
            ui.label(muted_caption(text, theme));
            ui.add(egui::Label::new(RichText::new(command.as_str()).monospace()).wrap());
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                button(
                    ui,
                    "Copy Command",
                    "update.copy_command",
                    ButtonVariant::Primary,
                    Action::Copy(command.clone()),
                );
                button(
                    ui,
                    "Close",
                    "update.close",
                    ButtonVariant::Secondary,
                    Action::Close,
                );
            });
        }
        UpdateStatus::Failed { message, offer, .. } => {
            // Only a check has no release yet that it is about.
            let title = if offer.is_some() {
                "The update did not finish"
            } else {
                "Could not check for updates"
            };
            heading(ui, theme, title);
            ui.add(egui::Label::new(message.as_str()).wrap());
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if let Some(page) = offer.as_ref().and_then(|o| o.release_page.clone()) {
                    button(
                        ui,
                        "Release Page",
                        "update.release_page",
                        ButtonVariant::Secondary,
                        Action::Open(page),
                    );
                }
                button(
                    ui,
                    "Close",
                    "update.close",
                    ButtonVariant::Secondary,
                    Action::Close,
                );
            });
        }
        _ => {}
    }
    action
}

fn heading(ui: &mut Ui, theme: &UiTheme, text: &str) {
    ui.label(panel_title(text, theme));
    ui.add_space(2.0);
}

fn version_line(ui: &mut Ui, theme: &UiTheme, offer: &UpdateOffer) {
    let mut text = format!("You have {CURRENT_VERSION}");
    if let Some(date) = &offer.date {
        text.push_str(&format!(" · released {date}"));
    }
    if let Some(size) = offer.size {
        text.push_str(&format!(" · {}", megabytes(size)));
    }
    ui.label(muted_caption(text, theme));
}

fn notes(ui: &mut Ui, theme: &UiTheme, offer: &UpdateOffer, open: &mut bool) {
    if offer.notes.trim().is_empty() {
        return;
    }
    let label = if *open {
        "Hide What's New"
    } else {
        "What's New"
    };
    if ui.small_button(label).clicked() {
        *open = !*open;
    }
    if *open {
        let width = ui.available_width();
        egui::ScrollArea::vertical()
            .id_salt("update_notes")
            .max_height(NOTES_HEIGHT)
            .show(ui, |ui| {
                crate::assistant::markdown::show(ui, &offer.notes, theme, true, width);
            });
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}
