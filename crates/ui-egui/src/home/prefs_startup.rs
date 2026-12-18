// SPDX-License-Identifier: GPL-3.0-or-later
//! The Startup section of Preferences: which layout the app opens with.

use crate::app::startup::{StartupMode, StartupView, ToolbarFold};
use crate::app::{FerroSchemUi, ShellLayoutSnapshot};
use crate::components::select::Select;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading};

pub(crate) fn render_prefs_startup(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.label(section_heading("Startup", theme));
    ui.label(muted_caption(
        "What opens first and how the workspace panels start.",
        theme,
    ));
    ui.add_space(6.0);
    let startup = &mut ui_state.startup_layout;
    let picked_view = ui
        .horizontal(|ui| {
            ui.label("On launch");
            Select::new("prefs_startup_view", &mut startup.view)
                .options(StartupView::ALL.map(|v| (v, v.label())))
                .width(220.0)
                .show(ui)
        })
        .inner;
    layout.register_rect("prefs.startup.view", picked_view.response.rect);
    let view_caption = match startup.view {
        StartupView::Home => "Open the Start page with recents and examples.",
        StartupView::BlankCanvas => "Open straight onto a blank schematic canvas.",
    };
    ui.label(muted_caption(view_caption, theme));
    ui.add_space(6.0);
    let picked = ui
        .horizontal(|ui| {
            ui.label("Workspace");
            Select::new("prefs_startup_mode", &mut startup.mode)
                .options(StartupMode::ALL.map(|m| (m, m.label())))
                .width(220.0)
                .show(ui)
        })
        .inner;
    layout.register_rect("prefs.startup.mode", picked.response.rect);
    let caption = match startup.mode {
        StartupMode::Clean => "Side panels collapsed and the toolbar folded to its menus.",
        StartupMode::Remember => "The panels and toolbar as you left them.",
        StartupMode::Custom => "Pick what starts open below.",
    };
    ui.label(muted_caption(caption, theme));
    if startup.mode != StartupMode::Custom {
        return;
    }
    ui.add_space(4.0);
    let browser = ui.checkbox(&mut startup.browser, "Browser expanded");
    layout.register_rect("prefs.startup.browser", browser.rect);
    let inspector = ui.checkbox(&mut startup.inspector, "Inspector expanded");
    layout.register_rect("prefs.startup.inspector", inspector.rect);
    let console = ui.checkbox(&mut startup.console, "Console open");
    layout.register_rect("prefs.startup.console", console.rect);
    let fold = ui
        .horizontal(|ui| {
            ui.label("Toolbar");
            Select::new("prefs_startup_toolbar", &mut startup.toolbar)
                .options(ToolbarFold::ALL.map(|f| (f, f.label())))
                .width(220.0)
                .show(ui)
        })
        .inner;
    layout.register_rect("prefs.startup.toolbar", fold.response.rect);
}
