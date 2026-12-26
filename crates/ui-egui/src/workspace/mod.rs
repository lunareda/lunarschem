// SPDX-License-Identifier: GPL-3.0-or-later
//! Workspace Explorer panel, nested folder tree, Quick Open (`Cmd/Ctrl+P`),
//! top-bar Workspace Switcher, and file/folder/workspace modal dialogs.

pub mod dialogs;
pub mod panel;
pub mod quick_open;
pub mod switcher;
pub mod tree;

use crate::style::icons::IconId;

/// File name endings **Open...** offers: every kind of file that has a way to open.
pub const OPEN_EXTENSIONS: &[&str] = &[
    "lsch", "lsym", "fsch", "fsym", "sch", "sym", "gds", "gds2", "gdsii", "gz", "mag", "def",
    "lef", "raw", "vcd", "fst", "v", "sv", "vh", "svh", "vhd", "vhdl", "lib", "mod", "model",
    "sub", "cir", "sp", "spi", "spice", "ckt", "inc", "lua", "tcl", "py",
];

pub use lunarschem_script::folder::SKIPPED_DIRS;

/// Broad file category for icons and opening dispatch inside a workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceFileKind {
    Schematic,
    Symbol,
    Hdl,
    Layout,
    /// Simulation results.
    Waveform,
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
            "lunarschem.toml"
                | "lunarschem.yaml"
                | "lunarschem.yml"
                | "ferroschem.toml"
                | "lunarschem.local.toml"
                | "lunarschem.local.yaml"
                | "lunarschem.local.yml"
                | "lunarschem.lock"
                | "xschemrc"
        ) {
            return Self::Config;
        }
        // Layouts are often gzipped.
        let base = base.strip_suffix(".gz").unwrap_or(base);
        let ext = base.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        match ext {
            "lsch" | "fsch" | "sch" => Self::Schematic,
            "lsym" | "fsym" | "sym" => Self::Symbol,
            "v" | "sv" | "vh" | "svh" | "vhd" | "vhdl" | "py" => Self::Hdl,
            "gds" | "gds2" | "gdsii" | "mag" | "def" | "lef" | "tlef" => Self::Layout,
            "raw" | "vcd" | "fst" => Self::Waveform,
            "lua" | "tcl" => Self::Script,
            "cir" | "sp" | "spi" | "spice" | "ckt" | "sub" | "inc" | "lib" | "mod" | "model"
            | "va" => Self::Model,
            _ => Self::Other,
        }
    }

    /// Opened as a schematic or symbol: those, and files whose name says nothing.
    #[must_use]
    pub const fn is_design(self) -> bool {
        matches!(
            self,
            Self::Schematic | Self::Symbol | Self::Config | Self::Other
        )
    }

    #[must_use]
    pub const fn icon(self) -> IconId {
        match self {
            Self::Schematic => IconId::FileText,
            Self::Symbol => IconId::EditSymbol,
            Self::Hdl => IconId::FileText,
            Self::Layout => IconId::Polygon,
            Self::Waveform => IconId::Waveform,
            Self::Script => IconId::Terminal,
            Self::Config => IconId::Sliders,
            Self::Model => IconId::Spice,
            Self::Other => IconId::FileText,
        }
    }

    /// The short name of the kind of `path`.
    #[must_use]
    pub fn badge(path: &str) -> &'static str {
        let lower = path.to_ascii_lowercase();
        let ends = |endings: &[&str]| endings.iter().any(|ending| lower.ends_with(ending));
        match Self::classify(path) {
            Self::Layout if ends(&[".def"]) => "DEF",
            Self::Layout if ends(&["lef"]) => "LEF",
            Self::Layout if ends(&[".mag"]) => "MAG",
            Self::Model if ends(&[".spice", ".sp", ".spi", ".cir", ".ckt"]) => "SPI",
            Self::Schematic => "SCH",
            Self::Symbol => "SYM",
            Self::Hdl => "HDL",
            Self::Layout => "GDS",
            Self::Waveform => "WAV",
            Self::Script => "SCR",
            Self::Config => "CFG",
            Self::Model => "MOD",
            Self::Other => "",
        }
    }
}

/// What a new file in a workspace is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewFileKind {
    Schematic,
    Symbol,
    Verilog,
}

