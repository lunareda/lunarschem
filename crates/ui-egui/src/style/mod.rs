// SPDX-License-Identifier: GPL-3.0-or-later
//! Theme, typography and icons.

mod brand;
pub mod icons;
mod icons_parts;
pub mod layout;
pub mod text_roles;
pub mod theme;
pub mod typography;

/// Inner padding for every text field, so the text and the cursor keep clear
/// of the rounded border.
pub(crate) const INPUT_MARGIN: egui::Margin = egui::Margin::symmetric(8, 4);
