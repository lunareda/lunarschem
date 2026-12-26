// SPDX-License-Identifier: GPL-3.0-or-later
//! The optional status bar: the floating pill's items docked in a thin bar
//! across the bottom of the window, with the run, save and selection state.

use egui::{Margin, Rect, RichText, Ui};

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::shell::nav_pill::{
    extra, group, show_fit, show_grid, show_hint, show_position, show_spacing, show_zoom_in,
    show_zoom_level, show_zoom_out,
};
use crate::shell::render_persistence_badge;
use crate::shell::toolbar::{Bar, Group, show_fitted};
use crate::shell::top_sim::status_text;
use crate::style::theme::UiTheme;

/// Height of the bar before text size is taken into account.
const MIN_HEIGHT: f32 = 26.0;

/// Run state and the zoom buttons stay longest; the hint goes first.
const GROUPS: [Group; 11] = [
    group(0, 1, show_run_state),
    group(0, 2, show_save_state),
    group(0, 6, show_selection),
    group(1, 0, show_zoom_out),
    group(1, 3, show_zoom_level),
    group(1, 0, show_zoom_in),
    group(2, 0, show_fit),
    group(2, 4, show_grid),
    group(2, 5, show_spacing),
    extra(3, 7, show_position),
    extra(4, 8, show_hint),
];

/// Dock the status bar at the bottom of the window. Call it before any other
/// bottom panel so that it sits underneath them all.
pub fn show_status_bar(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let height = (ui_state.typography.metrics().icon_button_height + 6.0).max(MIN_HEIGHT);
    let mut frame = theme.bar_frame();
    frame.inner_margin = Margin::symmetric(8, 0);
    let shown = egui::TopBottomPanel::bottom("status_bar")
        .exact_height(height)
        .frame(frame)
        .show(ctx, |ui| {
            let room = ui.available_width();
            ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
            ui.horizontal_centered(|ui| {
                let mut bar = Bar {
                    ui_state,
                    theme,
                    layout,
                };
                show_fitted(&mut bar, ui, &GROUPS, room, true);
            });
        });
    layout.status_bar_rect = Some(shown.response.rect);
}

/// Where the canvas helpers should keep clear of, given the canvas: a strip
/// with no height along its bottom edge, since the bar sits below it.
pub(crate) fn bottom_edge(canvas: Rect) -> Rect {
    Rect::from_min_max(canvas.left_bottom(), canvas.right_bottom())
}

fn show_run_state(bar: &mut Bar<'_>, ui: &mut Ui, icons: bool) {
    let response = match status_text(&bar.ui_state.sim_ui.status, bar.theme, icons) {
        Some((text, color, tooltip)) => ui
            .label(RichText::new(text).small().color(color))
            .on_hover_text(tooltip),
        None => ui.label(
            RichText::new("No run yet")
                .small()
                .color(bar.theme.text_muted),
        ),
    };
    bar.layout.register_rect("status.run", response.rect);
}

fn show_save_state(bar: &mut Bar<'_>, ui: &mut Ui, icons: bool) {
    let dirty = bar.ui_state.is_active_dirty();
    let response = match (dirty, bar.ui_state.persistence_status.as_ref()) {
        // Where the app keeps a copy by itself, that copy's state says more.
        (false, Some(status)) => render_persistence_badge(ui, status, bar.theme, icons),
        (true, _) => ui.label(
            RichText::new("Unsaved changes")
                .small()
                .color(bar.theme.accent),
        ),
        (false, None) => ui.label(RichText::new("Saved").small().color(bar.theme.text_muted)),
    };
    bar.layout.register_rect("status.save", response.rect);
}

fn show_selection(bar: &mut Bar<'_>, ui: &mut Ui, _icons: bool) {
    let count = bar.ui_state.session.selection.len();
    let text = match count {
        0 => "Nothing selected".to_owned(),
        1 => "1 selected".to_owned(),
        n => format!("{n} selected"),
    };
    let response = ui.label(RichText::new(text).small().color(bar.theme.text_muted));
    bar.layout.register_rect("status.selection", response.rect);
}
