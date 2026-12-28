// SPDX-License-Identifier: GPL-3.0-or-later
//! Where LunarSchem finds the outside programs and folders it uses (layer L0).
//!
//! Before this crate each runner read its own environment variable (`NGSPICE_BIN`,
//! `GHDL_BIN`, ...) and searched `PATH` by itself, so the desktop app, the CLI and the
//! runners could disagree, and nobody could set a path from the app. Now every runner asks
//! [`program`] or [`resolve`], which look through the same layers, lowest first:
//!
//! 1. auto-detect: `PATH`, then the login shell's `PATH` and the usual install folders
//!    ([`search`]), so an app opened from a file manager still finds tools; folders next to
//!    the ngspice in use or where PDK installers put them ([`folders`]);
//! 2. the tool's environment variable (this process's, then the login shell's);
//! 3. Preferences (the app's own settings);
//! 4. the workspace file (`lunarschem.toml` or `lunarschem.yaml`);
//! 5. the local file next to it (`lunarschem.local.toml`, not committed);
//! 6. a command line flag (`--tool ngspice=/path`).
//!
//! The hosts fill layers 3-6 into one process-wide [`ToolPaths`] with [`set_layer`]; the
//! runners only read. [`ToolPaths::resolve_with`] is the pure rule, tested without touching
//! the real environment.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

#[cfg(not(target_arch = "wasm32"))]
mod bundled;
pub mod folders;
#[cfg(not(target_arch = "wasm32"))]
pub mod group;
#[cfg(not(target_arch = "wasm32"))]
pub mod launch;
mod layers;
pub mod probe;
pub mod search;
mod tool;

#[cfg(not(target_arch = "wasm32"))]
pub use bundled::{bundled_beside, bundled_dir, bundled_with, ngspice_env, register_bundled_tools};
pub use folders::desktop_prefs_path;
pub use layers::{
    Layer, ResolvedTool, Source, ToolPaths, clear_layer, extra_dirs, from_any_folder, layer,
    program, resolve, set_bundled, set_extra_dirs, set_layer, set_login_env, snapshot,
};
pub use probe::{ToolStatus, probe_version, status};
#[cfg(not(target_arch = "wasm32"))]
pub use search::init_search_dirs;
pub use search::{expand_path, find_program, find_program_in_dir, usual_install_dirs};
pub use tool::{Tool, ToolKind};
