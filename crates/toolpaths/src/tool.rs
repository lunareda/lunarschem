// SPDX-License-Identifier: GPL-3.0-or-later
//! The outside programs and folders FerroSchem knows about, with the names used for them in
//! the workspace file, in the environment and on screen.

use serde::{Deserialize, Serialize};

/// Whether a [`Tool`] entry names a program to run or a folder to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolKind {
    Program,
    Folder,
}

/// An outside program or folder FerroSchem can use. The order is the order on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Ngspice,
    NgspiceScripts,
    NgspiceLibs,
    Openvaf,
    Cc,
    Iverilog,
    Vvp,
    Verilator,
    Ghdl,
    Magic,
    Netgen,
    Klayout,
    Python,
    Tclsh,
    PdkRoot,
}

impl Tool {
    /// Every tool, in the order shown on the Tools page and by `doctor`.
    pub const ALL: [Self; 15] = [
        Self::Ngspice,
        Self::NgspiceScripts,
        Self::NgspiceLibs,
        Self::Openvaf,
        Self::Cc,
        Self::Iverilog,
        Self::Vvp,
        Self::Verilator,
        Self::Ghdl,
        Self::Magic,
        Self::Netgen,
        Self::Klayout,
        Self::Python,
        Self::Tclsh,
        Self::PdkRoot,
    ];

    /// The key in the workspace file's `[tools]` table and in `--tool key=path`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Ngspice => "ngspice",
            Self::NgspiceScripts => "ngspice_scripts",
            Self::NgspiceLibs => "ngspice_libs",
            Self::Openvaf => "openvaf",
            Self::Cc => "cc",
            Self::Iverilog => "iverilog",
            Self::Vvp => "vvp",
            Self::Verilator => "verilator",
            Self::Ghdl => "ghdl",
            Self::Magic => "magic",
            Self::Netgen => "netgen",
            Self::Klayout => "klayout",
            Self::Python => "python",
            Self::Tclsh => "tclsh",
            Self::PdkRoot => "pdk_root",
        }
    }

    /// The tool with workspace key `key`.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        let key = key.trim().to_ascii_lowercase().replace('-', "_");
        Self::ALL.into_iter().find(|t| t.key() == key)
    }

    /// The environment variable that names it, as each runner read before.
    #[must_use]
    pub const fn env_var(self) -> &'static str {
        match self {
            Self::Ngspice => "NGSPICE_BIN",
            Self::NgspiceScripts => "FERROSCHEM_NGSPICE_SCRIPTS",
            Self::NgspiceLibs => "FERROSCHEM_NGSPICE_LIBS",
            Self::Openvaf => "OPENVAF_BIN",
            Self::Cc => "CC",
            Self::Iverilog => "IVERILOG_BIN",
            Self::Vvp => "VVP_BIN",
            Self::Verilator => "VERILATOR_BIN",
            Self::Ghdl => "GHDL_BIN",
            Self::Magic => "MAGIC_BIN",
            Self::Netgen => "NETGEN_BIN",
            Self::Klayout => "KLAYOUT_BIN",
            Self::Python => "FERROSCHEM_PYTHON_BIN",
            Self::Tclsh => "TCLSH_BIN",
            Self::PdkRoot => "PDK_ROOT",
        }
    }

    /// The program's usual name, looked for on `PATH`; `None` for a folder.
    #[must_use]
    pub const fn program_name(self) -> Option<&'static str> {
        match self {
            Self::Ngspice => Some("ngspice"),
            Self::Openvaf => Some("openvaf"),
            Self::Cc => Some("cc"),
            Self::Iverilog => Some("iverilog"),
            Self::Vvp => Some("vvp"),
            Self::Verilator => Some("verilator"),
            Self::Ghdl => Some("ghdl"),
            Self::Magic => Some("magic"),
            Self::Netgen => Some("netgen"),
            Self::Klayout => Some("klayout"),
            Self::Python => Some("python3"),
            Self::Tclsh => Some("tclsh"),
            Self::NgspiceScripts | Self::NgspiceLibs | Self::PdkRoot => None,
        }
    }

    #[must_use]
    pub const fn kind(self) -> ToolKind {
        match self.program_name() {
            Some(_) => ToolKind::Program,
            None => ToolKind::Folder,
        }
    }

    /// The name shown in the app.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ngspice => "ngspice",
            Self::NgspiceScripts => "ngspice scripts folder",
            Self::NgspiceLibs => "ngspice code model folder",
            Self::Openvaf => "OpenVAF (Verilog-A)",
            Self::Cc => "C compiler (XSPICE code models)",
            Self::Iverilog => "Icarus Verilog compiler",
            Self::Vvp => "Icarus Verilog runtime (vvp)",
            Self::Verilator => "Verilator",
            Self::Ghdl => "GHDL",
            Self::Magic => "Magic",
            Self::Netgen => "Netgen",
            Self::Klayout => "KLayout",
            Self::Python => "Python",
            Self::Tclsh => "Tcl shell",
            Self::PdkRoot => "PDK root folder",
        }
    }

    /// The argument that makes the program print its version, if it has one.
    #[must_use]
    pub const fn version_args(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Ngspice => Some(&["-v"]),
            Self::Iverilog => Some(&["-V"]),
            Self::Vvp => Some(&["-V"]),
            Self::Magic => Some(&["-dnull", "-noconsole", "--version"]),
            Self::Netgen => None,
            Self::Tclsh => None,
            Self::Openvaf
            | Self::Cc
            | Self::Verilator
            | Self::Ghdl
            | Self::Klayout
            | Self::Python => Some(&["--version"]),
            Self::NgspiceScripts | Self::NgspiceLibs | Self::PdkRoot => None,
        }
    }
}
