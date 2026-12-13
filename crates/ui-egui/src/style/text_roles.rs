// SPDX-License-Identifier: GPL-3.0-or-later
//! Fonts for each text role, resolved from the current style so they follow
//! the user's base size, Compact and the per-role overrides in Preferences.

use egui::{FontId, TextStyle};

use crate::style::typography::{panel_title_style, section_heading_style};

/// Resolve the active monospace code font from `ui.style()`.
#[must_use]
pub fn code_font_id(ui: &egui::Ui) -> FontId {
    TextStyle::Monospace.resolve(ui.style())
}

/// Resolve a slightly smaller monospace font (e.g., for compact diffs/readouts) that still scales with user preferences.
#[must_use]
pub fn small_mono_font_id(ui: &egui::Ui) -> FontId {
    let base = TextStyle::Monospace.resolve(ui.style()).size;
    FontId::monospace((base * 0.88).max(11.0).round())
}

/// Header role: panel, dialog and plot titles.
#[must_use]
pub fn header_font(ui: &egui::Ui) -> FontId {
    panel_title_style().resolve(ui.style())
}

/// Sub-header role: section headings, pane titles and group labels.
#[must_use]
pub fn sub_header_font(ui: &egui::Ui) -> FontId {
    section_heading_style().resolve(ui.style())
}

/// Label role: captions, hints, chips and axis labels, in the UI font.
#[must_use]
pub fn label_font(ui: &egui::Ui) -> FontId {
    TextStyle::Small.resolve(ui.style())
}

/// Label role in the code font, for numbers that line up (axis ticks, readouts).
#[must_use]
pub fn label_mono_font(ui: &egui::Ui) -> FontId {
    FontId::monospace(TextStyle::Small.resolve(ui.style()).size)
}
