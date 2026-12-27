// SPDX-License-Identifier: GPL-3.0-or-later
//! The messages shown to the user, all held by `LunarSchemUi::toasts`.

use egui::{Context, Rect};

use crate::app::LunarSchemUi;
use crate::app::types::{AppView, ShellLayoutSnapshot};
use crate::components::toast::{Severity, ToastFilter, ToastView};
use crate::style::theme::UiTheme;

/// The one place a document has for what a probe or its results just did.
pub(crate) const PROBE_SLOT: &str = "probe";

pub(crate) const RESULTS_READY: &str = "Waveform results are ready";

impl LunarSchemUi {
    /// Show an error until it is dismissed or cleared.
    pub fn report_error(&mut self, text: impl Into<String>) {
        let text = text.into();
        let link = self.docs.link_for(&text);
        self.toasts.push_error(text, link);
    }

    /// Take down every error, as when a later action succeeds.
    pub fn clear_error(&mut self) {
        self.toasts.clear_errors();
    }

    /// The newest error still shown.
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        self.toasts.newest_error()
    }

    /// What the active document has to say about its probes and results.
    #[must_use]
    pub fn probe_notice(&self) -> Option<&str> {
        self.toasts.slot_text(self.active_tab_id, PROBE_SLOT)
    }

    pub fn clear_probe_notice(&mut self) {
        self.toasts.clear_slot(self.active_tab_id, PROBE_SLOT);
    }

    pub(crate) fn notify_probe(&mut self, severity: Severity, text: impl Into<String>) {
        self.toasts
            .push_in(self.active_tab_id, PROBE_SLOT, severity, text);
    }

    /// Draw the messages of the main window above its bottom toolbar. Errors
    /// are left to the panel window in use, if there is one.
    pub(crate) fn show_main_toasts(
        &mut self,
        ctx: &Context,
        theme: &UiTheme,
        bounds: Rect,
        layout: &mut ShellLayoutSnapshot,
    ) {
        let main_focused = ctx.input(|i| i.viewport().focused) == Some(true);
        self.toasts.set_elsewhere(self.canvas_window_tabs());
        let elsewhere = self.focused_window.is_some() || self.focused_canvas_window.is_some();
        let filter = if main_focused || !elsewhere {
            ToastFilter::All
        } else {
            ToastFilter::NoErrors
        };
        let bottom = layout
            .nav_pill_rect
            .map_or(bounds.bottom() - 20.0, |r| r.top() - 8.0);
        // On a phone they run along the top, clear of the dock and the bars.
        let top = (self.view == AppView::Workspace && crate::shell::phone::is_phone(ctx))
            .then(|| bounds.top() + 8.0);
        let view = ToastView {
            bounds,
            bottom,
            top,
            scope: (self.view == AppView::Workspace).then_some(self.active_tab_id),
            filter,
        };
        self.toasts.show(ctx, theme, view, layout);
    }

    /// Draw the messages of a schematic window's document above its bottom
    /// toolbar, and the errors while it has focus.
    pub(crate) fn show_canvas_window_toasts(
        &mut self,
        ctx: &Context,
        theme: &UiTheme,
        bounds: Rect,
        layout: &mut ShellLayoutSnapshot,
    ) {
        let focused = ctx.input(|i| i.viewport().focused) == Some(true);
        let bottom = layout
            .nav_pill_rect
            .map_or(bounds.bottom() - 20.0, |r| r.top() - 8.0);
        let view = ToastView {
            bounds,
            bottom,
            top: None,
            scope: Some(self.active_tab_id),
            filter: ToastFilter::Document { errors: focused },
        };
        self.toasts.show(ctx, theme, view, layout);
    }

    /// Draw the errors inside a panel window.
    pub(crate) fn show_window_toasts(
        &mut self,
        ctx: &Context,
        theme: &UiTheme,
        layout: &mut ShellLayoutSnapshot,
    ) {
        let bounds = ctx.screen_rect();
        let view = ToastView {
            bounds,
            bottom: bounds.bottom() - 20.0,
            top: None,
            scope: None,
            filter: ToastFilter::ErrorsOnly,
        };
        self.toasts.show(ctx, theme, view, layout);
    }
}
