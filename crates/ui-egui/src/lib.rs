// SPDX-License-Identifier: GPL-3.0-or-later
//! Modern CAD-style `egui` presentation shell (layer L3).
//!
//! Consumes `L1 ferroschem-render` (`Scene2d`, `Camera2d`, `LayerPalette`) and calls
//! `L2 ferroschem-engine` (`Session::execute`) without owning native/web window loops,
//! enabling fast headless `egui::Context::run` verification alongside desktop and `wasm32`
//! `eframe` runners.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod app;
pub mod canvas;
pub mod command_palette;
pub mod home;
pub mod icons;
pub mod inspector;
pub mod samples;
pub mod shell;
pub mod theme;

pub use app::{AppView, FerroSchemUi, HomeSection, RibbonTab, ShellLayoutSnapshot};
pub use canvas::HitTarget;
pub use icons::IconId;
pub use samples::{BuiltinSample, builtin_samples};
pub use theme::{UiTheme, UiThemeId};