impl NewFileKind {
    pub const ALL: [Self; 3] = [Self::Schematic, Self::Symbol, Self::Verilog];

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Schematic => "New Schematic",
            Self::Symbol => "New Symbol",
            Self::Verilog => "New Verilog File",
        }
    }

    /// Added to a name that has no extension of this kind of file.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Schematic => ".lsch",
            Self::Symbol => ".lsym",
            Self::Verilog => ".v",
        }
    }

    #[must_use]
    pub fn file_name(self, name: &str) -> String {
        let kind = match self {
            Self::Schematic => WorkspaceFileKind::Schematic,
            Self::Symbol => WorkspaceFileKind::Symbol,
            Self::Verilog => WorkspaceFileKind::Hdl,
        };
        if WorkspaceFileKind::classify(name) == kind {
            name.to_owned()
        } else {
            format!("{name}{}", self.extension())
        }
    }
}

/// What a new Verilog file starts with: an empty module named as the file. Empty for another language.
#[must_use]
pub fn new_source_text(file_name: &str) -> String {
    let (stem, extension) = file_name.rsplit_once('.').unwrap_or((file_name, ""));
    if !["v", "sv"]
        .iter()
        .any(|v| extension.eq_ignore_ascii_case(v))
    {
        return String::new();
    }
    let word = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
    let mut name: String = stem.chars().map(word).collect();
    if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        name.insert(0, '_');
    }
    format!("module {name} (\n);\n\nendmodule\n")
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

/// Validate moving `old_rel` into `target_dir` (`""` for workspace root) and return the new path.
pub fn validate_move_target(
    old_rel: &str,
    target_dir: &str,
    is_dir: bool,
) -> Result<String, &'static str> {
    let old = old_rel.trim_matches('/');
    let dst_dir = target_dir.trim_matches('/');
    if old.is_empty() {
        return Err("Invalid source path");
    }
    let (current_parent, base) = old.rsplit_once('/').unwrap_or(("", old));
    if dst_dir == current_parent {
        return Err("Already in that folder");
    }
    if is_dir && (dst_dir == old || dst_dir.starts_with(&format!("{old}/"))) {
        return Err("Cannot move a folder into itself or a subfolder");
    }
    Ok(join_rel(dst_dir, base))
}

/// Choose a non-colliding sibling copy path (e.g. `amp_copy.lsch`) for duplicating a file.
#[must_use]
pub fn duplicate_rel_path(rel_file: &str, existing_files: &[String]) -> String {
    let clean = rel_file.trim_matches('/');
    let (parent, name) = clean.rsplit_once('/').unwrap_or(("", clean));
    let (stem, ext) = match name.rfind('.') {
        Some(idx) if idx > 0 => (&name[..idx], &name[idx..]),
        _ => (name, ""),
    };
    for idx in 1..=999 {
        let copy_name = if idx == 1 {
            format!("{stem}_copy{ext}")
        } else {
            format!("{stem}_copy_{idx}{ext}")
        };
        let candidate = join_rel(parent, &copy_name);
        if !existing_files.iter().any(|p| p == &candidate) {
            return candidate;
        }
    }
    join_rel(parent, &format!("{stem}_copy_1000{ext}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_validation_blocks_noop_and_self_or_descendant_folder() {
        assert_eq!(
            validate_move_target("blocks/amp.lsch", "", false),
            Ok("amp.lsch".to_owned())
        );
        assert_eq!(
            validate_move_target("amp.lsch", "sub", false),
            Ok("sub/amp.lsch".to_owned())
        );
        assert!(validate_move_target("blocks/amp.lsch", "blocks", false).is_err());
        assert!(validate_move_target("blocks", "blocks", true).is_err());
        assert!(validate_move_target("blocks", "blocks/nested", true).is_err());
    }

    #[test]
    fn duplicate_rel_path_picks_next_free_copy_suffix() {
        let existing = vec!["sub/amp.lsch".to_owned(), "sub/amp_copy.lsch".to_owned()];
        assert_eq!(
            duplicate_rel_path("sub/amp.lsch", &existing),
            "sub/amp_copy_2.lsch"
        );
        assert_eq!(duplicate_rel_path("readme", &existing), "readme_copy");
    }
}
