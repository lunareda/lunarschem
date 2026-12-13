// SPDX-License-Identifier: GPL-3.0-or-later
//! The floating Preferences panel that the top bar's gear opens over a
//! document, so a setting can be changed without leaving the work for Home.
//! It draws the same body as the Home page, so the two never drift apart.

use egui::{Id, Rect};

use crate::app::{FerroSchemUi, ShellLayoutSnapshot};
use crate::components::card_header::CardHeader;
use crate::components::overlay::Overlay;
use crate::home::prefs::preferences_body;
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;

/// Show the panel while `ui_state.preferences_open` is true.
pub fn show_preferences_panel(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    bounds: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.preferences_open {
        return;
    }
    let width = (bounds.width() * 0.82).clamp(340.0, 900.0);
    // A steady height, so switching to a short category does not shrink it.
    let room = (bounds.height() - 110.0).max(240.0);
    let height = (bounds.height() * 0.8).clamp(320.0, 760.0).min(room);
    let mut close = false;
    let shown = Overlay::top_centre(Id::new("preferences_panel"), bounds, 24.0, width)
        .backdrop(true)
        .show(ctx, theme, |ui| {
            ui.set_width(width);
            CardHeader::new("Preferences")
                .icon(IconId::Gear)
                .show(ui, theme, |ui| {
                    if icon_button(ui, IconId::Close, "Close [Esc]", theme.text_muted, true)
                        .clicked()
                    {
                        close = true;
                    }
                    layout.register("prefs.panel.close");
                });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("preferences_panel_scroll")
                .max_height(height)
                .min_scrolled_height(height)
                .show(ui, |ui| {
                    ui.set_min_height(height);
                    // Less the card's own margins, so only the settings scroll.
                    preferences_body(ui_state, ui, theme, layout, Some(height - 32.0));
                });
        });
    layout.register_rect("prefs.panel", shown.rect);
    if close || shown.clicked_outside {
        ui_state.preferences_open = false;
    }
}

/// The gear: Preferences open as a Home page on Home, and as the floating
/// panel over a document.
pub(crate) fn toggle_preferences(ui_state: &mut FerroSchemUi) {
    use crate::app::types::AppView;
    use crate::app::types::HomeSection;
    if ui_state.view == AppView::Workspace {
        ui_state.preferences_open = !ui_state.preferences_open;
    } else {
        ui_state.home_section = HomeSection::Preferences;
    }
}
