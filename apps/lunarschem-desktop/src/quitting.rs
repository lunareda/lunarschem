// SPDX-License-Identifier: GPL-3.0-or-later
//! Quitting (ADR 0040): closing the main window, Quit in the Mac menu with its Cmd+Q, and an update
//! that needs a restart all ask the same question about unsaved work, and quit on its answer.
//!
//! The Dock's Quit, logging out and shutting down end the app without asking it. The work then stays
//! in the recovery file.

use eframe::egui::{self, ViewportCommand};
use lunarschem_ui_egui::app::quitting::{QuitAnswer, QuitReason};

use super::DesktopApp;

impl DesktopApp {
    /// The main window was asked to close. It closes once the question is answered.
    pub(crate) fn hold_close(&mut self, ctx: &egui::Context) {
        if self.quit.is_none() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.ask_to_quit(ctx, QuitReason::User);
        }
    }

    pub(crate) fn ask_to_quit(&mut self, ctx: &egui::Context, reason: QuitReason) {
        self.ui.request_quit(reason);
        // The question is in the main window, which may be minimized or behind a window of its own.
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    /// Go on with a quit that was asked for, and close once nothing stands in the way.
    pub(crate) fn pump_quit(&mut self, ctx: &egui::Context) {
        let Some(answer) = self.ui.settle_quit(self.dialogs.is_open()) else {
            return;
        };
        if self.agree_to_quit(answer) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        ctx.request_repaint();
    }

    /// Whether the app closes now. An update that cannot be installed keeps it open.
    fn agree_to_quit(&mut self, answer: QuitAnswer) -> bool {
        if answer.reason == QuitReason::Update
            && !self.update_host.install(&self.ui.app_updates().clone())
        {
            return false;
        }
        self.quit = Some(answer);
        true
    }

    /// Bring the recovery file to its last state: gone when the user gave the work up, and with
    /// everything unsaved in it otherwise.
    pub(crate) fn finish_recovery(&mut self) {
        let discard = self.quit.is_some_and(|answer| answer.discard);
        if let Some(journal) = self.recovery.as_mut() {
            if discard {
                journal.give_up();
            } else {
                journal.finish(&mut self.ui);
            }
        }
    }
}
