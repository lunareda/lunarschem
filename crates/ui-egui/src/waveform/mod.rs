// SPDX-License-Identifier: GPL-3.0-or-later
//! FerroWave waveform viewer as FerroSchem hosts it.
//!
//! The widget (state, plot specs, painting, interaction) lives in the
//! `ferroschem-waveform-egui` crate. This module re-exports it under the old
//! paths, keeps the host's own drawing (drawer, dialogs, toolbar, phone sheets)
//! and adapts FerroSchem's theme, view modes and layout snapshot to the widget.

pub use ferroschem_waveform_egui::{
    analysis, drawer_analysis, export_csv, extras, interact, interact_extras, keys, menus,
    menus_extras, options, overview, paint, paint_extras, spec, spec_extras, state, view,
};

pub(crate) mod dialog;
pub(crate) mod drawer;
pub(crate) mod op_table;
pub mod phone;
pub(crate) mod toolbar;
pub mod viewer;

use ferroschem_render::PalettePreset;
use ferroschem_waveform::PlotTheme;
use ferroschem_waveform_egui::{ControlSink, Placement, WaveChrome};

use crate::app::types::{ShellLayoutSnapshot, WaveformViewMode};
use crate::style::theme::{UiTheme, UiThemeId};

/// Choose a [`PlotTheme`] matching the active FerroSchem UI chrome theme and canvas palette.
#[must_use]
pub const fn plot_theme_for(theme_id: UiThemeId, palette_preset: PalettePreset) -> PlotTheme {
    // The plot follows the canvas palette, which follows the app theme unless
    // the user picked a palette, so the plot, canvas and chrome match.
    match palette_preset {
        PalettePreset::Paper => PlotTheme::Paper,
        PalettePreset::LightCad => PlotTheme::Light,
        PalettePreset::FerroWarm | PalettePreset::Gruvbox => PlotTheme::Warm,
        PalettePreset::FerroWarmLight => PlotTheme::WarmLight,
        PalettePreset::DarkIc | PalettePreset::Solarized => {
            if UiTheme::from_id(theme_id).is_dark {
                PlotTheme::Dark
            } else {
                PlotTheme::Light
            }
        }
    }
}

/// The widget's chrome colours, taken from a FerroSchem UI theme.
#[must_use]
pub const fn wave_chrome(theme: &UiTheme) -> WaveChrome {
    WaveChrome {
        text_primary: theme.text_primary,
        text_muted: theme.text_muted,
        accent: theme.accent,
        danger: theme.danger,
        border_subtle: theme.border_subtle,
        surface_elevated: theme.surface_elevated,
    }
}

impl From<WaveformViewMode> for Placement {
    fn from(mode: WaveformViewMode) -> Self {
        match mode {
            WaveformViewMode::Closed => Self::Closed,
            WaveformViewMode::SplitRight | WaveformViewMode::SplitBottom => Self::Docked,
            WaveformViewMode::Floating => Self::Floating,
            WaveformViewMode::Window => Self::Window,
            WaveformViewMode::FullPage => Self::FullPage,
        }
    }
}

impl ControlSink for ShellLayoutSnapshot {
    fn register(&mut self, id: &str) {
        ShellLayoutSnapshot::register(self, id);
    }

    fn register_rect(&mut self, id: &str, rect: egui::Rect) {
        ShellLayoutSnapshot::register_rect(self, id, rect);
    }
}
