// SPDX-License-Identifier: GPL-3.0-or-later
//! How the window looks when the app opens: a clean canvas, the layout left
//! last time, or the user's own pick of panels and toolbar fold.

use serde::{Deserialize, Serialize};

use crate::app::LunarSchemUi;
use crate::app::types::{AppView, HomeSection};
use crate::components::panel::PanelId;

/// Which view the app opens onto when no document is passed at launch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupView {
    /// Open on the Start/Home gallery page backed by a clean blank schematic tab.
    #[default]
    Home,
    /// Open straight onto a blank schematic canvas.
    BlankCanvas,
}

impl StartupView {
    pub const ALL: [Self; 2] = [Self::Home, Self::BlankCanvas];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Home => "Home page",
            Self::BlankCanvas => "Blank schematic",
        }
    }
}

/// Which layout the app opens with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupMode {
    /// Side cards collapsed to edge tabs and the toolbar folded to its menus.
    #[default]
    Clean,
    /// The panels and toolbar fold as they were left.
    Remember,
    /// The panels and fold picked in [`StartupLayout`].
    Custom,
}

impl StartupMode {
    pub const ALL: [Self; 3] = [Self::Clean, Self::Remember, Self::Custom];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Clean => "Clean",
            Self::Remember => "Remember last layout",
            Self::Custom => "Custom",
        }
    }
}

/// How far the toolbar card is folded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolbarFold {
    /// Menus and the quick bar.
    Full,
    /// Menus only.
    #[default]
    Menus,
    /// The small folded card.
    Folded,
}

impl ToolbarFold {
    pub const ALL: [Self; 3] = [Self::Full, Self::Menus, Self::Folded];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Full => "Menus and tools",
            Self::Menus => "Menus only",
            Self::Folded => "Folded",
        }
    }
}

/// The startup setting, with the custom choices kept even while another mode
/// is picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StartupLayout {
    pub view: StartupView,
    pub mode: StartupMode,
    /// The Browser card starts expanded (otherwise as an edge tab).
    pub browser: bool,
    /// The Inspector card starts expanded (otherwise as an edge tab).
    pub inspector: bool,
    /// The console starts open.
    pub console: bool,
    pub toolbar: ToolbarFold,
}

impl Default for StartupLayout {
    fn default() -> Self {
        Self {
            view: StartupView::Home,
            mode: StartupMode::Clean,
            browser: false,
            inspector: false,
            console: false,
            toolbar: ToolbarFold::Menus,
        }
    }
}

impl StartupLayout {
    /// Read from stored settings; anything unreadable gives the default.
    #[must_use]
    pub fn from_value(value: &serde_json::Value) -> Self {
        serde_json::from_value(value.clone()).unwrap_or_default()
    }

    /// For stored settings.
    #[must_use]
    pub fn to_value(self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    /// The panels and fold this setting opens with, or `None` to keep the
    /// restored layout.
    const fn target(self) -> Option<Self> {
        match self.mode {
            StartupMode::Remember => None,
            StartupMode::Clean => Some(Self {
                view: self.view,
                mode: StartupMode::Clean,
                browser: false,
                inspector: false,
                console: false,
                toolbar: ToolbarFold::Menus,
            }),
            StartupMode::Custom => Some(self),
        }
    }
}

impl LunarSchemUi {
    /// Switch to the configured [`StartupView`] (`Home` or `BlankCanvas`).
    pub fn apply_startup_view(&mut self) {
        match self.startup_layout.view {
            StartupView::Home => {
                self.view = AppView::Home;
                self.home_section = HomeSection::Start;
            }
            StartupView::BlankCanvas => {
                self.view = AppView::Workspace;
            }
        }
    }

    /// Put the window in its startup layout. Hosts call this once at launch,
    /// after restoring the stored layout.
    pub fn apply_startup_layout(&mut self) {
        let Some(target) = self.startup_layout.target() else {
            return;
        };
        for (id, expanded) in [
            (PanelId::Browser, target.browser),
            (PanelId::Inspector, target.inspector),
        ] {
            if !self.panels.get(id).open {
                self.open_panel(id);
            }
            self.set_panel_collapsed(id, !expanded);
        }
        if self.panels.get(PanelId::ScriptConsole).open != target.console {
            self.set_panel_open(PanelId::ScriptConsole, target.console);
        }
        let prefs = &mut self.toolbar_prefs;
        prefs.collapsed = target.toolbar == ToolbarFold::Folded;
        prefs.quick_bar_shown = target.toolbar == ToolbarFold::Full;
    }
}
