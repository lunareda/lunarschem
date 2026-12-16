// SPDX-License-Identifier: GPL-3.0-or-later
//! Workspace Explorer panel, nested folder tree, Quick Open (`Cmd/Ctrl+P`),
//! top-bar Workspace Switcher, and file/folder/workspace modal dialogs.

pub mod dialogs;
pub mod panel;
pub mod quick_open;
pub mod switcher;
pub mod tree;

use crate::style::icons::IconId;

/// Broad file category for icons and opening dispatch inside a workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceFileKind {
    Schematic,
    Symbol,
    Hdl,
    Layout,
    Script,
    Config,
    Model,
    Other,
}

impl WorkspaceFileKind {
    #[must_use]
    pub fn classify(rel_path: &str) -> Self {
        let lower = rel_path.to_ascii_lowercase();
        let base = lower.rsplit('/').next().unwrap_or(&lower);
        if matches!(
            base,
            "ferroschem.toml"
                | "ferroschem.yaml"
                | "ferroschem.yml"
                | "ferroschem.local.toml"
                | "ferroschem.local.yaml"
                | "ferroschem.local.yml"
                | "ferroschem.lock"
                | "xschemrc"
        ) {
            return Self::Config;
        }
        let ext = base.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        match ext {
            "fsch" | "sch" => Self::Schematic,
            "fsym" | "sym" => Self::Symbol,
            "v" | "sv" | "vh" | "svh" | "vhd" | "vhdl" => Self::Hdl,
            "gds" | "gds2" | "gdsii" | "mag" => Self::Layout,
            "lua" | "tcl" | "py" => Self::Script,
            "cir" | "sp" | "spice" | "lib" | "va" | "mod" => Self::Model,
            _ => Self::Other,
        }
    }

    #[must_use]
    pub const fn icon(self) -> IconId {
        match self {
            Self::Schematic => IconId::FileText,
            Self::Symbol => IconId::EditSymbol,
            Self::Hdl => IconId::FileText,
            Self::Layout => IconId::Polygon,
            Self::Script => IconId::Terminal,
            Self::Config => IconId::Sliders,
            Self::Model => IconId::Spice,
            Self::Other => IconId::FileText,
        }
    }

    #[must_use]
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Schematic => "SCH",
            Self::Symbol => "SYM",
            Self::Hdl => "HDL",
            Self::Layout => "GDS",
            Self::Script => "SCR",
            Self::Config => "CFG",
            Self::Model => "MOD",
            Self::Other => "",
        }
    }
}

/// Validate a single file or folder name entered in a workspace dialog.
pub fn validate_entry_name(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a name");
    }
    if trimmed == "." || trimmed == ".." {
        return Err("Name cannot be `.` or `..`");
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains('\0') {
        return Err("Name cannot contain `/` or `\\`");
    }
    Ok(trimmed.to_owned())
}

/// Join a relative directory (`""` for root) and a validated child name.
#[must_use]
pub fn join_rel(dir: &str, name: &str) -> String {
    let clean_dir = dir.trim_matches('/');
    if clean_dir.is_empty() {
        name.to_owned()
    } else {
        format!("{clean_dir}/{name}")
    }
}

/// Normalize a filesystem path to forward slashes without a trailing slash for comparison.
#[must_use]
pub fn normalize_path(path: &str) -> String {
    let norm = path.replace('\\', "/");
    norm.trim_end_matches('/').to_owned()
}
